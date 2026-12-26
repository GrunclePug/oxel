// Measured colours on resolved relief. The simulation stores one value per
// 14 cm, and far less in the distance. This shader continues the surface down
// to the pixel: octaves of noise between the mesh spacing and the pixel width
// break up material borders without changing their average, bend the normal and
// shade the hollows. Close to the eye, stones and tyre prints gain real depth.
const NAT_STONE=vec3f(0.183,0.166,0.144);
const NAT_SAND=vec3f(0.364,0.238,0.123);
const NAT_DIRT=vec3f(0.157,0.086,0.045);
const NAT_MUD=vec3f(0.088,0.050,0.029);
const NAT_WET=vec3f(0.41,0.37,0.34);

/// Bumps per metre of height, for a bump of the size that thin snow leaves bare.
const NAT_LUMP=125.;

struct NatDetail {
    n: f32,       // resolved part of a unit-variance field
    known: f32,   // variance of that part
    slope: vec3f, // for a relief with unit slope per octave
    rises: vec3f, // change of n per metre
}
/// Every octave narrower than the mesh spacing and wider than a pixel.
fn nat_detail(q:vec3f, spacing:f32, pixel:f32, shift:vec3f, tilt:f32)->NatDetail {
    let top=log2(spacing*1.7/CELL);
    let low=log2(max(pixel*0.9,0.0025)/CELL);
    let first=i32(floor(top));
    let count=select(select(8,5,frame.settings.y<1.5),3,frame.settings.y<0.5);
    var out=NatDetail(0.,0.,vec3f(0.),vec3f(0.));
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
    return 1./(1.+exp(-t*inverseSqrt(max(0.012,1.-part*part*d.known))));
}

struct NatRelief {
    axes: vec3f,
    dx: vec3f,
    dy: vec3f,
    height: vec2f, // full range of soil lumps and of stones
    stones: f32,   // how densely stones cover the surface
    prints: f32,
    mean: f32,
    veil: Veil,
}
struct NatHit {
    offset: vec3f,
    slope: vec3f,
    soil: f32,
    stone: f32,
    tone: f32,
    open: f32, // sky visible from the point
    sun: f32,
    mark: f32,
    beyond: f32, // metres from the triangle to the point along the line of sight
}
// One 2.5 m tile holds soil height, stone height, burial rank and stone tone.
// The rotation repeats every 9 m along both axes.
fn nat_tile(q:vec2f, dx:vec2f, dy:vec2f, stones:f32)->vec4f {
    let m=mat2x2f(vec2f(2.,-3.),vec2f(3.,2.))*(1./9.);
    let t=textureSampleGrad(packs,pack_sampler,m*q,0,m*dx,m*dy);
    let raised=max(0.,t.g*min(1.,stones*2.45)-(1.-stones)*(2.1*t.b+0.025));
    let cover=smoothstep(0.012,0.095,raised);
    return vec4f(t.r,raised,cover,cover*min(1.,t.a/max(t.g,1./255.)));
}
fn nat_tiles(f:NatRelief, q:vec3f)->vec4f {
    var d=vec4f(0.);
    if f.axes.y>0. { d+=f.axes.y*nat_tile(q.xz,f.dx.xz,f.dy.xz,f.stones); }
    if f.axes.x>0. { d+=f.axes.x*nat_tile(q.zy+vec2f(0.71,0.38),f.dx.zy,f.dy.zy,f.stones); }
    if f.axes.z>0. { d+=f.axes.z*nat_tile(q.xy+vec2f(0.32,0.97),f.dx.xy,f.dy.xy,f.stones); }
    return d;
}
fn nat_height(f:NatRelief, q:vec3f, p:vec3f)->f32 {
    let h=dot(f.height,nat_tiles(f,q).rg)-f.mean;
    if f.prints==0. { return h; }
    return nat_pressed(h,print_under(f.veil,p.xz,f.dx.xz,f.dy.xz));
}
/// What pressed a print flattened the lumps and sank the stones there.
fn nat_pressed(h:f32, print:vec2f)->f32 { return h*(1.-0.85*min(1.,1.4*print.y))+print.x; }
/// Follow the view ray into the relief, then light what it meets.
fn nat_trace(g:Ground, f:NatRelief, label:vec3f, near:f32)->NatHit {
    let q=fine(label);
    let nv=max(dot(g.n,g.view),0.02);
    // Metres along the line of sight for each metre of height.
    let slant=near/max(0.2,nv);
    let along=(g.view-g.n*nv)*slant;
    let top=f.height.x+f.height.y-f.mean+f.veil.span.y;
    let bottom=-f.mean-f.veil.span.x;
    var at=0.;
    if near>0.001 {
        // A boot goes much deeper than a lug.
        let steps=select(10,18,frame.settings.y>1.5)+i32(min(14.,120.*max(0.,top-bottom-0.05)));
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
        for(var i=0;i<3;i++) {
            let h=mix(above,below,clamp(over/max(1e-7,over-under),0.2,0.8));
            let e=h-nat_height(f,q+along*h,g.p+along*h);
            if e>0. { above=h; over=e; } else { below=h; under=e; }
        }
        at=mix(above,below,clamp(over/max(1e-7,over-under),0.,1.));
    }
    var r:NatHit;
    r.offset=along*at;
    r.beyond=max(0.,-at*slant);
    let here=q+r.offset;
    let p=g.p+r.offset;
    let tile=nat_tiles(f,here);
    let print=print_under(f.veil,p.xz,f.dx.xz,f.dy.xz);
    let h=nat_pressed(dot(f.height,tile.rg)-f.mean,print);
    r.soil=tile.r;
    r.stone=tile.b;
    r.tone=tile.a/max(tile.b,0.001);
    r.mark=print.y*f.prints;
    let e=max(0.0027,g.pixel*0.6);
    let a=g.n.x/(1.+g.n.y);
    let t=vec3f(1.-a*g.n.x,-g.n.x,-a*g.n.z);
    let b=cross(t,g.n);
    let z=vec4f(nat_height(f,here+e*t,p+e*t),nat_height(f,here-e*t,p-e*t),
                nat_height(f,here+e*b,p+e*b),nat_height(f,here-e*b,p-e*b));
    let slope=(z.xz-z.yw)*(0.5/e);
    r.slope=t*slope.x+b*slope.y;
    let valley=max(0.,dot(z,vec4f(0.25))-h)/e;
    let depth=max(0.,-h)/max(0.002,top-bottom);
    r.open=1.-clamp(0.5*valley+0.7*depth,0.,0.6);
    r.sun=1.;
    let nl=dot(g.n,frame.sun.xyz);
    if near>0. && nl>0.02 {
        let ray=(frame.sun.xyz-g.n*nl)/max(0.16,nl);
        let rise=max(0.,top-h);
        var hidden=0.;
        for(var i=1;i<=5;i++) {
            let s=rise*f32(i*i)*0.036;
            let gap=nat_height(f,here+ray*s,p+ray*s)-(h+s);
            hidden=max(hidden,smoothstep(0.0003,0.002+0.2*s,gap));
            if hidden>=1. { break; }
        }
        r.sun=1.-0.92*hidden*near;
    }
    return r;
}

