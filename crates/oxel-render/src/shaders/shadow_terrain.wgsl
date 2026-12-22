// Terrain patches casting into the sun cascades: appended to shadow.wgsl.
// Each cascade draws its patches at one fixed level, unmorphed, so a cached
// cascade never depends on where the eye is. Positions are packed relative
// to each cascade's centre by TerrainState::shadow_mesh, with the same f32
// addition previously done here per patch. Each cascade is one draw.

struct TerrainShadowIn {
    @location(0) pos: vec3<f32>,
}

@vertex
fn vs_terrain(v: TerrainShadowIn, @builtin(instance_index) index: u32) -> VertexOut {
    var out: VertexOut;
    out.from_light = v.pos;
    out.clip = face.clip_from_light * vec4<f32>(out.from_light, 1.0);
    out.uv = vec2<f32>(0.0);
    out.layer = NO_TEXTURE;
    out.surface = 0u;
    out.fade = 0u;
    // The diagnostic uses instance 0 for the surface and 1 for skirts.
    out.category = 1u + index;
    return out;
}
