// Reduce the multisampled opaque pass. Weigh samples by their display
// brightness so one glint cannot leave a jagged edge, and keep the nearest
// depth so water and dust stay behind every covered sample.
@group(0) @binding(0) var many: texture_multisampled_2d<f32>;
@group(0) @binding(1) var many_z: texture_depth_multisampled_2d;
struct Single {
    @location(0) color:vec4f,
    @builtin(frag_depth) depth:f32,
}
@vertex fn resolve_vs(@builtin(vertex_index) i:u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i<<1u)&2u),f32(i&2u));
    return vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.,1.);
}
@fragment fn resolve_fs(@builtin(position) at:vec4f) -> Single {
    let p=vec2i(at.xy);
    var sum=vec4f(0.);
    var z=0.;
    var brush=0.;
    for (var i=0;i<4;i++) {
        let c=textureLoad(many,p,i);
        let w=1./(1.+max(c.r,max(c.g,c.b)));
        sum+=vec4f(c.rgb*w,w);
        brush+=0.25*c.a;
        z=max(z,textureLoad(many_z,p,i));
    }
    return Single(vec4f(sum.rgb/sum.w,brush),z);
}
