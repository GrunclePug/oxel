// Three flat steps of blue with a hard sun.
fn style_sky(ray:vec3f)->vec3f {
    let y=ray.y+0.02*sin(9.*atan2(ray.x,ray.z));
    let step=smoothstep(0.045,0.052,y)+smoothstep(0.16,0.167,y)+smoothstep(0.36,0.367,y);
    return mix(vec3f(0.80,0.88,0.84),vec3f(0.10,0.36,0.66),step/3.);
}
