// The height chart is already displaced on this draw. Its red channel
// counts metres from the first chart's datum, negative alpha means dry.
// The bed's material already includes absorption on the way down and up.
fn wet_height(chart:texture_2d_array<f32>,at:vec2i,layer:i32,centre:f32)->f32 {
    let h=textureLoad(chart,at,layer,0);
    return select(h.x,centre,h.w<0.);
}

// Normal and distance, or zero if a solid gets there first. Start at
// the local datum and correct twice for displacement. A dry first guess
// at the shore can still find the surface above a submerged endpoint.
fn water_hit(chart:texture_2d_array<f32>,pools:array<vec4f,2>,p:vec3f,way:vec3f,end:f32)->vec4f {
    let guess=(pools[0].w-p.y)/min(way.y,-0.001);
    return water_hit_from(chart,pools,p,way,end,guess);
}
fn water_hit_from(chart:texture_2d_array<f32>,pools:array<vec4f,2>,p:vec3f,way:vec3f,end:f32,guess:f32)->vec4f {
    if way.y>=-0.001 || pools[1].z<=0. {return vec4f(0.);}
    let size=vec2i(textureDimensions(chart));
    let datum=pools[0].w-p.y;
    var t=clamp(guess,0.,end);
    for(var i=0u;i<3u;i++){
        let q=p.xz+t*way.xz;
        let near=(q-pools[0].xy)*pools[0].z;
        let layer=select(0,1,any(abs(near-0.5)>vec2f(0.45)));
        let tile=pools[layer];
        let at=vec2i((q-tile.xy)*tile.z*vec2f(size));
        if any(at<vec2i(1)) || any(at>=size-1) {return vec4f(0.);}
        let h=textureLoad(chart,at,layer,0);
        if h.w<0. {
            if i==0u {
                t=end;
            } else {
                return vec4f(0.);
            }
        } else {
            let next=(datum+h.x)/way.y;
            let dx=vec2i(1,0);
            let dy=vec2i(0,1);
            // Return only a checked wet point. A grazing ray can cross
            // several texels even with a small residual in height.
            if t>0.005 && t<end && next>0.005 && next<end
                && abs(next-t)*(-way.y)<0.005 && abs(next-t)<0.05 {
                let x=wet_height(chart,at-dx,layer,h.x)-wet_height(chart,at+dx,layer,h.x);
                let z=wet_height(chart,at-dy,layer,h.x)-wet_height(chart,at+dy,layer,h.x);
                return vec4f(normalize(vec3f(x,2./(tile.z*f32(size.x)),z)),next);
            }
            t=clamp(next,0.,end);
        }
    }
    return vec4f(0.);
}
fn water_over_bed(n:vec3f,way:vec3f,depth:f32)->f32 {
    // A film thinner than the relief on the bed breaks into beads.
    let standing=smoothstep(0.005,0.06,depth);
    return standing*(0.02+0.98*pow(1.-saturate(-dot(n,way)),5.));
}
fn water_share(top:vec4f,way:vec3f,end:f32)->f32 {
    return water_over_bed(top.xyz,way,(end-top.w)*(-way.y));
}
