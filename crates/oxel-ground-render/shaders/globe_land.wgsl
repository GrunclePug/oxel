// Land and sea of a planet in square patches. Each vertex knows where it lies in
// the next coarser patch and goes there with distance, so nothing jumps.
struct GlobePost {
    @location(0) at:vec4f,       // from the middle of the patch, and up to the coarser one
    @location(1) normal:vec4f,   // in the axes of the planet, and the depth of water, see `patch.rs`
    @location(2) coarse:vec4f,
    @location(3) colour:vec4f,   // square roots, and the rest of that depth
    @location(4) dim:vec4f,
    @location(5) patch_at:vec4f, // its middle in the picture, and where it ends in the coarser one
}
struct GlobeOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec4f,        // and the height over the sea
    @location(1) n:vec4f,        // and the depth of water over the width of a piece
    @location(2) colour:vec4f,   // and the share under the mesh
    @location(3) sea:f32,        // share of the corners around that lie under water
}
/// Square roots of the colour of shallow sea, `oxel_planet::cover::sea(0.)`, in the steps
/// that a corner has, so that nothing is left of it on land.
const GLOBE_SHALLOWS=vec3f(36.,77.,88.)/255.;
fn globe_up(p:vec3f)->vec3f { return normalize(vec3f(p.x,p.y+frame.globe.x+frame.phase.z,p.z)); }
/// Below the mesh by `sinks` metres, so that only what lies beyond it shows.
fn globe_post(a:GlobePost, sinks:f32)->GlobeOut {
    var p=rotate_frame(a.at.xyz,frame.planet)+a.patch_at.xyz;
    let far=smoothstep(0.7,0.95,distance(p,frame.eye.xyz)/a.patch_at.w);
    let up=globe_up(p);
    p+=up*(a.at.w*far);
    let off=abs(p.xz-frame.hole.xy)/max(frame.hole.z,1.);
    let under=(1.-smoothstep(0.86,0.97,max(off.x,off.y)))*step(1.,frame.hole.z)*step(-1e5,p.y);
    let height=length(vec3f(p.x,p.y+frame.globe.x+frame.phase.z,p.z))-frame.globe.x;
    p-=up*(sinks*under);
    let n=mix(a.normal,a.coarse,far);
    let own=a.normal.w+a.colour.w/127.;
    let next=a.coarse.w+a.dim.w/127.;
    let water=mix(own,next,far);
    return GlobeOut(frame.view_proj*vec4f(p,1.),vec4f(p,height),vec4f(rotate_frame(n.xyz,frame.planet),water),
        vec4f(mix(a.colour.rgb,a.dim.rgb,far),under),mix(step(1e-6,own),step(1e-6,next),far));
}
@vertex fn globe_vs(a:GlobePost)->GlobeOut { return globe_post(a,60.); }
/// Over the mesh, to take its place on the way up.
@vertex fn globe_over_vs(a:GlobePost)->GlobeOut { return globe_post(a,-0.002*frame.globe.y); }
struct GlobeGbufOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec4f,
    @location(1) n:vec4f,
    @location(2) colour:vec4f,
    @location(3) sea:f32,
    @location(4) prev_p:vec3f,
    @location(5) @interpolate(flat) has_prev:f32,
}
@vertex fn globe_gbuf_vs(a:GlobePost, @location(6) prev_patch_at:vec4f)->GlobeGbufOut {
    let o=globe_post(a,60.);
    let has_prev=select(0.,1.,frame.prev_info.z>0.5 && prev_patch_at.w>0.);
    var prev_p=o.p.xyz;
    if has_prev>0.5 {
        prev_p=rotate_frame(a.at.xyz,frame.prev_planet)+prev_patch_at.xyz;
        let far=smoothstep(0.7,0.95,distance(o.p.xyz,frame.eye.xyz)/prev_patch_at.w);
        let up=globe_up(prev_p);
        prev_p+=up*(a.at.w*far)-up*(60.*o.colour.w);
    }
    return GlobeGbufOut(o.clip,o.p,o.n,o.colour,o.sea,prev_p,has_prev);
}

fn globe_material(f:GlobeOut)->Material {
    let up=globe_up(f.p.xyz);
    let soft=max(fwidth(f.n.w),1e-5);
    let wet=smoothstep(-0.7*soft,0.7*soft,f.n.w);
    let n=normalize(mix(normalize(f.n.xyz),up,wet));
    // Beside the coast the corners of a piece have the colours of land and of shallow sea,
    // see `SHALLOWS` in `patch.rs`. Take the sea out of what is dry.
    let sea=saturate(f.sea);
    let land=clamp((f.colour.rgb-sea*GLOBE_SHALLOWS)/max(1.-sea,1e-3),vec3f(0.05),vec3f(1.));
    let bright=mix(select(land,f.colour.rgb,sea<=0.),select(GLOBE_SHALLOWS,f.colour.rgb,sea>=0.999),wet);
    var m=material(bright*bright,mix(0.95,0.15,wet),0.,n);
    m.outer=up;
    m.ink=wet;
    m.height=f.p.w;
    m.kind=SURFACE_GLOBE;
    return m;
}
@fragment fn globe_fs(f:GlobeOut)->@location(0) vec4f { return vec4f(shade_material(globe_material(f),f.p.xyz),1.); }
@fragment fn globe_gbuf_fs(f:GlobeGbufOut)->GbufferOut {
    let base=GlobeOut(f.clip,f.p,f.n,f.colour,f.sea);
    return gbuffer_out(globe_material(base),f.p.xyz,f.prev_p,f.clip.xy,f.has_prev>0.5,1.);
}
@fragment fn globe_over_fs(f:GlobeOut)->@location(0) vec4f { return vec4f(shade_material(globe_material(f),f.p.xyz),frame.hole.w*f.colour.w); }
