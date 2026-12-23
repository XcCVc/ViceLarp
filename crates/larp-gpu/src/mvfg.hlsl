// mvfg.hlsl - larp's own frame generation from the title's motion vectors and depth (crate::mvfg). Ported from the
// PS5 frame generator of the same title (ps5-mvfg fork, native/m3b3/mvfg.comp), whose rules and numbers were tuned
// there against real frames; what was changed since is measured against true in-between pictures (mvfg/pictures.rs).
// One source, compiled once per pass with PASS defined.
//
// Convention: motion vectors in render pixels after the title's scale, pointing from frame B (the newer, t = 1) to
// frame A (the older, t = 0): A(p + m(p)) = B(p). Depth is kept as rz, 1 at the near plane and 0 at the far one
// (the title's own depth where it is inverted, else 1 - depth), so "farther" is "smaller" in every comparison.
//
// passes, once a generation: 1 prep (B's motion dilated by nearest depth, what is kept of B, and A's motion on from A),
// 8 what stands still on the screen (at the picture's size);
// for each generated frame: 0 clear (keys and level 0), 2 scatter keys (B's texels to time t, 2x2 footprint, the
// nearest wins), 3 scatter motion (the winners), 4 pyramid down (farthest valid child), 5 pyramid up (holes take the
// parent), 6 resolve at the picture's size;
// 7 the title's interface put back over a frame generated from pictures without it (crate::mvfg::interface).

cbuffer Constants : register(b0)
{
    uint2 rsz;      // the size of B's motion and depth in use (render pixels)
    uint2 rszA;     // A's
    uint2 osz;      // the picture's size
    float2 vscale;  // B's motion vectors to render pixels
    float t;        // this generated frame's time, 0 (A) to 1 (B)
    uint level;     // passes 4 and 5: the finer level of the two; pass 1: 1 to ask whether the camera went on (F_CUT)
    uint flags;
    float nearp;    // the near and far plane distances
    float farp;
    uint pad0;
    float2 jitter;  // B's depth and motion are sampled this far (render pixels) from where the picture shows them
    float2 jitterA; // A's
    uint2 pad1;
    // The camera's moves, for what stands still in the world (crate::mvfg::Between): B to A, A to B, and A to the
    // frame before it.
    float4 toA[3];
    float4 toB[3];
    float4 beforeA[3];
};

// flags
#define F_DEPTH_INVERTED 1u
#define F_HDR 2u       // the picture is linear scRGB (half float), not display-encoded
#define F_ANEW 4u      // no history (first frame, reset): only what the next generation needs of B
#define F_MVFLIP 256u  // the title's vectors point the other way
#define F_PQ 512u      // the picture is HDR10 PQ (R10G10B10A2_UNORM)
#define F_CUT 1024u    // A is right behind a cut: the camera's move to it is not known
// Rules turned off to compare (LARP_MVFG_OFF). With none off, as for everybody else, nothing asks for them: what they
// alone need is a twentieth of the last pass (crate::mvfg::pass_source).
#ifdef ALL_RULES
#define F_NOGAP 0u
#define F_NOEDGE 0u
#define F_NOSHADE 0u
#define F_NOCORE 0u
#define F_NOBOTH 0u
#define F_NOFRINGE 0u
#else
#define F_NOGAP 8u
#define F_NOEDGE 16u
#define F_NOSHADE 32u
#define F_NOCORE 64u
#define F_NOBOTH 128u
#define F_NOFRINGE 0x80000000u
#endif

float3 pq_encode(float3 lin)
{
    const float3 y = pow(saturate(lin * (80.0 / 10000.0)), 0.1593017578);
    return pow((0.8359375 + 18.8515625 * y) / (1.0 + 18.6875 * y), 78.84375);
}
float3 pq_decode(float3 e)
{
    const float3 p = pow(saturate(e), 1.0 / 78.84375);
    return pow(max(p - 0.8359375, 0.0) / max(18.8515625 - 18.6875 * p, 1e-6), 1.0 / 0.1593017578) * (10000.0 / 80.0);
}

Texture2D<float4> frameA : register(t0);
Texture2D<float4> frameB : register(t1);
Texture2D<float4> depthB : register(t2);
Texture2D<float4> mvB : register(t3);
RWTexture2D<float4> dil : register(u0); // B's motion dilated, its rz, and 1 + `ratio`
RWBuffer<uint> keys : register(u1);
// The motion at time t, its rz, and what it is worth: 1 + `ratio` where B's texel landed, FILLED where a hole took its
// parent's, 0 a hole.
RWTexture2D<float4> lvl[6] : register(u2);
RWTexture2D<float4> outImg : register(u8);
// A frame's motion, rz, and the nearest rz of the four texels beside. B's motion is the title's, to the frame before.
// A's was that too, and is, from pass 1 on, how what is there moves from B to A (`follow`), in B's render pixels.
RWTexture2D<float4> ownB : register(u9);
RWTexture2D<float4> ownA : register(u10);
// 1 where the picture stands still on the screen while the title's motion says it moves (pass 8)
RWTexture2D<uint> still : register(u11);
SamplerState linearClamp : register(s0);

static const float FILLED = 0.75;
// Past the most of 1 + `ratio`: what is there turns on the screen, a wheel (`turn_at`). `dil` and `lvl` have how it
// moves as a whole then, and above TURNS the way to its middle (`way_of`).
static const float TURNS = 16.0;

float rz_of(float d) { return (flags & F_DEPTH_INVERTED) != 0u ? d : 1.0 - d; }
float meters(float rz)
{
    const float n = min(nearp, farp), f = max(nearp, farp);
    // (Both kinds of depth as one division, by what is the same everywhere: each place is asked for its distance.)
    const float4 k = f > 1e6 || f <= n ? float4(n, 0.0, 1.0, 1e-9) : float4(n * f, n, f - n, 0.0);
    return rz <= 0.0 ? 1e5 : k.x / (k.y + max(rz, k.w) * k.z);
}
float rzB(int2 q) { return rz_of(depthB.Load(int3(clamp(q, int2(0, 0), int2(rsz) - 1), 0)).x); }
float2 mB(int2 q)
{
    const float2 m = mvB.Load(int3(clamp(q, int2(0, 0), int2(rsz) - 1), 0)).xy * vscale;
    return (flags & F_MVFLIP) != 0u ? -m : m;
}

// The view distance in A over the one in B, of a point that stands still in the world.
float ratio(float2 at, float rz)
{
    const float z = min(meters(rz), 1e4);
    const float2 d = float2(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0);
    return clamp(dot(toA[2].xyz, float3(d, 1.0)) + toA[2].w / z, 0.25, 4.0);
}
// How far a place is from B towards A at the time t: even steps in the world are uneven ones on the screen where the
// distance changes (a turning camera: 4 pixels at the picture's sides at 200 pixels a frame).
float share(float k) { return (1.0 - t) * k / ((1.0 - t) * k + t); }

