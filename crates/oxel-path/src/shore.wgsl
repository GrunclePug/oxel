@group(0) @binding(16) var heights:texture_2d_array<f32>;
fn across_water(p:vec3f,way:vec3f,end:f32,what:u32)->vec4f {
    let top=water_hit(heights,view.sources.pools,p,way,end);
    if top.w==0. { return vec4f(0.); }
    let back=reflect(way,top.xyz);
    let start=p+way*top.w+top.xyz*view.bias;
    let sky=back.y>0. && open(start,back,what);
    let light=mix(view.diffuse*INV_PI,sky_light(back),view.sources.sky_scale.w);
    return vec4f(select(vec3f(0.),light,sky),water_share(top,way,end));
}
