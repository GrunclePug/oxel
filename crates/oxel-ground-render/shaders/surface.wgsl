// The land and water passes. They decode the simulated surface into `Ground`
// and `Water` and hand those to the active style. Lengths are in metres,
// speeds in metres per second, shares between 0 and 1.

/// Foam at a point of the water, of one who keeps count of where it goes.
struct Lace {
    share: f32,         // of the surface under it
    churned: f32,       // the part of it which was churned up just now, from 0 to 1
    come: vec2f,        // how far it has come since it was born
    around: vec2f,      // the same as a mean over a metre or so
    drawn: f32,         // by how much of its length the water has drawn it out or in since
    apart: mat2x2f,     // way between the places where the foam of this pixel was born and
                        // that of the next one and of the next row
}
/// The jet that forms where water spills over a ledge.
struct FallingSheet {
    flow: vec2f,        // across and down the face of the sheet, m/s
    thickness: f32,     // normal to it, m
    air: f32,           // void fraction from the growing turbulent layer
}
/// What a style knows about one visible point of a water surface.
struct Water {
    p: vec3f,
    n: vec3f,           // unit normal of the water surface
    view: vec3f,
    range: f32,
    pixel: f32,
    bed: vec3f,         // unit normal of the ground below
    depth: f32,
    edge: f32,          // change of depth over one pixel
    flow: vec2f,        // horizontal velocity along x and z
    air: f32,           // volume share of bubbles
    foam: f32,          // share of the surface under foam
    churned: f32,       // the part of that foam which was churned up just now, from 0 to 1
    lies: Lace,         // what of it lies on the water of the world
    stirred: Lace,      // and what of it is in the fine water of a boat or a wheel
    steps: mat2x2f,     // way along x and z to the next pixel and row
    runs: mat2x2f,      // how much faster the water there flows
    milk: f32,          // cross section of the bubbles that `Churn` has below, per area
    silt: vec3f,        // volume shares of suspended sand, silt and clay
    soil: f32,          // share of the bed under loose soil or sand
    paved: f32,         // share of asphalt in the bed
    sky_open: f32,      // direct sun past clouds and haze before solid shadows
    sun: f32,
    fall: mat2x2f,      // metres across and down the face of a falling sheet per pixel
    sheet: FallingSheet,
    cut: bool,          // looking into the end of a column through its side
    geo_var: f32,       // geometric normal variance computed in uniform control flow
    uv: vec2f,          // position in `behind`
    z: f32,             // reversed depth, as stored in `behind_z`
    lift: f32,          // raster coverage lift above the physical water surface
}
// The image behind a transparent surface, and the whole image when finishing.
@group(1) @binding(0) var behind: texture_2d<f32>;
@group(1) @binding(1) var behind_z: texture_depth_2d;
@group(1) @binding(2) var behind_sampler: sampler;
// Clouds of air and silt in the water, and how much they let through of what lies
// below them. Only the pass that draws the water has them.
@group(1) @binding(3) var behind_clouds: texture_2d<f32>;
@group(1) @binding(4) var<storage,read> water_half: array<vec4u>;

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
/// The same for a style that draws ground and snow as one surface.
fn print_at(g:Ground)->vec2f {
    let v=print_veil(g.p.xz);
    let open=print_under(print_in_ground(v),g.p.xz,g.dx.xz,g.dy.xz)+vec2f(0.,print_afar(g.p.xz,g.dx.xz,g.dy.xz,false).x);
    if g.snow==0. { return open; }
    return mix(open,print_under(print_in_snow(v,g.snow_depth),g.p.xz,g.dx.xz,g.dy.xz)+
        vec2f(0.,print_afar(g.p.xz,g.dx.xz,g.dy.xz,true).x),g.snow);
}

/// How much of a block shows at a cell: it fades towards its rim.
fn churn_share(q:vec2f, i:i32)->f32 {
    let block=frame.churns[2*i];
    let side=frame.churns[2*i+1].x;
    return smoothstep(0.,abs(block.w),min(min(q.x,q.y),side-1.-max(q.x,q.y))/block.z);
}
/// Fine water at a point, as `wake_at`.
fn churn_at(p:vec2f)->vec4f {
    var sum=vec4f(0.);
    var rest=1.;
    for(var i=0;i<2;i++) {
        let block=frame.churns[2*i];
        if block.z==0. { break; }
        if block.w>0. { rest=1.; }
        let q=(p-block.xy)*block.z;
        let share=rest*churn_share(q,i);
        if share>0. {
            let here=churn_top(q,i);
            let e=1.;
            let x=churn_top(q+vec2f(e,0.),i).x-churn_top(q-vec2f(e,0.),i).x;
            let z=churn_top(q+vec2f(0.,e),i).x-churn_top(q-vec2f(0.,e),i).x;
            sum+=share*vec4f(here.x,vec2f(x,z)*(0.5*block.z/e),here.y);
        }
        rest-=share;
    }
    return sum;
}
/// Share of a point under the foam of fine water, that times how far it has come along x
/// and z, and how milky bubbles make the water under it.
fn churn_come(p:vec2f)->vec4f {
    var sum=vec4f(0.);
    var rest=1.;
    for(var i=0;i<2;i++) {
        let block=frame.churns[2*i];
        if block.z==0. { break; }
        if block.w>0. { rest=1.; }
        let q=(p-block.xy)*block.z;
        let share=rest*churn_share(q,i);
        if share>0. {
            sum+=share*vec4f(churn_top(q,i).yzw,churn_top(q,i+2).w);
        }
        rest-=share;
    }
    return sum;
}
fn churn_top(q:vec2f, block:i32)->vec4f {
    return textureSampleLevel(churn_tops,optical_sampler,(q+0.5)*(1./512.),block,0.);
}
/// One square of waves at a place in its cells: a cubic spline, whose corners do not
/// show, with four samples.
fn wake_cells(q:vec2f, layer:i32)->vec4f {
    let i=floor(q);
    let t=q-i;
    let u=1.-t;
    let a=u*u*u*(1./6.);
    let b=2./3.-0.5*t*t*(2.-t);
    let c=2./3.-0.5*u*u*(2.-u);
    let d=t*t*t*(1./6.);
    let near=a+b;
    let far=c+d;
    let lo=(i-0.5+b/near)*(1./128.);
    let hi=(i+1.5+d/far)*(1./128.);
    return near.y*(near.x*textureSampleLevel(wakes,optical_sampler,lo,layer,0.)
                  +far.x*textureSampleLevel(wakes,optical_sampler,vec2f(hi.x,lo.y),layer,0.))
          +far.y*(near.x*textureSampleLevel(wakes,optical_sampler,vec2f(lo.x,hi.y),layer,0.)
                  +far.x*textureSampleLevel(wakes,optical_sampler,hi,layer,0.));
}
/// Waves that run on over the water: height, and slope along x and z.
fn swell_at(p:vec2f, smoothly:bool)->vec4f {
    var sum=vec4f(0.);
    let off=abs(p-frame.swells[2].xy);
    for(var i=0;i<2;i++) {
        let map=frame.swells[i];
        if map.z==0. { break; }
        // The wide cells reach four times as far.
        let share=1.-smoothstep(0.75,1.,max(off.x,off.y)*map.z/(frame.swells[2].z*frame.swells[0].z));
        if share>0. { sum+=share*swell_cells(map.xy+p*map.z,i,map.w,map.z,smoothly); }
    }
    return sum;
}
fn swell_cells(q:vec2f, layer:i32, on:f32, per:f32, smoothly:bool)->vec4f {
    let wide=1./vec2f(textureDimensions(swell_maps));
    if !smoothly {
        let two=textureSampleLevel(swell_maps,pack_sampler,q*wide,layer,0.).xy;
        return vec4f(mix(two.x,two.y,on),0.,0.,0.);
    }
    let i=floor(q-0.5);
    let t=q-0.5-i;
    let u=1.-t;
    // Weights of four cells along each axis, and how they change: the cubic of Keys
    // (1981), as `oxel_ground::swell` has it. A spline would flatten the shorter waves.
    let wx=vec4f(-0.5*t.x*u.x*u.x,1.+t.x*t.x*(1.5*t.x-2.5),1.+u.x*u.x*(1.5*u.x-2.5),-0.5*u.x*t.x*t.x);
    let wz=vec4f(-0.5*t.y*u.y*u.y,1.+t.y*t.y*(1.5*t.y-2.5),1.+u.y*u.y*(1.5*u.y-2.5),-0.5*u.y*t.y*t.y);
    let dx=vec4f(-0.5*u.x*(1.-3.*t.x),t.x*(4.5*t.x-5.),-u.x*(4.5*u.x-5.),0.5*t.x*(1.-3.*u.x));
    let dz=vec4f(-0.5*u.y*(1.-3.*t.y),t.y*(4.5*t.y-5.),-u.y*(4.5*u.y-5.),0.5*t.y*(1.-3.*u.y));
    // The map is a torus.
    let n=i32(textureDimensions(swell_maps).x);
    let first=((vec2i(i)-1)%n+n)%n;
    var out=vec3f(0.);
    for(var z=0;z<4;z++) {
        var row=vec4f(0.);
        for(var x=0;x<4;x++) {
            let two=textureLoad(swell_maps,(first+vec2i(x,z))%n,layer,0).xy;
            row[x]=mix(two.x,two.y,on);
        }
        out+=vec3f(dot(row,wx)*wz[z],dot(row,dx)*wz[z],dot(row,wx)*dz[z]);
    }
    return vec4f(out.x,out.yz*per,0.);
}
/// Waves that boats add to the water at a point, and those that run on alone: height,
/// slope along x and z, and the share under foam.
fn wake_at(p:vec2f, smoothly:bool)->vec4f {
    var sum=churn_at(p)+swell_at(p,smoothly);
    for(var i=0;i<4;i++) {
        let w=frame.wakes[i];
        if w.z==0. { break; }
        let q=(p-w.xy)*w.z;
        // Where a square ends, its waves go on in the world.
        if all(q>vec2f(0.)) && all(q<vec2f(127.)) { sum+=wake_cells(q,i); }
    }
    return sum;
}
/// Depth-limited breaking: a wave from trough to crest is at most
/// 0.78 times the water depth. The flow solver carries the swash.
fn wake_lift(height:f32, depth:f32)->f32 {
    let crest=0.39*max(depth,0.);
    return clamp(height,-crest,crest);
}

