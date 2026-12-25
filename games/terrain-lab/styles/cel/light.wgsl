/// Three tones: lit, turned away and shadowed. Shade is blue, never black.
fn cel_tone(n:vec3f, sun:f32)->vec3f {
    let lit=dot(n,frame.sun.xyz)*smoothstep(0.35,0.65,sun);
    let w=0.02;
    let mid=smoothstep(0.16-w,0.16+w,lit);
    let high=smoothstep(0.5-w,0.5+w,lit);
    return mix(vec3f(0.30,0.36,0.56),vec3f(0.80,0.74,0.70),mid)+high*vec3f(0.26,0.24,0.14);
}
fn style_light(m:Material, p:vec3f, n:vec3f, sun:f32, env:vec3f)->vec3f {
    if m.kind==SURFACE_GROUND { return m.albedo*cel_tone(n,sun); }
    let base=mix(vec3f(dot(m.albedo,vec3f(0.3,0.6,0.1))),m.albedo,1.25)+vec3f(0.012);
    let h=normalize(normalize(frame.eye.xyz-p)+frame.sun.xyz);
    let gloss=smoothstep(0.985,0.988,dot(n,h))*step(m.roughness,0.55)*sun;
    return max(base,vec3f(0.))*cel_tone(n,sun)*1.25+gloss*0.5;
}
