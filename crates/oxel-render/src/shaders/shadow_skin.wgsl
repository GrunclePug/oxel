// The shadow pass's skinned vertex stage, after shadow.wgsl and skin.wgsl.
// The fragment stage is shadow.wgsl's.

@vertex
fn vs_skinned(v: SkinVertexIn, @builtin(instance_index) index: u32) -> VertexOut {
    let inst = instances[index];
    let m = inst.rel_from_model * skin_matrix(inst.params.z, v.joints, v.weights);
    let rel = (m * vec4<f32>(v.pos, 1.0)).xyz;
    var out: VertexOut;
    out.from_light = rel - face.light_rel.xyz;
    out.clip = face.clip_from_light * vec4<f32>(out.from_light, 1.0);
    out.uv = vec2<f32>(0.0);
    out.layer = NO_TEXTURE;
    out.surface = 0u;
    out.fade = inst.params.y;
    return out;
}
