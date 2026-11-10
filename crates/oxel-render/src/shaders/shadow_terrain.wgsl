// Terrain patches casting into the sun cascades: appended to shadow.wgsl.
// Each cascade draws its patches at one fixed level, unmorphed, so a cached
// cascade never depends on where the eye is. Their instances are placed
// relative to the cascade's centre (renderer.rs), as other casters are.

struct TerrainShadowIn {
    @location(0) pos: vec3<f32>,
}

@vertex
fn vs_terrain(v: TerrainShadowIn, @builtin(instance_index) index: u32) -> VertexOut {
    let t = instances[index].rel_from_model[3].xyz;
    var out: VertexOut;
    out.from_light = v.pos + t;
    out.clip = face.clip_from_light * vec4<f32>(out.from_light, 1.0);
    out.uv = vec2<f32>(0.0);
    out.layer = NO_TEXTURE;
    out.surface = 0u;
    out.fade = 0u;
    return out;
}