struct Land {
    @builtin(position) clip:vec4f,
    @location(0) p:vec4f,          // position, loose soil depth
    @location(1) normal:vec4f,     // normal, asphalt share
    @location(2) mineral:vec4f,    // visible areas
    @location(3) label:vec4f,      // soil label, moisture
    @location(4) rest:vec4f,       // soil label normal, water margin
    @location(5) snow:vec4f,       // label x and z, density, height
    @location(6) state:vec4f,      // hardness, joints, compaction, rut
    @location(7) snow_cover:f32,
    @location(8) turf:vec4f,       // as in `Ground`
    @location(9) trees_grid:vec3f, // crowns, position within the piece in sample spacings
    @location(10) previous:vec4f,
    @location(11) column:vec4f,    // packed mineral depths, even under snow
}
@vertex fn land_vs(c:PostCorner) -> Land { return land_corner(c); }
fn land_corner(c:PostCorner)->Land {
    var s=land_of(sward(weathered(post_of(c))));
    // The fine mesh inserts a midpoint between columns. Its averaged
    // depths are not the start of another exposed face.
    let grid=(s.p.xz-c.place.xy)/max(CELL,c.place.z);
    s.trees_grid=vec3f(s.trees_grid.x,grid);
    return s;
}
// The same pieces as the eye pass, binned over the nearby print tiles. A
// ray uses the real triangle floor even when it leaves the starting piece.
@group(3) @binding(1) var<storage,read> print_beds:array<vec4u>;

fn print_bed_post(c:PostCorner, at:vec2u)->vec3f {
    return post_of(PostCorner(at.x+17u*at.y,c.place,c.away,c.ids)).point.xyz;
}

/// Height and coverage of a triangle with possibly collapsed stitch vertices.
fn print_bed_face(p:vec2f,a:vec3f,b:vec3f,c:vec3f)->vec2f {
    let x=b.xz-a.xz;
    let z=c.xz-a.xz;
    let off=p-a.xz;
    let area=x.x*z.y-x.y*z.x;
    if abs(area)<1e-9 { return vec2f(0.); }
    let u=(off.x*z.y-off.y*z.x)/area;
    let v=(x.x*off.y-x.y*off.x)/area;
    if min(min(u,v),1.-u-v)<-1e-5 { return vec2f(0.); }
    return vec2f(a.y+u*(b.y-a.y)+v*(c.y-a.y),1.);
}

struct PrintBedQuad {
    origin:vec2f,
    pitch:f32,
    heights:vec4f,
}

fn print_bed_in_quad(quad:PrintBedQuad, f:vec2f)->f32 {
    let y=quad.heights;
    let side=select(y.y,y.z,f.y>=f.x);
    return y.x+max(f.x,f.y)*(side-y.x)+min(f.x,f.y)*(y.w-side);
}

fn print_bed_seam(c:PostCorner, at:vec2u, p:vec2f)->vec2f {
    let x=print_bed_post(c,at);
    let y=print_bed_post(c,at+vec2u(1u,1u));
    let a=print_bed_face(p,x,print_bed_post(c,at+vec2u(0u,1u)),y);
    if a.y>0. { return a; }
    return print_bed_face(p,x,y,print_bed_post(c,at+vec2u(1u,0u)));
}

