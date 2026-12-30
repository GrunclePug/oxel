// A finite normal binary16 has 30 exponents. Each actor gets two,
// leaving 11 bits for material transmission and local shade.
fn shares(tag:f32)->vec3f {
    if tag==0. { return vec3f(0.); }
    if !FULL { return vec3f(floor(abs(tag)),2.*fract(abs(tag)),0.); }
    let code=pack2x16float(vec2f(abs(tag),0.))-1024u;
    return vec3f(f32(1u+(code>>11u)),f32(code&63u)/63.,f32((code>>6u)&31u)/31.);
}
fn unpack_oct(g:vec4f)->vec3f {
    if g.w==0. { return vec3f(0.); }
    let z=1.-abs(g.x)-abs(g.y);
    let oct=g.xy+select(vec2f(-1.),vec2f(1.),g.xy>=vec2f(0.))*min(z,0.);
    return normalize(vec3f(oct,z));
}
