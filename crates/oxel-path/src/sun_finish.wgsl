// Step-2 edge-aware spatial pass and scalar direct sun shading for `Diffuse finish`.
struct ViewHead {
    clip: mat4x4f,
    inverse: mat4x4f,
    eye: vec3f, reach: f32,
    sun: vec3f, seed: u32,
    direct: vec3f, samples: u32,
    diffuse: vec3f, bias: f32,
}
@group(0) @binding(4) var sun_shadow: texture_2d<f32>;
@group(0) @binding(5) var<uniform> view: ViewHead;

fn sun_finish(pixel:vec2i,guide:vec4f,seam_a:f32)->vec3f {
    if seam_a>=0.999 || guide.w==0. { return vec3f(0.); }
    let sh=textureLoad(sun_shadow,pixel,0);
    let tag=shares(guide.w);
    let n=unpack_oct(guide);
    let nl=max(dot(n,view.sun),0.);
    if view.sun.y<=0. || nl<=0. || tag.y<=0. || tag.z<=0. { return vec3f(0.); }
    var vis=sh.x;
    if sh.y>0.5 && seam_a<=0. {
        let z=textureLoad(depth,pixel,0);
        let end=vec2i(textureDimensions(depth))-1;
        let spread=select(0.005,0.001,guide.w<0.);
        let gradient=vec2f(slope(pixel,z,vec2i(1,0),end),slope(pixel,z,vec2i(0,1),end));
        let actor=u32(tag.x);
        var s_sum=sh.x;
        var s_w=1.;
        for(var i=0u;i<8u;i++) {
            let slot=i32(i+select(0u,1u,i>=4u));
            let tap=(vec2i(slot%3,slot/3)-vec2i(1))*2;
            let at=pixel+tap;
            if all(at>=vec2i(0)) && all(at<=end) {
                let ns=textureLoad(sun_shadow,at,0);
                if ns.y>0.5 {
                    let gq=textureLoad(geometry,at,0);
                    if u32(shares(gq.w).x)==actor {
                        let dz=abs(textureLoad(depth,at,0)-z-dot(gradient,vec2f(tap)));
                        let align=saturate(dot(n,unpack_oct(gq)));
                        let w=exp2(-0.125*dot(vec2f(tap),vec2f(tap))-dz/(spread*z))*pow(align,16.);
                        s_sum+=ns.x*w;
                        s_w+=w;
                    }
                }
            }
        }
        vis=s_sum/s_w;
    }
    if vis<=0. { return vec3f(0.); }
    let base=textureLoad(paint,pixel,0);
    let sun=min(vec3f(65000.),tag.y*base.rgb*view.direct*(0.318309886*nl*tag.z*vis));
    return (1.-seam_a)*sun;
}
