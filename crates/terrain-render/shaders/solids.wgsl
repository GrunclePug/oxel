// Coloured rigid shapes under the style's own light.
struct SolidIn {
    @location(0) position:vec3f,
    @location(1) normal:vec3f,
    @location(2) colour:vec3f,
    @location(3) finish:vec3f,  // roughness, metal, own light
    @location(4) turn:vec4f,
    @location(5) offset:vec3f,
}
struct SolidOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    // Slivers narrower than a pixel must not extrapolate past their edge.
    @location(1) @interpolate(perspective,centroid) normal:vec3f,
    @location(2) @interpolate(perspective,centroid) colour:vec3f,
    @location(3) @interpolate(perspective,centroid) finish:vec3f,
}
struct SolidGbufOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(perspective,centroid) normal:vec3f,
    @location(2) @interpolate(perspective,centroid) colour:vec3f,
    @location(3) @interpolate(perspective,centroid) finish:vec3f,
    @location(4) prev_p:vec3f,
    @location(5) @interpolate(flat) has_prev:f32,
}
@vertex fn solid_shadow(a:SolidIn)->@builtin(position) vec4f {
    return shadow_clip(rotate_frame(a.position,a.turn)+a.offset);
}
fn solid_eval(a:SolidIn)->SolidOut {
    var o:SolidOut;
    o.p=rotate_frame(a.position,a.turn)+a.offset;
    o.normal=rotate_frame(a.normal,a.turn);
    o.clip=frame.view_proj*vec4f(o.p,1.);
    o.colour=a.colour;
    o.finish=a.finish;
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
)->SolidGbufOut {
    let base=solid_eval(a);
    let prev_p=rotate_frame(prev_position,prev_turn)+prev_offset.xyz;
    return SolidGbufOut(base.clip,base.p,base.normal,base.colour,base.finish,prev_p,prev_offset.w);
}
fn solid_material(s:SolidOut, front:bool)->Material {
    var n=normalize(s.normal);
    // Thin sheets are lit on both sides.
    if !front && dot(n,frame.eye.xyz-s.p)<0. {n=-n;}
    var m=material(s.colour,s.finish.x,s.finish.y,n);
    m.owner=OCCLUDERS;
    m.wet=rain_on(n.y);
    m.emissive=s.colour*s.finish.z;
    if frame.weather[2].z>0. && n.y>0.6 { m.burst=0.8; }
    return m;
}
@fragment fn solid_fs(s:SolidOut,@builtin(front_facing) front:bool)->@location(0) vec4f {
    return vec4f(shade_material(solid_material(s,front),s.p),1.);
}
@fragment fn solid_gbuf_fs(s:SolidGbufOut,@builtin(front_facing) front:bool)->GbufferOut {
    let base=SolidOut(s.clip,s.p,s.normal,s.colour,s.finish);
    return gbuffer_out(solid_material(base,front),s.p,s.prev_p,s.clip.xy,s.has_prev>0.5,1.);
}
