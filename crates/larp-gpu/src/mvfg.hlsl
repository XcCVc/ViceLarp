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
    uint level;     // passes 4 and 5: the finer level of the two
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
#define F_NOGAP 8u
#define F_NOEDGE 16u
#define F_NOSHADE 32u
#define F_NOCORE 64u
#define F_NOBOTH 128u
#define F_MVFLIP 256u  // the title's vectors point the other way
#define F_PQ 512u      // the picture is HDR10 PQ (R10G10B10A2_UNORM)
#define F_NOFRINGE 0x80000000u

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

float rz_of(float d) { return (flags & F_DEPTH_INVERTED) != 0u ? d : 1.0 - d; }
float meters(float rz)
{
    const float n = min(nearp, farp), f = max(nearp, farp);
    const float far_inf = n / max(rz, 1e-9);
    const float finite = n * f / (n + max(rz, 0.0) * (f - n));
    return rz <= 0.0 ? 1e5 : ((f > 1e6 || f <= n) ? far_inf : finite);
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
#if PASS == 1 // ---------------- prep: dilate B's motion by nearest depth ----------------
// What is in A's texel `o` moves from B to A by this, in B's render pixels: as the camera moved it since, and as it
// moved itself up to A, over level ground (its motion then gives how far, and how far away, unless it is near the
// height of the eye).
float2 follow(int2 o, float4 a)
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
[numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID)
{
    const int2 o = int2(id.xy);
    if ((flags & F_ANEW) == 0u && o.x < int(rszA.x) && o.y < int(rszA.y))
    {
        const float4 a = ownA[o];
        ownA[o] = float4(follow(o, a), a.zw);
    }
    if (o.x >= int(rsz.x) || o.y >= int(rsz.y))
        return;
    float bd = -1.0;
    float2 bm = float2(0.0, 0.0);
    for (int dy = -1; dy <= 1; ++dy)
        for (int dx = -1; dx <= 1; ++dx)
        {
            const int2 q = o + int2(dx, dy);
            const float d = rzB(q);
            if (d > bd)
            {
                bd = d;
                bm = mB(q);
            }
        }
    // An object's edge texels carry a mix of its motion and the background's; they scattered half-way into the gap
    // beside it as a streak in the object's color. Where something clearly farther is within 2 texels, take, of the
    // texels about as near as the nearest, the one whose motion differs most from that farther thing's.
    if (bd > 0.0 && (flags & F_NOEDGE) == 0u)
    {
        const int2 DIRS[8] = { int2(1, 0), int2(1, 1), int2(0, 1), int2(-1, 1), int2(-1, 0), int2(-1, -1), int2(0, -1), int2(1, -1) };
        float2 ms[17];
        float ds[17];
        float fd = 1e30;
        float2 fm = float2(0.0, 0.0);
        for (int i = 0; i < 17; ++i)
        {
            const int2 q = o + (i == 0 ? int2(0, 0) : DIRS[(i - 1) & 7] * (1 + ((i - 1) >> 3)));
            ms[i] = mB(q);
            ds[i] = rzB(q);
            if (i > 0 && max(ds[i], 0.0) < fd)
            {
                fd = max(ds[i], 0.0);
                fm = ms[i];
            }
        }
        const float zn = meters(bd), zf = meters(fd);
        if (zf > zn * 1.2 + 0.1)
        {
            float best = -1.0;
            for (int j = 0; j < 17; ++j)
                if (ds[j] > bd * 0.9)
                {
                    const float e = length(ms[j] - fm);
                    if (e > best)
                    {
                        best = e;
                        bm = ms[j];
                    }
                }
        }
    }
    bd = max(bd, 0.0);
    dil[o] = float4(bm, bd, 1.0 + ratio((float2(o) + 0.5 - jitter) / float2(rsz), bd));
    ownB[o] = float4(mB(o), rzB(o), max(max(rzB(o + int2(1, 0)), rzB(o - int2(1, 0))), max(rzB(o + int2(0, 1)), rzB(o - int2(0, 1)))));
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
    // The nearest texel at the time t wins a place (the road just behind a car has come nearer by B). Depths of one
    // band tie (2 %; at 20 % a wall's near part lost to its far one in a turn), and of those the slower texel wins -
    // what stands still on screen is what was in front. The low bits are the texel's own place, so that one alone
    // matches `keys[i] == key` in PASS == 3 (two would write in no order, a shimmer on outlines).
    const float k = v.w - 1.0, zt = v.z / ((1.0 - t) * k + t);
    const uint inv_speed = 255u - uint(min(int(length(v.xy)), 255));
    const uint tie = ((uint(o.y) & 0x7Fu) << 7) | (uint(o.x) & 0x7Fu);
    const uint band = zt > 0.0 ? (uint(clamp(int(floor((log2(zt) + 24.0) * DEPTH_BANDS)), 0, 1020)) + 2u) : 1u;
    const uint key = (band << 22) | (inv_speed << 14) | tie;
    splat(float2(o) - jitter + share(v.w - 1.0) * v.xy, key, v);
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
        if (v.w > 0.5 && v.z < bd)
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
    float3 best = v.xyz, near_ = v.xyz;
    float best_z = -1.0, near_r = 1e30;
    for (int it = 0; it < 5; ++it)
    {
        const float2 q = c + (1.0 - u) * cm * sc;
        const int2 iq = texelA(q);
        const float4 a = ownA[iq];
        const float2 am = a.xy;
        const float rr = length(am - cm);
        if (inside(q) && rr < near_r)
        {
            near_r = rr;
            near_ = float3(cm, a.z);
        }
        if (inside(q) && rr < max(2.0, 0.25 * length(cm)) && meters(a.z) > best_z)
        {
            best_z = meters(a.z);
            best = float3(cm, a.z);
        }
        cm = am;
        u = share(ratio(c / lim, a.z));
    }
    return best_z >= 0.0 ? float4(best, 1.0) : float4(near_, 0.0);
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
<<<<<<< HEAD
float off(float3 a, float3 b)
{
    const float3 d = abs(a - b);
    return max(d.r, max(d.g, d.b));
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
=======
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
>>>>>>> 0e74f520
// `want` against what is at `q`, a pixel of play each way: an edge that comes a little beside its place is the same.
float differs(Texture2D<float4> tex, float2 q, float3 want)
{
    float e = off(want, bilinear(tex, q).rgb);
    for (int k = 0; k < 4 && e > 12.0; ++k)
        e = min(e, off(want, bilinear(tex, q + float2((k & 1) != 0 ? 1.0 : -1.0, k > 1 ? 1.0 : -1.0)).rgb));
    return e;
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
                float differ = 0.0;
                const float4 ah = ownA[texelA(c)];
                const float2 ma = ah.xy;
                const float2 to = c + mb, from = c - ma * sc;
                const float4 at_a = ownA[texelA(to)], at_b = ownB[texelB(from)];
                if (inside(to) && same_thing(at_a, at_a.xy, bh.z, bh.xy))
                    differ = differs(frameA, to, b);
                if (inside(from) && same_thing(at_b, at_b.xy, ah.z, ma))
                    differ = max(differ, differs(frameB, from, a));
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
        still[p] = (is_ == 1u && stand > 3u) || (is_ == 2u && stand > 4u && stand > 4u * go) ? 1u : 0u;
}
#else
[numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID)
{
    const int2 p = int2(id.xy);
    if (p.x >= int(osz.x) || p.y >= int(osz.y))
        return;
    const float2 sc = float2(osz) / float2(rsz);
    const float2 c = float2(p) + 0.5, lim = float2(osz);
    // what B and A have at this place
    const float4 bh = ownB[texelB(c)], ah = ownA[texelA(c)];
    float4 v = lvl[0][clamp(int2(c / sc), int2(0, 0), int2(rsz) - 1)];
    // no motion found at any pyramid level (a band wider than the coarsest cell where the scene enters the frame while
    // turning): B's own motion here
    if (v.w < 0.5)
        v = float4(bh.xyz, FILLED);
    const bool hole = v.w < 0.9;
    float u = hole ? share(ratio(c / lim, v.z)) : share(v.w - 1.0);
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
    float zP = meters(v.z);
    const float thing_z = zP;
    float4 al = ownA[texelA(qA)], bl = ownB[texelB(qB)];
    bool seenB = !hole, onlyB = false;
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
        // (nor does A show it there: between two legs, both frames have a leg where it leads)
        if (!seenB && (!inside(qA) || meters(al.z) < zP * 0.97 - 0.05 || meters(al.z) > zP * 1.3 + 1.0))
        {
<<<<<<< HEAD
            const float2 q = c + (1.0 - u) * cm * sc;
            const int2 iq = texelA(q);
            const float4 a = ownA[iq];
            const float2 am = a.xy;
            const float rr = length(am - cm);
            if (inside(q) && rr < near_r)
            {
                near_r = rr;
                near_ = float3(cm, a.z);
            }
            if (inside(q) && rr < max(2.0, 0.25 * length(cm)) && meters(a.z) > best_z)
            {
                best_z = meters(a.z);
                best = float3(cm, a.z);
            }
            cm = am;
            u = share(ratio(c / lim, a.z));
=======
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
>>>>>>> 0e74f520
        }
    }
<<<<<<< HEAD
    if (hole)
        u = share(ratio(c / lim, v.z));
    float2 m = v.xy * sc;
    float2 qA = c + (1.0 - u) * m, qB = c - u * m;
    float zP = meters(v.z);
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
=======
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
>>>>>>> 0e74f520
    }
    const float4 cA = bilinear(frameA, qA);
    const float4 cB = bilinear(frameB, qB);
    const bool inA = inside(qA), inB = inside(qB);
    // A sample that lands on what stands still over the scene is not of the scene.
    const bool apart = off(cA.rgb, cB.rgb) > 48.0;
    const bool overA = apart && inA && still[int2(qA)] != 0u, overB = apart && inB && still[int2(qB)] != 0u;
<<<<<<< HEAD
    bool visA = inA && !overA, visB = seenB && inB && !overB;
=======
    bool visA = inA && !overA && !onlyB, visB = seenB && inB && !overB;
>>>>>>> 0e74f520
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
    const float few = (flags & F_NOCORE) == 0u ? 200.0 : 48.0;
    const float fA = saturate(min(min(qA.x, lim.x - qA.x), min(qA.y, lim.y - qA.y)) / few);
    const float fB = saturate(min(min(qB.x, lim.x - qB.x), min(qB.y, lim.y - qB.y)) / few);
    const float shA = visA ? (1.0 - t) * softA * max(fA, 0.02) : 0.0;
    const float shB = visB ? t * max(fB, 0.02) : 0.0;
    // neither usable: if only one of the two samples is inside the frame, take that one
    const float wNone = (inA && !overA) != (inB && !overB) ? (inA && !overA ? 1.0 : 0.0) : 1.0 - t;
    const float wA = (shA + shB) > 0.0 ? shA / (shA + shB) : wNone;
    float4 o = cA * wA + cB * (1.0 - wA);
    const float4 a0 = fetch(frameA, p), b0 = fetch(frameB, p);
    const float4 here = a0 * (1.0 - t) + b0 * t;
    const float du = off(a0.rgb, b0.rgb), dw = off(cA.rgb, cB.rgb);
    // B's and A's own motion at this place, in the picture's pixels: whether what is here moves with it
    const float2 mbh = bh.xy * sc, mah = ah.xy * sc;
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
<<<<<<< HEAD
        if (want && off(o.rgb, here.rgb) > 2.0)
        {
            const float3 A0 = lp5(frameA, float2(p)), B0 = lp5(frameB, float2(p));
            float kst = kdis * (1.0 - saturate((off(A0, B0) - 6.0) / 6.0));
            // only what the title's motion does not describe: followed with it, this place is not the same
            if (kst > 0.0)
            {
                const float2 pA = c + mbh, pB = c - mah;
                float moves = 1e4;
                if (inside(pA))
                    moves = off(B0, lp5(frameA, pA));
                if (inside(pB))
=======
        // (Two frames this far apart at the pixel itself are not the same place: see `unlike` below.)
        if (want && du < 24.0 && off(o.rgb, here.rgb) > 2.0)
        {
            // (Looked at where all of lp5's places are in the picture.)
            const float2 pc = clamp(c, 8.5, lim - 8.5);
            float3 A0, B0;
            float unlike;
            lp5_both(pc, A0, B0, unlike);
            float kst = kdis * (1.0 - saturate((off(A0, B0) - 6.0) / 6.0));
            // (Where an edge goes by the sums meet once, though what is around is not alike: a line in a wall.)
            kst *= 1.0 - saturate((max(unlike, du) - 14.0) / 10.0);
            // Only what the title's motion does not describe: followed with it, the pixel is not the same (a post not far
            // from it is in one of the sums below and not in the other). That says nothing where a sample is of what
            // stands still over the scene: between letters.
            if (kst > 0.0 && !(inA && still[int2(qA)] != 0u) && !(inB && still[int2(qB)] != 0u))
            {
                float own = 1e4;
                if (inside(c + mbh))
                    own = off(b0.rgb, bilinear(frameA, c + mbh).rgb);
                if (inside(c - mah))
                    own = min(own, off(a0.rgb, bilinear(frameB, c - mah).rgb));
                kst *= saturate((own - du - 2.0) / 6.0);
            }
            // nor is what is around it
            if (kst > 0.0)
            {
                const float2 pA = pc + mbh, pB = pc - mah;
                float moves = 1e4;
                if (all(pA >= 8.0) && all(pA < lim - 8.0))
                    moves = off(B0, lp5(frameA, pA));
                if (all(pB >= 8.0) && all(pB < lim - 8.0))
>>>>>>> 0e74f520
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
    // B's part is past the frame edge and A, where the sample lands, shows something that stands still on screen (the
    // car): neither frame has this place, so the same place in both
    if (offB && inA && length(mA_land) * sc.x < 24.0 && length(mA_land - v.xy) > 0.6 * length(v.xy))
        o = here;
    if (still[p] != 0u || ((overA || overB) && !visA && !visB))
        o = here;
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
