// Measured colours on resolved relief. The simulation stores one value per
// 14 cm, and far less in the distance. This shader continues the surface down
// to the pixel: octaves of noise between the mesh spacing and the pixel width
// break up material borders without changing their average, bend the normal and
// shade the hollows. Close to the eye, stones and tyre prints gain real depth.

/// Bumps per metre of height, for a bump of the size that thin snow leaves bare.
const NAT_LUMP=125.;
/// Metres around a point of a print whose height counts as that of its walls, at least.
const NAT_WALLS=0.03;
/// Distance band over which near signed grain depth fades out before the 16 m split.
const RELIEF_DEPTH_FADE=vec2f(12.,16.);
/// Laser-profiled height RMS of smooth settled snow [m] (doi:10.3189/002214308786570863).
const SNOW_SETTLED_RMS=0.0018;

struct NatDetail {
    n: f32,       // resolved part of a unit-variance field
    known: f32,   // variance of that part
    slope: vec3f, // for a relief with unit slope per octave
    rises: vec3f, // change of n per metre
    pixel: f32,   // metres along the long side of a pixel
}
/// The long side of a pixel on the ground. At a flat angle it is many times the short one, and
/// noise that has no mips of its own twinkles if it is finer than that.
fn nat_long(g:Ground)->f32 { return max(1e-5,max(length(g.dx),length(g.dy))); }
/// Anisotropic filtering resolves a scan along the narrower side of its footprint.
fn nat_sharp(a:f32, b:f32)->f32 { return max(min(a,b),0.125*max(a,b)); }
/// The same for a pixel of the final picture, for which `nat_scanned` filters.
fn nat_shown(g:Ground)->f32 {
    return nat_sharp(length(g.dx)/max(1.,frame.sampling.z),length(g.dy)/max(1.,frame.sampling.w));
}
/// Every octave narrower than the mesh spacing and wider than a pixel.
fn nat_detail(q:vec3f, spacing:f32, pixel:f32, shift:vec3f, tilt:f32)->NatDetail {
    let top=log2(spacing*1.7/CELL);
    let low=log2(max(pixel*0.9,0.0025)/CELL);
    let first=i32(floor(top));
    let count=select(select(8,5,frame.settings.y<1.5),3,frame.settings.y<0.5);
    var out=NatDetail(0.,0.,vec3f(0.),vec3f(0.),pixel);
    var total=0.;
    for(var i=0;i<count;i++) {
        let k=first-i;
        let x=f32(k);
        // Amplitude falls with the wavelength, by 2^-0.8 per octave.
        let a=min(1.,top-x)*exp2(0.8*(x-top));
        total+=a*a;
        let seen=clamp(x-low,0.,1.);
        if seen>0. && k<=9 {
            let t=noise_at(q,k,shift);
            out.n+=a*seen*t.w;
            out.known+=a*a*seen*seen;
            out.slope+=(min(1.,top-x)*seen*exp2(tilt*x))*t.xyz;
            out.rises+=(a*seen/(CELL*exp2(x)))*t.xyz;
        }
    }
    total+=0.49*exp2(1.6*(f32(first-count)+1.-top));
    out.n*=inverseSqrt(total);
    out.rises*=inverseSqrt(total);
    out.known/=total;
    return out;
}
/// A share c of the area, placed where the field is high. Averages to c over
/// the field whatever part of it a pixel can resolve.
fn nat_cover(c:f32, d:NatDetail)->f32 { return nat_dust(c,d,1.); }
/// The same with only a part of it as the field says, 0 to 1, and the rest finer
/// than anybody sees. It averages to c as well.
fn nat_dust(c:f32, d:NatDetail, part:f32)->f32 {
    if c<=0.001 || c>=0.999 { return c; }
    let t=log(c/(1.-c))+1.702*part*d.n;
    // An edge far away covers part of a pixel. It is never narrower than one, or it has steps.
    let sharp=min(inverseSqrt(max(0.012,1.-part*part*d.known)),4./max(1e-3,1.702*part*length(d.rises)*d.pixel));
    return 1./(1.+exp(-t*sharp));
}

/// A print belongs to the top of a column. Its map has no vertical axis.
fn nat_print(g:Ground)->Veil {
    if g.n.y<=0.43 { return Veil(); }
    return print_veil(g.p.xz);
}
fn nat_afar_print(g:Ground, snow:bool)->vec2f {
    if g.n.y<=0.43 { return vec2f(0.); }
    return print_afar(g.p.xz,g.dx.xz,g.dy.xz,snow);
}

/// Two kinds of ground on each other. The rarer one shows where it stands out most, by its share.
struct NatRelief {
    side: i32,       // the axis that it faces most, 0 to 2, from which its depth is read
    turns: vec4f,    // `NatScan.turn` of both
    levels: vec2f,   // mips of both for a pixel
    dx: vec3f,
    dy: vec3f,
    more: i32,
    less: i32,       // -1 without a second one
    rise: vec2f,     // metres from the lowest to the highest point of both
    mean: vec2f,
    stacks: bool,    // whether one of them is stones, which stand out of the other
    lift: f32,       // how far the rarer one lies above the other, less than zero
    part: f32,       // how much the rarer one shapes the surface, up to a half
    prints: f32,
    veil: Veil,
    at: NatPatch,
}
struct NatHit {
    offset: vec3f,
    slope: vec3f, // of the prints
    height: f32,
    open: f32,    // sky visible from the point
    sun: f32,
    mark: f32,
    beyond: f32,  // metres from the triangle to the point along the line of sight
    traced: f32,  // how much of the relief keeps its height and shade
}
fn nat_side(n:vec3f)->i32 {
    let a=abs(n);
    if a.y>=a.x && a.y>=a.z { return 1; }
    return select(2,0,a.x>a.z);
}
/// Height of a scan on the way of a ray, by plain samples: there are many of them.
fn nat_rise(id:i32, uv:vec2f, at:NatPatch, level:f32)->f32 {
    let one=textureSampleLevel(packs,pack_sampler,uv+at.one,id,level).a;
    // Only close to where the two change places, that is enough for a level without a step.
    let share=0.5*smoothstep(0.25,0.5,at.share);
    if share<=0. { return one; }
    return mix(one,textureSampleLevel(packs,pack_sampler,uv+at.two,id,level).a,share);
}
fn nat_rises(f:NatRelief, q:vec3f)->vec2f {
    var p=q.xz;
    if f.side==0 { p=q.zy+vec2f(0.71,0.38); }
    if f.side==2 { p=q.xy+vec2f(0.32,0.97); }
    let one=nat_rise(f.more,nat_turned(f.turns.xy,p),f.at,f.levels.x);
    if f.part<=0. { return vec2f(one,0.); }
    return vec2f(one,nat_rise(f.less,nat_turned(f.turns.zw,p),f.at,f.levels.y));
}
/// Stones stick out of what lies between them. Fine soils share one surface.
fn nat_joined(f:NatRelief, h:vec2f)->f32 {
    return select(mix(h.x,h.y,f.part),max(h.x,h.y+f.lift),f.stacks);
}
fn nat_height(f:NatRelief, q:vec3f, p:vec3f)->f32 {
    var h=0.;
    if f.rise.x>0. {
        let both=(nat_rises(f,q)-f.mean)*f.rise;
        h=nat_joined(f,both);
    }
    if f.prints==0. { return h; }
    return nat_pressed(h,print_under(f.veil,p.xz,f.dx.xz,f.dy.xz));
}
/// What pressed a print flattened the lumps and sank the stones there.
fn nat_pressed(h:f32, print:vec2f)->f32 { return h*(1.-0.85*min(1.,1.4*print.y))+print.x; }
/// The print at a point of the bed, which goes over into the plain ground from 9 to 11 m.
fn nat_bed_veil(p:vec2f)->Veil {
    var veil=print_in_ground(print_veil(p));
    veil.relief*=1.-smoothstep(9.,11.,distance(p,frame.eye.xz));
    return veil;
}
/// Find the gap to the bed and print at the world point on the ray.
fn nat_bed_gap(g:Ground, f:NatRelief, q:vec3f, t:f32, chart:ptr<function,PrintBedQuad>)->vec4f {
    let p=g.p-g.view*t;
    let bed=print_bed_cached(p.xz,chart);
    if bed.y==0. { return vec4f(0.,0.,0.,1e6); }
    let on=vec3f(p.x,bed.x,p.z);
    let off=on-g.p;
    var local=f;
    local.veil=nat_bed_veil(p.xz);
    let height=nat_height(local,q+off,on);
    return vec4f(off,p.y-bed.x-height);
}

