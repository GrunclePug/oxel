// The clouds between two of their states, see `deck.rs`: how much there is of each, and
// what makes cloud out of drops.
@group(0) @binding(0) var<uniform> mix_share: vec4f;
@group(0) @binding(1) var mix_before: texture_3d<f32>;
@group(0) @binding(2) var mix_after: texture_3d<f32>;
@group(0) @binding(3) var mix_now: texture_storage_3d<rgba16float,write>;
@group(0) @binding(4) var mix_rain_before: texture_3d<f32>;
@group(0) @binding(5) var mix_rain_after: texture_3d<f32>;
@group(0) @binding(6) var mix_rain_now: texture_storage_3d<rgba8unorm,write>;
@compute @workgroup_size(4,4,4)
fn mix_cs(@builtin(global_invocation_id) at: vec3u) {
    let before=textureLoad(mix_before, at, 0);
    let after=textureLoad(mix_after, at, 0);
    var now=before*mix_share.x + after*mix_share.y;
    // How the air moves there, 0.1 to 1, only counts where a cloud is near.
    let near=mix_share.xy*vec2f(step(0.05,before.a),step(0.05,after.a));
    now.a=select(0.,now.a/max(near.x+near.y,1e-4),near.x+near.y>1e-3);
    textureStore(mix_now, at, now);
    textureStore(mix_rain_now, at, textureLoad(mix_rain_before, at, 0)*mix_share.x + textureLoad(mix_rain_after, at, 0)*mix_share.y);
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