struct NatLayer {
    color: vec3f,
    rough: f32,
    slope: vec3f,
    open: f32,
    sun: f32,
    beyond: f32, // as in `NatHit`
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
        let seen=smoothstep(0.6,2.,l/g.pixel);
        if seen<=0. { continue; }
        let t=textureSampleLevel(noise_volume,pack_sampler,((bent+base)/l+vec3f(5.,11.*f32(k),3.))*(1./32.),0.);
        band+=seen*t.w*exp2(0.35*f32(k));
        // Beds weather into flat faces above sharp undercuts.
        ledge+=seen*(t.y*0.5+0.8*smoothstep(0.35,1.5,t.y));
        weight+=exp2(0.35*f32(k));
    }
    band/=max(weight,1e-3)*0.55;
    let host=mix(vec3f(0.185,0.098,0.056),vec3f(0.36,0.30,0.245),g.hardness);
    let iron=mix(vec3f(1.12,0.95,0.84),vec3f(0.93,0.97,0.99),smoothstep(-1.1,1.1,band));
    var color=host*iron*(1.+0.2*band*(0.35+0.65*steep))*(1.+0.12*d.n);
    color=mix(color,vec3f(0.075,0.05,0.036),g.joints*(0.25+0.5*smoothstep(0.2,1.6,-d.n)));
    let slope=d.slope*(0.11+0.07*steep+0.09*g.joints)+vec3f(0.125,1.,0.0625)*ledge*(0.06+0.34*steep);
    let open=clamp(1.+0.22*min(0.,d.n+0.35*ledge*steep),0.45,1.);
    return NatLayer(color,mix(0.8,0.92,g.joints),slope,open,1.,0.);
}
fn nat_asphalt(g:Ground)->NatLayer {
    var n=vec4f(0.);
    for(var k=-5;k<=-3;k++) {
        let seen=smoothstep(0.7,2.,CELL*exp2(f32(k))/g.pixel);
        if seen>0. { n+=seen*noise_at(g.p,k,vec3f(17.)); }
    }
    let worn=noise_at(g.p,3,vec3f(4.)).w;
    return NatLayer(vec3f(0.047,0.048,0.05)*(1.+0.2*n.w+0.1*worn),0.9,0.13*n.xyz,1.,1.,0.);
}
/// Loose soil in its own moving chart.
fn nat_soil(g:Ground, d:NatDetail, label:vec3f)->NatLayer {
    let m=g.mineral;
    // Anisotropic filtering resolves the tile along its narrower footprint.
    let sharp=max(min(length(g.dx),length(g.dy)),0.125*max(length(g.dx),length(g.dy)));
    let near=(1.-smoothstep(5.,11.,g.range))*(1.-smoothstep(0.004,0.02,sharp))*(1.-smoothstep(0.004,0.03,g.water));
    // Neighbouring materials interlock instead of fading into each other.
    let k=select(1,0,g.spacing<0.2);
    let a=noise_at(label,k-2,vec3f(3.,7.,1.)).w;
    let b=noise_at(label,k-1,vec3f(13.,2.,21.)).w;
    var share=m*exp(vec4f(1.3*a+0.9*b,0.9*d.n-0.5*b,-0.9*a+0.5*d.n,-1.1*b-0.6*d.n)*(1.-smoothstep(0.,1.,g.pixel*6.)));
    share/=max(1e-6,dot(share,vec4f(1.)));
    let gravel=share.x;
    let fines=max(1e-4,1.-gravel);
    var ground=share.y*NAT_SAND+share.z*NAT_DIRT+share.w*NAT_MUD;

    let patchy=noise_at(label,5,vec3f(9.)).w;
    let broad=noise_at(label,8,vec3f(2.)).w;
    let tint=1.+0.07*patchy+0.09*broad;

    var out=NatLayer(ground/fines,0.93,vec3f(0.),1.,1.,0.);
    let lumps=dot(share,vec4f(0.012,0.0035,0.017,0.013))*(1.-0.6*g.packed)*(1.-0.35*g.wet);
    var hit:NatHit;
    hit.open=1.;
    hit.sun=1.;
    // A pixel wider than the stones keeps their average cover and colour.
    let mean_cover=clamp(gravel*(1.42-0.5*gravel),0.,1.);
    hit.stone=mean_cover;
    hit.tone=0.46;
    hit.soil=0.5;
    let resolved=1.-smoothstep(0.006,0.03,sharp);
    let pressed=print_in_ground(print_veil(g.p.xz));
    if resolved>0. {
        var f:NatRelief;
        let sq=g.n*g.n;
        let axes=max(sq*sq*sq-0.004,vec3f(0.));
        f.axes=axes/max(1e-6,dot(axes,vec3f(1.)));
        f.dx=g.dx;
        f.dy=g.dy;
        f.stones=pow(clamp(gravel*1.1,0.,1.),0.72);
        f.height=vec2f(lumps,0.03*smoothstep(0.,0.1,gravel)*(1.-0.45*g.packed));
        f.veil=pressed;
        f.prints=select(0.,1.,f.veil.relief+f.veil.mark>0.);
        f.mean=dot(f.height,vec2f(0.5,0.2*gravel));
        let seen=nat_trace(g,f,label,near);
        hit=seen;
        hit.stone=mix(mean_cover,seen.stone,resolved);
        hit.tone=mix(0.46,seen.tone,resolved);
        hit.open=mix(1.,seen.open,resolved);
        hit.sun=mix(1.,seen.sun,resolved);
        hit.slope=seen.slope*resolved;
        hit.beyond=seen.beyond*resolved;
        hit.soil=mix(0.5,seen.soil,resolved);
    } else {
        hit.mark=print_under(pressed,g.p.xz,g.dx.xz,g.dy.xz).y;
    }
    // Beyond what is traced, prints shade themselves on average.
    let afar=print_afar(g.p.xz,g.dx.xz,g.dy.xz,false);
    hit.mark+=afar.x;
    hit.sun*=1.-0.92*(1.-near)*print_shade(afar.y,dot(g.n,frame.sun.xyz));
    // Wind ripples need dry, loose, undisturbed sand.
    let windblown=smoothstep(0.55,0.95,share.y)*(1.-smoothstep(0.1,0.5,g.wet))*(1.-smoothstep(0.05,0.25,g.packed))
        *(1.-smoothstep(0.01,0.05,abs(g.rut)))*smoothstep(0.7,0.92,g.n.y)*(1.-smoothstep(0.012,0.045,g.pixel))*g.label_fit;
    var ripple=vec3f(0.);
    if windblown>0. {
        let q=fine(label);
        let warp=noise_at(label,1,vec3f(1.)).w*0.55+noise_at(label,0,vec3f(8.)).w*0.22;
        // 70 and 24 whole waves per 9 m along the two axes.
        let phase=(70.*q.x+24.*q.z)*(6.2831853/9.)+3.4*warp;
        let crest=sin(phase+0.55*sin(phase));
        let strength=windblown*(0.55+0.45*clamp(0.5+0.5*patchy,0.,1.));
        ripple=vec3f(0.946,0.,0.324)*crest*0.2*strength;
        out.open*=1.-0.07*strength*(1.+cos(phase));
    }
    let grain=nat_grain(label,g.pixel);
    let stone_rgb=mix(vec3f(0.118,0.098,0.079),mix(vec3f(0.29,0.255,0.215),vec3f(0.27,0.185,0.125),fract(hit.tone*7.3)),hit.tone);
    let cover=clamp(hit.stone,0.,1.);
    let earth=out.color*tint*(1.+0.13*grain.w+0.34*(hit.soil-0.5)+0.10*d.n);
    out.color=mix(earth,stone_rgb*(1.+0.08*grain.w),cover);
    // Traffic crushes lumps, presses out air and leaves a darker, smoother face.
    let polish=clamp(0.75*hit.mark+0.35*g.packed,0.,1.);
    out.color*=1.-0.2*polish;
    out.rough=mix(0.94-0.14*polish,0.78,cover);
    let calm=1.-0.65*max(g.packed,min(1.,1.4*hit.mark));
    out.slope=hit.slope+ripple+0.05*grain.xyz*calm+
        d.slope*dot(share,vec4f(0.05,0.013,0.042,0.03))*calm;
    out.open*=hit.open*clamp(1.+0.09*min(0.,d.n),0.7,1.);
    out.sun=hit.sun;
    out.beyond=hit.beyond;
    return out;
}
/// Sand-sized texture, fading out where a pixel spans many grains.
fn nat_grain(q:vec3f, pixel:f32)->vec4f {
    var n=vec4f(0.);
    for(var k=-6;k<=-4;k++) {
        let seen=smoothstep(0.6,1.8,CELL*exp2(f32(k))/pixel);
        if seen>0. { n+=0.6*seen*noise_at(q,k,vec3f(23.)); }
    }
    return n;
}
/// Snow of 550 kg/m³. Fresh snow has 150.
const NAT_OLD_SNOW=vec3f(0.60,0.68,0.735);
// Low plants and crowns from above. `oxel_planet::cover` has the same, so that ground has
// one colour near by and from an orbit.
const NAT_GREEN=vec3f(0.060,0.088,0.027);
const NAT_STRAW=vec3f(0.215,0.165,0.085);
const NAT_MOSS=vec3f(0.050,0.066,0.018);
const NAT_LITTER=vec3f(0.095,0.060,0.034);
const NAT_CROWNS=vec3f(0.040,0.062,0.026);
/// A mat of low plants: tufts, with the soil's own lumps gone below them.
fn nat_turf(g:Ground, d:NatDetail, label:vec3f)->NatLayer {
    let patchy=noise_at(label,4,vec3f(6.,2.,19.)).w;
    let broad=noise_at(label,7,vec3f(15.,3.,8.)).w;
    // Each kind stands in groups between the others.
    let seen=1.-smoothstep(0.,1.,g.pixel*0.5);
    var share=g.turf*exp(seen*vec4f(0.9*patchy,0.8*broad,-0.9*patchy+0.5*broad,-0.8*broad));
    share/=max(dot(share,vec4f(1.)),1e-5);
    var tuft=vec4f(0.);
    for(var k=-5;k<=0;k++) {
        let near=smoothstep(0.6,1.8,CELL*exp2(f32(k))/g.pixel);
        if near>0. { tuft+=near*exp2(0.25*f32(k))*0.75*noise_at(label,k,vec3f(27.,5.,2.)); }
    }
    let open=clamp(1.+0.3*tuft.w,0.35,1.);
    let color=mat4x3f(NAT_GREEN,NAT_STRAW,NAT_MOSS,NAT_LITTER)*share*(1.+0.10*patchy+0.12*broad)*clamp(1.+0.28*tuft.w,0.3,2.);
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
    if lost<=0. { return r; }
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
    let grain=nat_grain(label,g.pixel);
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
    f.veil=print_in_snow(print_veil(g.p.xz),g.snow_depth);
    f.prints=1.;
    f.dx=g.dx;
    f.dy=g.dy;
    var hit:NatHit;
    hit.open=1.;
    hit.sun=1.;
    let near=(1.-smoothstep(5.,11.,g.range))*(1.-smoothstep(0.004,0.02,g.pixel));
    let resolved=1.-smoothstep(0.02,0.05,g.pixel);
    if resolved*(f.veil.relief+f.veil.mark)>0. {
        hit=nat_trace(g,f,label,near);
        hit.slope*=resolved;
        hit.beyond*=resolved;
        hit.open=mix(1.,hit.open,resolved);
    } else {
        hit.mark=print_under(f.veil,g.p.xz,g.dx.xz,g.dy.xz).y;
    }
    let afar=print_afar(g.p.xz,g.dx.xz,g.dy.xz,true);
    hit.mark+=afar.x;
    hit.sun*=1.-0.92*(1.-near)*print_shade(afar.y,dot(g.n,frame.sun.xyz));
    hit.sun*=1.-0.92*rut.shade;
    color*=1.-0.13*hit.mark;
    let slope=(d.slope*0.028+drift*0.03+0.035*grain.xyz)*(1.-0.8*max(ice,even))*(1.-0.6*hit.mark)
        +hit.slope+rut.slope;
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
    return g.snow_depth*g.n.y/max(0.2,dot(g.n,g.view))*(1.-smoothstep(1.,2.,g.pixel/max(1e-6,g.snow_depth)));
}
/// The ground there. Its label is that of the soil already, without the snow on it.
fn nat_below(g:Ground, down:f32)->Ground {
    var b=g;
    b.p-=g.view*down;
    b.label+=b.p-g.p+vec3f(0.,min(g.snow_depth,down*g.view.y),0.);
    return b;
}
fn style_ground(g:Ground)->Material {
    // One field decides which spots are raised. Snow and soil settle in the
    // hollows, and rock shows on the bumps.
    let d=nat_detail(g.p,g.spacing,g.pixel,vec3f(0.),-0.12);
    let low=NatDetail(-d.n,d.known,-d.slope,-d.rises);
    let soil=nat_cover(g.soil,low);
    var bare=low;
    if g.snow>0.001 && g.snow<0.999 {
        // Snow fills a print first, and nothing sticks out of its flat face.
        let v=print_in_ground(print_veil(g.p.xz));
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
            below=nat_detail(under.p,g.spacing,g.pixel,vec3f(0.),-0.12);
        }
    }
    var layer:NatLayer;
    if soil<0.999 {
        layer=nat_rock(under,below);
        if g.paved>0. { layer=nat_mix(layer,nat_asphalt(under),smoothstep(0.35,0.65,g.paved)); }
    }
    if soil>0.001 && snow<0.999 {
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
    // Water fills the pores before it stands on the surface.
    layer.color*=mix(vec3f(1.),NAT_WET,g.wet);
    var mat=0.;
    let grown=dot(g.turf,vec4f(1.));
    if grown>0.004 && snow<0.999 {
        // They grow where the soil is, in the hollows. Tyres and boots press them flat and
        // bare the soil under many.
        let at=print_under(print_in_ground(print_veil(g.p.xz)),g.p.xz,g.dx.xz,g.dy.xz).y
            +print_afar(g.p.xz,g.dx.xz,g.dy.xz,false).x;
        let left=(1.-0.7*saturate(at))*(1.-smoothstep(0.02,0.08,abs(g.rut)))*(1.-smoothstep(0.02,0.15,g.water));
        mat=nat_cover(min(grown,1.)*left,low);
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
    let open=1.-smoothstep(0.002,0.012,g.water);
    // Drops beat it rough, see below.
    var film=0.85*smoothstep(mix(0.85,0.985,wide),1.,g.wet)*open*(1.-g.rained)*(1.-mat);
    layer.rough=mix(layer.rough,0.27,film);
    if g.rained>0. {
        // What rain has filled to the top shines, near and far. The film goes up and down
        // with the crumbs, whose slopes are 0.3 to 0.6 in a field, and less on a track or
        // on rock. So it glints and does not mirror. `water_stands` fills the hollows.
        let shut=g.rained*smoothstep(mix(0.85,0.985,coarse),1.,g.fills)*open;
        let even=max(smoothstep(0.2,0.7,g.packed),1.-g.soil);
        layer.rough=mix(layer.rough,min(layer.rough,mix(0.72,0.45,even)),shut);
        film=max(film,shut);
    }
    layer.slope*=(1.-0.35*g.wet)*(1.-0.4*film);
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
    m.outer=g.n;
    m.open=layer.open;
    m.sun=layer.sun;
    // Drops burst on what is hard or wet, and sink into the rest.
    m.burst=max(0.4,film)*(1.-snow)*open;
    m.kind=SURFACE_GROUND;
    return m;
}
