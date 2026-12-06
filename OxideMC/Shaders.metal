#include <metal_stdlib>
using namespace metal;

// Must match oxide-core's world::mesh::Vertex: 12 bytes of position, 4 of colour.
struct ChunkVertex {
    packed_float3 pos;
    uchar4 color;
};

struct Uniforms {
    float4x4 viewProj;
    float4 fogColor;
    float4 fog; // x: fog start, y: fog end (blocks)
};

struct VOut {
    float4 position [[position]];
    float4 color;
    float dist;
};

vertex VOut chunk_vertex(uint vid [[vertex_id]],
                         const device ChunkVertex *verts [[buffer(0)]],
                         constant Uniforms &u [[buffer(1)]],
                         constant float4 &offset [[buffer(2)]]) {
    ChunkVertex v = verts[vid];
    float3 rel = float3(v.pos) + offset.xyz;
    VOut o;
    o.position = u.viewProj * float4(rel, 1.0);
    o.color = float4(v.color) / 255.0;
    o.dist = length(rel.xz);
    return o;
}

fragment float4 chunk_fragment(VOut in [[stage_in]], constant Uniforms &u [[buffer(0)]]) {
    float f = clamp((in.dist - u.fog.x) / max(u.fog.y - u.fog.x, 1.0), 0.0, 1.0);
    return float4(mix(in.color.rgb, u.fogColor.rgb, f), in.color.a);
}