fn print_bed_cached(p:vec2f, last:ptr<function,PrintBedQuad>)->vec2f {
    let f=(p-(*last).origin)/max(1e-6,(*last).pitch);
    if (*last).pitch>0. && all(f>=vec2f(0.)) && all(f<vec2f(1.)) {
        return vec2f(print_bed_in_quad(*last,f),1.);
    }
    let map=print_beds[0];
    if map.z==0u { return vec2f(0.); }
    let bin=vec2i(floor((p-bitcast<vec2f>(map.xy))*(1./1.125)));
    if any(bin<vec2i(0)) || any(bin>=vec2i(32)) { return vec2f(0.); }
    let row=print_beds[1u+u32(bin.x+32*bin.y)].xy;
    for(var i=0u;i<row.y;i++) {
        let n=row.x+3u*i;
        let place=bitcast<vec4f>(print_beds[n]);
        let ids=print_beds[n+2u];
        let rim=vec4i((vec4u(ids.w)>>vec4u(0u,5u,10u,15u))&vec4u(31u));
        let grid=(p-place.xy)/place.z;
        let at=vec2i(floor(grid));
        if any(at<rim.xz) || any(at>=rim.yw) { continue; }
        let quarters=(ids.w>>20u)&15u;
        let q=u32((at.x>>3)+2*(at.y>>3));
        let c=PostCorner(0u,place,bitcast<vec4f>(print_beds[n+1u]),ids);
        let sides=ids.z&15u;
        let seams=((sides&1u)!=0u && at.x<=1) || ((sides&2u)!=0u && at.x>=14)
            || ((sides&4u)!=0u && at.y<=1) || ((sides&8u)!=0u && at.y>=14);
        if !seams {
            if (quarters&(1u<<q))!=0u {
                let a=vec2u(at);
                let h=vec4f(print_bed_post(c,a).y,
                    print_bed_post(c,a+vec2u(1u,0u)).y,
                    print_bed_post(c,a+vec2u(0u,1u)).y,
                    print_bed_post(c,a+vec2u(1u,1u)).y);
                *last=PrintBedQuad(place.xy+vec2f(at)*place.z,place.z,h);
                return vec2f(print_bed_in_quad(*last,grid-vec2f(at)),1.);
            }
            continue;
        }
        // At a stitch a collapsed vertex moves one square along the side.
        // Read the triangle's actual XY footprint in the nearby squares.
        for(var z=max(rim.z,at.y-1);z<min(rim.w,at.y+2);z++) {
            for(var x=max(rim.x,at.x-1);x<min(rim.y,at.x+2);x++) {
                let k=u32((x>>3)+2*(z>>3));
                if (quarters&(1u<<k))==0u { continue; }
                let h=print_bed_seam(c,vec2u(u32(x),u32(z)),p);
                if h.y>0. { return h; }
            }
        }
    }
    return vec2f(0.);
}
/// As the individual tufts thin out, draw the surface of the sward.
/// The water pass, roots and soil labels still use the earth below it.
fn sward(v:Post)->Post {
    var a=v;
    let far=smoothstep(24.,74.,length(a.point.xyz-frame.eye.xyz));
    let blades=saturate(a.turf.x+a.turf.y);
    let cover=far*saturate(blades*frame.picture.undergrowth_how_much_of_it);
    if cover>0. {
        let free=(1.-saturate(a.solid.w+a.coverage.y))*(1.-smoothstep(0.01,0.09,a.point.w))
            *(1.-smoothstep(0.02,0.08,abs(a.flow.w)))*(1.-smoothstep(0.05,0.3,length(a.travel.xyz)));
        // Patches a few metres across. Vary the orientation between
        // patches but keep whole periods across the origin shift.
        let p=coarse(a.point.xyz).xz*(6.2831853/72.);
        let bend=sin(dot(p,vec2f(-2.,3.)));
        let tall=0.295+0.074*sin(dot(p,vec2f(3.,5.))+1.7*bend)
                      +0.069*sin(dot(p,vec2f(13.,-7.))-3.8*bend);
        a.point.y+=free*cover*tall;
    }
    return a;
}
fn land_of(a:Post) -> Land {
    let p=a.point.xyz;
    let density=select(150.,1000.*a.snow.z/max(a.snow.x,1e-8),a.snow.x>1e-8);
    let loose=max(a.soil,vec4f(0.));
    let total=dot(loose,vec4f(1.));
    return Land(
        frame.view_proj*vec4f(p,1.),
        vec4f(p,total),
        a.solid,
        a.mineral,
        vec4f(vec3f(p.x,a.water.w+a.travel.w,p.z)-a.travel.xyz,a.snow.w),
        // Zero is the mesh sentinel for dry land beyond the bank. Interpolating
        // back to zero from a negative margin draws a second, triangular shore.
        vec4f(a.label,select(a.point.w,-0.1,a.point.w==0.)),
        vec4f(p.xz-a.substrate_snow.zw,density,a.snow.x),
        vec4f(a.substrate_snow.xy,a.flow.zw),
        a.coverage.y,
        a.turf*(1.-smoothstep(0.05,0.3,length(a.travel.xyz))),
        vec3f(a.crowns,0.,0.),vec4f(0.),loose*(a.travel.w/max(total,1e-8)));
}
// How closely a transported chart still follows the surface it is drawn on.
// A mirrored, collapsed or stretched chart has no usable texture left.
fn chart_fit(a:vec3f, b:vec3f, dx:vec3f, dy:vec3f, axis:vec3f, facing:f32)->f32 {
    let area=cross(dx,dy);
    let inv=1./max(1e-26,dot(area,area));
    let dual_x=cross(dy,area)*inv;
    let dual_y=cross(area,dx)*inv;
    let c=cross(a,b);
    let signed_area=dot(c,axis)*facing*sqrt(inv);
    let trace=dot(a,a)*dot(dual_x,dual_x)+dot(b,b)*dot(dual_y,dual_y)+2.*dot(a,b)*dot(dual_x,dual_y);
    let det=dot(c,c)*inv;
    let large=max(1e-6,0.5*trace+sqrt(max(0.,0.25*trace*trace-det)));
    return smoothstep(0.1,0.5,signed_area)*smoothstep(0.08,0.4,det/large)*(1.-smoothstep(2.5,8.,large));
}
/// What the style makes of the ground, told from all else by its kind.
fn ground_material(g:Ground)->Material {
    var m=style_ground(g);
    m.kind=SURFACE_GROUND;
    return m;
}
/// Shares of the distance to which somebody draws trees, between which their crowns turn into
/// a colour of the ground.
const TREES_END=vec2f(0.82,1.);
fn crowns_seen(range:f32)->f32 { return smoothstep(TREES_END.x,TREES_END.y,range/frame.picture.woods_trees_in_sight); }
/// All of the ground at a point but what depends on its neighbours in the
/// picture: `dx`, `dy`, `pixel`, `label_fit` and `snow_fit`.
fn ground_of(s:Land)->Ground {
    var g:Ground;
    g.p=s.p.xyz;
    g.n=normalize(s.normal.xyz);
    let away=frame.eye.xyz-g.p;
    g.range=length(away);
    g.view=away/max(g.range,1e-6);
    g.spacing=spacing_at(g.p);
    g.label=s.label.xyz;
    g.snow_label=vec3f(s.snow.x,g.p.y,s.snow.y);
    g.snow=clamp(s.snow_cover,0.,1.);
    // Areas already exclude snow. Recover the shares of the open ground.
    let areas=max(s.mineral,vec4f(0.));
    let total=dot(areas,vec4f(1.));
    g.mineral=select(vec4f(0.,1.,0.,0.),areas/max(total,1e-12),total>1e-12);
    g.soil=clamp(total/max(1.-g.snow,1e-4),0.,1.);
    g.loose=max(0.,s.p.w);
    g.paved=clamp(s.normal.w,0.,1.);
    g.hardness=clamp(s.state.x,0.,1.);
    g.joints=clamp(s.state.y,0.,1.);
    g.snow_depth=max(0.,s.snow.w);
    g.snow_density=clamp(s.snow.z,60.,917.);
    g.water=s.rest.w;
    // Water wets its edge at once. Between vertices that are metres apart it gets deep so
    // slowly that this would be a wide band.
    g.wet=clamp(mix(s.label.w,1.,smoothstep(0.,max(0.006,0.02*g.spacing),s.rest.w)),0.,1.);
    g.packed=clamp(s.state.z,0.,1.);
    g.rut=s.state.w;
    g.turf=saturate(s.turf);
    g.crowns=saturate(s.trees_grid.x)*crowns_seen(g.range);
    return g;
}
/// Share of the soil's own texture that is left at a point.
fn label_left(rest:vec3f)->f32 { return smoothstep(0.,0.0625,dot(rest,rest)); }
/// Share of a point that shows the face of its triangle, and that face. The normals of the
/// vertices are those of round ground: beside a wall they lean half over, on the wall and on
/// the level ground at its edge alike, where hard ground has a corner. So has soil where the
/// vertices are too far apart to know of a wall.
fn face_of(n:vec3f, turn_x:vec3f, turn_y:vec3f, g:Ground)->vec4f {
    let up=cross(g.dy,g.dx);
    let area=max(dot(up,up),1e-30);
    let face=up*(select(-1.,1.,up.y>=0.)*inverseSqrt(area));
    // How far the normal turns over a cell, or farther out from one vertex to the next. It
    // is the same all over a triangle, so none is half sharp.
    let turns=(dot(turn_x,turn_x)*dot(g.dy,g.dy)+dot(turn_y,turn_y)*dot(g.dx,g.dx)
        -2.*dot(turn_x,turn_y)*dot(g.dx,g.dy))/area;
    let turn=sqrt(max(turns,0.))*g.spacing;
    let off=acos(clamp(dot(n,face),-1.,1.));
    let edge=frame.picture.ground_steep_edges;
    let hard=(1.-g.soil)*(1.-g.snow);
    let sharp=hard*max(smoothstep(edge,1.5*edge,turn),smoothstep(0.5*edge,0.75*edge,off));
    let wrong=smoothstep(1.6*edge,2.4*edge,off);
    // Far away a triangle is a whole hillside.
    let near=1.-smoothstep(1.,2.,g.spacing);
    return vec4f(face,near*max(sharp,wrong));
}
/// A cut shows the side of the upper column. Follow this triangle back to
/// its highest corner, then read down through the snow, packed soil and
/// bedrock there. Surface fractions alone know nothing of buried ground.
fn exposed(s:Land, face:vec3f, ground:Ground)->Ground {
    var g=ground;
    let grid=s.trees_grid.yz;
    let u=dpdx(grid);
    let v=dpdy(grid);
    let a=dpdx(s.column);
    let b=dpdy(s.column);
    let depths=vec2f(dpdx(s.snow.w),dpdy(s.snow.w));
    let det=u.x*v.y-u.y*v.x;
    // As vertices grow farther apart, keep the side projection on cliffs.
    // Gentler faces then represent a hillside with its own surface cover.
    let wall=1.-smoothstep(0.43,0.65,face.y);
    let cut=mix(wall,1.-smoothstep(0.22,0.43,face.y),smoothstep(1.,2.,g.spacing));
    if cut<=0. || abs(det)<1e-15 { return g; }
    // In each square the shared diagonal goes from (0,0) to (1,1).
    let t=fract(grid);
    let third=select(vec2f(0.,1.),vec2f(1.,0.),t.x>t.y);
    let uphill=-face.xz;
    var top=select(vec2f(0.),vec2f(1.),uphill.x+uphill.y>0.);
    if dot(uphill,third)>dot(uphill,top) { top=third; }
    let d=top-t;
    let pixels=vec2f(d.x*v.y-d.y*v.x,u.x*d.y-u.y*d.x)/det;
    let rise=max(0.,dot(pixels,vec2f(g.dx.y,g.dy.y)));
    let snow=max(0.,s.snow.w+dot(pixels,depths));
    let column=max(vec4f(0.),s.column+a*pixels.x+b*pixels.y);
    let soil=dot(column,vec4f(1.));
    let width=max(0.001,g.pixel);
    let below=rise-snow;
    g.n=normalize(mix(g.n,face,cut));
    g.snow=mix(g.snow,smoothstep(0.,width,-below),cut);
    g.snow_depth=mix(g.snow_depth,max(0.,-below),cut);
    g.soil=mix(g.soil,smoothstep(0.,width,soil-max(0.,below)),cut);
    if soil>1e-7 { g.mineral=mix(g.mineral,column/soil,cut); }
    g.loose=mix(g.loose,soil,cut);
    // Plants, tyres, road surfacing and transported surface labels end at the lip.
    g.paved*=1.-cut;
    g.turf*=1.-cut;
    g.ahead*=1.-cut;
    g.crowns*=1.-cut;
    g.rut*=1.-cut;
    g.label_fit*=1.-cut;
    g.snow_fit*=1.-cut;
    return g;
}
fn ground_at(s:Land)->Ground {
    var g=ground_of(s);
    g.print_bed=true;
    g.dx=dpdx(g.p);
    g.dy=dpdy(g.p);
    let face=face_of(g.n,dpdx(s.normal.xyz),dpdy(s.normal.xyz),g);
    g.n=normalize(mix(g.n,face.xyz,face.w));
    g.pixel=max(1e-5,sqrt(length(cross(g.dx,g.dy))));
    let here=dot(g.dx,g.view);
    let there=dot(g.dy,g.view);
    g.ahead=(dpdx(g.turf)*here+dpdy(g.turf)*there)/max(here*here+there*there,1e-5);
    let facing=sign(cross(g.dx,g.dy).y);
    let rest2=dot(s.rest.xyz,s.rest.xyz);
    g.label_fit=chart_fit(dpdx(g.label),dpdy(g.label),g.dx,g.dy,
        s.rest.xyz*inverseSqrt(max(1e-12,rest2)),facing)*label_left(s.rest.xyz);
    // An excavated bank can keep a full-size horizontal soil label.
    // Each normal component gives the area projected on that plane.
    // Fade the label where a side scan would see it edge on.
    let chart_n=cross(dpdx(g.label),dpdy(g.label));
    let area=max(dot(chart_n,chart_n),1e-24);
    let missing=abs(g.n)-abs(chart_n)*inverseSqrt(area);
    g.label_fit*=1.-smoothstep(0.35,0.59,max(missing.x,max(missing.y,missing.z)));
    let flat_x=vec3f(g.dx.x,0.,g.dx.z);
    let flat_y=vec3f(g.dy.x,0.,g.dy.z);
    let sx=dpdx(s.snow.xy);
    let sy=dpdy(s.snow.xy);
    g=afar_seen(g);
    g.snow_fit=0.;
    if g.snow>0.001 || face.y<0.65 {
        g.snow_fit=chart_fit(vec3f(sx.x,0.,sx.y),vec3f(sy.x,0.,sy.y),flat_x,flat_y,vec3f(0.,1.,0.),facing);
    }
    return rained_on(exposed(s,face.xyz,g));
}
/// The same with the drops of rain that have just fallen there.
fn rained_on(dry:Ground)->Ground {
    var g=dry;
    let share=frame.weather[2].w;
    if share<=0. { g.rained=0.; return g; }
    if share<0.002 { g.rained=share; } else { g.rained=drops_spot(g.p,g.pixel); }
    if g.rained>0. {
        g.fills=max(g.wet,mix(1.,rain_fills(g.mineral,g.packed),g.soil));
        // Water on the grains alone makes sand half as bright (Angstrom 1925).
        g.wet=mix(g.wet,max(g.fills,0.8),g.rained);
    }
    return g;
}
fn inspect_ground(g:Ground)->vec3f {
    let bare=(1.-g.soil)*mix(vec3f(0.22),vec3f(0.035),g.paved);
    let soil=g.mineral.x*vec3f(0.36,0.31,0.24)+g.mineral.y*vec3f(0.92,0.69,0.32)+
             g.mineral.z*vec3f(0.28,0.12,0.055)+g.mineral.w*vec3f(0.18,0.08,0.05);
    let lit=0.46+0.54*max(0.,dot(g.n,frame.sun.xyz));
    if frame.settings.x==1. { return mix(bare+g.soil*soil,vec3f(0.94),g.snow)*lit; }
    return (vec3f(0.027,0.051,0.065)+clamp(g.wet+2.*max(0.,g.water),0.,1.)*vec3f(0.018,0.3,0.61)+
        clamp(g.packed+abs(g.rut)*6.,0.,1.)*vec3f(0.95,0.31,0.03)+g.snow*vec3f(0.5,0.72,0.8))*lit;
}
/// Ground and water carry the edit brush above 1 in alpha, so that nothing
/// standing on them is painted. `developed` draws it over any style. Water that flies
/// before things takes its share from alpha, see `behind_shows`.
fn brush_at(p:vec3f)->f32 {
    let r=distance(p.xz,frame.brush.xz);
    let w=max(0.006,fwidth(r));
    let edge=1.-smoothstep(0.5*w,1.8*w,abs(r-frame.brush.w));
    return 1.+select(0.,max(edge,0.072*step(r,frame.brush.w)),frame.brush.w>0.);
}
/// Signed distance in metres along the view ray from the mesh to what the
/// style found. Positive in a hollow or print and negative at the top of a grain.
var<private> ground_beyond:f32;
fn land_colour(s:Land)->vec4f {
    let g=ground_at(s);
    let brush=brush_at(g.p);
    if inspect_material() { return vec4f(inspect_ground(g),brush); }
    return shade_solid(ground_material(g),g.p,brush);
}
@fragment fn land_fs(s:Land) -> @location(0) vec4f { return land_colour(s); }
@group(1) @binding(0) var<storage,read> last_surface:array<vec4f>;
fn old_post(c:PostCorner)->vec4f {
    return last_surface[289u*c.ids.x+c.at];
}
fn with_history(c:PostCorner)->Land {
    var s=land_corner(c);
    s.previous=vec4f(old_post(c).xyz+frame.previous_origin.xyz,f32(c.ids.w>>31u));
    return s;
}
@vertex fn land_history_vs(c:PostCorner)->Land { return with_history(c); }
@fragment fn land_gbuf_fs(s:Land) -> GbufferOut {
    let g=ground_at(s);
    let brush=brush_at(g.p);
    return ground_gbuffer_out(ground_material(g),g.p,s.previous.xyz,s.clip.xy,s.previous.w>0.5,brush);
}
struct Printed {
    @location(0) colour:vec4f,
    @builtin(frag_depth) depth:f32,
}
struct PrintedGbuf {
    @location(0) colour:vec4f,
    @location(1) motion:vec2f,
    @location(2) normal:vec4f,
    @location(3) albedo:vec4f,
    @location(4) mirror:vec4f,
    @builtin(frag_depth) depth:f32,
}
/// Reserve space in front of the bed for stones and raised print rims. Changing only
/// clip Z keeps the same projected triangles, interpolated points and material derivatives.
/// The projection of a height along a grazing ray can be up to 6.3 times
/// as long. Allow for the 64 mm print range and the crests of the scans.
fn relief_front(s:Land)->Land {
    var v=s;
    let w=s.clip.w;
    if w<=0. { return v; }
    let span=0.16*frame.picture.ground_height_of_lumps+0.41;
    let z=s.clip.z;
    v.clip.z=max(z,min(w,z*w/max(max(z,1e-4),w-span)));
    return v;
}
@vertex fn land_printed_vs(c:PostCorner)->Land { return relief_front(land_corner(c)); }
@vertex fn land_printed_history_vs(c:PostCorner)->Land { return relief_front(with_history(c)); }

