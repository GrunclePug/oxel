// A finite normal binary16 has 30 exponents. Each actor gets two,
// leaving 11 bits for material transmission and local shade.
fn shares(tag:f32)->vec3f {
    if tag==0. { return vec3f(0.); }
    if !FULL { return vec3f(floor(abs(tag)),2.*fract(abs(tag)),0.); }
    let code=pack2x16float(vec2f(abs(tag),0.))-1024u;
    let owner=f32(1u+(code>>11u));
    var sun=f32((code>>6u)&31u)/31.;
    // Ground encodes porous backscatter in the same 5 solar bits as sqrt(sun / 3).
    if tag>0. && owner==11. { sun=3.*sun*sun; }
    return vec3f(owner,f32(code&63u)/63.,sun);
}
// Combined ground (positive slot 11) carries the visible fraction of sky in
// the low four bits of roughness. A hollow need not be in the shade of the sun.
fn sky_share(tag:f32,rough:f32)->f32 {
    if !FULL || tag<=0. || shares(tag).x!=11. { return 1.; }
    return f32(u32(rough*2048.)&15u)/15.;
}
fn unpack_oct(g:vec4f)->vec3f {
    if g.w==0. { return vec3f(0.); }
    let z=1.-abs(g.x)-abs(g.y);
    let oct=g.xy+select(vec2f(-1.),vec2f(1.),g.xy>=vec2f(0.))*min(z,0.);
    return normalize(vec3f(oct,z));
}
