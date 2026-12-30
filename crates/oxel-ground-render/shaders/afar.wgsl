// Looks of far land that the mesh is too coarse for, see `afar.rs`. The mesh stays the
// ground: this says what lies on it between its vertices, as long as the land there is
// still what the generator made.

/// Texels along a box, and how far from its middle it is still sure to be filled.
const AFAR_WIDE=1024.;
const AFAR_REACH=488.;
const AFAR_LAYERS=10;
/// Rises are kept up to this.
const AFAR_STEEPEST=4.;

struct Afar {
    soil:vec4f,  // shares of gravel, sand and dirt, and how much soil hides the rock
    turf:vec4f,
    cover:vec4f, // snow, crowns, asphalt, one
    rise:vec2f,
}
fn afar_add(a:Afar, b:Afar, w:f32)->Afar {
    return Afar(a.soil+b.soil*w,a.turf+b.turf*w,a.cover+b.cover*w,a.rise+b.rise*w);
}
/// A cropped box can lag the mesh after a jump. Never sample an unfilled
/// part of it, even with a long filter tap across the rim.
fn afar_layer(l:i32, p:vec2f, radius:vec2f)->i32 {
    for(var k=max(l,0);k<AFAR_LAYERS;k++) {
        let reach=frame.afar[2*k].w;
        if all(abs(p-frame.afar[2*k+1].zw)+radius<vec2f(reach)) { return k; }
    }
    return AFAR_LAYERS;
}
fn afar_read(l:i32, p:vec2f)->Afar {
    let at=frame.afar[2*l];
    let uv=(p-at.xy)/(at.z*AFAR_WIDE)+frame.afar[2*l+1].xy;
    let r=textureSampleLevel(afar_images,pack_sampler,uv,4*l+3,0.);
    // Both bytes of a rise are filtered alike, so their sum is as well.
    let rise=(vec2f(r.x*256.+r.y,r.z*256.+r.w)*255.-32768.)*(AFAR_STEEPEST/32767.);
    return Afar(textureSampleLevel(afar_images,pack_sampler,uv,4*l,0.),
        textureSampleLevel(afar_images,pack_sampler,uv,4*l+1,0.),
        textureSampleLevel(afar_images,pack_sampler,uv,4*l+2,0.),rise);
}
/// All taps of a filter use the same pair. Check its whole footprint once.
struct AfarFilter {
    a:i32,
    b:i32,
    share:f32,
}
fn afar_filter(level:f32, p:vec2f, radius:vec2f)->AfarFilter {
    let a=afar_layer(i32(floor(level)),p,radius);
    let share=level-f32(a);
    if share<=0. { return AfarFilter(a,AFAR_LAYERS,0.); }
    return AfarFilter(a,afar_layer(a+1,p,radius),share);
}
fn afar_at(boxes:AfarFilter, p:vec2f)->Afar {
    let one=afar_read(boxes.a,p);
    if boxes.b>=AFAR_LAYERS { return one; }
    var none:Afar;
    return afar_add(afar_add(none,one,1.-boxes.share),afar_read(boxes.b,p),boxes.share);
}
/// The level whose texels are so wide, or the first one that reaches as far as a place.
fn afar_level(wide:f32, p:vec2f)->f32 {
    let off=abs(p-frame.eye.xz);
    let least=max(off.x,off.y)*(1./AFAR_REACH);
    return clamp(log2(max(max(wide,least),1e-6)*(1./CELL)),0.,f32(AFAR_LAYERS-1));
}
/// The ground with all that shows between the vertices of the mesh.
fn afar_seen(coarse:Ground)->Ground {
    var g=coarse;
    // Close by the world itself knows every cell.
    let wanted=frame.picture.ground_sharp_far_land
        *smoothstep(1.5,3.,g.spacing/g.pixel)*smoothstep(0.3,0.6,g.spacing);
    if wanted<=0. { return g; }
    let p=g.p.xz;
    let long=select(g.dx.xz,g.dy.xz,dot(g.dy.xz,g.dy.xz)>dot(g.dx.xz,g.dx.xz));
    let level=afar_level(g.pixel,p);
    let texel=CELL*exp2(level);
    // Under a flat view a pixel is long.
    let taps=clamp(ceil(length(long)/(1.5*texel)),1.,4.);
    let boxes=afar_filter(level,p,abs(long)*(0.5-0.5/taps));
    if boxes.a>=AFAR_LAYERS { return g; }
    var fine:Afar;
    for(var i=0.;i<taps;i+=1.) {
        fine=afar_add(fine,afar_at(boxes,p+long*((i+0.5)/taps-0.5)),1./taps);
    }
    // The same as wide as a square of the mesh. Where that shows something else, weather or
    // somebody has changed the land since, and the mesh knows better.
    let e=0.5*g.spacing;
    let wide=afar_filter(afar_level(g.spacing,p),p,vec2f(e));
    if wide.a>=AFAR_LAYERS { return g; }
    var mean:Afar;
    mean=afar_add(mean,afar_at(wide,p+vec2f(e,0.3*e)),0.25);
    mean=afar_add(mean,afar_at(wide,p+vec2f(-0.3*e,e)),0.25);
    mean=afar_add(mean,afar_at(wide,p+vec2f(-e,-0.3*e)),0.25);
    mean=afar_add(mean,afar_at(wide,p+vec2f(0.3*e,-e)),0.25);
    let bare=1.-max(g.snow,mean.cover.x);
    let kinds=max(abs(g.mineral.x-mean.soil.x),max(abs(g.mineral.y-mean.soil.y),abs(g.mineral.z-mean.soil.z)));
    let ground=wanted*(1.-smoothstep(0.35,0.7,max(max(abs(g.soil-mean.soil.w),abs(g.paved-mean.cover.z)),kinds)*bare));
    let snow=wanted*(1.-smoothstep(0.35,0.7,abs(g.snow-mean.cover.x)));
    let rise=-g.n.xz/max(g.n.y,0.1);
    let shape=wanted*(1.-smoothstep(0.5,1.,distance(rise,mean.rise)));
    g.mineral=mix(g.mineral,vec4f(fine.soil.xyz,max(0.,1.-dot(fine.soil.xyz,vec3f(1.)))),ground);
    g.soil=mix(g.soil,fine.soil.w,ground);
    g.paved=mix(g.paved,fine.cover.z,ground);
    g.turf=mix(g.turf,fine.turf,ground);
    g.crowns=mix(g.crowns,fine.cover.y*crowns_seen(g.range),ground);
    // The weather has gone on since. As much of the snow is left here, or of the bare ground,
    // as around, so all of it together stays what the mesh has.
    let less=fine.cover.x*g.snow/max(mean.cover.x,1e-3);
    let more=1.-(1.-fine.cover.x)*(1.-g.snow)/max(1.-mean.cover.x,1e-3);
    g.snow=mix(g.snow,saturate(select(more,less,g.snow<mean.cover.x)),snow);
    let to=mix(rise,fine.rise,shape);
    g.n=normalize(vec3f(-to.x,1.,-to.y));
    return g;
}
