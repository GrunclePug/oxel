// The world pass's skinned vertex stage, after world.wgsl and skin.wgsl. The
// fragment stage is world.wgsl's: bodies are untextured, so they light per
// pixel from their interpolated, skinned normals (smooth shading), in their
// material's colour, roughness and metalness.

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
    out.uv = vec2<f32>(0.0);
    out.tangent = vec3<f32>(0.0);
    out.bitangent = vec3<f32>(0.0);
    out.layer = NO_TEXTURE;
    out.flags = inst.params.x;
    out.surface = v.surface;
    out.fade = inst.params.y;
    out.mask = inst.params.w;
    return out;
}
