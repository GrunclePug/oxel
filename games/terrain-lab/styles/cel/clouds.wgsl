// White heaps with a hard edge, and a flat shade where they are thick.
fn style_clouds(ray:vec3f, clear:vec3f, seen:vec2f, air:vec3f, through:vec3f)->vec3f {
    let body=mix(vec3f(0.96,0.97,0.93),vec3f(0.74,0.84,0.86),smoothstep(0.80,0.82,seen.y));
    return mix(clear,body,smoothstep(0.46,0.54,seen.x));
}
