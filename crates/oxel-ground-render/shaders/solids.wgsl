// Coloured rigid shapes under the style's own light.
struct SolidIn {
    @location(0) position:vec3f,
    @location(1) normal:vec3f,
    @location(2) colour:vec3f,
    @location(3) finish:vec4f,  // roughness, metal, own light, clear coat
    @location(4) turn:vec4f,
    @location(5) offset:vec3f,
    @location(9) load:vec4u,
}
struct SolidOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    // Slivers narrower than a pixel must not extrapolate past their edge.
    @location(1) @interpolate(perspective,centroid) normal:vec3f,
    @location(2) @interpolate(perspective,centroid) colour:vec3f,
    @location(3) @interpolate(perspective,centroid) finish:vec4f,
    // In the axes of the shape.
    @location(4) @interpolate(perspective,centroid) at:vec3f,
}
struct SolidGbufOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(perspective,centroid) normal:vec3f,
    @location(2) @interpolate(perspective,centroid) colour:vec3f,
    @location(3) @interpolate(perspective,centroid) finish:vec4f,
    @location(4) @interpolate(perspective,centroid) at:vec3f,
    @location(5) prev_p:vec3f,
    @location(6) @interpolate(flat) has_prev:f32,
}
@vertex fn solid_shadow(a:SolidIn)->@builtin(position) vec4f {
    return shadow_clip(pressed_arm(a.position,rotate_frame(a.position,a.turn),a.load)+a.offset);
}
fn solid_eval(a:SolidIn)->SolidOut {
    var o:SolidOut;
    o.p=pressed_arm(a.position,rotate_frame(a.position,a.turn),a.load)+a.offset;
    o.normal=rotate_frame(a.normal,a.turn);
    o.clip=frame.view_proj*vec4f(o.p,1.);
    o.colour=a.colour;
    o.finish=a.finish;
    o.at=a.position;
    return o;
}
@vertex fn solid_vs(a:SolidIn)->SolidOut {
    return solid_eval(a);
}
@vertex fn solid_gbuf_vs(
    a:SolidIn,
    @location(6) prev_position:vec3f,
    @location(7) prev_turn:vec4f,
    @location(8) prev_offset:vec4f,
    @location(10) prev_load:vec4u,
)->SolidGbufOut {
    let base=solid_eval(a);
    let prev_p=pressed_arm(prev_position,rotate_frame(prev_position,prev_turn),prev_load)+prev_offset.xyz;
    return SolidGbufOut(base.clip,base.p,base.normal,base.colour,base.finish,base.at,prev_p,prev_offset.w);
}
// How the skin of dried paint waves, as slopes: orange peel, 10 and 5 mm from crest to crest.
// Each ends before a pixel is an eighth of that wide, or it would cut the sun into dots.
fn peel(at:vec3f, wide:f32)->vec3f {
    let shown=1.-smoothstep(vec2f(0.0006,0.0003),vec2f(0.0013,0.0007),vec2f(wide));
    if shown.x<=0. {return vec3f(0.);}
    let a=at*vec3f(610.,730.,670.);
    let b=at.zxy*vec3f(1130.,970.,1270.);
    let large=sin(a+2.*sin(a.yzx*0.61));
    let small=sin(b+2.*sin(b.yzx*0.47));
    return 0.0035*(shown.x*large+0.6*shown.y*small);
}
fn solid_normal(s:SolidOut, front:bool)->vec3f {
    let n=normalize(s.normal);
    // Thin sheets are lit on both sides.
    return select(n,-n,!front && dot(n,frame.eye.xyz-s.p)<0.);
}
fn solid_material(s:SolidOut, front:bool)->Material {
    let n=solid_normal(s,front);
    let wide=length(fwidth(s.at));
    var m=material(s.colour,s.finish.x,s.finish.y,n);
    m.owner=OCCLUDERS;
    m.wet=rain_on(n.y);
    m.emissive=s.colour*s.finish.z;
    m.coat=s.finish.w;
    if m.coat>0. {m.outer=normalize(n+peel(s.at,wide));}
    if frame.weather[2].z>0. && n.y>0.6 { m.burst=0.8; }
    return m;
}
@fragment fn solid_fs(s:SolidOut,@builtin(front_facing) front:bool)->@location(0) vec4f {
    return shade_solid(solid_material(s,front),s.p,1.);
}
@fragment fn solid_gbuf_fs(s:SolidGbufOut,@builtin(front_facing) front:bool)->GbufferOut {
    let base=SolidOut(s.clip,s.p,s.normal,s.colour,s.finish,s.at);
    return gbuffer_glazed(solid_material(base,front),s.p,s.prev_p,s.clip.xy,s.has_prev>0.5,1.);
}
// A pane. What is behind it shows, in the share of light that the mean of `colour` lets
// through. A tint would need a target that takes a share for each colour.
fn glass_mirrors(once:f32)->f32 { return 2.*once/(1.+once); }
fn glass_held(colour:vec3f,mirrors:f32)->f32 {
    return 1.-(1.-mirrors)*saturate(dot(colour,vec3f(1./3.)));
}
@fragment fn solid_glass_fs(s:SolidOut,@builtin(front_facing) front:bool)->@location(0) vec4f {
    let n=solid_normal(s,front);
    let view=normalize(frame.eye.xyz-s.p);
    // Both of its faces mirror.
    let once=fresnel_schlick(max(dot(view,n),0.),vec3f(0.04)).x;
    let mirrors=glass_mirrors(once);
    let held=glass_held(s.colour,mirrors);
    var clear=material(vec3f(0.),s.finish.x,0.,n);
    clear.owner=OCCLUDERS;
    let way=reflect(-view,n);
    let light=pane_light(s.p,n,way)*mirrors+mirrors/once*film_sun(n,s.p,sun_on(clear,s.p),GLASS_WAVES);
    return veiled_pane(s.p,vec4f(style_air(s.p,light/held)*held,held));
}

@fragment fn solid_motion_fs(s:SolidGbufOut,@builtin(front_facing) front:bool)->@location(0) vec2f {
    let base=SolidOut(s.clip,s.p,s.normal,s.colour,s.finish,s.at);
    let n=solid_normal(base,front);
    let once=fresnel_schlick(max(dot(normalize(frame.eye.xyz-s.p),n),0.),vec3f(0.04)).x;
    let held=glass_held(s.colour,glass_mirrors(once));
    if !pane_moves(s.p,held) { discard; }
    return motion_px(s.clip.xy,s.prev_p,s.has_prev>0.5);
}
