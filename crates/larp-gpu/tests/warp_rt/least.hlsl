// The least a ray query can be: which part of the test the adapter does not take.
RaytracingAccelerationStructure scene : register(t0);
RWStructuredBuffer<uint> o : register(u0);
#ifndef GROUP
#define GROUP 8
#endif
[numthreads(GROUP, GROUP, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    float2 p = (float2(id.xy) + 0.37f) / 64.0f * 6.0f - 3.0f;
    RayDesc ray = {float3(p, -1.0f), 0.0f, float3(0.01f, 0.02f, 1.0f), 10.0f};
    RayQuery<RAY_FLAG_NONE> q;
#ifdef OPAQUE
    q.TraceRayInline(scene, RAY_FLAG_FORCE_OPAQUE, 0xffu, ray);
    q.Proceed();
#else
    q.TraceRayInline(scene, RAY_FLAG_NONE, 0xffu, ray);
    while (q.Proceed()) q.CommitNonOpaqueTriangleHit();
#endif
    o[(id.y * 64u + id.x) * 12u] = 1u | (uint(q.CommittedStatus() == COMMITTED_TRIANGLE_HIT) << 1);
}
