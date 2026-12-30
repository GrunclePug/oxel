struct Emitter { position: vec4f, intensity: vec4f, aim: vec4f }
struct Sources {
    lights: array<Emitter,8>,
    count: u32, rebased: u32, radius: f32, clear: f32,
    pools: array<vec4f,2>,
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
    for(var i=0u;i<min(view.sources.count,8u);i++){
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
