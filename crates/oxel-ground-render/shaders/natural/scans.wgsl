// The direct view and close glass share the same scans and coordinates.
struct NatLayer {
    color: vec3f,
    rough: f32,
    slope: vec3f,
    open: f32,
    sun: f32,
    beyond: f32, // as in `NatHit`
}

// Scans of real ground, see `scans.rs`. Each holds colour over its mean colour, height and slope,
// so the colours above stay what the ground has on average, near and far.
const NAT_GRAVEL=0;
const NAT_SANDY=1;
const NAT_EARTH=2;
const NAT_MUDDY=3;
const NAT_ROCK=4;
const NAT_ASPHALT=5;
const NAT_WET=vec3f(0.41,0.37,0.34);
// Three bits for the eight nonzero shares of road, two for dampness.
// A zero share uses the surrounding rock or soil instead.
fn nat_road_pattern(coverage:f32,wet:f32)->u32 {
    let area=u32(round(8.*coverage))-1u;
    return u32(NAT_ASPHALT+1) | (area<<3u) | (u32(round(3.*wet))<<6u);
}
/// Deviation of the heights of a scan, whose range is 1.
const NAT_DEVIATES=0.15;
struct NatScan {
    turn: vec2f,   // whole tiles in 9 m along both axes: how wide it is and how it lies
    rise: f32,     // metres from its lowest to its highest point
    mean: f32,     // mean height, 0 to 1
    rough: f32,    // deviation of its slope
}
fn nat_scan(id:i32)->NatScan {
    // Tiles are 2.8, 2.5, 1.5, 1.3, 2.8 and 2.0 m wide, as the real ones were.
    switch id {
        case 0 { return NatScan(vec2f(3.,1.),0.034,0.56,0.55); }
        case 1 { return NatScan(vec2f(2.,3.),0.012,0.45,0.20); }
        case 2 { return NatScan(vec2f(6.,1.),0.016,0.39,0.38); }
        case 3 { return NatScan(vec2f(6.,3.),0.034,0.54,0.54); }
        case 4 { return NatScan(vec2f(1.,3.),0.05,0.58,0.30); }
        default { return NatScan(vec2f(4.,2.),0.003,0.63,0.13); }
    }
}
/// Which two parts of a scan a place shows, and how much of the second one. The eye finds a tile
/// that repeats, so each patch of ground takes another part (after I. Quilez).
struct NatPatch { one:vec2f, two:vec2f, share:f32 }
fn nat_patch(q:vec3f)->NatPatch {
    let l=1.7*noise_at(q,4,vec3f(5.,17.,29.)).w;
    let f=fract(l);
    let odd=floor(l+0.5);
    let even=floor(l);
    let hash=vec2f(0.754878,0.569840);
    // Between two whole numbers one of them is the nearest and the other the lowest or its neighbour.
    let other=select(even,even+1.,f<0.5);
    return NatPatch(fract(odd*hash),fract(other*hash),0.5*smoothstep(0.7,1.,2.*min(f,1.-f)));
}
fn nat_turned(turn:vec2f, p:vec2f)->vec2f {
    return vec2f(turn.x*p.x-turn.y*p.y,turn.y*p.x+turn.x*p.y)*(1./9.);
}
struct NatScanned { ratio:vec3f, height:f32, slope:vec2f }
/// A scan on a plane. `wider` shows it that many times as large, on coordinates that repeat
/// every `9*wider` m.
fn nat_scanned(id:i32, q:vec2f, dx:vec2f, dy:vec2f, at:NatPatch)->NatScanned {
    let turn=nat_scan(id).turn;
    let uv=nat_turned(turn,q);
    // The scan is resolved on the final pixel grid. A balanced render has
    // wider input pixels, not coarser material. Scale both anisotropic axes.
    let ux=nat_turned(turn,dx)/max(1.,frame.sampling.z);
    let uy=nat_turned(turn,dy)/max(1.,frame.sampling.w);
    var c=textureSampleGrad(packs,pack_sampler,uv+at.one,id,ux,uy);
    var s=textureSampleGrad(packs,pack_sampler,uv+at.one,6+id/2,ux,uy);
    if at.share>0. {
        c=mix(c,textureSampleGrad(packs,pack_sampler,uv+at.two,id,ux,uy),at.share);
        s=mix(s,textureSampleGrad(packs,pack_sampler,uv+at.two,6+id/2,ux,uy),at.share);
    }
    let own=4.*(select(s.xy,s.zw,(id&1)==1)-0.5);
    // Back from the axes of the scan.
    let back=normalize(turn);
    return NatScanned(4.*c.rgb*c.rgb,c.a,vec2f(back.x*own.x+back.y*own.y,back.x*own.y-back.y*own.x));
}
struct NatOn { ratio:vec3f, height:f32, slope:vec3f }
/// The same on any surface, from up to three sides by `axes`, which add up to one.
fn nat_scan_on(id:i32, axes:vec3f, q:vec3f, dx:vec3f, dy:vec3f, at:NatPatch)->NatOn {
    var r=NatOn(vec3f(0.),0.,vec3f(0.));
    if axes.y>0. {
        let s=nat_scanned(id,q.xz,dx.xz,dy.xz,at);
        r=NatOn(axes.y*s.ratio,axes.y*s.height,axes.y*vec3f(s.slope.x,0.,s.slope.y));
    }
    if axes.x>0. {
        let s=nat_scanned(id,q.zy+vec2f(0.71,0.38),dx.zy,dy.zy,at);
        r=NatOn(r.ratio+axes.x*s.ratio,r.height+axes.x*s.height,r.slope+axes.x*vec3f(0.,s.slope.y,s.slope.x));
    }
    if axes.z>0. {
        let s=nat_scanned(id,q.xy+vec2f(0.32,0.97),dx.xy,dy.xy,at);
        r=NatOn(r.ratio+axes.z*s.ratio,r.height+axes.z*s.height,r.slope+axes.z*vec3f(s.slope.x,s.slope.y,0.));
    }
    return r;
}
/// Lumps wider than this can be pressed flat, metres. Grains below it stay grains.
const NAT_LUMPS=0.03;
fn nat_lumps_flat(id:i32, q:vec2f, at:NatPatch)->vec2f {
    let turn=nat_scan(id).turn;
    let uv=nat_turned(turn,q);
    let level=log2(NAT_LUMPS*length(turn)*(2048./9.));
    var s=textureSampleLevel(packs,pack_sampler,uv+at.one,6+id/2,level);
    if at.share>0. { s=mix(s,textureSampleLevel(packs,pack_sampler,uv+at.two,6+id/2,level),at.share); }
    let own=4.*(select(s.xy,s.zw,(id&1)==1)-0.5);
    let back=normalize(turn);
    return vec2f(back.x*own.x+back.y*own.y,back.x*own.y-back.y*own.x);
}
/// The part of the slope of `nat_scan_on` that belongs to lumps.
fn nat_lumps_on(id:i32, axes:vec3f, q:vec3f, at:NatPatch)->vec3f {
    var slope=vec3f(0.);
    if axes.y>0. { let s=nat_lumps_flat(id,q.xz,at); slope=axes.y*vec3f(s.x,0.,s.y); }
    if axes.x>0. { let s=nat_lumps_flat(id,q.zy+vec2f(0.71,0.38),at); slope+=axes.x*vec3f(0.,s.y,s.x); }
    if axes.z>0. { let s=nat_lumps_flat(id,q.xy+vec2f(0.32,0.97),at); slope+=axes.z*vec3f(s.x,s.y,0.); }
    return slope;
}
fn nat_axes(n:vec3f)->vec3f {
    let sq=n*n;
    let axes=max(sq*sq*sq-0.004,vec3f(0.));
    return axes/max(1e-6,dot(axes,vec3f(1.)));
}
fn nat_blotches(id:i32, p:vec2f, dx:vec2f, dy:vec2f, warp:vec2f)->vec3f {
    let a=textureSampleGrad(packs,pack_sampler,p*(1./16.)+warp,id,dx*(1./16.),dy*(1./16.)).rgb;
    // Rotate the next octave. Its deposits do not run through the same
    // places as the gravel and lumps of the first one.
    let turn=mat2x2f(vec2f(1.,0.5),vec2f(-0.5,1.));
    let b=textureSampleGrad(packs,pack_sampler,turn*p*(1./128.)+0.37-0.31*warp,
        id,turn*dx*(1./128.),turn*dy*(1./128.)).rgb;
    return mix(vec3f(1.),4.*a*a,0.34)*mix(vec3f(1.),4.*b*b,0.29);
}

