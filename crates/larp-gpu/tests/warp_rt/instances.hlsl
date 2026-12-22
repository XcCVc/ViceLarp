// The instance pass: 64-byte descriptions into the buffer the build reads.
cbuffer C : register(b0) { uint2 blas; };
RWStructuredBuffer<uint> o : register(u0);
[numthreads(4, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint a = id.x * 16u;
    float x = float(id.x) * 1.5f - 2.0f;
    float m[12] = {1, 0, 0, x, 0, 1, 0, x * 0.5f, 0, 0, 1, float(id.x) * 0.25f};
    for (uint i = 0u; i < 12u; i++) o[a + i] = asuint(m[i]);
    o[a + 12] = (id.x + 40u) | (0xffu << 24u);
    o[a + 13] = id.x * 3u + 5u;
    o[a + 14] = blas.x; o[a + 15] = blas.y;
}
