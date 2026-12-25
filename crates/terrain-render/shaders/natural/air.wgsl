fn style_air(p:vec3f, radiance:vec3f) -> vec3f {
    let d = p-frame.eye.xyz;
    let ray=d*inverseSqrt(max(dot(d,d),1e-9));
    let near=mix(haze_above(ray),radiance,transmission(d));
    if frame.globe.w==0. { return near; }
    let air=globe_air(ray,length(d));
    return mix(near,radiance*air.through+air.light,frame.globe.w);
}
