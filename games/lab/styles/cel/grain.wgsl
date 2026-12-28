fn style_grain(albedo:vec3f, light:vec3f)->vec3f {
    // The paint of the ground and the clods, in the same two tones.
    let base=max(mix(vec3f(dot(albedo,vec3f(0.3,0.6,0.1))),albedo,1.25)+vec3f(0.012),vec3f(0.));
    let full=dot(frame.ambient.rgb+frame.insolation.rgb*0.5,vec3f(1.));
    let sunlit=smoothstep(0.3,0.36,dot(light,vec3f(1.))/max(full,1e-6));
    return base*mix(cel_tone(frame.sun.xyz,0.),cel_tone(frame.sun.xyz,1.),sunlit)*1.25;
}