bool inside(float2 q) { return all(q >= float2(0.0, 0.0)) && all(q < float2(osz)); }
int2 texelB(float2 c) { return clamp(int2(floor(c * float2(rsz) / float2(osz) + jitter)), int2(0, 0), int2(rsz) - 1); }
int2 texelA(float2 c) { return clamp(int2(floor(c * float2(rszA) / float2(osz) + jitterA)), int2(0, 0), int2(rszA) - 1); }
#if PASS == 1 || PASS == 6 // ---------------- what turns ----------------
#if PASS == 1
float2 motionB(int2 q) { return mB(q); }
#else
float2 motionB(int2 q) { return ownB[clamp(q, int2(0, 0), int2(rsz) - 1)].xy; }
#endif
// How a motion changes to a texel beside, from how it does two texels on, `a`, and from two texels back, `b`: on both
// sides, or, at the edge of a thing, on the side that is of the same one.
float2 change(float2 a, float2 b)
{
    return 0.5 * (length(a - b) < 1.0 + 0.25 * length(a) ? 0.5 * (a + b) : dot(a, a) < dot(b, b) ? a : b);
}
// What turns goes along arcs, and its vectors are their chords: half way along those a wheel would have shrunk.
// `to_A`: how what is round the texel `o` of B is turned from B to A; `angle` by how much, 0 where it is no turn (the
// ground slides or grows, but nothing there goes round).
float turn_at(int2 o, float2 m, out float2x2 to_A)
{
    to_A = float2x2(1.0, 0.0, 0.0, 1.0);
    // (One look is enough for most: on what turns no two places move alike.)
    const float2 right = motionB(o + int2(2, 0)) - m;
    [branch] if (dot(right, right) < 0.04)
        return 0.0;
    const float2 x = change(right, m - motionB(o - int2(2, 0)));
    const float2 y = change(motionB(o + int2(0, 2)) - m, m - motionB(o - int2(0, 2)));
    to_A = float2x2(1.0 + x.x, y.x, x.y, 1.0 + y.y);
    const float d = determinant(to_A), c = 0.5 * (to_A[0][0] + to_A[1][1]);
    return d > 0.4 && d < 2.0 && c * c < 0.94 * d ? acos(c / sqrt(d)) : 0.0;
}
// The turn `to_A`, by `angle`, at the share `u` of its way.
float2x2 part_of(float2x2 to_A, float angle, float u)
{
    const float size = sqrt(determinant(to_A));
    const float a = sin(u * angle) / sin(angle) / size, b = sin((1.0 - u) * angle) / sin(angle);
    return pow(size, u) *
           float2x2(a * to_A[0][0] + b, a * to_A[0][1], a * to_A[1][0], a * to_A[1][1] + b);
}
// `d` before the turn `by`.
float2 back(float2x2 by, float2 d)
{
    return float2(by[1][1] * d.x - by[0][1] * d.y, by[0][0] * d.y - by[1][0] * d.x) / determinant(by);
}
// The way from a texel to the middle of what turns there, in steps of 4 texels and up to 88 each way, as a number that
// a half float keeps above TURNS.
float way_kept(float2 way)
{
    const float2 n = clamp(round(way / 4.0), -22.0, 22.0) + 22.0;
    return n.x + 45.0 * n.y;
}
int2 way_of(float w)
{
    const uint n = uint(w - TURNS);
    return (int2(n % 45u, n / 45u) - 22) * 4;
}
// From the middle of what turns to the place that moves by `m`, where it all moves by `whole`.
float2 from_middle(float2x2 to_A, float2 m, float2 whole)
{
    const float2 r = m - whole;
    const float4 j = float4(to_A[0][0] - 1.0, to_A[0][1], to_A[1][0], to_A[1][1] - 1.0);
    return float2(j.w * r.x - j.y * r.y, j.x * r.y - j.z * r.x) / (j.x * j.w - j.y * j.z);
}
#endif
#if PASS == 1 // ---------------- prep: dilate B's motion by nearest depth ----------------
// What is in A's texel `o` moves from B to A by this, in B's render pixels: as the camera moved it since, and as it
// moved itself up to A, over level ground (its motion then gives how far, and how far away, unless it is near the
// height of the eye).
float2 as_before(int2 o, float4 a)
{
    const float2 at = (float2(o) + 0.5 - jitterA) / float2(rszA);
    const float z = min(meters(a.z), 1e4);
    const float2 was = at + a.xy / float2(rszA); // its place in the frame before A
    const float3 p = float3(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 1.0) * z;
    const float3 stood = float3(dot(beforeA[0], float4(p, 1.0)), dot(beforeA[1], float4(p, 1.0)), dot(beforeA[2], float4(p, 1.0)));
    const float2 s = float2(was.x * 2.0 - 1.0, 1.0 - was.y * 2.0);
    // (It stood still on the screen while the camera moved: the player's own car or character. It stays there.)
    const float2 swept = (float2(stood.x, -stood.y) / max(stood.z, 1e-3) * 0.5 + 0.5 - at) * float2(rszA);
    if (length(swept) > 2.0 && length(a.xy) < 0.25 * length(swept) + 0.7)
        return a.xy * float2(rsz) / float2(rszA);
    // the way it went itself, in the camera's axes: none up or down
    float dz = abs(s.y) > 0.1 ? stood.z - stood.y / s.y : 0.0;
    dz = abs(dz) < 0.15 * z ? dz : 0.0;
    float3 way = float3(stood.x - s.x * (stood.z - dz), 0.0, dz);
    // under half a render pixel: it stands still
    if (abs(way.x) / max(stood.z, 1e-3) * float(rszA.x) < 1.0 && abs(dz) < 0.02 * z)
        way = float3(0.0, 0.0, 0.0);
    for (int k = 0; k < 2; ++k)
        way = float3(dot(toB[0].xyz, way), dot(toB[1].xyz, way), dot(toB[2].xyz, way));
    const float3 q = float3(dot(toB[0], float4(p, 1.0)), dot(toB[1], float4(p, 1.0)), dot(toB[2], float4(p, 1.0))) + way;
    const float w = max(q.z, 1e-3);
    return (at - float2(q.x / w * 0.5 + 0.5, 0.5 - q.y / w * 0.5)) * float2(rsz);
}
// Right behind a cut the camera's move to A is not known, and taken for the one since (`beforeA`). Whether A's own
// motion says so too at the `n`th of 64 places over the picture, for what stands still in the world there.
static const uint AGREE = 16; // of 64: the camera went on as it did
uint agrees(uint2 n)
{
    const int2 o = int2((n * 2 + 1) * rszA / 16);
    const float4 a = ownA[o];
    const float2 at = (float2(o) + 0.5 - jitterA) / float2(rszA);
    const float4 p = float4(float3(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 1.0) * min(meters(a.z), 1e4), 1.0);
    const float3 stood = float3(dot(beforeA[0], p), dot(beforeA[1], p), dot(beforeA[2], p));
    const float2 swept = (float2(stood.x, -stood.y) / max(stood.z, 1e-3) * 0.5 + 0.5 - at) * float2(rszA);
    return length(a.xy - swept) < 1.0 + 0.1 * length(swept) ? 1u : 0u;
}
// What is in A's texel `o` moves from B to A by this. Where the camera did not go on as it did, as what stands still in
// the world moves, unless B's own motion where it leads to says as before (it stands still on the screen).
float2 follow(int2 o, float4 a)
{
    const float2 m = as_before(o, a);
    [branch] if ((flags & F_CUT) == 0u)
        return m;
    [branch] if (keys[0] >= AGREE)
        return m;
    const float2 at = (float2(o) + 0.5 - jitterA) / float2(rszA);
    const float z = min(meters(a.z), 1e4);
    const int2 there = int2(floor(at * float2(rsz) + jitter - m));
    [branch] if (length(mB(there) - m) < 1.0 + 0.05 * length(m) && abs(meters(rzB(there)) - z) < 0.2 * z + 0.3)
        return m;
    const float4 p = float4(float3(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 1.0) * z, 1.0);
    const float3 q = float3(dot(toB[0], p), dot(toB[1], p), dot(toB[2], p));
    const float w = max(q.z, 1e-3);
    return (at - float2(q.x / w * 0.5 + 0.5, 0.5 - q.y / w * 0.5)) * float2(rsz);
}
// How what turns at B's texel `o` moves as a whole: as the first thing over it that does not turn and is about as far
// away does, a wheel's car. `change` is how much the motion changes there from a texel to the next.
bool moves_as(int2 o, float change, out float2 whole)
{
    const float z = meters(rzB(o));
    float up = 3.0;
    whole = float2(0.0, 0.0);
    for (int i = 0; i < 14 && float(o.y) >= up; ++i, up *= 1.4)
    {
        const int2 q = o - int2(0, int(up));
        whole = mB(q);
        if (length(mB(q + int2(2, 0)) - whole) < 0.7 * change)
            return abs(meters(rzB(q)) - z) < 0.1 * z + 0.2;
    }
    return false;
}
// The places round a texel: 0 is itself, 1 to 8 those beside it, 9 to 16 the same twice as far.
static const int2 DIRS[8] = { int2(1, 0), int2(1, 1), int2(0, 1), int2(-1, 1),
                              int2(-1, 0), int2(-1, -1), int2(0, -1), int2(1, -1) };
