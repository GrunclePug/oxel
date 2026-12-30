struct Frame {
    projection: mat4x4f,
    inverse: mat4x4f,
    eye_time: vec4f,
    sun_gamma: vec4f,
    subject: vec4f,
    forward: vec4f,
    wave_origin: vec4f,
}
@group(0) @binding(0) var<uniform> frame: Frame;

struct Varying {
    @builtin(position) clip: vec4f,
    @location(0) ray: vec3f,
    @location(1) normal: vec3f,
    @location(2) colour: vec3f,
    @location(3) @interpolate(flat) mode: f32,
}

fn rotate(q: vec4f, p: vec3f) -> vec3f {
    return p + 2. * cross(q.xyz, cross(q.xyz,p) + q.w*p);
}

@vertex fn place(@builtin(vertex_index) i:u32, @location(0) p:vec4f,
        @location(1) n:vec3f, @location(2) rgb:vec3f, @location(3) translation:vec4f,
        @location(4) turn:vec4f, @location(5) scale:vec4f) -> Varying {
    var v: Varying;
    v.mode = translation.w;
    if v.mode < 0. {
        let xy = vec2f(f32((i<<1u)&2u),f32(i&2u))*2.-1.;
        v.clip = vec4f(xy,0.,1.);
        let far = frame.inverse * v.clip;
        v.ray = far.xyz - frame.eye_time.xyz*far.w;
        return v;
    }
    var world = translation.xyz + rotate(turn, p.xyz * scale.xyz);
    if v.mode == 2. { world.y += max(-0.25,p.w)-0.001; }
    v.clip = frame.projection * vec4f(world,1.);
    v.ray = world-frame.eye_time.xyz;
    v.normal = rotate(turn,n);
    v.colour = rgb*scale.w;
    return v;
}

// World-space noise keeps the first water and ground anchored while driving.
fn grain(p: vec2f) -> f32 {
    var q = fract(p.xyx * vec3f(0.1031,0.1030,0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x+q.y)*q.z);
}
fn noise(p: vec2f) -> f32 {
    let cell = floor(p);
    let f = fract(p);
    let t = f*f*(3.-2.*f);
    return mix(mix(grain(cell), grain(cell+vec2f(1.,0.)), t.x),
               mix(grain(cell+vec2f(0.,1.)), grain(cell+1.), t.x), t.y);
}

@fragment fn light(v:Varying) -> @location(0) vec4f {
    let sun = frame.sun_gamma.xyz;
    let ray = normalize(v.ray);
    let day = 0.18+0.82*smoothstep(-0.15,0.17,sun.y);
    let haze = vec3f(0.68,0.81,0.89)*day;
    let blue = vec3f(0.085,0.34,0.70)*day;
    var c: vec3f;
    if v.mode < 0. {
        let a = max(0.,dot(ray,sun));
        let uv = ray.xz / max(ray.y,0.04);
        let cover = 0.56*noise(uv)+0.28*noise(uv*3.7)+0.16*noise(uv*12.);
        let clouds = smoothstep(0.47,0.72,cover)*smoothstep(0.025,0.24,ray.y);
        c = mix(mix(haze,blue,sqrt(saturate(ray.y*1.7))),vec3f(day),clouds) +
            vec3f(1.,0.82,0.54)*(0.36*pow(a,24.)+smoothstep(0.99985,0.99996,a));
    } else {
        let range_m = length(v.ray);
        let world = v.ray + frame.eye_time.xyz;
        if v.mode == 2. {
            let xz = world.xz + frame.wave_origin.xy;
            let t = frame.eye_time.w;
            let drift = vec2f(t*0.38,t*0.07);
            let rough = noise(xz*vec2f(0.35,1.6)+drift);
            let chop = noise((xz.yx*vec2f(6.3,1.9)+rough)-drift*2.1);
            let slope = (vec2f(rough,chop)-0.5)*vec2f(0.16,0.22);
            let n = normalize(vec3f(slope.x,1.,slope.y));
            let r = reflect(ray,n);
            let gloss = pow(saturate(dot(r,sun)),140.);
            let reflected = mix(haze,blue,saturate(r.y*2.));
            let angle = pow(saturate(1.-abs(dot(n,ray))),4.);
            let body = mix(vec3f(0.009,0.074,0.076),vec3f(0.03,0.19,0.17),rough);
            c = mix(body*day,reflected,0.09+angle*0.51)+vec3f(gloss);
        } else {
            let n = normalize(v.normal);
            let diffuse = max(0.,dot(n,sun));
            let bounce = vec3f(0.26,0.34,0.45)*(0.78+0.4*n.y);
            c = v.colour*day*(bounce + vec3f(1.15,1.04,0.86)*diffuse);
        }
        if v.mode == 1. {
            let xz = world.xz + frame.wave_origin.xy;
            let rough = noise(xz*0.55)*0.3+noise(xz*5.)*0.24+noise(xz*30.)*0.27;
            c *= 0.51 + rough;
        }
        if v.mode > 0. && frame.subject.w > 0. {
            let d = world-frame.subject.xyz;
            let axis = frame.forward.xz;
            let along = clamp(dot(d.xz,axis),-0.6*frame.subject.w,0.6*frame.subject.w);
            let width = max(0.38,0.50*frame.subject.w);
            let fade = smoothstep(0.2,1.14,length(d.xz-along*axis)/width);
            c *= 1.-0.62*(1.-fade)*(1.-smoothstep(0.8,2.4,abs(d.y)));
        }
        c = mix(haze,c,exp(-range_m*0.0011));
    }
    return vec4f(pow(max(c,vec3f(0.)),vec3f(frame.sun_gamma.w)),1.);
}
