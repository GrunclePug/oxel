struct Single {
    @location(0) colour:vec4f,
    @builtin(frag_depth) depth:f32,
}
@group(2) @binding(0) var veil_light:texture_2d<f32>;
@group(2) @binding(3) var veil_layer:texture_2d<f32>;

/// The cloud pass ends at the nearest face at a silhouette. The stored
/// ray went to the farthest sample in this block. Add its missing segment
/// to each more distant solid before averaging. Sky already has its clouds.
fn resolve_samples(pixel:vec2f,light:array<vec4f,4>,z:vec4f)->Single {
    let depth=centre_depth(z);
    var share=vec4f(0.);
    var veil=vec4f(0.);
    var ray=vec3f(0.);
    if frame.deck[12].y>0. && any((z>vec4f(0.)) & (z<vec4f(0.9*depth))) {
        let h=vec2i(pixel)/2;
        let info=textureLoad(veil_layer,h,0);
        if info.w>0. && info.y>0. {
            let to=unproject(pixel*frame.viewport.zw,depth)-frame.eye.xyz;
            ray=normalize(to);
            let km=length(to)*0.001;
            let cloud=textureLoad(veil_light,h,0);
            let before=plume_fraction(km,info,cloud.a);
            // Divide out the light lost on the path to the near face.
            let opacity=1.-cloud.a;
            veil=vec4f(cloud.rgb,opacity)/max(1.-before*opacity,1e-4);
            for(var i=0;i<4;i++) {
                if z[i]>0. && z[i]<0.9*depth {
                    share[i]=plume_fraction(km*depth/z[i],info,cloud.a)-before;
                }
            }
        }
    }
    // Weigh by display brightness so one glint cannot leave a jagged edge.
    var sum=vec4f(0.);
    var brush=0.;
    for(var i=0;i<4;i++) {
        var c=light[i];
        if share[i]>0. {
            let through=saturate(1.-share[i]*veil.a);
            let shade=select(c.a*through,c.a,c.a>1.);
            c=vec4f(style_clouds(ray,c.rgb,vec4f(share[i]*veil.rgb,through)),shade);
        }
        let w=1./(1.+max(c.r,max(c.g,c.b)));
        sum+=vec4f(c.rgb*w,w);
        brush+=0.25*c.a;
    }
    return Single(vec4f(sum.rgb/sum.w,brush),depth);
}
