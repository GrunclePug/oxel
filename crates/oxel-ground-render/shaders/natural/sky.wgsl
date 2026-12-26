fn style_sky(ray: vec3f) -> vec3f {
    let elevated = sky_above(ray);
    var near = elevated;
    if ray.y<0. {
        // Land that no mesh shows: more and more haze before it, up to the horizon.
        let high = max(frame.phase.z+frame.eye.y,2.);
        let thin = exp(-high/1500.);
        let far = 1500.*(1.-thin)/max(-ray.y,1e-4);
        near = mix(elevated,ground_flux()*0.318309886,exp(-frame.extinction.rgb*far));
    }
    if frame.globe.w==0. { return near; }
    return mix(near,globe_sky(ray),frame.globe.w);
}
