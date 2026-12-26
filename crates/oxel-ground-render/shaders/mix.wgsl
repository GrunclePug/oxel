// The clouds between two of their states, see `deck.rs`: how much there is of each.
@group(0) @binding(0) var<uniform> mix_share: vec4f;
@group(0) @binding(1) var mix_before: texture_3d<f32>;
@group(0) @binding(2) var mix_after: texture_3d<f32>;
@group(0) @binding(3) var mix_now: texture_storage_3d<rgba16float,write>;
@compute @workgroup_size(4,4,4)
fn mix_cs(@builtin(global_invocation_id) at: vec3u) {
    textureStore(mix_now, at, textureLoad(mix_before, at, 0)*mix_share.x + textureLoad(mix_after, at, 0)*mix_share.y);
}
