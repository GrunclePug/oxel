fn style_sky(ray: vec3f) -> vec3f {
    let elevated = sky_above(ray);
    let near = mix(ground_flux()*0.318309886, elevated, smoothstep(-0.15,0.,ray.y));
    if frame.globe.w==0. { return near; }
    return mix(near,globe_sky(ray),frame.globe.w);
}