/// Broad blotches projected from the same sides as the grains. The slowly
/// changing chart breaks tile repetitions without a hard edge at a patch.
fn nat_broad(id:i32, axes:vec3f, q:vec3f, dx:vec3f, dy:vec3f)->vec3f {
    let p=coarse(q);
    let a=dx/max(1.,frame.sampling.z);
    let b=dy/max(1.,frame.sampling.w);
    let wide=max(length(dx),length(dy));
    let shim=0.125*(1.-smoothstep(2.,12.,wide))*noise_at(q,7,vec3f(2.,17.,11.)).xz;
    var colour=vec3f(0.);
    if axes.y>0. { colour=axes.y*nat_blotches(id,p.xz,a.xz,b.xz,shim); }
    if axes.x>0. { colour+=axes.x*nat_blotches(id,p.zy,a.zy,b.zy,shim); }
    if axes.z>0. { colour+=axes.z*nat_blotches(id,p.xy,a.xy,b.xy,shim); }
    return colour;
}

/// Sand-sized texture, fading out where a pixel spans many grains.
fn nat_grain(q:vec3f, pixel:f32)->vec4f {
    if pixel>=0.015 { return vec4f(0.); }
    var n=vec4f(0.);
    for(var k=-6;k<=-4;k++) {
        let seen=smoothstep(0.6,1.8,CELL*exp2(f32(k))/pixel);
        if seen>0. { n+=0.6*seen*noise_at(q,k,vec3f(23.)); }
    }
    return n;
}

fn nat_tuft(label:vec3f,footprint:f32)->vec4f {
    var tuft=vec4f(0.);
    for(var k=0;k>=-5;k--) {
        let near=smoothstep(0.75,2.25,CELL*exp2(f32(k))/footprint);
        if near<=0. { break; }
        tuft+=near*exp2(0.25*f32(k))*noise_at(label,k,vec3f(27.,5.,2.));
    }
    return tuft;
}
