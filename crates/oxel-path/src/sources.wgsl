struct Emitter { position: vec4f, intensity: vec4f, aim: vec4f }
struct Sources {
    lights: array<Emitter,8>,
    count: u32, rebased: u32, radius: f32, clear: f32,
    pools: array<vec4f,2>,
    sky_scale: vec4f,
    sky_along: vec4f,
    sky_up: vec4f,
    sky_across: vec4f,
    leaf_light: vec4f,
}
fn sky_light(way:vec3f)->vec3f {
    let base=view.diffuse*INV_PI;
    if all(view.sources.sky_scale.xyz<=vec3f(0.)) { return base; }
    let h=vec2f(view.sun.x,view.sun.z);
    let hl=dot(h,h);
    let axis=select(vec2f(1.,0.),h*inverseSqrt(max(hl,1e-12)),hl>1e-8);
    let along=dot(way.xz,axis);
    let across=dot(way.xz,vec2f(-axis.y,axis.x));
    let shape=max(vec3f(0.05),vec3f(1.)+view.sources.sky_along.xyz*along+view.sources.sky_across.xyz*across
        +view.sources.sky_up.xyz*(way.y-2./3.));
    return base*(shape*view.sources.sky_scale.xyz);
}
fn sky_peak()->vec3f {
    if all(view.sources.sky_scale.xyz<=vec3f(0.)) { return vec3f(1.); }
    let up=view.sources.sky_up.xyz;
    let peak=max(vec3f(0.05),vec3f(1.)+abs(view.sources.sky_along.xyz)+abs(view.sources.sky_across.xyz)
        +max(up*(1./3.),up*(-2./3.)));
    return peak*view.sources.sky_scale.xyz;
}
struct Beam { way:vec3f, end:f32, energy:vec3f }
fn lamp(p:vec3f,n:vec3f,id:u32)->Beam {
    let l=view.sources.lights[id];
    let delta=l.position.xyz-p;
    let d2=dot(delta,delta);
    let reach2=l.position.w*l.position.w;
    if d2>=reach2 || d2<=1e-8 { return Beam(); }
    let d=sqrt(d2);
    let way=delta/d;
    let nl=dot(n,way);
    if nl<=0. {return Beam();}
    var cone=1.;
    if l.aim.w>=-1. {
        cone=smoothstep(l.aim.w,mix(l.aim.w,1.,0.35),dot(-way,l.aim.xyz));
    }
    let x=d2/reach2;
    let win=1.-x*x;
    let radius=l.intensity.w;
    let energy=l.intensity.rgb*(INV_PI*nl*cone*win*win/(d2+radius*radius));
    return Beam(way,max(0.,d-radius-view.bias),energy);
}
fn shine(p:vec3f,b:Beam,what:u32)->vec3f {
    if all(b.energy<=vec3f(0.)) {return vec3f(0.);}
    if b.end>0. && trace_to(p,b.way,what,4u,b.end).kind!=RAY_QUERY_INTERSECTION_NONE {
        return vec3f(0.);
    }
    return b.energy;
}
fn local_sum(p:vec3f,n:vec3f,what:u32)->vec3f {
    var sum=vec3f(0.);
    for(var i=0u;i<8u && i<view.sources.count;i++){
        sum+=shine(p,lamp(p,n,i),what);
    }
    return sum;
}
fn disc(uv:vec2f)->vec3f {
    // The azimuth and squared radius are uniform over the projected disc.
    let r=view.sources.radius;
    return hemisphere(view.sun,vec2f(uv.x,uv.y*r*r));
}
fn solar(p:vec3f,n:vec3f,shade:f32,uv:vec2f,what:u32)->vec3f {
    let energy=view.direct*(INV_PI*max(dot(n,view.sun),0.)*shade);
    if view.sun.y<=0. || all(energy<=vec3f(0.)) {return vec3f(0.);}
    return select(vec3f(0.),energy,open(p,disc(uv),what));
}
// 0 = open sun, 1 = solid blocker, 2 = cutout/crown blocker.
// Keeps terminate-on-first-hit (4u) and full candidate/cutout fidelity so thick or
// distant canopies never leak sun or project coarse blobs onto walls and decks.
fn solar_hit(p:vec3f,uv:vec2f,what:u32)->u32 {
    let hit=trace_ray(p,disc(uv),what,4u);
    if hit.kind==RAY_QUERY_INTERSECTION_NONE {return 0u;}
    return select(1u,2u,(hit.instance_custom_data&0x400000u)!=0u);
}