static const int ROWS[9] = { 6, 7, 8, 5, 0, 1, 4, 3, 2 };
int2 around(int i) { return i == 0 ? int2(0, 0) : DIRS[(i - 1) & 7] * (1 + ((i - 1) >> 3)); }
// Is what is at B's texel `o` there two texels to one side of it too, and up or down of it? A wire is not, and a post's
// edge, whose motion is as unlike that of what is beside them as if it bent away.
bool goes_on(int2 o)
{
    const float aside = max(rzB(o + int2(2, 0)), rzB(o - int2(2, 0)));
    const float up_down = max(rzB(o + int2(0, 2)), rzB(o - int2(0, 2)));
    return min(aside, up_down) > 0.9 * rzB(o);
}
// Whether B's texel `o`, which moves by `m`, is of something that turns: how that moves as a whole then, and where its
// middle is. Seen aslant it bends away beside its outline, and how the motion changes there is no turn (it is squeezed
// or drawn out): then it is one if a place near it turns, and `o` moves as it does there.
bool turns_with(int2 o, float2 m, out float2 whole, out float2 middle)
{
    whole = middle = float2(0.0, 0.0);
    float2x2 to_A;
    float angle = turn_at(o, m, to_A);
    const float d = determinant(to_A);
    const bool bent = angle == 0.0 && (d <= 0.4 || d >= 2.0);
    int2 q = o;
    float2 mq = m;
    [branch] if (bent)
    {
        [branch] if (!goes_on(o))
            return false;
        [loop] for (int i = 0; i < 24 && angle == 0.0; ++i)
        {
            q = o + DIRS[i & 7] * (i < 8 ? 5 : i < 16 ? 13 : 30);
            mq = mB(q);
            angle = turn_at(q, mq, to_A);
        }
    }
    // (On its own, before what looks for the whole: both sides of an `||` are worked out, at every texel.)
    [branch] if (angle == 0.0)
        return false;
    [branch] if (!moves_as(q, length(float2(to_A[0][0] - 1.0, to_A[1][0])), whole))
        return false;
    middle = float2(q) - from_middle(to_A, mq, whole);
    // (Once more from near there, where nothing is bent.)
    q = int2(round(lerp(float2(q), middle, 0.7)));
    mq = mB(q);
    float2x2 inner;
    if (turn_at(q, mq, inner) > 0.0)
    {
        to_A = inner;
        middle = float2(q) - from_middle(to_A, mq, whole);
    }
    const float2 r = from_middle(to_A, m, whole);
    return !bent || length(float2(o) - middle - r) < 0.5 * length(r) + 2.0;
}
[numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID)
{
    const int2 o = int2(id.xy);
    [branch] if (level != 0u) // (one group, right behind a cut, before the pass itself)
    {
        InterlockedAdd(keys[0], agrees(id.xy));
        return;
    }
    if ((flags & F_ANEW) == 0u && o.x < int(rszA.x) && o.y < int(rszA.y))
    {
        const float4 a = ownA[o];
        ownA[o] = float4(follow(o, a), a.zw);
    }
    if (o.x >= int(rsz.x) || o.y >= int(rsz.y))
        return;
    // How near what is round the texel is: itself and the eight beside it (row by row: of the equally near the first
    // counts), then the eight twice as far. (Unrolled: `ds` is 17 registers then, not memory read at a moving index.)
    float ds[17];
    float bd = -1.0;
    int nearest = 0;
    [unroll] for (int n = 0; n < 9; ++n)
    {
        const int i = ROWS[n];
        ds[i] = rzB(o + around(i));
        [flatten] if (ds[i] > bd)
        {
            bd = ds[i];
            nearest = i;
        }
    }
    const float2 mo = mB(o);
    int2 of = o + around(nearest); // whose motion it is
    float2 bm = nearest == 0 ? mo : mB(of);
    // An object's edge texels carry a mix of its motion and the background's; they scattered half-way into the gap
    // beside it as a streak in the object's color. Where something clearly farther is within 2 texels, take, of the
    // texels about as near as the nearest, the one whose motion differs most from that farther thing's.
    [branch] if (bd > 0.0 && (flags & F_NOEDGE) == 0u)
    {
        float fd = 1e30;
        int farthest = 0;
        [unroll] for (int i = 1; i < 17; ++i)
        {
            if (i > 8)
                ds[i] = rzB(o + around(i));
            [flatten] if (max(ds[i], 0.0) < fd)
            {
                fd = max(ds[i], 0.0);
                farthest = i;
            }
        }
        const float zn = meters(bd), zf = meters(fd);
        [branch] if (zf > zn * 1.2 + 0.1)
        {
            const float2 fm = mB(o + around(farthest));
            float best = -1.0;
            for (int j = 0; j < 17; ++j)
                [branch] if (ds[j] > bd * 0.9)
                {
                    const int2 q = o + around(j);
                    const float2 m = mB(q);
                    const float e = length(m - fm);
                    if (e > best)
                    {
                        best = e;
                        bm = m;
                        of = q;
                    }
                }
        }
    }
    bd = max(bd, 0.0);
    dil[o] = float4(bm, bd, 1.0 + ratio((float2(o) + 0.5 - jitter) / float2(rsz), bd));
    [branch] if (bd > 0.0 && dot(bm, bm) > 0.01) // (a tenth of a pixel: a wheel's hub hardly moves)
    {
        // (One look is enough for most, before all the rest: on what turns no two places move alike.)
        const float2 right = mB(of + int2(2, 0)) - bm;
        [branch] if (dot(right, right) >= 0.04)
        {
            float2 whole, middle;
            if (turns_with(of, bm, whole, middle))
                dil[o] = float4(whole, bd, TURNS + way_kept(middle - float2(o)));
        }
    }
    ownB[o] = float4(mo, ds[0], max(max(ds[1], ds[5]), max(ds[3], ds[7])));
}
#elif PASS == 0 // ---------------- clear: keys and level 0 ----------------
[numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID)
{
    uint lw, lh;
    lvl[0].GetDimensions(lw, lh);
    const int2 o = int2(id.xy);
    if (o.x >= int(lw) || o.y >= int(lh))
        return;
    if (o.x < int(rsz.x) && o.y < int(rsz.y))
        keys[uint(o.y) * rsz.x + uint(o.x)] = 0u;
    lvl[0][o] = float4(0.0, 0.0, 0.0, 0.0);
}
#elif PASS == 2 || PASS == 3 // ---------------- scatter: B's texels to their place at time t ----------------
static const float DEPTH_BANDS = 32.0; // to a doubling of the distance
void splat(float2 pos, uint key, float4 v)
{
    const int2 f = int2(floor(pos));
    for (int j = 0; j < 4; ++j)
    {
        const int2 q = f + int2(j & 1, j >> 1);
        if (q.x < 0 || q.y < 0 || q.x >= int(rsz.x) || q.y >= int(rsz.y))
            continue;
        const uint i = uint(q.y) * rsz.x + uint(q.x);
#if PASS == 2
        uint was;
        InterlockedMax(keys[i], key, was);
#else
        if (keys[i] == key)
            lvl[0][q] = v;
#endif
    }
}
[numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID)
{
    const int2 o = int2(id.xy);
    if (o.x >= int(rsz.x) || o.y >= int(rsz.y))
        return;
    const float4 v = dil[o];
    if (v.w < 0.5)
        return;
    // (What turns goes as the whole of it does: its outline does not turn.)
    const float k = v.w >= TURNS ? 1.0 : v.w - 1.0;
    const float2 gone = share(k) * v.xy;
    // The nearest texel at the time t wins a place (the road just behind a car has come nearer by B). Depths of one
    // band tie (2 %; at 20 % a wall's near part lost to its far one in a turn), and of those the slower texel wins -
    // what stands still on screen is what was in front. The low bits are the texel's own place, so that one alone
    // matches `keys[i] == key` in PASS == 3 (two would write in no order, a shimmer on outlines).
    const float zt = v.z / ((1.0 - t) * k + t);
    const uint inv_speed = 255u - uint(min(int(length(v.xy)), 255));
    const uint tie = ((uint(o.y) & 0x7Fu) << 7) | (uint(o.x) & 0x7Fu);
    const uint band = zt > 0.0 ? (uint(clamp(int(floor((log2(zt) + 24.0) * DEPTH_BANDS)), 0, 1020)) + 2u) : 1u;
    const uint key = (band << 22) | (inv_speed << 14) | tie;
    splat(float2(o) - jitter + gone, key, v);
}
#elif PASS == 4 // ---------------- pyramid down: each cell = its farthest valid child ----------------
[numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID)
{
    uint sw, sh, dw, dh;
    lvl[level].GetDimensions(sw, sh);
    lvl[level + 1].GetDimensions(dw, dh);
    const uint2 active_src = min(uint2(sw, sh), max((rsz + ((1u << level) - 1u)) >> level, uint2(1u, 1u)));
    const uint2 active_dst = min(uint2(dw, dh), max((rsz + ((1u << (level + 1u)) - 1u)) >> (level + 1u), uint2(1u, 1u)));
    const int2 o = int2(id.xy);
    if (o.x >= int(dw) || o.y >= int(dh))
        return;
    if (o.x >= int(active_dst.x) || o.y >= int(active_dst.y))
    {
        lvl[level + 1][o] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }
    float4 best = float4(0.0, 0.0, 0.0, 0.0);
    float bd = 1e30;
    for (int j = 0; j < 4; ++j)
    {
        const int2 q = o * 2 + int2(j & 1, j >> 1);
        if (q.x >= int(active_src.x) || q.y >= int(active_src.y))
            continue;
        const float4 v = lvl[level][q];
        if (v.w > 0.5 && v.w < TURNS && v.z < bd)
        {
            bd = v.z;
            best = v;
        }
    }
    lvl[level + 1][o] = best;
}
#elif PASS == 5 // ---------------- pyramid up: a hole takes its parent ----------------
[numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID)
{
    uint fw, fh, pw, ph;
    lvl[level].GetDimensions(fw, fh);
    lvl[level + 1].GetDimensions(pw, ph);
    const uint2 active_fine = min(uint2(fw, fh), max((rsz + ((1u << level) - 1u)) >> level, uint2(1u, 1u)));
    const uint2 active_parent = min(uint2(pw, ph), max((rsz + ((1u << (level + 1u)) - 1u)) >> (level + 1u), uint2(1u, 1u)));
    const int2 o = int2(id.xy);
    if (o.x >= int(active_fine.x) || o.y >= int(active_fine.y))
        return;
    if (lvl[level][o].w > 0.5)
        return;
    const float4 p = lvl[level + 1][min(o / 2, int2(active_parent) - 1)];
    if (p.w > 0.5)
        lvl[level][o] = float4(p.xyz, FILLED);
}
#elif PASS == 6 || PASS == 8 // ---------------- resolve: the generated frame at time t ----------------
// Colors are worked on in "8-bit units", 0..255 of a display encoding (as stored for the title's 8-bit pictures, PQ
// for a linear HDR one), so every threshold means what it meant on the PS5.
float4 enc(float4 c)
{
    if ((flags & F_HDR) != 0u)
        return float4(pq_encode(c.rgb) * 255.0, c.a);
    if ((flags & F_PQ) != 0u)
        return float4(saturate(c.rgb) * 255.0, c.a * 255.0);
    return c * 255.0;
}
float4 fetch(Texture2D<float4> s, int2 q) { return enc(s.Load(int3(clamp(q, int2(0, 0), int2(osz) - 1), 0))); }
float4 bilinear(Texture2D<float4> s, float2 q) { return enc(s.SampleLevel(linearClamp, q / float2(osz), 0.0)); }
float3 lp5(Texture2D<float4> s, float2 q)
{
    const int2 c = int2(q);
    float3 a = float3(0.0, 0.0, 0.0);
    for (int k = 0; k < 5; ++k)
    {
        const int2 off = k == 0 ? int2(0, 0) : int2((k & 1) != 0 ? 8 : -8, k > 2 ? 8 : -8);
        a += fetch(s, c + off).rgb;
    }
    return a / 5.0;
}
// What is at the place `c` where nothing of B lands or neither frame has what does: the background. The motion guessed
// (`v`, at `u` of the way), then A's own followed to this place; a candidate is valid when A, where it lands, moves the
// way it assumes, and of the valid ones the farthest wins (`w` 1; 0 where none is, the one nearest to it then).
float4 behind(float2 c, float4 v, float u)
{
    const float2 sc = float2(osz) / float2(rsz), lim = float2(osz);
    float2 cm = v.xy;
    float cz = v.z; // the depth of what moves by `cm`
    float3 best = v.xyz, near_ = v.xyz;
    float best_z = -1.0, near_r = 1e30;
    for (int it = 0; it < 5; ++it)
    {
        const float2 q = c + (1.0 - u) * cm * sc;
        const int2 iq = texelA(q);
        const float4 a = ownA[iq];
        const float2 am = a.xy;
        const float rr = length(am - cm);
        const bool nearer = rr < near_r, valid = rr < max(2.0, 0.25 * length(cm)) && meters(a.z) > best_z;
        [branch] if (inside(q) && (nearer || valid))
        {
            // (Were it as assumed, B would show the same where it leads, or something nearer over it. Farther: it is
            // not. So a fence's board is not taken for what is behind the gap beside it.)
            const float2 qb = c - u * cm * sc;
            if (!inside(qb) || meters(ownB[texelB(qb)].z) <= meters(a.z) * 1.05 + 0.1)
            {
                if (nearer)
                {
                    near_r = rr;
                    // (What A shows there may be what hides it.)
                    near_ = float3(cm, min(cz, a.z));
                }
                if (valid)
                {
                    best_z = meters(a.z);
                    best = float3(cm, a.z);
                }
            }
        }
        cm = am;
        cz = a.z;
        u = share(ratio(c / lim, a.z));
    }
    return best_z >= 0.0 ? float4(best, 1.0) : float4(near_, 0.0);
}
// Does A at `qA` or B at `qB` show something farther than `z`, with nothing nearer beside it? Its color then.
bool farther(float2 qA, float2 qB, float z, out float4 o)
{
    const float4 a = ownA[texelA(qA)], b = ownB[texelB(qB)];
    o = float4(0.0, 0.0, 0.0, 0.0);
    if (inside(qA) && meters(max(a.z, a.w)) > z)
    {
        o = bilinear(frameA, qA);
        return true;
    }
    if (inside(qB) && meters(max(b.z, b.w)) > z)
    {
        o = bilinear(frameB, qB);
        return true;
    }
    return false;
}
// The background where neither frame shows it (the gap in a fence, hidden by one board in A and by the next in B), from
// what is beside it: from where it would be in each frame, `qA` and `qB`, out both ways along `way` (how what hides it
// moves) to the first place clearly farther than that is (`cover`, meters); the two by their nearness. False where
// there is none.
bool beside(float2 qA, float2 qB, float2 way, float cover, out float4 o)
{
    const float z = cover * 1.2 + 0.3;
    const float2 d = dot(way, way) > 1.0 ? normalize(way) : float2(1.0, 0.0);
    float4 one = float4(0.0, 0.0, 0.0, 0.0), other = one, there;
    float to_one = 0.0, to_other = 0.0; // 0: not found yet
    for (int k = 1; k < 13 && (to_one == 0.0 || to_other == 0.0); ++k)
    {
        const float s = 1.0 + 0.5 * float(k * k);
        if (to_one == 0.0 && farther(qA + s * d, qB + s * d, z, there))
        {
            to_one = s;
            one = there;
        }
        if (to_other == 0.0 && farther(qA - s * d, qB - s * d, z, there))
        {
            to_other = s;
            other = there;
        }
    }
    const float w1 = to_one > 0.0 ? 1.0 / to_one : 0.0, w2 = to_other > 0.0 ? 1.0 / to_other : 0.0;
    o = (one * w1 + other * w2) / max(w1 + w2, 1e-6);
    return w1 + w2 > 0.0;
}
float off(float3 a, float3 b)
{
    const float3 d = abs(a - b);
    return max(d.r, max(d.g, d.b));
}
// lp5 of both frames at one place, and how far apart they are there on average, place by place.
void lp5_both(float2 q, out float3 a, out float3 b, out float apart)
{
    const int2 c = int2(q);
    a = b = float3(0.0, 0.0, 0.0);
    apart = 0.0;
    for (int k = 0; k < 5; ++k)
    {
        const int2 d = k == 0 ? int2(0, 0) : int2((k & 1) != 0 ? 8 : -8, k > 2 ? 8 : -8);
        const float3 ca = fetch(frameA, c + d).rgb, cb = fetch(frameB, c + d).rgb;
        a += ca;
        b += cb;
        apart += off(ca, cb);
    }
    a /= 5.0;
    b /= 5.0;
    apart /= 5.0;
}
float4 out_of(float3 c, float a)
{
    if ((flags & F_HDR) != 0u)
        return float4(pq_decode(c / 255.0), a);
    return float4(saturate(c / 255.0), saturate(a / 255.0));
}
#if PASS == 8 // ---------------- what stands still on the screen: once a generation, for all its frames ----------------
// The interface in the picture, subtitles, a sight: the title's motion is that of what is behind them. Such a place is
// about the same in both real frames, and followed with the motion the two are not the same, though what the motion
// leads to is there to be seen (nothing nearer covers it). Where both hold (one color, a pattern that repeats) the 8 by
// 8 pixels around decide: a wall or the sky is also unchanged at most places while its windows go by.
groupshared uint stand, go;
// Is what `there` holds, moving by `m` as it does, the thing at `rz` followed by `mine`, with nothing nearer beside it?
bool same_thing(float4 there, float2 m, float rz, float2 mine)
{
    return meters(max(there.z, there.w)) > meters(rz) * 0.8 - 0.1 && length(m - mine) < 0.25 * length(mine) + 2.0;
}
// Is all of A round the place `c` as far away as `z`? Beside an edge a pixel can be of the one thing and the motion it
// is followed with the other's.
bool all_as_far(float2 c, float z)
{
    bool same = true;
    for (int k = 0; k < 4; ++k)
    {
        const float s = (k & 1) != 0 ? 1.0 : -1.0;
        const float2 d = (k > 1 ? float2(0.0, s) : float2(s, 0.0)) * float2(osz) / float2(rsz);
        same = same && abs(meters(ownA[texelA(c + d)].z) - z) < 0.1 * z + 0.1;
    }
    return same;
}
// `want` against what is at `q`, a pixel of play each way: an edge that comes a little beside its place is the same.
// `e`: how far off it is at `q` itself; under `enough` it is no matter how far.
float differs(Texture2D<float4> tex, float2 q, float3 want, float e, float enough)
{
    for (int k = 0; k < 4 && e > enough; ++k)
        e = min(e, off(want, bilinear(tex, q + float2((k & 1) != 0 ? 1.0 : -1.0, k > 1 ? 1.0 : -1.0)).rgb));
    return e;
}
// Whether more round `c` stands still, of what moves by `m` behind it, as over a map: at two of 16 places a 60th and a
// 30th of the picture's height away. (A post that has come to where another was looks so too, only as wide as it is.)
bool stands_round(float2 c, float2 m)
{
    static const float2 WAYS[4] = {float2(1.0, 0.0), float2(0.7, 0.7), float2(0.0, 1.0), float2(-0.7, 0.7)};
    uint n = 0u;
    [loop] for (int k = 0; k < 16 && n < 2u; ++k)
    {
        const float2 q = c + WAYS[k & 3] * ((k & 4) != 0 ? -1.0 : 1.0) * (k < 8 ? 1.0 : 2.0) * float(osz.y) / 60.0;
        [branch] if (inside(q) && inside(q + m))
        {
            const float3 b = fetch(frameB, int2(q)).rgb;
            n += off(b, bilinear(frameA, q + m).rgb) > max(12.0, 5.0 * off(fetch(frameA, int2(q)).rgb, b)) ? 1u : 0u;
        }
    }
    return n > 1u;
}
[numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID, uint gi : SV_GroupIndex)
{
    if (gi == 0u)
    {
        stand = 0u;
        go = 0u;
    }
    GroupMemoryBarrierWithGroupSync();
    // (The groups lie round the picture's middle, one of them on it: a sight's dot there is a few pixels, which four
    // groups would share. So they begin up to a group before the picture.)
    const int2 p = int2(id.xy) + int2((osz / 2u + 4u) % 8u) - 8;
    const bool there = p.x >= 0 && p.y >= 0 && p.x < int(osz.x) && p.y < int(osz.y);
    uint is_ = 0u; // 1: stands still, 2: may
    bool would = false; // stand still, if A's thing is what B has where A's move before leads to, which nothing says
    if (there)
    {
        const float2 c = float2(p) + 0.5, sc = float2(osz) / float2(rsz);
        const float4 bh = ownB[texelB(c)];
        const float2 mb = bh.xy * sc;
        if (dot(mb, mb) > 4.0)
        {
            const float3 a = fetch(frameA, p).rgb, b = fetch(frameB, p).rgb;
            const float same = off(a, b);
            if (same < 24.0)
            {
                // (What decides below: over 12 and five times `same`, or, for `go`, half of it where that is over 8.
                // Where the colors are less apart there is no need to know whose the place is.)
                const float counts = same > 8.0 ? 0.5 * same : max(12.0, 5.0 * same), enough = max(12.0, counts);
                float differ = 0.0;
                const float2 to = c + mb;
                [branch] if (inside(to))
                {
                    const float e = off(b, bilinear(frameA, to).rgb);
                    [branch] if (e >= counts)
                    {
                        const float4 at_a = ownA[texelA(to)];
                        if (same_thing(at_a, at_a.xy, bh.z, bh.xy))
                            differ = differs(frameA, to, b, e, enough);
                    }
                }
                // (Decided by B's thing alone, A's changes nothing.)
                [branch] if (differ <= 12.0 || same >= 0.2 * differ)
                {
                    // Only B's vectors say where A's thing went: from the place its move before that leads to, the one
                    // whose own vector comes back here. (Where that place shows its color, it did go there.)
                    const float4 ah = ownA[texelA(c)];
                    float2 mf = ah.xy, from = c - mf * sc;
                    float e = 255.0;
                    [branch] if (inside(from))
                        e = off(a, bilinear(frameB, from).rgb);
                    [branch] if (e >= counts)
                    {
                        float4 at_b = ownB[texelB(from)];
                        bool of_it = length(at_b.xy - mf) < max(float(rsz.y) / 120.0, 1.0);
                        [branch] if (!of_it)
                        {
                            const float4 first_b = at_b;
                            const float2 first = from;
                            const float first_e = e;
                            mf = at_b.xy;
                            from = c - mf * sc;
                            at_b = ownB[texelB(from)];
                            [branch] if (inside(from) && length(at_b.xy - mf) < 1.0)
                            {
                                e = off(a, bilinear(frameB, from).rgb);
                                [branch] if (e >= counts)
                                    of_it = all_as_far(c, meters(ah.z));
                            }
                            [branch] if (!of_it && inside(first) && same_thing(first_b, first_b.xy, ah.z, ah.xy))
                            {
                                const float d = differs(frameB, first, a, first_e, enough);
                                [branch] if (d > 12.0 && same < 0.2 * d)
                                    would = stands_round(c, mb);
                            }
                        }
                        [branch] if (of_it && inside(from) && same_thing(at_b, at_b.xy, ah.z, ah.xy))
                            differ = max(differ, differs(frameB, from, a, e, enough));
                    }
                }
                if (differ > 12.0 && same < 0.2 * differ)
                    is_ = 1u;
                else if (same < 2.5)
                    is_ = 2u;
                if (is_ == 1u)
                    InterlockedAdd(stand, 1u);
                else if (same > 8.0 && differ < 0.5 * same)
                    InterlockedAdd(go, 1u);
            }
            else
                InterlockedAdd(go, 1u);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (there)
    {
        const bool of_map = would && stand > 40u && go == 0u; // (over what one frame alone shows)
        still[p] = (is_ == 1u && stand > 3u) || (is_ == 2u && stand > 4u && stand > 4u * go) || of_map ? 1u : 0u;
    }
}
#else
[numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID)
{
    const int2 p = int2(id.xy);
    if (p.x >= int(osz.x) || p.y >= int(osz.y))
        return;
    const float2 sc = float2(osz) / float2(rsz);
    const float2 c = float2(p) + 0.5, lim = float2(osz);
    const float4 b0 = fetch(frameB, p);
    // what stands still on the screen is where it was
    [branch] if (still[p] != 0u)
    {
        outImg[p] = out_of((fetch(frameA, p) * (1.0 - t) + b0 * t).rgb, b0.a);
        return;
    }
    float4 v = lvl[0][clamp(int2(c / sc), int2(0, 0), int2(rsz) - 1)];
    // no motion found at any pyramid level (a band wider than the coarsest cell where the scene enters the frame while
    // turning): B's own motion here
    [branch] if (v.w < 0.5)
        v = float4(ownB[texelB(c)].xyz, FILLED);
    const bool hole = v.w < 0.9;
    const bool turns = v.w >= TURNS;
    float u = hole ? share(ratio(c / lim, v.z)) : turns ? 1.0 - t : share(v.w - 1.0);
    // A gap because B's part has left the frame, not because something covers it (at speed: a line and a box along the
    // bottom and right): B's own motion continued past the frame edge, followed back to the last place inside the frame.
    bool offB = false;
    if (hole && (flags & F_NOCORE) == 0u)
    {
        float2 M = v.xy * sc;
        for (int it = 0; it < 4 && !offB; ++it)
        {
            const float2 d = u * M;
            float2 q = c - d;
            const bool out_ = !inside(q);
            if (out_)
            {
                float s = 1.0;
                if (q.x < 0.5)
                    s = min(s, (c.x - 0.5) / max(d.x, 1e-3));
                if (q.x > lim.x - 0.5)
                    s = min(s, (c.x - (lim.x - 0.5)) / min(d.x, -1e-3));
                if (q.y < 0.5)
                    s = min(s, (c.y - 0.5) / max(d.y, 1e-3));
                if (q.y > lim.y - 0.5)
                    s = min(s, (c.y - (lim.y - 0.5)) / min(d.y, -1e-3));
                q = c - max(s, 0.0) * d;
            }
            const float4 n = ownB[texelB(q)];
            if (out_ && length(n.xy * sc - M) < 0.25 * length(M) + 2.0)
            {
                offB = true;
                v.xyz = n.xyz;
            }
            M = n.xy * sc;
        }
    }
    // (The motion at the edge is not quite the one past it; A had the place itself.)
    for (int e = 0; offB && e < 3; ++e)
    {
        const float2 q = c + (1.0 - share(ratio(c / lim, v.z))) * v.xy * sc;
        const float4 a = ownA[texelA(q)];
        if (!inside(q) || length(a.xy - v.xy) >= max(2.0, 0.25 * length(v.xy)))
            break;
        v.xyz = a.xyz;
    }
    // A gap (nothing of B lands here: it was hidden in B, so it is background). The pyramid's fill often hands it the
    // motion of the object that left, a block-shaped ghost beside the character on camera turns.
    if (hole && !offB && (flags & F_NOGAP) == 0u)
        v.xyz = behind(c, v, u).xyz;
    if (hole)
        u = share(ratio(c / lim, v.z));
    float2 m = v.xy * sc;
    float2 qA = c + (1.0 - u) * m, qB = c - u * m;
    bool onlyB = false;
    // The outline of what turns stays as it is, and is followed like any other thing's. What is inside it has turned:
    // from the same place on it in B, `at`, back to where that was in B itself, and on to A.
    [branch] if (turns)
    {
        const int2 at = texelB(qB);
        bool within = true;
        [unroll] for (int n = 0; n < 4; ++n)
        {
            const int2 d = n < 2 ? int2(4 * n - 2, 0) : int2(0, 4 * n - 10);
            within = within && dil[clamp(at + d, int2(0, 0), int2(rsz) - 1)].w >= TURNS;
        }
        const int2 middle = at + way_of(dil[at].w);
        float2x2 to_A;
        const float angle = within ? turn_at(middle, motionB(middle), to_A) : 0.0;
        [branch] if (angle > 0.0)
        {
            const float2 whole = v.xy;
            const float2x2 part = part_of(to_A, angle, u);
            const float2 r = from_middle(to_A, ownB[at].xy, whole) + qB / sc - (float2(at) + 0.5 - jitter);
            const float2 rB = back(part, r), goes = mul(to_A, rB) - rB;
            // (About there. The texel of B it leads to says where it went itself, and is up to a texel off, `aside`. If
            // it is not of the thing, which ends there, the place is taken for one of the outline.)
            const int2 from = texelB(qB + (rB - r) * sc);
            const float2 p1 = float2(from) + 0.5 - jitter, m1 = ownB[from].xy;
            [branch] if (length(m1 - whole - goes) < 2.0 + 0.25 * length(goes))
            {
                const float2 r1 = from_middle(to_A, m1, whole);
                const float2 aside = back(part, c / sc - p1 - u * whole + r1 - mul(part, r1));
                qB = (p1 + aside) * sc;
                qA = (p1 + m1 + mul(to_A, aside)) * sc;
                m = qA - qB;
                v.xy = m / sc;
                onlyB = dil[texelB(qA - whole * sc)].w < TURNS; // (A shows what is beside it there)
            }
        }
    }
    float zP = meters(v.z);
    const float thing_z = zP;
    float4 al = ownA[texelA(qA)], bl = ownB[texelB(qB)];
    bool seenB = !hole;
    // The rim: B's motion was dilated, so what is right beside something nearer came here with that thing's motion, a
    // line of standing background round everything that moves otherwise. Where neither frame has the thing itself, this
    // is the background: its own motion.
    if (!hole && inside(qA) && inside(qB) && meters(al.z) > zP * 1.2 + 0.3 && meters(bl.z) > zP * 1.2 + 0.3)
    {
        v = float4(bl.xyz, FILLED);
        u = share(ratio(c / lim, v.z));
        m = v.xy * sc;
        qA = c + (1.0 - u) * m;
        qB = c - u * m;
        zP = meters(v.z);
        al = ownA[texelA(qA)];
        bl = ownB[texelB(qB)];
        seenB = meters(bl.z) > zP * 0.8 - 0.1;
        // (Something nearer that moves alike, a post before its wall, is what is here, unless A shows what is farther.)
        if (!seenB && inside(qB) && length(bl.xy - v.xy) < 1.0 + 0.05 * length(v.xy) &&
            meters(bl.z) > thing_z * 1.2 + 0.3 && (!inside(qA) || meters(al.z) < meters(bl.z) * 1.2 + 0.3))
        {
            seenB = true;
            v.z = bl.z;
            zP = meters(v.z);
        }
        // (nor does A show it there: between two legs, both frames have a leg where it leads)
        if (!seenB && (!inside(qA) || meters(al.z) < zP * 0.97 - 0.05 || meters(al.z) > zP * 1.3 + 1.0))
        {
            const float4 w = behind(c, v, u);
            // (Without a proof only where it is behind the thing: a crossing car came out worse otherwise.)
            if (w.w > 0.0 || meters(w.z) > thing_z * 1.05)
            {
                v.xyz = w.xyz;
                u = share(ratio(c / lim, v.z));
                m = v.xy * sc;
                qA = c + (1.0 - u) * m;
                qB = c - u * m;
                zP = meters(v.z);
                al = ownA[texelA(qA)];
                bl = ownB[texelB(qB)];
            }
        }
    }
    // The same where what is beside is hardly farther (the road under a car, from above), told by its motion, alike in
    // both frames and not the thing's: only past the thing's soft edge (`w`), and only where a frame is seen to have
    // it, moving so. (By the depth alone, or by one frame's word, a car's side went with the road.)
    else if (!hole && inside(qA) && inside(qB) && min(min(meters(al.z), meters(bl.z)), meters(bl.w)) > zP * 1.01 &&
             min(length(al.xy - v.xy), length(bl.xy - v.xy)) > 1.0 &&
             length(al.xy - bl.xy) < 0.5 * length(bl.xy - v.xy))
    {
        const float un = share(ratio(c / lim, bl.z));
        const float2 mn = bl.xy * sc, qAn = c + (1.0 - un) * mn, qBn = c - un * mn;
        const float4 an = ownA[texelA(qAn)], bn = ownB[texelB(qBn)];
        const float near_m = 1.0 + 0.05 * length(bl.xy), zn = meters(bl.z);
        const bool okA = inside(qAn) && length(an.xy - bl.xy) < near_m && abs(meters(an.z) - zn) < 0.03 * zn + 0.1;
        const bool okB = inside(qBn) && length(bn.xy - bl.xy) < near_m && abs(meters(bn.z) - zn) < 0.03 * zn + 0.1;
        if (okA || okB)
        {
            v = float4(bl.xyz, FILLED);
            u = un;
            m = mn;
            qA = qAn;
            qB = qBn;
            zP = zn;
            al = an;
            bl = bn;
            seenB = okB;
            onlyB = !okA;
        }
    }
    const float4 cA = bilinear(frameA, qA);
    const float4 cB = bilinear(frameB, qB);
    const bool inA = inside(qA), inB = inside(qB);
    // A sample that lands on what stands still over the scene is not of the scene.
    const float dw = off(cA.rgb, cB.rgb);
    bool overA = false, overB = false;
    [branch] if (dw > 48.0)
    {
        overA = inA && still[int2(qA)] != 0u;
        overB = inB && still[int2(qB)] != 0u;
    }
    bool visA = inA && !overA && !onlyB, visB = seenB && inB && !overB;
    float softA = 1.0; // A's share, lowered step by step as A's own motion disagrees (a hard switch showed as outlines)
    const float2 mA_land = inA ? al.xy : float2(1e4, 1e4); // how A's sample moves (unknown: huge)
    if (visA)
    {
        // is the point hidden in A by something nearer, or did A show something much farther there?
        const float zA = meters(al.z);
        // the far limit grows with the motion: a road rushing at the camera is 2-3 m farther in A than in B
        const float far_k = (flags & F_NOCORE) == 0u ? length(m) / 150.0 : 0.0;
        visA = zA > zP * 0.97 - 0.05 && zA < zP * (1.3 + far_k) + 1.0;
        // a car's bumper and the road under it are almost equally far: compare A's own motion there too
        if (visA && (visB || (seenB && overB)))
        {
            const float lim_m = max(4.0, 0.6 * length(v.xy));
            softA = 1.0 - saturate((length(mA_land - v.xy) - lim_m) / (0.5 * lim_m));
            visA = visB || softA > 0.5;
        }
    }
    // the character's outline as a hairline in the sky on both sides on camera turns: one sample lands right beside
    // the character in its frame and carries the soft edge; the other frame has a clean sample: use that one alone
    if (visA && visB && (flags & F_NOFRINGE) == 0u)
    {
        const bool eA = meters(al.w) < zP * 0.8 - 0.1, eB = meters(bl.w) < zP * 0.8 - 0.1;
        if (eA && !eB)
            visA = false;
        else if (eB && !eA)
            visB = false;
    }
    // near the edge of the frame a sample fades out, so the line where one frame stops having the scene does not show
    // (F_NOCORE's bit is asked for as it is, so that this is no constant: by one the compiler would multiply instead of
    // divide, which rounds otherwise.)
    const float few = (flags & 64u) == 0u ? 200.0 : 48.0;
    const float fA = saturate(min(min(qA.x, lim.x - qA.x), min(qA.y, lim.y - qA.y)) / few);
    const float fB = saturate(min(min(qB.x, lim.x - qB.x), min(qB.y, lim.y - qB.y)) / few);
    const float shA = visA ? (1.0 - t) * softA * max(fA, 0.02) : 0.0;
    const float shB = visB ? t * max(fB, 0.02) : 0.0;
    // neither usable: if only one of the two samples is inside the frame, take that one
    const float wNone = (inA && !overA) != (inB && !overB) ? (inA && !overA ? 1.0 : 0.0) : 1.0 - t;
    const float wA = (shA + shB) > 0.0 ? shA / (shA + shB) : wNone;
    float4 o = cA * wA + cB * (1.0 - wA);
    [branch] if (!visA && !visB && !overA && !overB)
    {
        float4 found;
        if (beside(qA, qB, al.xy * sc - m, min(meters(al.z), meters(bl.z)), found))
            o = found;
    }
    // Shading that stays in place on screen while the ground under it moves (the car's shadow, its contact strip): the
    // title's motion is the ground's, so the warp carries lit road into the shadow and the dark strip down the road.
    // Where only one frame gives the sample, or the two disagree, and the same place is about equally bright in both
    // real frames, take that place itself.
    if ((flags & F_NOSHADE) == 0u)
    {
        bool want = false;
        float kdis = 1.0;
        if (visA && visB && wA > 0.05 && wA < 0.95 && (flags & (F_NOCORE | F_NOBOTH)) == 0u)
        {
            kdis = saturate((dw - 10.0) / 10.0);
            if (min(fA, fB) < 1.0)
                kdis = max(kdis, saturate((abs(wA - 0.5) * 2.0 - 0.1) / 0.8));
            want = kdis > 0.0;
        }
        else if (wA <= 0.05 && !hole && inA && inB)
            want = length(mA_land) * sc.x < 16.0;
        else if (wA >= 0.95 && hole && inA)
        {
            want = !inB;
            if (inB)
            {
                want = length(bl.xy - v.xy) < 0.35 * length(v.xy) + 2.0;
                // B moves faster there than the guess: followed with B's own motion, this place is past the frame edge
                if (!want && (flags & F_NOCORE) == 0u)
                    want = !inside(c - u * bl.xy * sc);
            }
        }
        float4 a0 = b0, here = b0;
        [branch] if (want)
        {
            a0 = fetch(frameA, p);
            here = a0 * (1.0 - t) + b0 * t;
        }
        const float du = off(a0.rgb, b0.rgb);
        // (Two frames this far apart at the pixel itself are not the same place: see `unlike` below.)
        if (want && du < 24.0 && off(o.rgb, here.rgb) > 2.0)
        {
            // B's and A's own motion at this place, in the picture's pixels: whether what is here moves with it
            const float2 mbh = ownB[texelB(c)].xy * sc, mah = ownA[texelA(c)].xy * sc;
            // Only what the title's motion does not describe: followed with it, the pixel is not the same (a post not far
            // from it is in one of the sums below and not in the other). That says nothing where a sample is of what
            // stands still over the scene: between letters. (Asked first: mostly it does describe it, and that is all.)
            float unsaid = 1.0;
            [branch] if (!(inA && still[int2(qA)] != 0u) && !(inB && still[int2(qB)] != 0u))
            {
                float own = 1e4;
                [branch] if (inside(c + mbh))
                    own = off(b0.rgb, bilinear(frameA, c + mbh).rgb);
                [branch] if (own > du + 2.0 && inside(c - mah))
                    own = min(own, off(a0.rgb, bilinear(frameB, c - mah).rgb));
                unsaid = saturate((own - du - 2.0) / 6.0);
            }
            [branch] if (unsaid > 0.0)
            {
                // (Looked at where all of lp5's places are in the picture.)
                const float2 pc = clamp(c, 8.5, lim - 8.5);
                float3 A0, B0;
                float unlike;
                lp5_both(pc, A0, B0, unlike);
                float kst = kdis * (1.0 - saturate((off(A0, B0) - 6.0) / 6.0));
                // (Where an edge goes by the sums meet once, though what is around is not alike: a line in a wall.)
                kst *= 1.0 - saturate((max(unlike, du) - 14.0) / 10.0);
                kst *= unsaid;
                // nor is what is around it
                [branch] if (kst > 0.0)
                {
                    const float2 pA = pc + mbh, pB = pc - mah;
                    float moves = 1e4;
                    if (all(pA >= 8.0) && all(pA < lim - 8.0))
                        moves = off(B0, lp5(frameA, pA));
                    if (all(pB >= 8.0) && all(pB < lim - 8.0))
                        moves = min(moves, off(A0, lp5(frameB, pB)));
                    kst *= moves < 1e4 ? saturate((moves - off(A0, B0) - 3.0) / 6.0) : 0.0;
                }
                if (kst > 0.0 && (flags & F_NOCORE) == 0u)
                    o.rgb = lerp(o.rgb, here.rgb, kst);
                else if (kst > 0.0)
                {
                    const float3 Aw = lp5(frameA, qA), Bw = lp5(frameB, qB);
                    o.rgb = clamp(o.rgb + kst * ((A0 * (1.0 - t) + B0 * t) - (Aw * wA + Bw * (1.0 - wA))), 0.0, 255.0);
                }
            }
        }
    }
    // B's part is past the frame edge and A, where the sample lands, shows something that stands still on screen (the
    // car): neither frame has this place, so the same place in both
    [branch] if ((offB && inA && length(mA_land) * sc.x < 24.0 && length(mA_land - v.xy) > 0.6 * length(v.xy)) ||
                 ((overA || overB) && !visA && !visB))
        o = fetch(frameA, p) * (1.0 - t) + b0 * t;
    outImg[p] = out_of(o.rgb, b0.a);
}
#endif
#elif PASS == 7 // ---------------- interface: the title's interface over a generated frame ----------------
// (crate::mvfg::interface) frameA the title's picture, frameB the same without its interface (crate::hudless): the
// generated frame was made from pictures without it, so where the two differ the interface is put back from the
// picture, unmoved, in proportion to the difference (its edges and translucent parts partly).
[numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID)
{
    const int2 p = int2(id.xy);
    if (p.x >= int(osz.x) || p.y >= int(osz.y))
        return;
    const float4 shown = frameA.Load(int3(p, 0));
    const float3 bare = frameB.Load(int3(p, 0)).rgb;
    const bool is_hdr = (flags & F_HDR) != 0u;
    const bool is_pq = (flags & F_PQ) != 0u;
    const float3 s_lin = is_pq ? pq_decode(shown.rgb) : shown.rgb;
    const float3 b_lin = is_pq ? pq_decode(bare) : bare;
    const float3 d = abs(s_lin - b_lin);
    float w = max(d.r, max(d.g, d.b));
    if (is_hdr || is_pq)
        w /= max(1.0, max(max(s_lin.r, max(s_lin.g, s_lin.b)), max(b_lin.r, max(b_lin.g, b_lin.b))));
    w = saturate(w * 64.0);
    if (w > 0.0)
    {
        if (is_pq)
        {
            const float4 gen = outImg[p];
            const float3 g_lin = pq_decode(gen.rgb);
            outImg[p] = float4(pq_encode(lerp(g_lin, s_lin, w)), lerp(gen.a, shown.a, w));
        }
        else
            outImg[p] = lerp(outImg[p], shown, w);
    }
}
#endif
