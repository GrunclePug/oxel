// White heaps with a hard edge, and a flat shade where little light gets to.
fn style_clouds(ray:vec3f, clear:vec3f, cloud:vec4f)->vec3f {
    let covers=1.-cloud.a;
    let bright=dot(cloud.rgb,vec3f(0.2126,0.7152,0.0722))/max(covers,1e-3);
    let white=dot(frame.deck[4].rgb,vec3f(0.2126,0.7152,0.0722))*0.2;
    let body=mix(vec3f(0.74,0.84,0.86),vec3f(0.96,0.97,0.93),smoothstep(0.55,0.6,bright/max(white,1e-3)));
    return mix(clear,body,smoothstep(0.46,0.54,covers));
}
