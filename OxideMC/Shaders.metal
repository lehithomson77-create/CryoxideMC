#include <metal_stdlib>
using namespace metal;

// Must match oxide-core's world::mesh::Vertex: 12 bytes of position, 4 of
// atlas texture coordinates (0..65535 across the atlas), 4 of colour, 4 of
// light levels.
struct ChunkVertex {
    packed_float3 pos;
    ushort2 uv;
    uchar4 color;
    uchar4 light; // sky, block (0..15)
};

struct Uniforms {
    float4x4 viewProj;
    float4 fogColor;
    float4 fog; // x: fog start, y: fog end (blocks), z: daylight (0.2..1)
};

struct VOut {
    float4 position [[position]];
    float4 color;
    float2 uv;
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
    // Minecraft's light curve: level / (4 - 3·level), never quite black.
    float sky = float(v.light.x) / 15.0 * u.fog.z;
    float blk = float(v.light.y) / 15.0;
    // fog.w: the dimension's own glow (the Nether and the End aren't dark).
    float l = max(max(sky, blk), u.fog.w);
    float b = 0.05 + 0.95 * (l / (4.0 - 3.0 * l));
    float3 warm = blk > sky ? float3(1.0, 0.93, 0.82) : float3(1.0);
    o.color = float4(float3(v.color.rgb) / 255.0 * b * warm, float(v.color.a) / 255.0);
    o.uv = float2(v.uv) / 65535.0;
    o.dist = length(rel.xz);
    return o;
}

constexpr sampler pixels(filter::nearest, address::clamp_to_edge);

static float4 shade(VOut in, texture2d<float> atlas, constant Uniforms &u) {
    float4 c = atlas.sample(pixels, in.uv) * in.color;
    float f = clamp((in.dist - u.fog.x) / max(u.fog.y - u.fog.x, 1.0), 0.0, 1.0);
    return float4(mix(c.rgb, u.fogColor.rgb, f), c.a);
}

// Solid and cut-out blocks (leaves, flowers, glass): see-through pixels are
// simply not drawn.
fragment float4 chunk_fragment(VOut in [[stage_in]],
                               constant Uniforms &u [[buffer(0)]],
                               texture2d<float> atlas [[texture(0)]]) {
    float4 c = shade(in, atlas, u);
    if (c.a < 0.5) discard_fragment();
    return float4(c.rgb, 1.0);
}

// Water, stained glass, ice: blended over what's behind.
fragment float4 chunk_fragment_blend(VOut in [[stage_in]],
                                     constant Uniforms &u [[buffer(0)]],
                                     texture2d<float> atlas [[texture(0)]]) {
    float4 c = shade(in, atlas, u);
    if (c.a < 0.01) discard_fragment();
    return c;
}