/// The displaced point relative to the mesh and its reverse depth. The early
/// depth test may only reject what is behind something even at the front.
fn relief_hit(s:Land)->vec4f {
    let ray=s.p.xyz-frame.eye.xyz;
    let dist=sqrt(max(1e-12,dot(ray,ray)));
    let finite=select(0.,ground_beyond,ground_beyond==ground_beyond && abs(ground_beyond)<1e4);
    var shift=clamp(finite,-0.5*dist,10.);
    let clip=frame.view_proj*vec4f(s.p.xyz+ray*(shift/dist),1.);
    var depth=select(0.,saturate(clip.z/max(clip.w,1e-6)),clip.w>1e-6);
    if depth>s.clip.z {
        // Solve reverse-Z `base_depth / (1 + shift / dist) = s.clip.z` so G-buffer
        // motion stays on the clamped depth surface when a near vertex capped clip.z.
        let base_clip=frame.view_proj*vec4f(s.p.xyz,1.);
        let base_depth=select(0.,saturate(base_clip.z/max(base_clip.w,1e-6)),base_clip.w>1e-6);
        if shift<0. {
            shift=clamp(dist*(base_depth/max(s.clip.z,1e-6)-1.),shift,0.);
        }
        depth=s.clip.z;
    }
    return vec4f(ray*(shift/dist),depth);
}
@fragment fn land_printed_fs(s:Land) -> Printed {
    let colour=land_colour(s);
    return Printed(colour,relief_hit(s).w);
}
@fragment fn land_printed_gbuf_fs(s:Land) -> PrintedGbuf {
    let g=ground_at(s);
    let brush=brush_at(g.p);
    let m=ground_material(g);
    let hit=relief_hit(s);
    let out=ground_gbuffer_out(m,g.p,s.previous.xyz+hit.xyz,s.clip.xy,s.previous.w>0.5,brush);
    return PrintedGbuf(out.colour,out.motion,out.normal,out.albedo,out.mirror,hit.w);
}
@vertex fn ground_shadow(c:PostCorner) -> @builtin(position) vec4f {
    return shadow_clip(sward(weathered(post_of(c))).point.xyz);
}