/// Return the first surface of the displaced heightfield, even if it is
/// carried by a different triangle than the original rasterized point.
fn nat_trace_bed(g:Ground, f:NatRelief, q:vec3f, span:vec2f, face:vec3f)->vec4f {
    var chart:PrintBedQuad;
    // When a sward or new snow moves the visible surface, follow its own
    // relief. The chart contains the bed before those visual layers.
    let base=print_bed_cached(g.p.xz,&chart);
    if base.y==0. || abs(base.x-g.p.y)>=0.001 { return vec4f(0.,0.,0.,1e6); }
    // A height is not a distance along the ray. Allow both the starting
    // slope and level land on its other side, within the neighbourhood.
    let slant=max(6.3,1./max(0.035,abs(g.view.y)));
    let across=abs(face.y)/max(0.035,abs(dot(face,g.view)));
    let reach=max(slant,across);
    var a=-min(0.41,max(0.,reach*span.x));
    let end=min(2.84,max(0.024,-reach*span.y+0.022));
    let steps=i32(clamp(ceil((end-a)/0.022),3.,150.));
    let step=(end-a)/f32(steps);
    var above=nat_bed_gap(g,f,q,a,&chart);
    if above.w<=0. { return vec4f(above.xyz,a); }
    for(var i=1;i<=steps;i++) {
        var b=a+step;
        var below=nat_bed_gap(g,f,q,b,&chart);
        if below.w<=0. {
            for(var j=0;j<4;j++) {
                let t=mix(a,b,clamp(above.w/max(1e-7,above.w-below.w),0.15,0.85));
                let at=nat_bed_gap(g,f,q,t,&chart);
                if at.w>0. { a=t; above=at; } else { b=t; below=at; }
            }
            let w=saturate(above.w/max(1e-7,above.w-below.w));
            return vec4f(mix(above.xyz,below.xyz,w),mix(a,b,w));
        }
        a=b;
        above=below;
    }
    return vec4f(0.,0.,0.,1e6);
}

/// Follow the view ray into the relief, then light what it meets.
fn nat_trace(g:Ground, relief:NatRelief, label:vec3f, near:f32, snow:bool)->NatHit {
    let q=fine(label);
    // The prism starts on the rasterized triangle. Smoothed normals are for
    // lighting. Using them here makes the floor wander across a steep edit.
    let cross_slope=cross(g.dy,g.dx);
    let triangle=select(-cross_slope,cross_slope,cross_slope.y>=0.)
        *inverseSqrt(max(1e-30,dot(cross_slope,cross_slope)));
    // A deep snow print reaches across the compacted triangles of the bed.
    // Blend into their smoothed tangent to avoid extending one wall under
    // the floor of the next triangle.
    let soft=select(0.,smoothstep(0.05,0.07,relief.veil.span.x),snow);
    let face=normalize(mix(triangle,g.n,soft));
    let nv=clamp(dot(face,g.view),0.,1.);
    // Print heights are vertical. On a rock wall a scan follows the face.
    let upright=(1.-soft)*smoothstep(0.24,0.43,face.y);
    let up=normalize(mix(face,vec3f(0.,1.,0.),upright));
    let vertical=dot(face,up);
    let horiz=length(g.p.xz-frame.eye.xz);
    let large=smoothstep(0.01,0.035,max(relief.veil.span.x,relief.veil.span.y));
    let detailed_print=(1.-soft)*large*(1.-smoothstep(9.,11.,horiz));
    // Surface grains can be smaller than a pixel before the imprint that
    // displaced them is. Keep the imprint's trace independent of their fade.
    let scale=max(near,detailed_print)*mix(smoothstep(0.035,0.17,nv),1.,soft);
    var f=relief;
    f.rise*=near/max(near,max(detailed_print,1e-6));
    let slant=scale*vertical/max(mix(0.035,0.2,soft),nv);
    // Move to the point where the ray hits a plane of height h, then
    // subtract that height to read the chart at its base.
    let along=g.view*slant-up*mix(scale,nv*slant,soft);
    let top=nat_joined(f,(1.-f.mean)*f.rise)+f.veil.span.y;
    let bottom=nat_joined(f,-f.mean*f.rise)-f.veil.span.x;
    var at=0.;
    var bed_hit=vec4f(0.,0.,0.,1e6);
    if g.print_bed && !snow && g.snow_depth<=0.001 && f.veil.span.x>=0.028 && detailed_print>0. {
        var bed=f;
        bed.rise=relief.rise*near;
        bed_hit=nat_trace_bed(g,bed,q,vec2f(top,bottom),triangle);
    }
    let on_bed=bed_hit.w<1e5;
    // Where the relief moves nothing by a pixel there is nothing to follow.
    let moves=(top-bottom)*length(along)/max(g.pixel,1e-6);
    if !on_bed && scale>0.001 && moves>0.7 {
        // A boot goes much deeper than a lug.
        let cap=select(6.,10.,frame.settings.y>1.5)+min(14.,120.*max(0.,top-bottom-0.05));
        let steps=i32(clamp(min(cap,2.+0.5*moves),1.,24.));
        let dz=(top-bottom)/f32(steps);
        var above=top;
        var over=top-nat_height(f,q+along*top,g.p+along*top);
        var below=above;
        var under=over;
        for(var i=0;i<steps;i++) {
            below=above-dz;
            under=below-nat_height(f,q+along*below,g.p+along*below);
            if under<=0. { break; }
            above=below;
            over=under;
        }
        for(var i=0;i<2;i++) {
            let h=mix(above,below,clamp(over/max(1e-7,over-under),0.2,0.8));
            let e=h-nat_height(f,q+along*h,g.p+along*h);
            if e>0. { above=h; over=e; } else { below=h; under=e; }
        }
        at=mix(above,below,clamp(over/max(1e-7,over-under),0.,1.));
    }
    var r:NatHit;
    r.traced=scale;
    r.offset=select(along*at,bed_hit.xyz,on_bed);
    let here=q+r.offset;
    let p=g.p+r.offset;
    if on_bed { f.veil=nat_bed_veil(p.xz); }
    let h=nat_height(f,here,p);
    r.height=h;
    // Even straight down, where there is no visible parallax to march,
    // a stone can cover the edge of a sole or a tyre. Fade grain depth
    // before the 16 m pipeline split while keeping deep-print recess inside
    // the horizontal reach of `Prints::deep_tiles` (11 m).
    let near_depth=1.-smoothstep(RELIEF_DEPTH_FADE.x,RELIEF_DEPTH_FADE.y,g.range);
    let signed=select(-select(h,at,moves>0.7)*slant,bed_hit.w,on_bed);
    var far_recess=0.;
    // Lumps and stones shade the hollows between them.
    var lump=h;
    var walls=0.;
    if f.prints>0. {
        let print=print_under(f.veil,p.xz,f.dx.xz,f.dy.xz);
        let deep_keep=smoothstep(0.03,0.04,f.veil.span.x)*(1.-smoothstep(9.,11.,horiz));
        far_recess=max(0.,-print.x*slant)*deep_keep;
        r.mark=print.y;
        let e=max(0.0027,g.pixel*0.6);
        r.slope=vec3f(print_under(f.veil,p.xz+vec2f(e,0.),f.dx.xz,f.dy.xz).x-print_under(f.veil,p.xz-vec2f(e,0.),f.dx.xz,f.dy.xz).x,0.,
            print_under(f.veil,p.xz+vec2f(0.,e),f.dx.xz,f.dy.xz).x-print_under(f.veil,p.xz-vec2f(0.,e),f.dx.xz,f.dy.xz).x)*(0.5/e);
        // The floor of a print sees the sky but for its walls, and how high those stand tells
        // the ground around, as far as they are deep.
        lump-=print.x;
        var around=f.veil;
        let wide=max(NAT_WALLS,2.*abs(print.x));
        around.blur=sqrt(around.blur*around.blur+wide*wide);
        let sunk=max(0.,print_under(around,p.xz,f.dx.xz,f.dy.xz).x-print.x);
        walls=sunk*inverseSqrt(sunk*sunk+0.25*wide*wide);
    }
    r.beyond=mix(far_recess,signed,near_depth);
    let lumps=top-bottom-f.veil.span.x-f.veil.span.y;
    r.open=1.-clamp(1.1*max(0.,-lump)/max(0.002,lumps)+walls,0.,0.6);
    r.sun=1.;
    let nl=dot(face,frame.sun.xyz);
    // Shade shorter than a pixel is in the mean already.
    if scale>0. && nl>0.02 && f.rise.x+f.prints>0. && (top-bottom)>nl*g.pixel {
        let ray=frame.sun.xyz*(vertical/max(0.16,nl))-up;
        let rise=max(0.,top-h);
        var hidden=0.;
        for(var i=1;i<=4;i++) {
            let s=rise*f32(i*i)*0.056;
            let gap=nat_height(f,here+ray*s,p+ray*s)-(h+s);
            hidden=max(hidden,smoothstep(0.0003,0.002+0.2*s,gap));
            if hidden>=1. { break; }
        }
        r.sun=1.-0.92*hidden*scale;
    }
    return r;
}
/// Mean light of the sun on ground whose own shade nobody can tell apart any more. The scans
/// keep 0.88 to 0.97 of it with their shade traced, at any height of the sun, as sides that
/// lean towards a low sun make up for the shade. The rest is in how such ground scatters light.
fn nat_shade(rough:f32)->f32 { return 1.-0.08*rough; }

