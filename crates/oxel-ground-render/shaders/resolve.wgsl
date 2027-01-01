// Reduce the multisampled opaque pass.
@group(1) @binding(0) var many: texture_multisampled_2d<f32>;
@group(1) @binding(1) var many_z: texture_depth_multisampled_2d;
@fragment fn resolve_fs(f:Fullscreen) -> Single {
    let p=vec2i(f.clip.xy);
    var c:array<vec4f,4>;
    var z=vec4f(0.);
    for(var i=0;i<4;i++) {
        c[i]=textureLoad(many,p,i);
        z[i]=textureLoad(many_z,p,i);
    }
    return resolve_samples(f.clip.xy,c,z);
}