struct Wet {
    @builtin(position) clip:vec4f,
    @location(0) p:vec4f,        // position, depth
    @location(1) bed:vec4f,      // ground normal, liquid volume per area
    @location(2) normal:vec3f,
    @location(3) sediment:vec4f, // concentration times liquid
    @location(4) flow:vec2f,
    // The ground straight below, as in `Land`.
    @location(5) mineral:vec4f,
    @location(6) label:vec4f,
    @location(7) snow:vec4f,
    @location(8) state:vec4f,
    @location(9) cover:vec4f,    // loose soil, asphalt, snow, share of the label left
    @location(10) rim:vec2f,     // height of the floor on the wet side times its weight, weight
    @location(11) level:f32,     // before displacing the vertex with wind and wakes
    @location(12) jet:vec3f,     // direction over a lip and seconds since leaving it
    @location(13) lift:f32,      // raster coverage lift above the physical surface
}
/// At the open side of a tank the next dry post may be metres below
/// the floor. The triangle carries a cut through the water, down to the
/// floor on the wet side only. On a beach the water meets the sand first.
fn wet_rim(post:Post, depth:f32, origin:f32)->vec2f {
    // Refinement rounds a ledge down while preserving the free
    // surface. The liquid column still ends at the original floor.
    let extra=max(post.point.w-post.last.x,0.);
    let bottom=post.point.y-origin+select(0.,extra,post.last.x>0.);
    return select(vec2f(0.),vec2f(bottom,1.),depth>0.);
}
fn wet_ends(y:f32, depth:f32, rim:vec2f)->bool {
    return depth<=1e-5 || y*rim.y<rim.x;
}
fn wet_face(dx:vec3f,dy:vec3f)->vec3f {
    let area=cross(dy,dx);
    let face=area*inverseSqrt(max(1e-30,dot(area,area)));
    return select(-face,face,face.y>=0.);
}
/// Smooth the surface across waves, but bend the normal over the lip of
/// a near-vertical sheet. All three tops may have upward vertex normals.
fn wet_normal(top:vec3f, dx:vec3f, dy:vec3f)->vec4f {
    let n=wet_face(dx,dy);
    // A vertex on the lip or at the foot also touches the almost
    // vertical face. Its slope cannot apply to the horizontal pool.
    // Keep both faces of a crease separate once the normal
    // differs by ten degrees. Fully smooth small ripples.
    let agree=smoothstep(0.98481,0.99863,dot(n,normalize(top)));
    let weight=agree*smoothstep(0.3,0.72,n.y);
    return vec4f(normalize(mix(n,top,weight)),weight);
}
/// At a grazing angle the exposed part of a shallow pool can fit
/// between two sample rows. Give it room for the waterline filter
/// (3/4 pixel) and the outer opaque depth sample (3/8 pixel).
fn wet_offset(a:Post,p:vec3f,step:f32)->f32 {
    let depth=p.y-a.point.y;
    let eye=frame.eye.xyz-p;
    let above=dot(eye,a.water.xyz);
    let z=(frame.view_proj*vec4f(p,1.)).w;
    if min(depth,min(above,z))<=0. {return 0.;}
    let pixel=z*frame.falls[6].w; // world height of a pixel at this post
    // Only when a pixel spans several metres of the surface. Fade in
    // as the projected spacing falls from half a pixel to a quarter.
    let width=max(12.*CELL,step)*above;
    let unresolved=smoothstep(2.*width,4.*width,pixel*z);
    // Leave films between grains alone. Taper off at a bank and when
    // the column is tall enough to resolve. Stay within a cell of the
    // surface, and below the eye even at the horizon.
    let film=smoothstep(CRUMBS_M,3.*CRUMBS_M,depth);
    let upper=min(min(CELL,above),1.125*pixel);
    let lift=clamp(min(3.75*pixel-depth,4.*depth),0.,upper);
    return unresolved*film*lift;
}
/// Position after wakes, swell and wind, and the raster offset in w.
/// The surface history and spill launches use the physical elevation.
fn wet_position(a:Post)->vec4f {
    if a.point.w<=0. {return vec4f(a.point.xyz+vec3f(0.,a.point.w,0.),0.);}
    let step=max(CELL,0.012*distance(a.point.xz,frame.focus.xz));
    let wave=wake_at(a.point.xz,false).x+wind_wave_height(a.point.xz,a.point.w,step);
    let depth=a.point.w+wake_lift(wave,a.point.w);
    let p=a.point.xyz+vec3f(0.,depth,0.);
    return vec4f(p,wet_offset(a,p,step));
}
struct DrawnPiece { place:vec4f, away:vec4f, ids:vec4u }
@group(1) @binding(0) var<storage,read> drawn_pieces:array<DrawnPiece>;
@group(1) @binding(1) var<storage,read_write> drawn_surface:array<vec4f>;
@compute @workgroup_size(17) fn save_surface(@builtin(global_invocation_id) id:vec3u) {
    let c=drawn_pieces[id.y];
    let a=weathered(post_of(PostCorner(id.x,c.place,c.away,c.ids)));
    var height=a.point.y;
    if a.point.w!=0. {height=wet_position(a).y;}
    drawn_surface[289u*c.ids.x+id.x]=vec4f(sward(a).point.xyz,height);
}
/// Streamers use the same posts as the water above them. Each spans
/// two neighbours along the lip. The two broad faces leave it one
/// depth apart vertically. As they accelerate, their separation normal
/// to the sheet falls as u / speed, preserving the discharge.
struct JetPoint {
    source:u32,
    p:vec3f,
    normal:vec3f,
    axis_time:vec3f,
    offset:vec3f,
}
fn spilling(c:PostCorner)->bool { return (c.ids.z&0x80000000u)!=0u; }
fn jet_point(c:PostCorner)->JetPoint {
    let k=c.at%6u;
    let end=k==1u || k==2u || k==4u;
    let right=k==2u || k>=4u;
    let face=(c.at/6u)%4u;
    // Top, underside, then the two sides of the section.
    let second=select(right!=(face==1u),face==3u,face>=2u);
    let above=face==0u || (face>=2u && right==(face==2u));
    let at=select(c.ids.y,c.ids.z&0x7fffffffu,second);
    let post=post_at(c.ids.x,vec2u(at%17u,at/17u));
    let axis=c.away.xy;
    let depth=post.point.w;
    let drop=select(c.away.z,c.away.w,second);
    let g=max(0.01,frame.ripples[2].z);
    let u=dot(post.flow.xy,axis);
    let fraction=f32(c.at/24u+u32(end))/16.;
    let t=sqrt(2.*drop/g)*fraction;
    let distance=u*t;
    let shift=vec3f(axis.x*distance,-drop*fraction*fraction-select(depth,0.,above),axis.y*distance);
    let p=post.point.xyz+vec3f(c.place.x,depth,c.place.y)+shift;
    let up=normalize(vec3f(axis.x*g*t,u,axis.y*g*t));
    let along=vec3f(axis.y,0.,-axis.x);
    let n=select(select(-up,up,above),select(-along,along,second),face>=2u);
    return JetPoint(at,p,n,vec3f(axis,t),shift);
}
struct WetHistory {
    @builtin(position) clip:vec4f,
    @location(0) previous:vec3f,
    @location(1) depth:vec2f,
    @location(2) @interpolate(flat) known:u32,
    @location(3) rim:vec3f,
}
fn wet_previous(c:PostCorner)->vec3f {
    let prev=old_post(c);
    return prev.xwz+frame.previous_origin.xyz;
}
@vertex fn wet_history_vs(c:PostCorner)->WetHistory {
    if spilling(c) {
        let jet=jet_point(c);
        let prev=last_surface[289u*c.ids.x+jet.source];
        let past=prev.xwz+jet.offset+frame.previous_origin.xyz;
        return WetHistory(frame.view_proj*vec4f(jet.p,1.),past,vec2f(1.,prev.w-prev.y),c.ids.w>>31u,vec3f(jet.p.y,0.,0.));
    }
    let a=weathered(post_of(c));
    let wet=wet_position(a);
    let offset=vec3f(0.,wet.w,0.);
    let p=wet.xyz+offset;
    let prev=old_post(c);
    let depth=p.y-a.point.y;
    // Follow the same point in the footprint in both frames.
    return WetHistory(frame.view_proj*vec4f(p,1.),wet_previous(c)+offset,
        vec2f(depth,prev.w-prev.y),c.ids.w>>31u,vec3f(p.y,wet_rim(a,depth,0.)));
}
@fragment fn wet_motion_fs(v:WetHistory)->@location(0) vec2f {
    if wet_ends(v.rim.x,v.depth.x,v.rim.yz) {discard;}
    return motion_px(v.clip.xy,v.previous,v.known!=0u && v.depth.y>1e-5);
}
@vertex fn wet_vs(c:PostCorner)->Wet {
    if spilling(c) {
        let jet=jet_point(c);
        let a=post_at(c.ids.x,vec2u(jet.source%17u,jet.source/17u));
        let depth=a.point.w;
        let p=jet.p;
        return Wet(frame.view_proj*vec4f(p,1.),vec4f(p,depth),vec4f(0.,1.,0.,a.last.x),
            jet.normal,a.sediment*a.last.x,a.flow.xy,vec4f(0.),vec4f(0.),vec4f(0.),vec4f(0.),vec4f(0.),
            vec2f(p.y-depth,1.),p.y,jet.axis_time,0.);
    }
    let a=weathered(post_of(c));
    let wet=wet_position(a);
    let offset=vec3f(0.,wet.w,0.);
    // Move the raster height and the signed depth together. Their
    // difference is still the bed, even on a triangle crossing the bank.
    let p=wet.xyz+offset;
    let depth=p.y-a.point.y;
    let liquid=max(0.,a.last.x);
    let land=land_of(a);
    return Wet(frame.view_proj*vec4f(p,1.),vec4f(p,depth),vec4f(a.solid.xyz,liquid),
        a.water.xyz,a.sediment*liquid,a.flow.xy,
        land.mineral,land.label,land.snow,land.state,
        vec4f(land.p.w,land.normal.w,land.snow_cover,label_left(land.rest.xyz)),
        wet_rim(a,depth,0.),a.point.y+a.point.w,vec3f(0.),wet.w);
}
// The pixel at hand, for `bed_at`, and how far its neighbours are.
var<private> wet_here:Wet;
var<private> wet_steps:array<vec3f,2>;
/// Light that leaves the bed at a point near the one below this pixel, also
/// where the picture does not reach. What the ground is made of comes from
/// straight below, the patterns on it from the point itself. No plants stand in water.
fn bed_at_wide(p:vec3f, dx:vec3f, dy:vec3f, min_pixel:f32)->vec3f {
    let s=wet_here;
    let shift=p-vec3f(s.p.x,s.p.y-s.p.w,s.p.z);
    var g=ground_of(Land(s.clip,vec4f(p,s.cover.x),vec4f(s.bed.xyz,s.cover.y),s.mineral,s.label+vec4f(shift,0.),
        vec4f(0.,1.,0.,s.p.w),s.snow+vec4f(shift.xz,0.,0.),s.state,s.cover.z,vec4f(0.),vec3f(0.),vec4f(0.),vec4f(0.)));
    g.dx=dx;
    g.dy=dy;
    g.pixel=max(max(1e-5,sqrt(length(cross(g.dx,g.dy)))),min_pixel);
    g.label_fit=s.cover.w;
    g.snow_fit=1.;
    // The caller only estimates the point. It may lie a little under the ground, where a ray would
    // meet the other side of that, so the shadow maps say what the sun does.
    var m=style_bed(g);
    m.kind=SURFACE_GROUND;
    return light_bed(m,p,visibility_at(p,m.outer));
}
fn bed_at(p:vec3f)->vec3f {
    return bed_at_wide(p,wet_steps[0],wet_steps[1],0.);
}
/// One map of the foam that lies on the water, at a place in cells of the first.
/// `smoothly` takes a cubic spline through its cells.
fn foam_map(p:vec2f, level:i32, smoothly:bool)->vec4f {
    let wide=1./1024.;
    let q=p*exp2(-f32(level));
    if !smoothly { return textureSampleLevel(foam_maps,pack_sampler,q*wide,level,0.); }
    let w=cubic_square(q,wide);
    return w.near.y*(w.near.x*textureSampleLevel(foam_maps,pack_sampler,w.lo,level,0.)
                  +w.far.x*textureSampleLevel(foam_maps,pack_sampler,vec2f(w.hi.x,w.lo.y),level,0.))
          +w.far.y*(w.near.x*textureSampleLevel(foam_maps,pack_sampler,vec2f(w.lo.x,w.hi.y),level,0.)
                  +w.far.x*textureSampleLevel(foam_maps,pack_sampler,w.hi,level,0.));
}
/// Which map of foam a pixel this wide takes at a point, counted from the first, and how
/// much is left of it where the last one ends.
fn foam_level(p:vec2f, pixel:f32)->vec2f {
    let maps=frame.sheets[0];
    if maps.w==0. { return vec2f(0.); }
    let off=abs(p-frame.sheets[1].xy)/frame.sheets[1].z;
    let away=max(max(off.x,off.y),1e-3);
    // Each map holds twice the reach of the one before, and no cell gets much
    // smaller than a pixel.
    return vec2f(max(log2(away)+1.,log2(pixel*maps.z)),1.-smoothstep(0.85,1.,away*exp2(1.-maps.w)));
}
/// Foam on the water at a point, from the map of this level: its share of the surface,
/// that times how far it has come along x and z, and how milky the water is below.
fn foam_lies(p:vec2f, level:f32)->vec4f {
    let maps=frame.sheets[0];
    let last=maps.w-1.;
    let l=clamp(level,0.,last);
    let q=maps.xy+p*maps.z;
    let near=foam_map(q,i32(l),i32(l)==0);
    return mix(near,foam_map(q,min(i32(l)+1,i32(last)),false),fract(l));
}
/// What the maps know of the time since they were written, near the eye.
struct Since {
    way:vec2f,      // metres that the water has carried the foam on
    share:f32,      // by how much its share of the surface has changed
    churned:f32,    // share under foam that was churned just now
}
/// Beats after which their count starts again in the maps.
const FOAM_BEATS=1024.;
/// Clocks count from 1 and wrap. A missing tile reads 0. Nothing
/// waits longer than 32 beats unless the world stands still.
fn foam_beats(stamp:vec4f)->vec4f {
    let gone=(frame.sheets[1].w+1.-stamp+FOAM_BEATS)%FOAM_BEATS;
    return select(min(gone,vec4f(32.)),vec4f(0.),stamp==vec4f(0.));
}
fn foam_between(p:vec2f,l:i32)->Since {
    let maps=frame.sheets[0];
    let q=(maps.xy+p*maps.z)*exp2(-f32(l))-0.5;
    let layer=i32(maps.w)+l;
    // Apply each tile's clock before blending its rates into the
    // neighbouring cells. Load them one by one. Drivers disagree about
    // what a gather from these maps returns.
    let f=fract(q);
    let weight=vec4f(1.-f.x,f.x,1.-f.x,f.x)*vec4f(1.-f.y,1.-f.y,f.y,f.y);
    let first=vec2i(floor(q));
    var went:array<vec4f,4>;
    var change:array<vec4f,4>;
    for (var i=0;i<4;i++) {
        let cell=(first+vec2i(i&1,i>>1u))&vec2i(1023);
        went[i]=textureLoad(foam_maps,cell,layer,0);
        change[i]=textureLoad(foam_maps,cell,layer+2,0);
    }
    let carried=weight*foam_beats(vec4f(went[0].w,went[1].w,went[2].w,went[3].w));
    let aged=weight*foam_beats(vec4f(change[0].w,change[1].w,change[2].w,change[3].w));
    var out=Since(vec2f(0.),0.,0.);
    for (var i=0;i<4;i++) {
        out.way+=carried[i]*went[i].yz;
        out.share+=aged[i]*change[i].x;
        out.churned+=weight[i]*went[i].x;
    }
    return out;
}
fn foam_since(p:vec2f, level:f32)->Since {
    let near=1.-smoothstep(1.7,2.,level);
    if near<=0. { return Since(vec2f(0.),0.,0.); }
    if level<=0. { return foam_between(p,0); }
    let wide=foam_between(p,1);
    if level>=1. { return Since(near*wide.way,near*wide.share,near*wide.churned); }
    let fine=foam_between(p,0);
    return Since(mix(fine.way,wide.way,level),mix(fine.share,wide.share,level),
                 mix(fine.churned,wide.churned,level));
}
/// How foam was drawn out that has come so far here, and at a place `e` metres further
/// along each axis, all times its share there.
fn lace_drawn(l:ptr<function,Lace>, steps:mat2x2f, x:vec4f, z:vec4f, e:f32) {
    let least=1e-4;
    // Where there is none beside it, it was not drawn.
    let dx=select(vec2f(0.),(x.yz/max(x.x,least)-(*l).come)/e,x.x>least);
    let dz=select(vec2f(0.),(z.yz/max(z.x,least)-(*l).come)/e,z.x>least);
    let drawn=mat2x2f(dx,dz);
    (*l).apart=steps-drawn*steps;
    (*l).drawn=sqrt(dot(dx,dx)+dot(dz,dz));
}
/// The foam that lies on the water of the world, and how milky it is there.
fn lies_at(p:vec2f, pixel:f32, steps:mat2x2f, milk:ptr<function,f32>)->Lace {
    var out=Lace(0.,0.,vec2f(0.),vec2f(0.),0.,steps);
    let look=foam_level(p,pixel);
    if look.y<=0. { return out; }
    let since=foam_since(p,look.x);
    // Since it was written the water has brought here what was a little upstream.
    let q=p-since.way;
    let here=foam_lies(q,look.x);
    var frayed=here;
    if here.x>0.002 && pixel<0.1 {
        frayed=foam_lies(q+foam_frays(q-here.yz/here.x),look.x);
    }
    *milk=frayed.w*look.y;
    out.share=clamp(frayed.x+since.share,0.,1.)*look.y;
    if out.share<=0.002 || here.x<=0.002 { return out; }
    out.churned=clamp(since.churned/max(here.x,1e-4),0.,1.);
    out.come=here.yz/max(here.x,1e-4);
    if pixel<0.3 {
        let e=max(0.14,2.*pixel);
        lace_drawn(&out,steps,foam_lies(q+vec2f(e,0.),look.x),foam_lies(q+vec2f(0.,e),look.x),e);
        if out.drawn>FOAM_TEARS.x {
            let wide=foam_map(frame.sheets[0].xy+q*frame.sheets[0].z,i32(frame.sheets[0].w)-1,true);
            out.around=wide.yz/max(wide.x,1e-4)+since.way;
        }
    }
    out.come+=since.way;
    return out;
}
/// The foam in fine water at a point, `share` of it. All of it is new.
fn stirred_at(p:vec2f, pixel:f32, steps:mat2x2f, here:vec4f, share:f32)->Lace {
    var out=Lace(clamp(share,0.,1.),1.,here.yz/max(here.x,1e-4),vec2f(0.),0.,steps);
    if out.share>0.002 && pixel<0.3 {
        let e=max(0.14,2.*pixel);
        lace_drawn(&out,steps,churn_come(p+vec2f(e,0.)),churn_come(p+vec2f(0.,e)),e);
        if out.drawn>FOAM_TEARS.x {
            let r=0.5;
            let wide=here+churn_come(p+vec2f(r,r))+churn_come(p+vec2f(-r,r))+churn_come(p+vec2f(r,-r))+churn_come(p-vec2f(r,r));
            out.around=wide.yz/max(wide.x,1e-4);
        }
    }
    return out;
}
/// The water surface at a pixel, from the derivatives of its position.
fn water_seen(s:Wet, dx:vec3f, dy:vec3f, runs:mat2x2f, edge:f32, geo_var:f32, level:vec2f)->Water {
    var w:Water;
    w.p=s.p.xyz;
    let wake=wake_at(w.p.xz,true);
    // Find creases on the original surface. The wind and wake slopes
    // are sampled separately at the pixel. A displaced triangle would
    // add its own copy of the wave and put facets in the reflection.
    let normal=wet_normal(s.normal,vec3f(dx.x,level.x,dx.z),vec3f(dy.x,level.y,dy.z));
    w.n=normal.xyz;
    let calm=smoothstep(0.02,0.5,s.p.w)*smoothstep(0.3,0.72,w.n.y);
    w.n=normalize(vec3f(w.n.x,w.n.y,w.n.z)-w.n.y*calm*vec3f(wake.y,0.,wake.z));
    w.pixel=max(1e-5,sqrt(length(cross(dx,dy))));
    w.steps=mat2x2f(dx.xz,dy.xz);
    let across=sheet_across(w.n);
    w.fall=mat2x2f(vec2f(dot(across,dx.xz),-dx.y),vec2f(dot(across,dy.xz),-dy.y));
    w.runs=runs;
    let stirred=churn_come(w.p.xz);
    var frayed=stirred;
    if stirred.x>0.002 && w.pixel<0.1 {
        // The cells of fine water are too wide for the shreds at the rim of a wash and of the
        // bubbles below it.
        frayed=churn_come(w.p.xz+foam_frays(w.p.xz-stirred.yz/stirred.x));
    }
    var milk=0.;
    w.lies=lies_at(w.p.xz,w.pixel,w.steps,&milk);
    w.stirred=stirred_at(w.p.xz,w.pixel,w.steps,stirred,frayed.x);
    w.foam=1.-(1.-w.stirred.share)*(1.-w.lies.share);
    if w.foam>0.002 { w.churned=clamp((1.-(1.-w.stirred.share)*(1.-w.lies.churned*w.lies.share))/w.foam,0.,1.); }
    w.milk=frayed.w+milk;
    let away=frame.eye.xyz-w.p;
    w.range=length(away);
    w.view=away/max(w.range,1e-6);
    // The wall and floor share a shading normal at the rim.
    // A refracted ray intersects the plane of the actual bed.
    let bed=s.p.y-s.p.w;
    w.bed=wet_face(vec3f(dx.x,dpdx(bed),dx.z),vec3f(dy.x,dpdy(bed),dy.z));
    w.depth=min(s.p.w,w.p.y-s.rim.x/max(s.rim.y,1e-6));
    w.edge=edge;
    // At a front the mesh lowers a partly filled cell towards the
    // bed. Either sign of its remaining depth sees the same cut.
    // Compare before adding wind and wakes, which can also lower it.
    let jet=dot(s.jet.xy,s.jet.xy)>0.5;
    let shown=(s.level-s.p.y)+s.p.w;
    w.cut=!jet && w.n.y<0.3 && (s.rim.y<0.99999 || shown<s.bed.w-1e-5);
    if jet {
        w.n=normalize(s.normal);
        w.foam=0.;
        w.churned=0.;
        w.milk=0.;
    }
    if w.cut {
        w.n=normalize(vec3f(w.n.x,0.,w.n.z));
        w.bed=vec3f(0.,1.,0.);
        // Foam floats on top. This side only exposes the bubbles and
        // sediment already suspended inside the liquid.
        w.foam=0.;
        w.churned=0.;
        w.milk=0.;
    }
    w.flow=s.flow;
    let load=max(s.sediment,vec4f(0.))/max(s.bed.w,1e-6);
    w.air=clamp(load.x,0.,1.);
    if jet {
        let down=max(frame.ripples[2].z,0.01)*s.jet.z;
        w.sheet=sheet_after(w,dot(w.flow,s.jet.xy),0.5*down*s.jet.z);
        w.sheet.flow.y=down;
    } else if !w.cut && w.n.y<0.3 { w.sheet=falling_sheet(w); }
    w.silt=clamp(load.yzw,vec3f(0.),vec3f(1.));
    let areas=max(s.mineral,vec4f(0.));
    w.soil=clamp(dot(areas,vec4f(1.))/max(1.-clamp(s.cover.z,0.,1.),1e-4),0.,1.);
    w.paved=clamp(s.cover.y,0.,1.);
    let open_sky=1.-cloud_shade(w.p);
    w.sky_open=0.;
    w.sun=0.;
    if open_sky>0. {
        w.sky_open=open_sky*exp(-0.55*haze_towards_sun(w.p).x);
        w.sun=w.sky_open*unblocked_at(w.p,w.n,0.);
    }
    // Only the smooth part inherits the variation of the vertex normals.
    w.geo_var=geo_var*normal.w*normal.w;
    w.uv=s.clip.xy*frame.viewport.zw;
    w.z=s.clip.z;
    w.lift=s.lift;
    return w;
}
@fragment fn wet_fs(s:Wet) -> @location(0) vec4f {
    let dx=dpdx(s.p.xyz);
    let dy=dpdy(s.p.xyz);
    let dn_x=dpdx(s.normal);
    let dn_y=dpdy(s.normal);
    let geo_var=min(0.25*(dot(dn_x,dn_x)+dot(dn_y,dn_y)),0.08);
    let edge=fwidth(s.p.w);
    let level=vec2f(dpdx(s.level),dpdy(s.level));
    let runs=mat2x2f(dpdx(s.flow),dpdy(s.flow));
    let brush=brush_at(s.p.xyz);
    // Dry land. A `discard` would switch off the early depth test and shade
    // the whole screen, so show what lies behind instead.
    let cloud=haze_until(s.clip.xy*frame.viewport.zw,frame.phase.w/s.clip.z);
    if wet_ends(s.p.y,s.p.w,s.rim) {
        let dry=textureLoad(behind,vec2i(s.clip.xy),0);
        let left=select(dry.a,dry.a*cloud.a,frame.picture.upscale!=0u && frame.settings.x==0.);
        return vec4f(dry.rgb*cloud.a+cloud.rgb,left);
    }
    let w=water_seen(s,dx,dy,runs,edge,geo_var,level);
    wet_here=s;
    wet_steps=array<vec3f,2>(dx,dy);
    if inspect_material() {
        let under=textureSampleLevel(behind,behind_sampler,w.uv,0.).rgb;
        let look=mix(under,vec3f(0.045,0.54,0.96)+w.silt,0.32);
        return vec4f(look*cloud.a+cloud.rgb,brush);
    }
    // Clouds in front of the water, and not those behind it.
    // A shallow wave carries a reflection and a bottom moving at different
    // speeds. Give the fresh sample more say without losing the wave's motion.
    var left=brush;
    if frame.picture.upscale!=0u && frame.settings.x==0. && brush<=1. {
        left=cloud.a*mix(0.70,0.97,smoothstep(0.,0.5,w.depth));
    }
    return vec4f(style_air(w.p,style_water(w))*cloud.a+cloud.rgb,left);
}

