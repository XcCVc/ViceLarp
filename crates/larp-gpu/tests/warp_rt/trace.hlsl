RaytracingAccelerationStructure scene : register(t0);
RWStructuredBuffer<uint> o : register(u0);
#define N 12u
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    float2 p = (float2(id.xy) + 0.37f) / 64.0f * 6.0f - 3.0f;
    RayDesc ray = {float3(p, -1.0f), 0.0f, float3(0.01f, 0.02f, 1.0f), 10.0f};
#ifndef NO_NAN
    if ((id.x + id.y * 5u) % 17u == 0u) ray.Origin.x = asfloat(0x7fc00000u);
#endif
    if ((id.x * 3u + id.y) % 19u == 0u) ray.TMax = -1.0f;
    bool traced = (0.0f <= ray.TMax) && !any(isnan(ray.Origin)) && !any(isnan(ray.Direction));
#ifdef NO_SKIP
    RayQuery<RAY_FLAG_NONE> q;
#else
    RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> q;
#endif
#ifdef NO_CULL
#define CULL RAY_FLAG_NONE
#else
#define CULL RAY_FLAG_CULL_BACK_FACING_TRIANGLES
#endif
#ifdef ALWAYS
    // Every lane traces; those that would not have a mask no instance has.
    if (!traced) { ray.Origin = 0.0f.xxx; ray.TMax = 0.0f; }
    q.TraceRayInline(scene, CULL, traced ? 0xffu : 0u, ray);
#else
    if (traced) q.TraceRayInline(scene, CULL, 0xffu, ray);
#endif
    uint count = 0u;
    for (;;)
    {
        bool more = false;
#ifdef ALWAYS
        more = q.Proceed();
#else
        if (traced) more = q.Proceed();
#endif
        if (!more) break;
        count += 1u;
#ifndef NO_ABORT
        if (count >= 4095u) { q.Abort(); break; }
#endif
#ifdef NO_CANDIDATE
        q.CommitNonOpaqueTriangleHit();
#else
        if (((q.CandidatePrimitiveIndex() + q.CandidateInstanceIndex()) & 1u) == 0u) q.CommitNonOpaqueTriangleHit();
#endif
    }
    bool hit = false; float t = 0.0f; bool front = false; float2 bary = 0.0f.xx;
    uint contribution = 0u, index = 0u, geometry = 0u, primitive = 0u;
    if (traced)
    {
        hit = q.CommittedStatus() == COMMITTED_TRIANGLE_HIT;
#ifdef ONLY_STATUS
#elif !defined(LARP_COMMITTED_GUARD)
        t = q.CommittedRayT();
        front = q.CommittedTriangleFrontFace();
        bary = q.CommittedTriangleBarycentrics();
        uint c = q.CommittedInstanceContributionToHitGroupIndex();
        uint i = q.CommittedInstanceIndex();
        uint g = q.CommittedGeometryIndex() << 8u;
        uint r = q.CommittedPrimitiveIndex();
        contribution = select(hit, c, 0u); index = select(hit, i, 0u); geometry = select(hit, g, 0u); primitive = select(hit, r, 0u);
#else
        [branch] if (hit)
        {
            t = q.CommittedRayT();
            front = q.CommittedTriangleFrontFace();
            bary = q.CommittedTriangleBarycentrics();
            contribution = q.CommittedInstanceContributionToHitGroupIndex();
            index = q.CommittedInstanceIndex();
            geometry = q.CommittedGeometryIndex() << 8u;
            primitive = q.CommittedPrimitiveIndex();
        }
#endif
    }
    uint at = (id.y * 64u + id.x) * N;
    o[at + 0] = uint(traced) | (uint(hit) << 1);
    o[at + 1] = select(hit, asuint(t), asuint(ray.TMax));
    o[at + 2] = select(hit, select(front, 254u, 255u), 0u);
    o[at + 3] = select(hit, asuint(bary.x), 0u);
    o[at + 4] = select(hit, asuint(bary.y), 0u);
    o[at + 5] = contribution; o[at + 6] = index; o[at + 7] = geometry; o[at + 8] = primitive; o[at + 9] = count;
    o[at + 10] = 0u; o[at + 11] = 0u;
}
