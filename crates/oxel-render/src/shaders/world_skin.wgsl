// The world pass's skinned vertex stage, after world.wgsl and skin.wgsl. The
// fragment stage is world.wgsl's: bodies light per pixel from their
// interpolated, skinned normals (smooth shading), sampling their material's
// texture or map set at texel centres like any surface (SPEC 9.6).

@vertex
fn vs_skinned(v: SkinVertexIn, @builtin(instance_index) index: u32) -> VertexOut {
    let inst = instances[index];
    let m = inst.rel_from_model * skin_matrix(inst.params.z, v.joints, v.weights);
    var out: VertexOut;
    let rel = (m * vec4<f32>(v.pos, 1.0)).xyz;
    out.clip = frame.clip_from_rel * vec4<f32>(rel, 1.0);
    out.rel_pos = rel;
    out.normal = normalize((m * vec4<f32>(v.normal, 0.0)).xyz);
    out.color = v.color;
    out.uv = v.uv;
    out.tangent = (m * vec4<f32>(v.tangent, 0.0)).xyz;
    out.bitangent = (m * vec4<f32>(v.bitangent, 0.0)).xyz;
    out.layer = v.layer;
    out.flags = inst.params.x;
    out.surface = v.surface;
    out.fade = inst.params.y;
    out.mask = inst.params.w;
    return out;
}
