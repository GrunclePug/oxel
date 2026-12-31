// Asphalt: stones in bitumen that traffic has worn free, cracks, patches, and an edge that
// crumbles into the verge. Paint lies in a thin film on the stones and leaves them first.

/// Share of a point that is asphalt. The mesh knows its edge to a cell, and chips break
/// out of it.
fn nat_asphalt_ends(g:Ground)->f32 {
    if g.paved>=0.999 { return 1.; }
    let chips=0.5*noise_at(g.p,-1,vec3f(31.)).w+0.35*noise_at(g.p,1,vec3f(7.)).w;
    let soft=max(0.05,min(0.5,g.pixel/(2.*CELL)));
    return smoothstep(0.5-soft,0.5+soft,g.paved+frame.picture.road_broken_edge*chips);
}
/// How far away in metres a line is that wanders over the ground, `size` metres from bend
/// to bend. It is where a field of noise is zero.
fn nat_crack(q:vec3f, k:i32, shift:vec3f)->f32 {
    let n=noise_at(q,k,shift);
    return abs(n.w)*CELL*exp2(f32(k))/max(0.35,length(n.xyz));
}
fn nat_bitumen(age:f32)->vec3f {
    return mix(vec3f(0.030,0.031,0.034),vec3f(0.092,0.0925,0.093),age);
}
fn nat_asphalt(g:Ground)->NatLayer {
    return nat_asphalt_on(g,nat_patch(g.p));
}
fn nat_asphalt_on(g:Ground,offsets:NatPatch)->NatLayer {
    var on:Marks;
    if g.n.y>0.43 { on=marks_at(g.p,g.dx,g.dy); }
    let near=1.-smoothstep(0.0015,0.005,g.pixel);
    let broad=noise_at(g.p,5,vec3f(4.)).w;
    let worn=noise_at(g.p,3,vec3f(4.)).w;
    let blot=noise_at(g.p,1,vec3f(27.)).w;

    // Aged bitumen is grey, and its stones stand out of it. A young patch is still black.
    let old=frame.picture.road_age*(1.-0.8*on.patched);
    var color=nat_bitumen(old);
    color*=1.+old*(0.08*broad+0.07*worn+0.05*blot);
    // Stones and grit as they were scanned. New asphalt still has bitumen on them.
    let axes=nat_axes(g.n);
    let scan=nat_scan_on(NAT_ASPHALT,axes,fine(g.p),g.dx,g.dy,offsets);
    let own=nat_scan(NAT_ASPHALT);
    let tops=scan.height-own.mean;
    // The scanned road had earth on it, so only its light and dark count.
    let tone=dot(scan.ratio*nat_broad(NAT_ASPHALT,axes,g.p,g.dx,g.dy),vec3f(0.2126,0.7152,0.0722));
    color*=mix(1.,tone,0.4+0.6*old);
    var slope=2.*scan.slope*(frame.picture.road_stone_height/own.rise)*mix(0.6,1.,old);
    let grain=nat_grain(g.p,g.pixel);
    color*=1.+0.06*grain.w;
    var open=clamp(0.55+0.75*scan.height,0.6,1.);
    var rough=0.92;

    // Frost and wheels crack what is old, in places. Some of the wide ones are sealed.
    let bend=0.05*vec3f(blot,0.,noise_at(g.p,1,vec3f(55.)).w)
        +0.012*vec3f(noise_at(g.p,-1,vec3f(3.)).w,0.,noise_at(g.p,-1,vec3f(61.)).w);
    let tired=old*min(1.,frame.picture.road_cracks)
        *smoothstep(0.2,1.1,noise_at(g.p,6,vec3f(19.)).w+0.35*worn+0.6*(frame.picture.road_cracks-1.));
    var seam=on.seam;
    if tired>0. {
        let wide=max(g.pixel,0.0005);
        let first=nat_crack(g.p+bend,4,vec3f(71.));
        let sealed=frame.picture.road_sealed_cracks*smoothstep(0.1,0.3,noise_at(g.p,7,vec3f(83.)).w);
        let gap=0.5*frame.picture.road_crack_width*tired*(0.6+0.4*grain.w*near+0.4*smoothstep(-1.,1.,blot));
        var crack=marks_stripe(first,gap,wide)*(1.-sealed);
        // Smaller ones branch off where it is worst.
        let worse=smoothstep(0.55,0.95,tired);
        if worse>0. {
            crack=max(crack,marks_stripe(nat_crack(g.p+bend,2,vec3f(13.)),0.3*frame.picture.road_crack_width*worse,wide));
        }
        color=mix(color,vec3f(0.016,0.013,0.010),crack);
        open*=1.-0.5*crack;
        seam=max(seam,sealed*marks_stripe(first+0.004*blot,0.021,max(wide,0.004)));
    }
    // Dust and washed in sand lie in the low places.
    let dusty=old*frame.picture.road_dust*smoothstep(-0.2,1.8,broad+0.4*worn+0.5*grain.w*near)*(1.-0.8*smoothstep(0.,0.25,tops));
    color=mix(color,vec3f(0.118,0.107,0.092),dusty);
    // Tar is smooth and black.
    color=mix(color,vec3f(0.017,0.017,0.019)*(1.+0.2*grain.w),seam);
    rough=mix(rough,0.62,seam);
    slope*=1.-0.8*seam;
    let oil=on.oil*smoothstep(-0.9,0.6,blot+0.4*noise_at(g.p,-1,vec3f(9.)).w);
    color*=1.-frame.picture.road_oil_spots*oil;
    rough=mix(rough,0.5,oil);

    if on.paint>0. {
        // It goes from the tops of the stones first, and in flakes where water got under.
        let flakes=0.75*noise_at(g.p,-2,vec3f(17.)).w+0.5*noise_at(g.p,0,vec3f(33.)).w
            +0.45*blot+0.6*grain.w*near-2.6*tops;
        let gone=frame.picture.road_paint_wear*(1.-on.left);
        let left=on.left/max(on.left+gone,1e-3);
        let edge=max(0.15,smoothstep(0.002,0.05,g.pixel)*1.6);
        let stays=smoothstep(-edge,edge,flakes-0.95*log(max(1e-3,gone)/max(1e-3,on.left)));
        let film=on.paint*mix(stays,left,smoothstep(0.02,0.15,g.pixel))*(1.-seam);
        // Rubber and dust have greyed what is left.
        let scuffed=frame.picture.road_paint_dirt*(0.10+0.22*smoothstep(-0.3,1.8,noise_at(g.p,2,vec3f(63.)).w+0.6*noise_at(g.p,-1,vec3f(5.)).w)
            +0.10*(1.-left));
        let dull=on.colour*(frame.picture.road_paint_brightness+0.05*worn+0.04*grain.w)*(1.-0.35*oil);
        color=mix(color,mix(dull,0.45*dull+vec3f(0.05,0.047,0.042),min(1.,scuffed*2.)),film);
        rough=mix(rough,frame.picture.road_paint_roughness,film);
        slope*=1.-0.55*film;
        open=mix(open,1.,0.6*film);
    }
    return NatLayer(color,rough,slope,open,1.,0.);
}
