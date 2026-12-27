// Pack the mean like RGB9E5. Keep the second moment in half precision.
// A scalar layout has a 12-byte stride, including the surface and age.
struct Sample { colour:u32, surface:u32, z:u32 }
@group(0) @binding(12) var<storage,read> was: array<Sample>;
@group(0) @binding(13) var<storage,read_write> next_samples: array<Sample>;

fn encode(rgb:vec3f,rms:f32,state:u32,n:vec3f,rough:f32)->Sample {
    let peak=max(max(rgb.x,rgb.y),max(rgb.z,1e-7));
    let e=clamp(ceil(log2(peak*512./511.))+15.,0.,31.);
    let f=vec3u(round(rgb*exp2(24.-e)));
    let colour=f.x|(f.y<<9u)|(f.z<<18u)|(u32(e)<<27u);
    let oct=n.xy/max(dot(abs(n),vec3f(1.)),1e-6);
    let uv=select(oct,(1.-abs(oct.yx))*select(vec2f(-1.),vec2f(1.),oct>=vec2f(0.)),n.z<0.);
    let b=vec2u(round((uv+1.)*31.5));
    let surface=pack2x16float(vec2f(rms,0.))|(b.x<<16u)|(b.y<<22u)|(u32(round(rough*15.))<<28u);
    return Sample(colour,surface,state);
}
fn old_surface(s:Sample)->vec4f {
    let uv=vec2f(f32((s.surface>>16u)&63u),f32((s.surface>>22u)&63u))/31.5-1.;
    return vec4f(unpack_oct(vec4f(uv,0.,1.)),f32(s.surface>>28u)/15.);
}
fn old_light(s:Sample)->vec4f {
    let f=vec3f(vec3u(s.colour,s.colour>>9u,s.colour>>18u)&vec3u(511u));
    let rms=unpack2x16float(s.surface).x;
    return vec4f(f*exp2(f32(s.colour>>27u)-24.),rms*rms);
}
