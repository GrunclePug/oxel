// The shadow pass's body vertex stage, after shadow.wgsl and skin.wgsl.
// Bodies arrive posed (renderer.rs poses each once a frame on the CPU), so a
// face only places them. The fragment stage is shadow.wgsl's fs_solid.

struct PosedIn {
    @location(0) pos: vec3<f32>,
}

@vertex
fn vs_posed(v: PosedIn, @builtin(instance_index) index: u32) -> VertexOut {
    let inst = instances[index];
    var out: VertexOut;
    // Shadow instances are placed relative to the light (renderer.rs).
    out.from_light = (inst.rel_from_model * vec4<f32>(v.pos, 1.0)).xyz;
    out.clip = face.clip_from_light * vec4<f32>(out.from_light, 1.0);
    out.uv = vec2<f32>(0.0);
    out.layer = NO_TEXTURE;
    out.surface = 0u;
    out.fade = inst.params.y;
    out.category = 4u;
    return out;
}
