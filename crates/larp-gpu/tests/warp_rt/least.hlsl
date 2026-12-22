// The least a ray query can be, and what the title's programs have more of, one at a time.
RaytracingAccelerationStructure scene : register(t0);
RWStructuredBuffer<uint> o : register(u0);
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    float2 p = (float2(id.xy) + 0.37f) / 64.0f * 6.0f - 3.0f;
    RayDesc ray = {float3(p, -1.0f), 0.0f, float3(0.01f, 0.02f, 1.0f), 10.0f};
    uint at = (id.y * 64u + id.x) * 12u;
    uint mask = 0xffu;
    bool traced = true;
#ifdef SOME
    traced = (id.x + id.y * 5u) % 17u != 0u;
#endif
#ifdef SOME_MASK
    if ((id.x + id.y * 5u) % 17u == 0u) mask = 0u;
#endif
#ifdef SOME_TMAX
    if ((id.x + id.y * 5u) % 17u == 0u) ray.TMax = 0.0f;
#endif
#ifdef SKIP
    RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> q;
#else
    RayQuery<RAY_FLAG_NONE> q;
#endif
#ifdef CULL
#define F RAY_FLAG_CULL_BACK_FACING_TRIANGLES
#else
#define F RAY_FLAG_NONE
#endif
    uint count = 0u;
    bool hit = false;
    if (traced)
    {
        q.TraceRayInline(scene, F, mask, ray);
        while (q.Proceed())
        {
            count++;
#ifdef CANDIDATE
            if (((q.CandidatePrimitiveIndex() + q.CandidateInstanceIndex()) & 1u) == 0u) q.CommitNonOpaqueTriangleHit();
#else
            q.CommitNonOpaqueTriangleHit();
#endif
        }
        hit = q.CommittedStatus() == COMMITTED_TRIANGLE_HIT;
    }
    uint r[8] = {0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u};
#if defined(READ_GUARDED)
    [branch] if (hit)
    {
#elif defined(READ_PLAIN)
    if (traced)
    {
#else
    if (false)
    {
#endif
        r[0] = asuint(q.CommittedRayT());
        r[1] = q.CommittedTriangleFrontFace() ? 1u : 0u;
        r[2] = asuint(q.CommittedTriangleBarycentrics().x);
        r[3] = asuint(q.CommittedTriangleBarycentrics().y);
#ifndef NO_INSTANCE
        r[4] = q.CommittedInstanceContributionToHitGroupIndex();
        r[5] = q.CommittedInstanceIndex();
#endif
        r[6] = q.CommittedGeometryIndex();
        r[7] = q.CommittedPrimitiveIndex();
    }
    o[at] = uint(traced) | (uint(hit) << 1);
#ifndef FEW
    for (uint i = 0u; i < 8u; i++) o[at + 1u + i] = select(hit, r[i], 0u);
    o[at + 9u] = count;
#endif
}
