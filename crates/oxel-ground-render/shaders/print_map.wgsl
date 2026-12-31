/// How the prints around a point show today.
struct Veil {
    relief: f32, // share of their height that is left
    blur: f32,   // width in metres over which more of their own material smears them
    mark: f32,   // share of their darker face that shows
    snow: f32,   // 1 where they lie in the snow, 0 in the ground below
    span: vec2f, // how far they go below and above the smooth surface, metres
    fine: f32,   // share of the finer of their two maps, which lies around the focus
}
/// Share of the prints with a shape. Further out only their dark band goes on.
fn print_near(p:vec2f)->f32 {
    let reach=frame.imprint.x;
    if reach==0. { return 0.; }
    // At most 30 m, whose fade ends just before the map does.
    let whole=frame.picture.ground_prints_distance;
    return 1.-smoothstep(whole,1.145*whole,distance(p,frame.focus.xz));
}
/// What a coarse look at the prints tells: their darker face beyond those with a
/// shape, and everywhere the deviation of their height in metres. Both on the
/// ground, or on snow.
fn print_afar(p:vec2f, dx:vec2f, dy:vec2f, snow:bool)->vec2f {
    let reach=frame.imprint.y;
    let off=distance(p,frame.focus.xz);
    if off>=0.97*reach { return vec2f(0.); }
    const WIDE=1./144.;
    let t=textureSampleGrad(tracks,pack_sampler,(frame.phase.xy+p)*WIDE,dx*WIDE,dy*WIDE).rg;
    return max(select(t,-t,snow),vec2f(0.))*vec2f(1.-print_near(p),0.008)*(1.-smoothstep(0.75*reach,0.97*reach,off));
}
/// Share of the snow at a point that something pressed, as far as `print_afar` sees.
fn print_floor(p:vec2f, dx:vec2f, dy:vec2f)->f32 {
    let reach=frame.imprint.y;
    let off=distance(p,frame.focus.xz);
    if off>=0.97*reach { return 0.; }
    const WIDE=1./144.;
    let t=textureSampleGrad(tracks,pack_sampler,(frame.phase.xy+p)*WIDE,dx*WIDE,dy*WIDE).r;
    return smoothstep(0.05,0.35,-t)*(1.-smoothstep(0.75*reach,0.97*reach,off));
}
/// Share of direct sun that lugs of some deviation keep from their own grooves,
/// for whoever does not trace them: walls twice as high, 6 cm apart.
fn print_shade(rough:f32, nl:f32)->f32 {
    return min(0.5,rough*(2./0.06)*sqrt(max(0.,1.-nl*nl))/max(nl,0.05));
}
fn print_veil(p:vec2f)->Veil {
    let inside=print_near(p);
    if inside==0. { return Veil(0.,0.,0.,0.,vec2f(0.),0.); }
    let at=(frame.phase.xy+p)*(1./72.);
    let v=textureSampleLevel(veils,pack_sampler,at,0,0.);
    if v.x+v.z==0. { return Veil(0.,0.,0.,0.,vec2f(0.),0.); }
    let span=textureSampleLevel(veils,pack_sampler,at,1,0.).xy;
    // The finer map is half as wide. Half a tile of each is lost, as the focus is off its middle.
    let reach=0.5*frame.imprint.x-0.5625;
    let fine=1.-smoothstep(0.76*reach,0.97*reach,distance(p,frame.focus.xz));
    return Veil(v.x*inside,v.y*0.1275,v.z*inside,v.w,span*(0.51*inside),fine);
}
/// A changed or erased print has no matching surface in the last
/// picture. Leave motion unknown during this upload, including its edges.
fn print_history_known(p:vec2f)->bool {
    if frame.imprint.w==0. || print_near(p)==0. { return true; }
    let at=(frame.phase.xy+p)*(1./72.);
    return textureSampleLevel(veils,pack_sampler,at,1,0.).z<0.001;
}
/// The prints that show on the bare ground, wherever snow leaves some open.
fn print_in_ground(v:Veil)->Veil {
    return Veil(v.relief*(1.-v.snow),v.blur,v.mark*(1.-v.snow),v.snow,v.span*(1.-v.snow),v.fine);
}
/// The prints that show on snow of some depth: its own, and those of the ground
/// below it, which it evens out and whose face it hides.
fn print_in_snow(v:Veil, depth:f32)->Veil {
    let over=frame.imprint.z*depth*(1.-v.snow);
    return Veil(v.relief,sqrt(v.blur*v.blur+over),v.mark*v.snow,v.snow,v.span,v.fine);
}
/// One of the two maps of prints at a place, in shares of its width. Close up, where a
/// texel is wider than a pixel, a quadratic spline blends the texels, with four samples.
/// The straight lines of one sample give every edge stairs and every slope a crease.
fn print_texels(at:vec2f, dx:vec2f, dy:vec2f, layer:i32)->vec2f {
    const WIDE=4096.;
    // Texels along the narrow side of what the pixel sees. A sampler goes up to sixteen
    // times as far along the other one.
    let long=max(max(dot(dx,dx),dot(dy,dy)),1e-20);
    let narrow=WIDE*max(abs(dx.x*dy.y-dx.y*dy.x)/sqrt(long),0.0625*sqrt(long));
    let spline=1.-smoothstep(0.4,0.8,narrow);
    if spline==0. { return textureSampleGrad(imprints,pack_sampler,at,layer,dx,dy).rg; }
    let q=at*WIDE;
    let t=fract(q)-0.5;
    // Two samples along each axis: the texel before with a part of this one, and the rest
    // of it with the one after. From further away they move together into one.
    let far=0.5+0.5*t;
    let near=1.-far;
    let lo=at-(t+(0.5-t)*(0.5-t)/(1.-t))*(spline/WIDE);
    let hi=at-(t-(0.5+t)*(0.5+t)/(1.+t))*(spline/WIDE);
    // Where a pixel sees less than a texel along both sides this is the same, and cheaper.
    if long*(WIDE*WIDE)<1. {
        return near.y*(near.x*textureSampleLevel(imprints,pack_sampler,lo,layer,0.).rg
                      +far.x*textureSampleLevel(imprints,pack_sampler,vec2f(hi.x,lo.y),layer,0.).rg)
              +far.y*(near.x*textureSampleLevel(imprints,pack_sampler,vec2f(lo.x,hi.y),layer,0.).rg
                     +far.x*textureSampleLevel(imprints,pack_sampler,hi,layer,0.).rg);
    }
    return near.y*(near.x*textureSampleGrad(imprints,pack_sampler,lo,layer,dx,dy).rg
                  +far.x*textureSampleGrad(imprints,pack_sampler,vec2f(hi.x,lo.y),layer,dx,dy).rg)
          +far.y*(near.x*textureSampleGrad(imprints,pack_sampler,vec2f(lo.x,hi.y),layer,dx,dy).rg
                 +far.x*textureSampleGrad(imprints,pack_sampler,hi,layer,dx,dy).rg);
}
/// Height in metres and darker face of the prints at a point.
fn print_under(veil:Veil, p:vec2f, dx:vec2f, dy:vec2f)->vec2f {
    if veil.relief+veil.mark==0. { return vec2f(0.); }
    // A wider footprint in the mips is that blur.
    let across=vec2f(dot(dx,dx),dot(dy,dy))+1e-12;
    let grow=sqrt(1.+vec2f(veil.blur*veil.blur)/across);
    let q=frame.phase.xy+p;
    var t=vec2f(0.);
    for(var layer=0;layer<2;layer++) {
        let share=select(1.-veil.fine,veil.fine,layer==0);
        if share==0. { continue; }
        let wide=select(1./72.,1./36.,layer==0);
        t+=share*print_texels(q*wide,dx*(grow.x*wide),dy*(grow.y*wide),layer);
    }
    return t*vec2f(veil.relief,veil.mark);
}
