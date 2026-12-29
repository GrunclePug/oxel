// GGX distribution, height-correlated Smith visibility and Schlick Fresnel.
fn style_light(m:Material, p:vec3f, n:vec3f, visibility:f32, env:vec3f) -> vec3f {
    let albedo=m.albedo;
    let metal=m.metal;
    let v = normalize(frame.eye.xyz-p);
    let l = frame.sun.xyz;
    let h = (v+l) * inverseSqrt(max(1.e-10, dot(v+l,v+l)));
    let nv = max(0.001,dot(n,v));
    // Under water the light comes from higher up, and as much of it on a level face. A
    // film on a slope is not level, so this begins with depth, by assumption.
    let over = water_down(p);
    let nl = max(0.,dot(n,mix(l,water_sun()*(l.y/water_sun().y),smoothstep(0.,0.1,over))));
    let nh = clamp(dot(n,h),0.,1.);
    let lv = max(dot(h,v),0.);
    let r = clamp(m.roughness,0.06,1.);
    let a2 = r*r*r*r;
    let b = nh*nh*(a2-1.)+1.;
    let d = a2/(3.14159265*b*b);
    let smith = 0.5/max(0.0001,nl*sqrt(nv*nv*(1.-a2)+a2)+nv*sqrt(nl*nl*(1.-a2)+a2));
    // Paint and stone, with an index of 1.5, mirror 4 % in air and 0.35 % in
    // water.
    let dull=mix(0.04,0.0035,smoothstep(0.,0.01,over));
    let f0 = mix(vec3f(dull),albedo,metal);
    // Dry soil and stone chips have no face that mirrors: what grains send forwards falls into
    // the hollows between them (Hapke 1981). A film of water or the polish of tyres brings it back.
    let porous = m.porous*(1.-smoothstep(0.,0.01,over));
    let whole = 1.-0.85*porous;
    let f = fresnel_schlick(lv,f0)*whole;
    // They send more of it back to where it came from (Oren and Nayar 1994).
    let toward = dot(l,v)-nl*nv;
    let rough2 = 0.35*porous;
    // Colours of soils are measured with that in them, so all of it together stays the same.
    let lost = 0.5*rough2/(rough2+0.33);
    let back = (1.-lost+0.45*rough2/(rough2+0.09)*select(toward,toward/max(max(nl,nv),0.05),toward>0.))/(1.-0.9*lost);
    let diffuse = albedo*(1.-metal)*(1.-f)*back*0.318309886;
    let direct = (diffuse + d*smith*f) * nl * visibility * frame.sun.w * frame.insolation.xyz;
    let reflection = reflect(-v,n);
    let dims=vec2f(textureDimensions(rough_reflectance));
    let coords=vec2f(sqrt(min(nv,1.)),(r-0.06)/0.94);
    let uv=(coords*(dims-1.)+0.5)/dims;
    let lut=textureSampleLevel(rough_reflectance,optical_sampler,uv,0.);
    let w=(lut.rb*256.+lut.ga)/257.;
    let reflectance=(f0*w.x+w.y)*whole;
    // Only what is smooth shows clouds.
    var seen=style_sky(reflection);
    if r<0.5 { seen=mix(sky_smeared(p,reflection,r*r),seen,smoothstep(0.3,0.5,r)); }
    // On saturated mud a thin film lies over rough grains. Keep their
    // broad specular lobe and change just what its glossy fraction sees.
    let gloss=max(1.-smoothstep(0.22,0.5,r),smoothstep(0.4,0.9,m.film));
    if path_gloss && m.coat==0. && gloss>0. {
        let returned=mirror_light(p,m.outer,reflection,seen);
        seen=mix(seen,returned,gloss);
    } else if path_gloss && m.coat<0. && gloss>0. {
        glaze_weight=(1.-r)*reflectance*gloss;
        glaze_sky=seen;
    }
    let spec_light=mix(seen,env*0.318309886,r);
    let indirect=env*albedo*(1.-metal)*(1.-reflectance)*0.318309886;
    if path_share > 0. {
        // Rays see the large occluders. The opening between the grains
        // belongs to indirect light alone, after its spatial filter.
        path_weight = path_share*(1.-metal)*(1.-reflectance);
        path_back = back;
        let sun_diffuse=diffuse*nl*visibility*frame.sun.w*frame.insolation.xyz;
        return direct - path_share*sun_diffuse + indirect*(1.-path_share) + spec_light*reflectance;
    }
    return direct + indirect + spec_light*reflectance;
}