/// Farthest reversed depth across each 2x2 full-res quad so half-res water only skips
/// texels where all four underlying opaque pixels stand in front of the water.
@fragment fn wet_half_depth_fs(f:Fullscreen) -> @builtin(frag_depth) f32 {
    let size=vec2i(textureDimensions(behind_z));
    let base=vec2i(f.clip.xy)*2;
    let p0=min(base,size-1);
    let p1=min(base+vec2i(1,0),size-1);
    let p2=min(base+vec2i(0,1),size-1);
    let p3=min(base+vec2i(1,1),size-1);
    let z0=textureLoad(behind_z,p0,0);
    let z1=textureLoad(behind_z,p1,0);
    let z2=textureLoad(behind_z,p2,0);
    let z3=textureLoad(behind_z,p3,0);
    return min(min(z0,z1),min(z2,z3));
}
/// Half-resolution water reflection pass: computes ripples and screen-space reflection
/// radiance once per 2x2 quad, packed with surface normal and camera range into one
/// `vec4u` for bilateral upsampling in `wet_fs`.
@fragment fn wet_half_fs(s:Wet) -> @location(0) vec4u {
    let dx=dpdx(s.p.xyz)*0.5;
    let dy=dpdy(s.p.xyz)*0.5;
    let dn_x=dpdx(s.normal)*0.5;
    let dn_y=dpdy(s.normal)*0.5;
    let geo_var=min(0.25*(dot(dn_x,dn_x)+dot(dn_y,dn_y)),0.08);
    let edge=fwidth(s.p.w)*0.5;
    let level=vec2f(dpdx(s.level),dpdy(s.level))*0.5;
    let bed=s.p.y-s.p.w;
    let bed_dx=dpdx(bed)*0.5;
    let bed_dy=dpdy(bed)*0.5;
    if wet_ends(s.p.y,s.p.w,s.rim) { discard; }
    let jet=dot(s.jet.xy,s.jet.xy)>0.5;
    if jet { return vec4u(0u); }
    var w:Water;
    w.p=s.p.xyz;
    let wake=wake_at(w.p.xz,true);
    let normal=wet_normal(s.normal,vec3f(dx.x,level.x,dx.z),vec3f(dy.x,level.y,dy.z));
    w.n=normal.xyz;
    let calm=smoothstep(0.02,0.5,s.p.w)*smoothstep(0.3,0.72,w.n.y);
    w.n=normalize(vec3f(w.n.x,w.n.y,w.n.z)-w.n.y*calm*vec3f(wake.y,0.,wake.z));
    w.pixel=max(1e-5,sqrt(length(cross(dx,dy))));
    w.steps=mat2x2f(dx.xz,dy.xz);
    let away=frame.eye.xyz-w.p;
    w.range=length(away);
    w.view=away/max(w.range,1e-6);
    w.bed=wet_face(vec3f(dx.x,bed_dx,dx.z),vec3f(dy.x,bed_dy,dy.z));
    w.depth=min(s.p.w,w.p.y-s.rim.x/max(s.rim.y,1e-6));
    w.edge=edge;
    let shown=(s.level-s.p.y)+s.p.w;
    w.cut=w.n.y<0.3 && (s.rim.y<0.99999 || shown<s.bed.w-1e-5);
    if w.cut || w.n.y<0.3 { return vec4u(0u); }
    w.flow=s.flow;
    w.geo_var=geo_var*normal.w*normal.w;
    w.lift=s.lift;
    let ripples=water_ripples(w);
    let n=water_surface_normal(w,ripples);
    let var_uc=ripples.hidden_uc+vec2f(0.5*w.geo_var);
    let cone_tot=var_uc+ripples.cone_var_uc;
    let mirror_p=vec3f(w.p.x,w.p.y-w.lift,w.p.z);
    let mirror_v=normalize(frame.eye.xyz-mirror_p);
    let reflect_env=water_reflect_cone(n,reflect(-mirror_v,n),mirror_v,cone_tot);
    let light=clamp(water_reflect_light(mirror_p,n,reflect_env,w.pixel,reflect_env.open),vec3f(0.),vec3f(65000.));
    return vec4u(
        pack2x16float(light.rg),
        pack2x16float(vec2f(light.b,1.)),
        pack2x16float(n.xz),
        pack2x16float(vec2f(min(w.range,65000.),reflect_env.spread.x)),
    );
}

