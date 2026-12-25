fn style_clouds(ray:vec3f, clear:vec3f, seen:vec2f, air:vec3f, through:vec3f)->vec3f {
    let toward=max(dot(ray,frame.solar.xyz),0.);
    // Thin edges let the sun shine through, thick middles are grey below.
    let shine=mix(1.35,0.7,seen.y)+1.5*pow(toward,24.)*(1.-seen.y);
    let cloud=frame.cloud.rgb*(3.*(1.+2.*max(ray.y,0.))/(7.*3.14159265))*shine;
    return mix(air,mix(clear,cloud,smoothstep(0.,1.,seen.x)),through);
}
