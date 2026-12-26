// The clouds between two of their states, see `deck.rs`: how much there is of each, and
// what makes cloud out of drops.
@group(0) @binding(0) var<uniform> mix_share: vec4f;
@group(0) @binding(1) var mix_before: texture_3d<f32>;
@group(0) @binding(2) var mix_after: texture_3d<f32>;
@group(0) @binding(3) var mix_now: texture_storage_3d<rgba16float,write>;
@compute @workgroup_size(4,4,4)
fn mix_cs(@builtin(global_invocation_id) at: vec3u) {
    textureStore(mix_now, at, textureLoad(mix_before, at, 0)*mix_share.x + textureLoad(mix_after, at, 0)*mix_share.y);
}
/// Half as many cells each way: the share of them that is cloud, and that times its depths
/// below the sun and the sky.
@compute @workgroup_size(4,4,4)
fn soften_cs(@builtin(global_invocation_id) at: vec3u) {
    var sum=vec4f(0.);
    for(var i=0u;i<8u;i++) {
        let one=textureLoad(mix_before, 2u*at+vec3u(i&1u,(i>>1u)&1u,i>>2u), 0);
        sum+=saturate(mix_share.z*one.r-mix_share.w)*vec4f(1.,one.gb,0.);
    }
    textureStore(mix_now, at, 0.125*sum);
}
@compute @workgroup_size(4,4,4)
fn halve_cs(@builtin(global_invocation_id) at: vec3u) {
    var sum=vec4f(0.);
    for(var i=0u;i<8u;i++) {
        sum+=textureLoad(mix_before, 2u*at+vec3u(i&1u,(i>>1u)&1u,i>>2u), 0);
    }
    textureStore(mix_now, at, 0.125*sum);
}