// Terrain is a single-valued height field. Rasterize the same triangles used
// for land_vs, including their LOD morph and the physical snow surface.
// The mesh anchor is integral and the grid centres are at i + 1/2 on both axes.
struct TrackVertex {
    @builtin(position) clip:vec4f,
    @location(0) height:f32
}
@vertex fn track_vs(c:PostCorner)->TrackVertex {
    let a=post_of(c);
    let xy=(a.point.xz-frame.track.xy)*(frame.track.z/frame.track.w)*vec2f(2.,-2.);
    return TrackVertex(vec4f(xy,0.5,1.),weathered(a).point.y);
}
@fragment fn track_fs(t:TrackVertex)->@location(0) vec2f {
    // Explicit validity distinguishes missing geometry from land at sea level.
    return vec2f(t.height,1.);
}

struct Fullscreen {
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
}
@vertex fn full_vs(@builtin(vertex_index) i:u32) -> Fullscreen {
    let uv = vec2f(f32((i<<1u)&2u),f32(i&2u));
    return Fullscreen(vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.,1.),uv);
}
/// The sky, and the clouds before it that `billows_fs` has drawn.
fn sky_at(f:Fullscreen, ray:vec3f)->vec3f {
    if frame.deck[2].w<=0. {
        let sky=style_sky(ray);
        let clear=sky+solar_disc(ray)+globe_stars(ray,sky);
        if frame.deck[6].w<=0. || frame.globe.x<=0. { return clear; }
        return style_clouds(ray,clear,billows_sky_at(f.uv));
    }
    let sky=sky_between(ray);
    let open=1.-deck_higher();
    let cloud=billows_sky_at(f.uv);
    return style_clouds(ray,sky+(solar_disc(ray)+globe_stars(ray,sky))*open,cloud);
}
@fragment fn sky_fs(f:Fullscreen) -> @location(0) vec4f {
    let ray = normalize(unproject(f.uv,0.001)-frame.eye.xyz);
    return vec4f(sky_at(f,ray),1.);
}
@fragment fn sky_gbuf_fs(f:Fullscreen) -> GbufferOut {
    let ray = normalize(unproject(f.uv,0.001)-frame.eye.xyz);
    var motion=motion_sky_px(f.clip.xy,ray);
    if frame.deck[2].w>0. || (frame.deck[6].w>0. && frame.globe.x>0.) {
        // Use the sky taps of billows_sky_at, never the solid side of a silhouette.
        let dim=vec2i(textureDimensions(behind_clouds));
        let at=f.uv*vec2f(dim)-0.5;
        var depth=0.;
        var weight=0.;
        for (var k=0; k<4; k++) {
            let off=vec2i(k&1,k>>1);
            let info=textureLoad(behind_clouds,clamp(vec2i(floor(at))+off,vec2i(0),dim-1),0);
            if info.x<0. && info.z>0. && info.y>0. && info.y<500. {
                let b=mix(1.-fract(at),fract(at),vec2f(off));
                depth+=info.y*b.x*b.y;
                weight+=b.x*b.y;
            }
        }
        if weight>1e-4 {
            let p=frame.eye.xyz+ray*(1000.*depth/weight)-frame.cloud_drift.xyz;
            motion=motion_px(f.clip.xy,p,frame.cloud_drift.w>0.);
        }
    }
    return GbufferOut(vec4f(sky_at(f,ray),1.),motion,vec4f(0.),vec4f(0.),vec4f(0.));
}

