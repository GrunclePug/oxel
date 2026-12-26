fn style_air(p:vec3f, radiance:vec3f)->vec3f {
    let far=distance(p,frame.eye.xyz);
    let step=0.18*smoothstep(118.,122.,far)+0.24*smoothstep(395.,405.,far)+0.26*smoothstep(1180.,1220.,far);
    return mix(radiance,vec3f(0.62,0.80,0.84),step);
}
