fn unpack_normal(g:vec4f)->vec3f { return g.xyz; }
@fragment fn bounce(@builtin(position) xy: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(xy.xy);
    let z = textureLoad(depth,pixel,0);
    let guide = textureLoad(normals,pixel,0);
    let normal = guide.xyz;
    let resolved=edge(pixel,z,guide.w);
    var share = select(1.,select(guide.w,-1.-guide.w,guide.w<0.),INDIRECT_ONLY);
    if FULL {share=shares(guide.w).y;}
    if share <= 0. || z <= 0. || dot(normal,normal) < 0.5 {
        clear_sample(pixel);
        if INDIRECT_ONLY { return resolved; }
        discard;
    }
    let p = position(pixel,z);
    if distance(p,view.eye) > view.reach {
        clear_sample(pixel);
        if INDIRECT_ONLY { return resolved; }
        discard;
    }
    let n = normalize(normal);
    let base=textureLoad(albedo,pixel,0);
    let tag=shares(guide.w);
    let light=collect(pixel,p,n,integrate(pixel,p,n,view.seed,0u,tag.z,sky_share(guide.w,base.w)));
    // Every eligible writer contributes to history, even beside a seam.
    let bounce_light=base.rgb * light * share;
    return resolved+vec4f((1.-resolved.a)*bounce_light,0.);
}