/// How much of its real depth the ground still has at a distance.
fn nat_deep(range:f32)->f32 {
    let deep=frame.picture.ground_depth_fades_from;
    return 1.-smoothstep(deep,max(deep+1.,frame.picture.ground_depth_ends_at),range);
}

/// Bedded rock. Bands follow a gently dipping plane across the whole map.
fn nat_rock(g:Ground, d:NatDetail)->NatLayer {
    let steep=1.-smoothstep(0.55,0.95,g.n.y);
    let bent=vec3f(g.p.x*0.125,g.p.y+0.125*g.p.x+0.0625*g.p.z,g.p.z*0.125);
    let base=vec3f(frame.phase.x*0.125,frame.phase.z+0.125*frame.phase.x+0.0625*frame.phase.y,frame.phase.y*0.125);
    var band=0.;
    var ledge=0.;
    var weight=0.;
    for(var k=-1;k<=4;k++) {
        let l=CELL*exp2(f32(k));
        let seen=smoothstep(1.,3.,l/nat_long(g));
        if seen<=0. { continue; }
        let t=textureSampleLevel(noise_volume,pack_sampler,((bent+base)/l+vec3f(5.,11.*f32(k),3.))*(1./32.),0.);
        band+=seen*t.w*exp2(0.35*f32(k));
        // Beds weather into flat faces above sharp undercuts.
        ledge+=seen*(t.y*0.5+0.8*smoothstep(0.35,1.5,t.y));
        weight+=exp2(0.35*f32(k));
    }
    band/=max(weight,1e-3)*0.55;
    let host=mix(vec3f(0.20,0.135,0.09),vec3f(0.36,0.31,0.26),g.hardness);
    let iron=mix(vec3f(1.12,0.95,0.84),vec3f(0.93,0.97,0.99),smoothstep(-1.1,1.1,band));
    var color=host*iron*(1.+0.2*band*(0.35+0.65*steep))*(1.+0.12*d.n);
    color=mix(color,vec3f(0.075,0.05,0.036),g.joints*(0.25+0.5*smoothstep(0.2,1.6,-d.n)));
    let axes=nat_axes(g.n);
    let face=nat_scan_on(NAT_ROCK,axes,fine(g.p),g.dx,g.dy,NatPatch(vec2f(0.),vec2f(0.),0.));
    // The same face eight times as large carries the shape on where the small one is lost.
    let big=nat_scan_on(NAT_ROCK,axes,coarse(g.p)*(1./8.),g.dx*(1./8.),g.dy*(1./8.),NatPatch(vec2f(0.),vec2f(0.),0.));
    color*=face.ratio*mix(vec3f(1.),big.ratio,0.7);
    let slope=d.slope*(0.05+0.05*g.joints)+1.3*face.slope+1.5*big.slope
        +vec3f(0.125,1.,0.0625)*ledge*(0.03+0.2*steep);
    let open=clamp(1.+0.22*min(0.,d.n+0.35*ledge*steep)-1.2*max(0.,0.5-face.height)-0.8*max(0.,0.5-big.height),0.4,1.);
    return NatLayer(color,mix(0.8,0.92,g.joints),slope,open,1.,0.);
}
fn nat_mineral(k:i32)->vec3f {
    switch k {
        case 0 { return MINERAL_STONE; }
        case 1 { return MINERAL_SAND; }
        case 2 { return MINERAL_DIRT; }
        default { return MINERAL_MUD; }
    }
}
/// Strength of the fine relief of each kind of soil, in mineral order.
fn nat_grain_relief(share:vec4f)->f32 {
    return dot(share,vec4f(0.02,0.012,0.025,0.025));
}
/// Loose soil in its own moving chart.
fn nat_soil(g:Ground, d:NatDetail, label:vec3f)->NatLayer {
    let sharp=nat_sharp(length(g.dx),length(g.dy));
    // Real depth and shade fade out by distance, and earlier where a pixel is too wide for them.
    let near=nat_deep(g.range)*(1.-smoothstep(0.006,0.03,sharp))*(1.-smoothstep(0.004,0.03,g.water));
    // Neighbouring materials interlock instead of fading into each other.
    // Twice as wide where vertices are farther apart, and bit by bit, or a ring would show there.
    let mix_w=1.-smoothstep(0.,1.,g.pixel*6.);
    var share=g.mineral;
    if mix_w>0. && max(max(g.mineral.x,g.mineral.y),max(g.mineral.z,g.mineral.w))<0.999 {
        let wide=smoothstep(0.15,0.55,g.spacing);
        var a=0.;
        var b=0.;
        if wide<=0. {
            a=noise_at(label,-2,vec3f(3.,7.,1.)).w;
            b=noise_at(label,-1,vec3f(13.,2.,21.)).w;
        } else if wide>=1. {
            a=noise_at(label,-1,vec3f(3.,7.,1.)).w;
            b=noise_at(label,0,vec3f(13.,2.,21.)).w;
        } else {
            a=mix(noise_at(label,-2,vec3f(3.,7.,1.)).w,noise_at(label,-1,vec3f(3.,7.,1.)).w,wide);
            b=mix(noise_at(label,-1,vec3f(13.,2.,21.)).w,noise_at(label,0,vec3f(13.,2.,21.)).w,wide);
        }
        share=g.mineral*exp(vec4f(0.8*a+0.6*b,0.7*d.n-0.5*b,-0.7*a+0.5*d.n,-0.9*b-0.5*d.n)*mix_w);
    }
    share/=max(1e-6,dot(share,vec4f(1.)));
    // The two that there is most of, over a floor of what the third has, so that none leaps in.
    var more=0;
    for(var i=1;i<4;i++) { if share[i]>share[more] { more=i; } }
    var less=select(0,1,more==0);
    for(var i=0;i<4;i++) { if i!=more && share[i]>share[less] { less=i; } }
    var third=0.;
    for(var i=0;i<4;i++) { if i!=more && i!=less { third=max(third,share[i]); } }
    let rest=max(1e-5,share[less]-third);
    let part=clamp(rest/(rest+share[more]-third),0.,0.5);

    let patchy=noise_at(label,5,vec3f(9.)).w;
    let slope_coverage=smoothstep(0.91,0.995,g.n.y);
    // Darker, finer deposits collect on gentle ground. On slopes the stone
    // fraction sets the share of exposed, lighter patches.
    let deposited=smoothstep(-0.8,1.2,-patchy);
    let gravel_patch=smoothstep(-0.4,0.9,patchy+2.*share.x-0.75);
    let weathering=mix(0.17*gravel_patch*(1.-0.45*g.wet),-deposited*(0.14+0.06*g.wet),slope_coverage)
        *smoothstep(0.18,0.75,g.loose)*(1.-smoothstep(0.6,4.5,nat_long(g)));
    let one=nat_scan(more);
    let two=nat_scan(less);
    let flat=(1.-0.6*g.packed)*(1.-0.35*g.wet)*frame.picture.ground_height_of_lumps;
    var f:NatRelief;
    let axes=nat_axes(g.n);
    f.side=nat_side(g.n);
    f.turns=vec4f(one.turn,two.turn);
    f.levels=log2(max(g.pixel,1e-5)*2048./9.*vec2f(length(one.turn),length(two.turn)));
    f.dx=g.dx;
    f.dy=g.dy;
    f.more=more;
    f.less=select(-1,less,part>0.004);
    f.stacks=f.less>=0 && (more==NAT_GRAVEL || less==NAT_GRAVEL);
    f.rise=vec2f(one.rise,two.rise)*flat;
    f.mean=vec2f(one.mean,two.mean);
    let spread=max(1e-5,NAT_DEVIATES*length(f.rise));
    let odds=log(max(part,1e-4)/(1.-part));
    f.lift=spread*odds*(1./1.702);
    f.part=select(0.,part,f.less>=0);
    // A little sand between lumps of mud does not shape them.
    if !f.stacks { f.part*=smoothstep(0.15,0.3,part); }
    f.at=nat_patch(label);
    f.veil=print_in_ground(nat_print(g));
    f.prints=select(0.,1.,f.veil.relief+f.veil.mark>0.);
    var hit:NatHit;
    hit.open=1.;
    hit.sun=1.;
    if near>0. || f.prints>0. { hit=nat_trace(g,f,label,near,false); }
    let q=fine(label)+hit.offset;
    let resolved=1.-smoothstep(0.006,0.05,sharp);

    let top=nat_scan_on(more,axes,q,g.dx,g.dy,f.at);
    var ratio=top.ratio*nat_mineral(more);
    var slope=top.slope;
    // Once a pixel of the final picture is wider than that there are only lumps.
    let grains=1.-smoothstep(NAT_LUMPS,1.25*NAT_LUMPS,nat_shown(g));
    var lumps=slope;
    if grains>0. { lumps=mix(slope,nat_lumps_on(more,axes,q,f.at),grains); }
    var rough=one.rough;
    var height=(top.height-f.mean.x)*f.rise.x;
    var stone=select(0.,1.,more==NAT_GRAVEL);
    if f.less>=0 {
        let other=nat_scan_on(less,axes,q,g.dx,g.dy,f.at);
        let over=((other.height-f.mean.y)*f.rise.y-height)/spread;
        // A stone has an edge. Sand, loam and mud mix grain by grain.
        let fine_soils=more!=NAT_GRAVEL && less!=NAT_GRAVEL;
        let told=resolved*select(1.,0.35,fine_soils);
        let shows=1./(1.+exp(-(odds+1.702*over*told)*inverseSqrt(max(0.012,1.-told*told))));
        ratio=mix(ratio,other.ratio*nat_mineral(less),shows);
        slope=mix(slope,other.slope,shows);
        var second=other.slope;
        if grains>0. { second=mix(second,nat_lumps_on(less,axes,q,f.at),grains); }
        lumps=mix(lumps,second,shows);
        rough=mix(rough,two.rough,shows);
        stone=mix(stone,select(0.,1.,less==NAT_GRAVEL),shows);
    }
    // What the other two of the four add to the mean.
    let mean=share.x*MINERAL_STONE+share.y*MINERAL_SAND+share.z*MINERAL_DIRT+share.w*MINERAL_MUD;
    let shown=mix(nat_mineral(more),nat_mineral(less),select(0.,part,f.less>=0));
    var broad=nat_broad(more,axes,label,g.dx,g.dy);
    if f.less>=0 { broad=mix(broad,nat_broad(less,axes,label,g.dx,g.dy),part); }
    let grain=nat_grain(label,nat_long(g));
    var out:NatLayer;
    out.color=ratio*(mean/shown)*broad*(1.+weathering+0.05*patchy+0.05*d.n+0.05*grain.w*(1.-stone));

    // Beyond what is traced, prints and stones shade themselves on average.
    let nl=dot(g.n,frame.sun.xyz);
    let afar=nat_afar_print(g,false);
    var mark=0.;
    if f.prints>0. {
        if near>0. { mark=hit.mark; } else { mark=print_under(f.veil,g.p.xz,g.dx.xz,g.dy.xz).y; }
    }
    mark+=afar.x;
    let shape_light=max(near,hit.traced);
    out.sun=mix(nat_shade(rough*flat),hit.sun,shape_light)*(1.-0.92*(1.-near)*print_shade(afar.y,nl));
    out.open=mix(1.-0.12*rough,hit.open,shape_light);
    out.beyond=hit.beyond;

    // Wind ripples need dry, loose, undisturbed sand.
    let windblown=smoothstep(0.55,0.95,share.y)*(1.-smoothstep(0.1,0.5,g.wet))*(1.-smoothstep(0.05,0.25,g.packed))
        *(1.-smoothstep(0.01,0.05,abs(g.rut)))*smoothstep(0.7,0.92,g.n.y)*(1.-smoothstep(0.012,0.045,g.pixel))*g.label_fit;
    var ripple=vec3f(0.);
    if windblown>0. {
        let r=fine(label);
        let warp=noise_at(label,1,vec3f(1.)).w*0.55+noise_at(label,0,vec3f(8.)).w*0.22;
        // 70 and 24 whole waves per 9 m along the two axes.
        let phase=(70.*r.x+24.*r.z)*(6.2831853/9.)+3.4*warp;
        let crest=sin(phase+0.55*sin(phase));
        // Only here and there does the wind make them.
        let strength=windblown*smoothstep(-0.3,1.2,patchy);
        ripple=vec3f(0.946,0.,0.324)*crest*0.16*strength;
        out.open*=1.-0.06*strength*(1.+cos(phase));
    }
    // Traffic crushes lumps, presses out air and leaves a darker, smoother face.
    let polish=clamp(0.75*mark+0.35*g.packed,0.,1.);
    out.color*=1.-0.2*polish;
    out.rough=mix(0.94-0.14*polish,0.78,stone);
    // A sole, a tyre or water takes away lumps. The grains between them stay as rough.
    let soaked=1.-0.35*g.wet;
    let calm=(1.-0.65*max(g.packed,min(1.,1.4*mark)))*soaked;
    let kept=(1.-0.45*g.packed)*(1.-0.85*min(1.,1.4*mark))*soaked;
    out.slope=(slope-lumps*(1.-kept))*frame.picture.ground_height_of_lumps+(hit.slope+ripple)*soaked
        +0.02*grain.xyz*(1.-stone)+d.slope*nat_grain_relief(share)*calm;
    out.open*=clamp(1.+0.09*min(0.,d.n),0.7,1.);
    return out;
}
/// Snow of 550 kg/m³. Fresh snow has 150.
const NAT_OLD_SNOW=vec3f(0.80,0.845,0.875);
// Low plants and crowns from above. `oxel_space::terrain::cover` has the same, so that ground has
// one colour near by and from an orbit.
const NAT_GREEN=vec3f(0.060,0.088,0.027);
const NAT_STRAW=vec3f(0.215,0.165,0.085);
const NAT_MOSS=vec3f(0.050,0.066,0.018);
const NAT_LITTER=vec3f(0.095,0.060,0.034);
const NAT_CROWNS=vec3f(0.040,0.062,0.026);
/// Look between standing tufts. Through several layers the apparent
/// depth is greater than the footprint on the ground. The neighbouring
/// rays meet a stem at nearly the same position up its height. Sample
/// neighbouring sections of the meadow along the ray, so that the
/// reflected light runs up the stalks, not in stripes across the hill.
fn nat_row(p:vec2f, view:vec2f, step:f32, width:f32, shear:f32)->vec2f {
    let x=p.x/step;
    let t=fract(x);
    let z=step*view.y/view.x;
    let y=floor(x);
    let u=(p.y-z*t)/width;
    let v=(p.y+z*(1.-t))/width;
    let a=vec3f(u+0.5*y,y+0.5+u*(1./16.),u*(5./16.)+y*(3./8.)+7.);
    let b=vec3f(v+0.5*(y+1.),y+1.5+v*(1./16.),v*(5./16.)+(y+1.)*(3./8.)+7.);
    let lo=textureSampleLevel(noise_volume,pack_sampler,(a+vec3f(shear*t,0.,0.))/32.,0.);
    let hi=textureSampleLevel(noise_volume,pack_sampler,(b-vec3f(shear*(1.-t),0.,0.))/32.,0.);
    return mix(lo.wx,hi.wx,smoothstep(0.,1.,t));
}