fn behind_at(uv:vec2f)->vec3f { return textureSampleLevel(behind,behind_sampler,uv,0.).rgb; }
fn behind_depth(uv:vec2f)->f32 {
    return textureLoad(behind_z,vec2i(clamp(uv*frame.viewport.xy,vec2f(0.),frame.viewport.xy-1.)),0);
}
/// Light from the solid still showing through spray, clouds and glass,
/// or none where `shelter.wgsl` has already found its shade.
fn behind_shows(uv:vec2f)->f32 { return saturate(textureSampleLevel(behind,behind_sampler,uv,0.).a); }
/// The style's display colour with the edit brush drawn over it.
fn developed(uv:vec2f)->vec3f {
    let brush=saturate(textureSampleLevel(behind,behind_sampler,uv,0.).a-1.);
    return mix(saturate(style_finish(uv)),vec3f(1.,0.696,0.215),brush);
}
@fragment fn linear_fs(f:Fullscreen)->@location(0) vec4f {return vec4f(developed(f.uv),1.);}
@fragment fn gamma_fs(f:Fullscreen)->@location(0) vec4f {
    return vec4f(displayed(developed(f.uv),f.clip.xy),1.);
}
/// A number from 0 to 1 for each pixel, even among its neighbours (Jimenez 2014).
fn pixel_dice(at:vec2f)->f32 { return fract(52.9829189*fract(dot(floor(at),vec2f(0.06711056,0.00583715)))); }
/// Display codes of a linear colour for a target that does not convert.
fn displayed(c:vec3f, at:vec2f)->vec3f {
    // One code of triangular dither hides banding in the sky.
    let h=pixel_dice(at);
    return select(1.055*pow(c,vec3f(1./2.4))-0.055,12.92*c,c<=vec3f(0.0031308))+(h-0.5)/255.;
}
