fn style_air(p:vec3f, radiance:vec3f) -> vec3f {
    let air=air_before(p-frame.eye.xyz);
    return radiance*air.through+air.light;
}