fn nat_ears(p:vec2f, view:vec2f, step:f32, width:f32, lean:f32)->vec2f {
    if dot(view,view)<0.01 { return vec2f(0.); }
    let across=smoothstep(-0.28,0.28,(abs(view.x)-abs(view.y))/length(view));
    var lit=vec2f(0.);
    if across>0. { lit+=across*nat_row(p,view,step,width,lean); }
    if across<1. { lit+=(1.-across)*nat_row(p.yx,view.yx,step,width,lean); }
    return lit;
}
/// A mat of low plants: tufts, with the soil's own lumps gone below them.
fn nat_turf(g:Ground, d:NatDetail, label:vec3f)->NatLayer {
    let group_noise=noise_at(label,4,vec3f(6.,2.,19.));
    let footprint=nat_long(g);
    let patchy=group_noise.w*(1.-smoothstep(0.9,3.8,footprint));
    let band=noise_at(label,7,vec3f(15.,3.,8.));
    let broad=band.w*(1.-smoothstep(8.,25.,footprint));
    // Each kind stands in groups between the others.
    let seen=1.-smoothstep(0.,1.,g.pixel*0.5);
    let pattern=exp(seen*vec4f(0.9*patchy,0.8*broad,-0.9*patchy+0.5*broad,-0.8*broad));
    var share=g.turf*pattern;
    share/=max(dot(share,vec4f(1.)),1e-5);
    // Low stems seen side on hide the soil's highlights. A single
    // screen pixel spans many blades along the view and perhaps only
    // one across it. Stop resolving the little hollows between roots.
    let facing=saturate(dot(g.view,g.n));
    let upright=saturate((share.x+share.y)*frame.picture.undergrowth_how_much_of_it);
    // They only take the place of the tufts as fast as the rows farther out are drawn.
    let rows=(1.-smoothstep(0.12,0.52,facing))*upright*smoothstep(5.,23.,g.range);
    var tuft=nat_tuft(label,footprint)*(0.46-0.40*rows);
    // Beyond the last resolved blades, clusters still catch and lose
    // the sun. A gust travels across rooted clumps without taking their
    // colour or their shadow along with it. Moss and litter stay put.
    let grass=upright*smoothstep(6.,16.,g.range);
    if grass>0. {
        let clumps=1.-smoothstep(0.17,0.62,footprint);
        tuft+=grass*(1.-smoothstep(0.7,2.5,footprint))*vec4f(0.07*group_noise.xyz,0.085*patchy);
        if clumps>0. { tuft+=grass*clumps*0.22*noise_at(label,2,vec3f(10.,13.,1.)); }
        let wind=vec2f(frame.falls[7].w,frame.falls[8].w)*frame.picture.undergrowth_wind_near_the_ground;
        let bends=grass*dot(wind,wind)/(dot(wind,wind)+34.)*(1.-smoothstep(8.,27.,footprint));
        if bends>0. {
            let moved=3.2*frame.falls[11].zw;
            let swayed=label-vec3f(moved.x,0.,moved.y);
            let longer=smoothstep(1.4,6.,footprint);
            var gust=vec4f(0.);
            if longer<1. { gust+=(1.-longer)*noise_at(swayed,5,vec3f(18.,9.,21.)); }
            if longer>0. { gust+=longer*noise_at(swayed,7,vec3f(14.,17.,11.)); }
            tuft+=bends*vec4f(0.19*gust.xyz,0.97*gust.w);
        }
        // The tops of a few blades across a pixel, then a clump.
        let width=g.pixel*g.pixel/footprint;
        let light=grass*(1.-smoothstep(0.30,0.65,facing));
        let leaf=light*(1.-smoothstep(0.011,0.029,width))*(1.-smoothstep(0.4,1.7,footprint));
        let farther=smoothstep(0.045,0.135,width);
        let ear=light*smoothstep(0.008,0.025,width)*(1.-farther)*(1.-smoothstep(5.1,19.,footprint));
        let sheaf=light*farther*(1.-smoothstep(0.20,0.39,width))*(1.-smoothstep(11.,34.,footprint));
        let pos=coarse(g.p).xz+0.005*group_noise.xz+0.103*band.xz;
        let sway=0.07*dot(wind,vec2f(-g.view.z,g.view.x));
        let shear=0.64*patchy+sway*(0.97+0.36*tuft.w)+0.55*band.w;
        var rods=vec2f(0.);
        if leaf>0. { rods+=leaf*nat_ears(pos,g.view.xz,8.*CELL,0.125*CELL,1.5*shear); }
        if ear>0. { rods+=ear*nat_ears(pos,g.view.xz,16.*CELL,0.5*CELL,1.1*shear); }
        if sheaf>0. { rods+=sheaf*nat_ears(pos,g.view.xz,32.*CELL,CELL,shear); }
        // At a boundary the heads of a few taller plants stand
        // against the colours of the patch behind them. Follow the
        // local change of cover in the direction of the eye.
        let depth=(0.06+0.17*rods.x)/max(0.065,facing);
        let shift=clamp(g.ahead*depth,vec4f(-0.38),vec4f(0.38));
        let tips=saturate(g.turf+shift)*pattern;
        share=mix(share,tips/max(dot(tips,vec4f(1.)),0.001),0.89*light*smoothstep(0.,0.15,dot(tips,vec4f(1.))));
        tuft.w+=0.65*rods.x;
        tuft.x+=0.145*rods.y; tuft.z+=0.136*rods.x;
    }
    let open=clamp(1.+(0.3-0.14*grass)*tuft.w,0.35,1.);
    let color=mat4x3f(NAT_GREEN,NAT_STRAW,NAT_MOSS,NAT_LITTER)*share*(1.+0.079*patchy+0.13*broad+0.22*grass-0.19*rows)*clamp(1.+0.24*tuft.w,0.3,2.);
    return NatLayer(color,0.92,(0.34-0.18*(share.z+share.w))*tuft.xyz+0.05*d.slope,open,1.,0.);
}
/// Crowns of a wood that is too far away for trees. They show by their shade: a slope would
/// mirror the sun behind them, which leaves do not.
fn nat_crowns(g:Ground)->NatLayer {
    var n=vec4f(0.);
    for(var k=4;k<=6;k++) {
        let seen=smoothstep(0.6,1.8,CELL*exp2(f32(k))/g.pixel);
        if seen>0. { n+=0.6*seen*noise_at(g.p,k,vec3f(3.,8.,11.)); }
    }
    let broad=noise_at(g.p,9,vec3f(4.)).w;
    return NatLayer(NAT_CROWNS*clamp(1.+0.4*n.w+0.15*broad,0.3,2.),0.95,0.12*n.xyz,clamp(1.+0.3*n.w,0.4,1.),1.,0.);
}
/// A wheel track in snow where the mesh is too coarse to have one: how much of a point is
/// its floor, how much of that its wall shades, and the slope of the wall.
struct NatRut { floor: f32, shade: f32, slope: vec3f }
fn nat_rut(g:Ground)->NatRut {
    var r:NatRut;
    // A tyre is as wide as two samples of the finest mesh.
    let lost=smoothstep(0.14,0.22,g.spacing);
    if lost<=0. || g.n.y<=0.43 { return r; }
    let p=g.p.xz;
    let here=print_floor(p,g.dx.xz,g.dy.xz);
    if here<=0. { return r; }
    r.floor=lost*here;
    // A wheel packs snow to about 330 kg/m³.
    let sink=g.snow_depth*clamp(1.-g.snow_density/330.,0.,0.7);
    let e=max(0.08,0.7*g.pixel);
    let x=print_floor(p+vec2f(e,0.),g.dx.xz,g.dy.xz)-print_floor(p-vec2f(e,0.),g.dx.xz,g.dy.xz);
    let z=print_floor(p+vec2f(0.,e),g.dx.xz,g.dy.xz)-print_floor(p-vec2f(0.,e),g.dx.xz,g.dy.xz);
    r.slope=vec3f(x,0.,z)*(-0.5*lost*sink/e);
    let sun=frame.sun.xyz;
    let ray=sun.xz*(sink/max(0.1,sun.y));
    let wall=min(print_floor(p+0.4*ray,g.dx.xz,g.dy.xz),print_floor(p+0.8*ray,g.dx.xz,g.dy.xz));
    r.shade=lost*max(0.,here-wall);
    return r;
}
fn nat_snow(g:Ground, d:NatDetail, label:vec3f)->NatLayer {
    let rut=nat_rut(g);
    let density=mix(g.snow_density,max(g.snow_density,330.),rut.floor);
    let settled=clamp((density-150.)/400.,0.,1.);
    // What a tyre has pressed is flat and shines. Wind makes the bumps, and new snow has
    // few of them yet.
    let pressed=smoothstep(170.,330.,density);
    let even=max(pressed,0.75*(1.-smoothstep(100.,170.,density)));
    let ice=smoothstep(550.,860.,g.snow_density);
    let grain=nat_grain(label,nat_long(g));
    let white=mix(FRESH_SNOW,NAT_OLD_SNOW,settled);
    var color=mix(white,vec3f(0.19,0.30,0.37),ice)*(1.+0.025*grain.w);
    // Drifts line up with the wind.
    let world=coarse(label);
    let long=vec3f(world.x*0.25+world.z*0.125,world.y,world.z*0.5-world.x*0.125);
    var drift=vec3f(0.);
    for(var k=-2;k<=2;k++) {
        let seen=smoothstep(0.8,2.4,CELL*exp2(f32(k))/g.pixel)*(1.-smoothstep(3.,8.,CELL*exp2(f32(k))/g.spacing));
        if seen>0. {
            drift+=seen*textureSampleLevel(noise_volume,pack_sampler,(long/(CELL*exp2(f32(k)))+31.)*(1./32.),0.).xyz;
        }
    }
    // Prints in the snow, and what it lets through of those in the ground.
    var f:NatRelief;
    f.veil=print_in_snow(nat_print(g),g.snow_depth);
    f.prints=1.;
    f.less=-1;
    f.dx=g.dx;
    f.dy=g.dy;
    var hit:NatHit;
    hit.open=1.;
    hit.sun=1.;
    let near=nat_deep(g.range)*(1.-smoothstep(0.006,0.03,g.pixel));
    let resolved=1.-smoothstep(0.02,0.05,g.pixel);
    if resolved*(f.veil.relief+f.veil.mark)>0. {
        hit=nat_trace(g,f,label,near,true);
        hit.slope*=resolved;
        hit.beyond*=resolved;
        hit.open=mix(1.,hit.open,resolved);
    } else if f.veil.mark>0. {
        hit.mark=print_under(f.veil,g.p.xz,g.dx.xz,g.dy.xz).y;
    }
    let afar=nat_afar_print(g,true);
    hit.mark+=afar.x;
    hit.sun*=1.-0.92*(1.-near)*print_shade(afar.y,dot(g.n,frame.sun.xyz));
    hit.sun*=1.-0.92*rut.shade;
    color*=1.-0.13*hit.mark;
    // Smooth, settled snow measured by laser profilometry has a height RMS
    // of 1.8 mm (https://doi.org/10.3189/002214308786570863). Keep its wind-shaped texture
    // and use the height and derivative of the same unit-variance field.
    let loose=(1.-0.8*max(ice,even))*(1.-0.6*hit.mark);
    let amplitude=min(SNOW_SETTLED_RMS*frame.picture.ground_height_of_lumps,0.25*g.snow_depth)*loose;
    // Snow is rough at every width between its grains and the drifts. Without those of 2 to
    // 14 cm it was smooth from where the grains are lost to where the drifts fill a pixel.
    let slope=d.rises*amplitude+(drift*0.03+0.035*grain.xyz+0.012*d.slope)*loose+hit.slope+rut.slope;
    let near_depth=1.-smoothstep(RELIEF_DEPTH_FADE.x,RELIEF_DEPTH_FADE.y,g.range);
    hit.beyond-=near*near_depth*d.n*amplitude/max(0.2,dot(g.n,g.view));
    // Pressed grains are still grains. Under a low sun they send three times as much
    // forwards as to the sides, and only ice is a mirror.
    return NatLayer(color,mix(0.86-0.2*pressed,0.12,ice),slope,hit.open,hit.sun,hit.beyond);
}
fn nat_mix(a:NatLayer, b:NatLayer, t:f32)->NatLayer {
    return NatLayer(mix(a.color,b.color,t),mix(a.rough,b.rough,t),mix(a.slope,b.slope,t),
        mix(a.open,b.open,t),mix(a.sun,b.sun,t),mix(a.beyond,b.beyond,t));
}
/// Metres along the line of sight from the top of the snow to the ground below it, as
/// long as that is not lost in a pixel.
fn nat_down(g:Ground)->f32 {
    if g.n.y<=0.43 { return 0.; }
    return g.snow_depth*g.n.y/max(0.2,dot(g.n,g.view))*(1.-smoothstep(1.,2.,g.pixel/max(1e-6,g.snow_depth)));
}
/// The ground there. Its label is that of the soil already, without the snow on it.
fn nat_below(g:Ground, down:f32)->Ground {
    var b=g;
    b.p-=g.view*down;
    b.label+=b.p-g.p+vec3f(0.,min(g.snow_depth,down*g.view.y),0.);
    return b;
}
/// How steep a face is, from 0 below 35 degrees to 1 above 55.
fn nat_steep(n:vec3f)->f32 { return 1.-smoothstep(0.574,0.819,n.y); }
/// The relief that a steep face of soil or rock has beyond that of level ground: water and
/// frost leave it rough. What is paved was cast even.
fn nat_scarp(g:Ground, d:NatDetail, soil:f32)->vec3f {
    let bare=max(soil,1.-smoothstep(0.35,0.65,g.paved));
    let wear=mix(0.05,0.25*nat_grain_relief(g.mineral),soil);
    return d.slope*(wear*frame.picture.ground_steep_relief*nat_steep(g.n)*bare);
}
fn style_ground(g:Ground)->Material {
    // One field decides which spots are raised. Snow and soil settle in the
    // hollows, and rock shows on the bumps.
    let d=nat_detail(g.p,g.spacing,nat_long(g),vec3f(0.),-0.12);
    let low=NatDetail(-d.n,d.known,-d.slope,-d.rises,d.pixel);
    let soil=nat_cover(g.soil,low);
    var bare=low;
    if g.snow>0.001 && g.snow<0.999 {
        // Snow fills a print first, and nothing sticks out of its flat face.
        let v=print_in_ground(nat_print(g));
        let print=print_under(v,g.p.xz,g.dx.xz,g.dy.xz);
        bare.n=low.n*(1.-0.85*min(1.,1.4*print.y))-print.x*NAT_LUMP;
    }
    // Flakes come down on lumps and hollows alike, so new snow is an even dust. Sun
    // and wind make patches of it with time.
    // Nothing sticks out of snow that is deeper than lumps and lugs are high. What light
    // still finds its way through takes the colour of the ground along, but no shape.
    let thick=smoothstep(0.01,0.04,g.snow_depth)*(1.-smoothstep(0.2,0.4,g.spacing));
    let patchy=(1.-thick)*mix(0.65,1.,smoothstep(120.,240.,g.snow_density));
    let snow=nat_dust(g.snow,bare,patchy);
    let hides=mix(snow,1.,thick);
    // Snow lies on the ground and does not lift it. The mesh has the top of the snow, so
    // what is bare shows further down.
    var under=g;
    var below=d;
    var down=0.;
    if snow>0.001 && hides<0.999 {
        down=nat_down(g);
        if down>0. {
            under=nat_below(g,down);
            below=nat_detail(under.p,g.spacing,nat_long(g),vec3f(0.),-0.12);
        }
    }
    var mat=0.;
    let grown=dot(g.turf,vec4f(1.));
    if grown>0.004 && snow<0.999 {
        // They grow where the soil is, in the hollows. Tyres and boots press them flat and
        // bare the soil under many.
        let at=print_under(print_in_ground(print_veil(g.p.xz)),g.p.xz,g.dx.xz,g.dy.xz).y
            +print_afar(g.p.xz,g.dx.xz,g.dy.xz,false).x;
        let left=(1.-0.7*saturate(at))*(1.-smoothstep(0.02,0.08,abs(g.rut)))*(1.-smoothstep(0.02,0.15,g.water));
        // A ray through standing grass meets several rows of blades at
        // low angles. At the vertical only their footprint hides the soil.
        let blades=(g.turf.x+g.turf.y)/grown;
        let angle=1.-smoothstep(0.07,0.61,abs(dot(g.view,g.n)));
        let rows=saturate(blades*angle*frame.picture.undergrowth_how_much_of_it)*smoothstep(5.,23.,g.range);
        let single=min(grown,1.);
        let reaches=smoothstep(0.04,0.48,blades)*(1.-smoothstep(0.025,0.18,abs(dot(g.view,g.n))));
        let gaps=(1.-single)*(1.-single);
        let low_sun=1.-smoothstep(0.08,0.31,abs(dot(g.view,g.n)));
        let between=gaps*gaps;
        let cover=mix(single,1.-between*mix(1.,between,low_sun),max(rows,reaches*smoothstep(12.,34.,g.range)));
        mat=nat_dust(cover*left,low,1.-0.92*rows);
        mat=min(1.,mat*(1.+0.047*rows));
    }
    var layer:NatLayer;
    var paved=0.;
    if mat<1. && soil<0.999 && snow<0.999 {
        layer=nat_rock(under,below);
        if g.paved>0. {
            paved=nat_asphalt_ends(under);
            layer=nat_mix(layer,nat_asphalt(under),paved);
        }
    }
    if mat<1. && soil>0.001 && snow<0.999 {
        // Sheared soil has lost its pattern and takes the one of the place.
        let fit=smoothstep(0.25,0.75,g.label_fit);
        var loose:NatLayer;
        if fit>0.02 { loose=nat_soil(under,below,under.label); }
        if fit<0.98 {
            let fresh=nat_soil(under,below,under.p);
            if fit>0.02 { loose=nat_mix(fresh,loose,fit); } else { loose=fresh; }
        }
        if soil<0.999 { layer=nat_mix(layer,loose,soil); } else { layer=loose; }
    }
    // Water fills the pores before it stands on the surface, and receding swash leaves
    // a wet band that follows the ground relief as it drains and dries.
    // The first of it darkens the most (Lobell and Asner 2002).
    let swash=pool_swash(g.p.xz);
    let swash_soil=g.soil*(1.-g.paved);
    let swash_damp=saturate(swash.x*1.25-0.25*d.n*smoothstep(0.,0.3,swash.x))*smoothstep(0.,0.05,swash.x);
    let swash_film=saturate(swash.y*1.3-0.3*d.n*smoothstep(0.,0.3,swash.y))*smoothstep(0.,0.05,swash.y);
    let shore_wick=swash_soil*smoothstep(-0.05,0.,g.water)*saturate(0.85-0.25*d.n);
    let wet_pore=max(g.wet,max(max(swash_damp*swash_soil,shore_wick),0.6*swash.y*g.paved));
    // The hollows stay wet as sand drains. Spread the water over
    // them without changing the mean. Once all pores are full there
    // is no dry patch left on top of a grain.
    var cap_wet=0.;
    var wet_tint=0.;
    if wet_pore>0. {
        cap_wet=nat_dust(wet_pore,low,0.35*swash_soil*smoothstep(0.1,0.9,wet_pore));
        wet_tint=(1.-exp(-4.*cap_wet))*(1./0.981684);
        layer.color*=mix(vec3f(1.),NAT_WET,wet_tint);
    }
    // A spare byte in the ray vertex. On the shoulder let the same
    // pavement blend limit the weight of road detail and fresh paint.
    let exposed=(1.-snow)*(1.-g.crowns)*(1.-smoothstep(0.,0.06,g.water));
    let road=paved*(1.-soil)*(1.-mat)*exposed;
    if round(8.*road)>0. {
        ground_pattern=nat_road_pattern(road,wet_tint);
    } else {
        var scan=NAT_ROCK;
        if soil>0.5 {
            let coarse_soil=select(NAT_GRAVEL,NAT_SANDY,g.mineral.y>g.mineral.x);
            let fine_soil=select(NAT_EARTH,NAT_MUDDY,g.mineral.w>g.mineral.z);
            scan=select(coarse_soil,fine_soil,g.mineral[fine_soil]>g.mineral[coarse_soil]);
        }
        ground_pattern=u32(scan+1) | (u32(round(7.*mat))<<3u) | (u32(round(3.*exposed))<<6u);
    }
    if mat>0. {
        let beyond=layer.beyond;
        layer=nat_mix(layer,nat_turf(under,below,mix(g.p,under.label,step(0.5,g.label_fit))),mat);
        layer.beyond=beyond*(1.-mat);
    }
    // Wet grains shine by the film on them. Pores that are not full draw it in, and under
    // water there is none. The wide pores of sand and gravel do so where the water stands
    // a finger below, unless mud fills them, and a bank is dark and dull there. Far away,
    // where vertices are metres apart, only rain makes a film (`weathered.wgsl`).
    let coarse=(1.-smoothstep(0.25,0.6,g.mineral.w+0.5*g.mineral.z))*g.soil;
    let wide=max(coarse,smoothstep(0.4,1.2,g.spacing));
    let rise=0.002724/max(frame.ripples[2].w,0.05);
    let open=1.-smoothstep(0.,rise,g.water);
    // Capillary suction darkens a few centimetres of sand. Free water only
    // climbs about one capillary length. The wider pores of coarse
    // soil take it in. Under a pool the free surface owns the glint.
    let damp_sheen=0.6*swash_soil*smoothstep(mix(0.65,0.92,wide),1.,cap_wet)*open*(1.-g.rained)*(1.-mat);
    layer.rough=mix(layer.rough,min(layer.rough,0.56),damp_sheen);
    let meniscus=smoothstep(-rise,0.,g.water)*saturate(0.8-0.3*d.n)*(1.-wide);
    var film=0.85*swash_soil*max(swash_film,meniscus*cap_wet)*open*(1.-g.rained)*(1.-mat);
    layer.rough=mix(layer.rough,0.22,film);
    if g.rained>0. {
        // What rain has filled to the top shines, near and far. The film goes up and down
        // with the crumbs, whose slopes are 0.3 to 0.6 in a field, and less on a track or
        // on rock. So it glints and does not mirror. `water_stands` fills the hollows.
        let shut=g.rained*smoothstep(mix(0.85,0.985,coarse),1.,g.fills)*open;
        let even=max(smoothstep(0.2,0.7,g.packed),1.-g.soil);
        layer.rough=mix(layer.rough,min(layer.rough,mix(0.72,0.45,even)),shut);
        film=max(film,shut);
    }
    // Soil has its own share of that in `nat_soil`.
    layer.slope*=(1.-0.35*g.wet*(1.-soil*(1.-mat)))*(1.-0.4*film);
    layer.slope+=nat_scarp(g,below,soil);
    if snow>0.001 {
        let white=nat_snow(g,d,mix(g.p,g.snow_label,step(0.5,g.snow_fit)));
        if snow<0.999 {
            let through=mix(layer.color,white.color,snow);
            layer.beyond+=down;
            layer=nat_mix(layer,white,hides);
            layer.color=through;
            // It gets thinner towards a bare spot, and its edge leans no more than it can.
            let edge=bare.rises*(g.snow_depth*hides*(1.-hides)*1.702*patchy*inverseSqrt(max(0.012,1.-patchy*patchy*bare.known)));
            layer.slope+=edge*min(1.,0.7/max(1e-4,length(edge)));
        } else { layer=white; }
    }
    if g.crowns>0.004 {
        // They stand over the snow, and some of it lies on them.
        layer=nat_mix(layer,nat_crowns(g),g.crowns*(1.-0.4*snow));
    }
    ground_beyond=layer.beyond;
    let bend=layer.slope-g.n*dot(g.n,layer.slope);
    let n=normalize(g.n-bend*min(1.,1.6/max(1e-4,length(bend))));
    var m=material(clamp(layer.color,vec3f(0.),vec3f(0.95)),layer.rough,0.,n);
    // Snow scatters light within itself, and its colour has that in it.
    m.porous=smoothstep(0.5,0.85,layer.rough)*(1.-hides);
    m.outer=g.n;
    m.open=layer.open;
    m.sun=layer.sun;
    // Drops burst on what is hard or wet, and sink into the rest.
    m.film=film*(1.-snow);
    m.burst=max(0.4,film)*(1.-snow)*open;
    m.kind=SURFACE_GROUND;
    return m;
}
/// Single-patch scanned soil for submerged beds: keeps real mineral scan colour,
/// broad blotches, normals and cavity shading without `nat_trace` parallax or tyre
/// prints. Takes a single scan where one mineral clearly dominates and blends
/// symmetrically across 2-, 3-, and 4-way mineral ties.
fn nat_bed_soil(g:Ground, d:NatDetail, label:vec3f)->NatLayer {
    let mix_w=1.-smoothstep(0.,1.,g.pixel*6.);
    var share=g.mineral;
    if mix_w>0. && max(max(g.mineral.x,g.mineral.y),max(g.mineral.z,g.mineral.w))<0.999 {
        let a=noise_at(label,-1,vec3f(3.,7.,1.)).w;
        let b=noise_at(label,0,vec3f(13.,2.,21.)).w;
        share=g.mineral*exp(vec4f(0.8*a+0.6*b,0.7*d.n-0.5*b,-0.7*a+0.5*d.n,-0.9*b-0.5*d.n)*mix_w);
    }
    share/=max(1e-6,dot(share,vec4f(1.)));
    let lead=max(max(share.x,share.y),max(share.z,share.w));
    let near=smoothstep(vec4f(lead-0.2),vec4f(lead),share);
    let w=near/max(1e-6,dot(near,vec4f(1.)));
    let axes=nat_axes(g.n);
    let q=fine(label);
    let flat=(1.-0.6*g.packed)*(1.-0.35*g.wet)*frame.picture.ground_height_of_lumps;
    var ratio=vec3f(0.);
    var slope=vec3f(0.);
    var scan_rough=0.;
    for(var i=0;i<4;i++) {
        let wi=w[i];
        if wi>0. {
            let top=nat_scan_on(i,axes,q,g.dx,g.dy,NatPatch(vec2f(0.),vec2f(0.),0.));
            ratio+=wi*top.ratio*nat_broad(i,axes,label,g.dx,g.dy);
            slope+=wi*top.slope;
            scan_rough+=wi*nat_scan(i).rough;
        }
    }
    let mean=share.x*MINERAL_STONE+share.y*MINERAL_SAND+share.z*MINERAL_DIRT+share.w*MINERAL_MUD;
    let patchy=noise_at(label,5,vec3f(9.)).w;
    let polish=clamp(0.35*g.packed,0.,1.);
    let color=ratio*mean*(1.+0.05*patchy+0.05*d.n)*(1.-0.2*polish);
    let calm=1.-0.65*g.packed;
    let kept=(1.-0.45*g.packed)*frame.picture.ground_height_of_lumps;
    let out_slope=slope*kept+d.slope*nat_grain_relief(share)*calm;
    let out_open=(1.-0.12*scan_rough)*clamp(1.+0.09*min(0.,d.n),0.7,1.);
    let out_sun=nat_shade(scan_rough*flat);
    return NatLayer(color,mix(0.94-0.14*polish,0.78,w.x),out_slope,out_open,out_sun,0.);
}
/// Underwater bed material for refracted rays (`bed_at_wide`): preserves real scanned
/// rock, asphalt and soil colour, normals and cavity shading without parallax relief
/// marching (`nat_trace`), tyre prints, turf, snow ruts or ray queries.
fn style_bed(g:Ground)->Material {
    let d=nat_detail(g.p,g.spacing,nat_long(g),vec3f(0.),-0.12);
    let low=NatDetail(-d.n,d.known,-d.slope,-d.rises,d.pixel);
    let soil=nat_cover(g.soil,low);
    var layer:NatLayer;
    if soil<0.999 {
        layer=nat_rock(g,d);
        if g.paved>0. {
            let old=frame.picture.road_age;
            let axes=nat_axes(g.n);
            let scan=nat_scan_on(NAT_ASPHALT,axes,fine(g.p),g.dx,g.dy,NatPatch(vec2f(0.),vec2f(0.),0.));
            let own=nat_scan(NAT_ASPHALT);
            let tone=dot(scan.ratio,vec3f(0.2126,0.7152,0.0722));
            let col=mix(vec3f(0.030,0.031,0.034),vec3f(0.092,0.0925,0.093),old)*mix(1.,tone,0.4+0.6*old);
            let sl=2.*scan.slope*(frame.picture.road_stone_height/own.rise)*mix(0.6,1.,old);
            layer=nat_mix(layer,NatLayer(col,0.92,sl,clamp(0.55+0.75*scan.height,0.6,1.),1.,0.),nat_asphalt_ends(g));
        }
    }
    if soil>0.001 {
        let loose=nat_bed_soil(g,d,mix(g.p,g.label,step(0.5,g.label_fit)));
        if soil<0.999 { layer=nat_mix(layer,loose,soil); } else { layer=loose; }
    }
    let swash_soil=g.soil*(1.-g.paved);
    let shore_wick=swash_soil*smoothstep(-0.05,0.,g.water)*saturate(0.85-0.25*d.n);
    let wet_pore=clamp(max(g.wet,shore_wick),0.,1.);
    if wet_pore>0. {
        let cap_wet=nat_dust(wet_pore,low,0.35*swash_soil*smoothstep(0.1,0.9,wet_pore));
        layer.color*=mix(vec3f(1.),NAT_WET,(1.-exp(-4.*cap_wet))*(1./0.981684));
    }
    layer.slope*=1.-0.35*wet_pore;
    layer.slope+=nat_scarp(g,d,soil);
    if g.snow>0.001 {
        layer.color=mix(layer.color,NAT_OLD_SNOW,g.snow);
    }
    let bend=layer.slope-g.n*dot(g.n,layer.slope);
    let n=normalize(g.n-bend*min(1.,1.6/max(1e-4,length(bend))));
    var m=material(clamp(layer.color,vec3f(0.),vec3f(0.95)),layer.rough,0.,n);
    m.porous=smoothstep(0.5,0.85,layer.rough);
    m.outer=g.n;
    m.open=layer.open;
    m.sun=layer.sun;
    m.kind=SURFACE_GROUND;
    return m;
}
