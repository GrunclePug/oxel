// Skinned bodies (SPEC 5.15): the joint palette and the skinned vertex
// format, shared by the world and shadow passes. Appended to world.wgsl or
// shadow.wgsl (which declare `instances`), then world_skin.wgsl or
// shadow_skin.wgsl; static meshes use those shaders without it.

// Every visible body's joint palette, one after another; an instance's
// `params.z` is the index of its first joint.
@group(0) @binding(5) var<storage, read> joints: array<mat4x4<f32>>;

// Matches `GpuSkinVertex` in renderer.rs.
struct SkinVertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) joints: vec4<u32>,
    @location(4) weights: vec4<f32>,
    // Surface flags (mesh.rs).
    @location(5) surface: u32,
    // Texture coordinates in texels, and rest-pose metres per texel along
    // them, as in world.wgsl's VertexIn.
    @location(6) uv: vec2<f32>,
    @location(7) tangent: vec3<f32>,
    @location(8) bitangent: vec3<f32>,
    // Texture or map set layer, or NO_TEXTURE.
    @location(9) layer: u32,
}

// The matrix taking a rest-pose vertex into the posed body: its four
// joints' palette entries, blended by weight.
fn skin_matrix(base: u32, j: vec4<u32>, w: vec4<f32>) -> mat4x4<f32> {
    return joints[base + j.x] * w.x
        + joints[base + j.y] * w.y
        + joints[base + j.z] * w.z
        + joints[base + j.w] * w.w;
}
