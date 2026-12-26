// Thousands of copies of a few shapes, each made of small pieces that shrink
// away one by one where a pixel covers more than they are worth.
struct Coat {
    low: vec4f,    // colour below the first height, and that height in metres
    high: vec4f,   // colour above the second, and that
    mark: vec4f,   // colour of marks and the share of the grid that has one
    grid: vec4f,   // size of a mark around and along, brightness inside a crown, light let through over light sent back
    finish: vec4f, // roughness, 1 if the colour goes by the dice of a piece and not by height, 1 for sheets,
                   // what is cut out of a sheet: millimetres of a leaf and the share of its way that the
                   // sheet covers, or below zero shoots so many metres apart, a brush of them with 1 more
}
struct Joint {
    at: vec4f,     // its lower end, and the height on the shape that is there
    turn: vec4f,
    more: vec4f,   // height at its upper end, share of the pieces on it that are left
    bow: vec4f,    // along x and z, what it is set back there, and with each metre
}
struct PrevCrowdInstance {
    turn: vec4f,
    offset: vec4f,
    show: vec4f,
    sway: vec4f,
    more: vec4f,
    breeze: vec4f, // xy = breeze, z = 1 if known in last frame else 0
}
@group(1) @binding(0) var<storage,read> coats: array<Coat>;
@group(1) @binding(1) var<storage,read> crowd_joints: array<Joint>;
@group(1) @binding(2) var<storage,read> prev_crowd_instances: array<PrevCrowdInstance>;
@group(1) @binding(3) var<storage,read> prev_crowd_joints: array<Joint>;
struct CrowdIn {
    @location(0) position:vec3f,
    @location(1) arm:vec4f,     // from the middle of its piece, and the rank at which the piece goes
    @location(2) normal:vec4f,  // and how much the piece grows as others go
    @location(3) uv:vec2f,
    @location(4) hangs:f32,
    @location(5) dice:vec4f,    // flutter, dice of what carries it, how long and wide its sheet is, see `crowd_sheet`
    @location(6) kind:u32,      // coat, 256 for the core, 512 for what lies on it, 1024 for each corner of a sheet
                                // from 1 at its point to 3, 4096 if rays find its shadow
    @location(7) turn:vec4f,
    @location(8) offset:vec4f,  // and its size along Y
    @location(9) show:vec4f,    // size across, share of pieces kept, growth of the rest, how laden
    @location(10) sway:vec4f,   // way of the top along X and Z, 1/height, how much of their outlines sheets may show
    @location(11) more:vec4f,   // first joint, count of joints, tint, share of the sky
    @location(12) breeze:vec2f, // wind along X and Z in m/s
}
struct CrowdOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(perspective,centroid) normal:vec3f,
    @location(2) @interpolate(perspective,centroid) uv:vec2f,
    @location(3) @interpolate(perspective,centroid) height:f32,
    @location(4) @interpolate(flat) kind:u32,
    @location(5) @interpolate(flat) more:vec4f,  // tint, share of the sky, how laden, dice of the piece
    @location(6) @interpolate(perspective,centroid) sheet:vec2f, // metres across it and back from its point
    @location(7) @interpolate(flat) size:vec3f,  // from its point to its short side and half of that, m, and from 0 for
                                                 // a plain sheet to 1 for one of which the whole outline shows
}
struct CrowdPlace {
    p:vec3f,
    n:vec3f,
    size:vec3f, // of its sheet, as in `CrowdOut`
}
const CROWD_SOFT=0.12;
/// Metres that a pixel covers at a place.
fn crowd_pixel(p:vec3f)->f32 { return 0.89*distance(p,frame.eye.xyz)*frame.viewport.w; }
/// From the point of a sheet to the middle of its short side, and half of that, m.
fn crowd_sheet(a:CrowdIn)->vec2f { return max(a.show.x,a.offset.w)*0.01*exp2(12.75*a.dice.zw); }
/// How much of the outline of what a sheet stands for shows, from 0 where it has less
/// than `LEAF` pixels, and how much larger it is drawn than it was made: with leaves
/// back to the wood that carries it, else as much as an outline covers less than it.
fn crowd_opens(cut:f32, pixel:f32, size:vec2f)->vec2f {
    let long=select(size.x,sqrt(size.x*size.y),cut<0.)/pixel;
    let shown=smoothstep(LEAF,2.*LEAF,long);
    return vec2f(shown,mix(1.,select(select(1./fract(cut),1.5,cut<0.),1.8,cut< -1.),shown));
}
fn crowd_put(j:Joint, p:vec3f)->vec3f {
    let up=p.y-j.at.w;
    let back=j.bow.xy+up*j.bow.zw;
    return j.at.xyz+rotate_frame(vec3f(p.x-back.x,up,p.z-back.y),j.turn);
}
fn crowd_joint(k:u32, prev:bool)->Joint {
    if prev { return prev_crowd_joints[k]; }
    return crowd_joints[k];
}
/// `gaps` says whether its sheets may be cut.
fn crowd_place_at(a:CrowdIn, gaps:bool, time:f32, prev:bool)->CrowdPlace {
    // Which joint holds it.
    let high=a.hangs*a.offset.w;
    let count=u32(a.more.y);
    var k=u32(a.more.x);
    let first=k;
    let last=first+max(count,1u)-1u;
    if count>0u {
        for(;k<last && high>crowd_joint(k,prev).more.x;k++) {}
    }
    let scale=vec3f(a.show.x,a.offset.w,a.show.x);
    var size=saturate((a.show.y*(1.+CROWD_SOFT)-a.arm.w)/CROWD_SOFT);
    if (a.kind&512u)!=0u { size*=saturate(a.show.w); }
    size*=mix(1.,a.show.z,a.normal.w);
    var shown=0.;
    if gaps && a.sway.w>0. && (a.kind&3072u)!=0u {
        // The same for all of its corners.
        let middle=(a.position-a.arm.xyz)*scale;
        var seat=rotate_frame(middle,a.turn);
        if count>0u { seat=crowd_put(crowd_joint(k,prev),middle); }
        let opens=crowd_opens(coats[a.kind&255u].finish.w,crowd_pixel(a.offset.xyz+seat),size*crowd_sheet(a));
        shown=a.sway.w*opens.x;
        size*=mix(1.,opens.y,a.sway.w);
    }
    let sheet=vec3f(size*crowd_sheet(a),shown);
    var p=(a.position-a.arm.xyz*(1.-size))*scale;
    var n=normalize(a.normal.xyz/scale);
    if count>0u {
        let ends=vec2f(crowd_joint(first,prev).at.w,crowd_joint(last,prev).more.x);
        let core=(a.kind&256u)!=0u;
        let h=clamp(high,ends.x,ends.y);
        let own=crowd_joint(k,prev);
        if core {
            p.y+=h-high;
        } else if h!=high || a.dice.y>own.more.y {
            // Gone, with all of its corners in one point.
            return CrowdPlace(a.offset.xyz+own.at.xyz,n,vec3f(0.));
        }
        // Between the middles of two joints the bend is shared out.
        let middle=0.5*(own.at.w+own.more.x);
        let long=max(own.more.x-own.at.w,1e-4);
        let way=(h-middle)/long;
        var other=k;
        if way>0. && k<last { other=k+1u; }
        if way<0. && k>first { other=k-1u; }
        let next=crowd_joint(other,prev);
        let share=abs(way);
        p=mix(crowd_put(own,p),crowd_put(next,p),share);
        n=normalize(mix(rotate_frame(n,own.turn),rotate_frame(n,next.turn),share));
    } else {
        p=rotate_frame(p,a.turn);
        n=rotate_frame(n,a.turn);
    }
    // The core bends like a rod that is held at its foot, and carries the rest.
    let t=high*a.sway.z;
    let bend=a.sway.xy*t*t*(1.5-0.5*t);
    let slope=a.sway.xy*a.sway.z*t*(3.-1.5*t);
    let about=vec3f(slope.y,0.,-slope.x);
    let arm=p-vec3f(0.,high,0.);
    if count==0u {
        p+=cross(about,arm);
        n=normalize(n+cross(about,n));
    }
    p+=vec3f(bend.x,-0.6*dot(a.sway.xy,a.sway.xy)*a.sway.z*t*t*t,bend.y);
    // Limbs turn out of the wind, the farther the longer they are, and thrash about
    // that, each with a beat of its own. Whatever hangs on a limb goes along, for its
    // way depends on nothing but the place where it grew. How far is set by eye: a
    // twig of 1.5 m and 12 mm in 20 m/s bends by about half its length.
    let wind=length(a.breeze);
    if wind>0. && (a.kind&256u)==0u && a.show.z<4. {
        let own=6.2832*(a.dice.y*7.+a.more.z*13.);
        let out=length((a.position-vec3f(0.,a.hangs,0.))*scale);
        let yields=0.4*wind*wind/(wind*wind+290.)*out*saturate(out/1.5);
        let way=a.breeze/wind;
        let beat=0.45*sin(time*(6.+5.*a.dice.y)+own);
        let aside=0.3*sin(time*(4.7+4.*a.dice.y)+1.7*own);
        p+=yields*vec3f(way.x*(1.+beat)-way.y*aside,0.5*aside-0.3,way.y*(1.+beat)+way.x*aside);
        // Leaves flutter on their twigs.
        let blow=a.dice.x*wind;
        let leaf=dot(a.position-a.arm.xyz,vec3f(23.,17.,29.));
        let limb=vec3f(sin(time*(3.1+2.3*a.dice.y)+own),0.7*sin(time*(4.3+1.7*a.dice.y)+1.7*own),cos(time*(3.7+1.9*a.dice.y)+own));
        let fine=vec3f(sin(time*13.+leaf),cos(time*11.+1.3*leaf),sin(time*9.+0.7*leaf));
        p+=blow*(0.0042*limb+0.0018*fine);
    }
    return CrowdPlace(p+a.offset.xyz,n,sheet);
}
fn crowd_place(a:CrowdIn, gaps:bool)->CrowdPlace {
    return crowd_place_at(a,gaps,frame.settings.z,false);
}
// One copy that hangs on joints, bent for rays. `corners` are its first corner and their count.
struct Bent {
    turn:vec4f,
    offset:vec4f,
    show:vec4f,
    sway:vec4f,
    more:vec4f,
    corners:vec4u,
}
@group(2) @binding(0) var<storage,read> bent_corners:array<array<u32,11>>;
@group(2) @binding(1) var<storage,read_write> bent_places:array<vec4f>;
@group(2) @binding(2) var<uniform> bent:Bent;
@compute @workgroup_size(64) fn crowd_bent_cs(@builtin(global_invocation_id) id:vec3u) {
    if id.x>=bent.corners.y { return; }
    let raw=bent_corners[bent.corners.x+id.x];
    var a:CrowdIn;
    a.position=bitcast<vec3f>(vec3u(raw[0],raw[1],raw[2]));
    a.arm=vec4f(unpack2x16float(raw[3]),unpack2x16float(raw[4]));
    a.normal=unpack4x8snorm(raw[5]);
    a.uv=bitcast<vec2f>(vec2u(raw[6],raw[7]));
    a.hangs=bitcast<f32>(raw[8]);
    a.dice=unpack4x8unorm(raw[9]);
    a.kind=raw[10];
    a.turn=bent.turn;
    a.offset=bent.offset;
    a.show=bent.show;
    a.sway=bent.sway;
    a.more=bent.more;
    bent_places[id.x]=vec4f(crowd_place_at(a,false,0.,false).p,1.);
}
fn crowd_shade(a:CrowdIn)->vec4f { return shadow_clip(crowd_place(a,false).p); }
@vertex fn crowd_shadow(a:CrowdIn)->@builtin(position) vec4f { return crowd_shade(a); }
/// Without what rays find.
@vertex fn crowd_crown_shadow(a:CrowdIn)->@builtin(position) vec4f {
    if (a.kind&4096u)!=0u { return vec4f(0.,0.,2.,1.); }
    return crowd_shade(a);
}
fn crowd_eval(a:CrowdIn)->CrowdOut {
    var o:CrowdOut;
    let at=crowd_place(a,true);
    o.p=at.p;
    o.normal=at.n;
    o.clip=frame.view_proj*vec4f(at.p,1.);
    o.uv=a.uv;
    o.height=a.hangs*a.offset.w;
    if (a.kind&256u)!=0u { o.height=a.position.y*a.offset.w; }
    o.kind=a.kind;
    o.more=vec4f(a.more.zw,a.show.w,a.arm.w);
    let corner=(a.kind>>10u)&3u;
    o.size=at.size;
    if corner>1u { o.sheet=vec2f(select(1.,-1.,corner==3u)*at.size.y,at.size.x); }
    return o;
}
@vertex fn crowd_vs(a:CrowdIn)->CrowdOut {
    return crowd_eval(a);
}
struct CrowdGbufOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(perspective,centroid) normal:vec3f,
    @location(2) @interpolate(perspective,centroid) uv:vec2f,
    @location(3) @interpolate(perspective,centroid) height:f32,
    @location(4) @interpolate(flat) kind:u32,
    @location(5) @interpolate(flat) more:vec4f,
    @location(6) @interpolate(perspective,centroid) sheet:vec2f,
    @location(7) @interpolate(flat) size:vec3f,
    @location(8) prev_p:vec3f,
    @location(9) @interpolate(flat) has_prev:f32,
}
@vertex fn crowd_gbuf_vs(a:CrowdIn, @builtin(instance_index) id:u32)->CrowdGbufOut {
    let o=crowd_eval(a);
    let prev=prev_crowd_instances[id];
    var prev_p=o.p;
    if prev.breeze.z>0.5 {
        var pa=a;
        pa.turn=prev.turn;
        pa.offset=prev.offset;
        pa.show=prev.show;
        pa.sway=prev.sway;
        pa.more=prev.more;
        pa.breeze=prev.breeze.xy;
        prev_p=crowd_place_at(pa,true,frame.prev_info.y,true).p;
    }
    return CrowdGbufOut(o.clip,o.p,o.normal,o.uv,o.height,o.kind,o.more,o.sheet,o.size,prev_p,prev.breeze.z);
}
fn crowd_dice(cell:vec2f)->f32 {
    var h=bitcast<vec2u>(vec2i(cell))*vec2u(1597334677u,3812015801u);
    let q=(h.x^h.y)*1597334677u;
    return f32((q^(q>>15u))*2654435769u)/4294967296.;
}
/// A place on bark, in cells of its grid: how much of its colour is that of the
/// marks, how deep it lies in a crack, and how it leans around the stem and up.
/// Few marks are spots on smooth bark. Many are plates with cracks between them.
fn crowd_bark(q:vec2f, share:f32, print:f32)->vec4f {
    let home=floor(q);
    let spots=share<0.2;
    var spot=0.;
    var near=vec2f(9.);
    var way=vec2f(0.);
    var own=0.;
    for(var i=-1;i<=1;i++) { for(var k=-1;k<=1;k++) {
        let cell=home+vec2f(f32(i),f32(k));
        let one=crowd_dice(cell);
        let two=crowd_dice(cell.yx+vec2f(5.,11.));
        let to=q-cell-0.5-0.7*vec2f(one-0.5,two-0.5);
        if spots {
            // Wider than high, thin at both ends.
            let long=0.25+0.55*two;
            let edge=abs(to.y)-0.36*(1.-to.x*to.x/(long*long))*(0.7+0.6*crowd_dice(floor(q*vec2f(9.,1.))+cell));
            spot=max(spot,select(0.,saturate(0.5-edge/max(print,0.02)),one<1.7*share));
        } else {
            let far=length(to);
            if far<near.x { near=vec2f(far,near.x); way=to; own=one; } else { near.y=min(near.y,far); }
        }
    } }
    if spots { return vec4f(spot,0.,0.,0.); }
    let crack=1.-smoothstep(0.06,0.2+print,near.y-near.x);
    let two=crowd_dice(vec2f(own*4096.,3.));
    return vec4f(1.-smoothstep(share-0.12,share+0.12,two),crack,way*(0.35+0.6*crack));
}
/// How much of a pixel lies on a strip whose middle is so far away.
fn crowd_strip(off:f32, half:f32, pixel:f32)->f32 {
    return saturate((min(off+0.5*pixel,half)-max(off-0.5*pixel,-half))/pixel);
}
/// What of a pixel leaves cover: how much, how they lean to both sides, how bright.
struct CrowdLeaves { cover:f32, lean:vec2f, bright:f32 }
/// The one of two leaves that lies on top where both are.
fn crowd_over(a:CrowdLeaves, b:CrowdLeaves)->CrowdLeaves {
    let best=a.cover*(0.5+a.bright)>=b.cover*(0.5+b.bright);
    return CrowdLeaves(max(a.cover,b.cover),select(b.lean,a.lean,best),select(b.bright,a.bright,best));
}
/// A leaf of a length from its foot at zero on, seen `along` it and `aside`: a stalk,
/// then round and to a point.
fn crowd_leaf(along:f32, aside:f32, long:f32, dice:vec2f, print:f32)->CrowdLeaves {
    let t=along/max(long,1e-5);
    if long<0.3*print || t<0. || t>1. { return CrowdLeaves(0.,vec2f(0.),1.); }
    let blade=max(t-0.12,0.)/0.88;
    let half=max(0.76*sqrt(blade)*pow(1.-blade,0.8),0.02)*long;
    // Its halves stand up from the rib, and it hangs a little to one side.
    let fold=0.3*clamp(aside/(0.1*long),-1.,1.);
    return CrowdLeaves(crowd_strip(aside,half,print),vec2f(fold+0.6*(dice.x-0.5),0.7*(dice.y-0.5)),0.72+0.5*dice.y);
}
/// The longest leaf that stays on its side of an edge of the sheet, which would cut it
/// straight. Its foot is so far `off` that, and a metre on `goes` so much farther.
fn crowd_room(off:f32, goes:f32)->f32 { return off/max(max(-goes,0.36-0.5*goes),1e-3); }
/// Side twigs along the middle of a sheet and leaves on both sides of them. Of those
/// that grow on a twig of true size one in so many `steps` is left, each `long` m.
/// `odd` leaves out what the set with twice as many steps has at the very same place.
fn crowd_leaves(s:CrowdOut, least:f32, steps:f32, long:f32, odd:bool, print:f32)->CrowdLeaves {
    // Forward for each metre aside, the way from one side twig to the next and from
    // leaf to leaf, over the length of a leaf.
    const LEANS=0.55; const TWIGS=0.85; const LEAVES=0.55; const FIRST=0.25;
    let turned=1./sqrt(1.+LEANS*LEANS);
    let edge=vec2f(-s.size.x,s.size.y)/length(s.size.xy);
    let out=abs(s.sheet.x);
    let side=select(-1.,1.,s.sheet.x>0.);
    let own=floor(4096.*s.more.w)+side*0.5;
    // From the point of the sheet, which stays where it is.
    let apart=TWIGS*least*steps;
    let first=crowd_dice(vec2f(own*2.,17.))*TWIGS*least;
    let row=floor((s.sheet.y+LEANS*out-first)/apart);
    var best=CrowdLeaves(0.,vec2f(0.),1.);
    for(var i=0;i<2;i++) {
        let which=row+f32(i);
        let foot=first+which*apart;
        if which<0. || foot>s.size.x { continue; }
        // Along this twig and forward of it.
        let up=foot-s.sheet.y;
        let to=vec2f(out+LEANS*up,up-LEANS*out)*turned;
        let near=round((to.x/least-FIRST)/(LEAVES*steps)-0.4);
        for(var k= -1;k<2;k++) {
            let count=near+f32(k);
            if count<0. || (odd && fract(0.5*which)==0. && fract(0.5*count)==0.) { continue; }
            // Named as on a twig of true size, so that it is the same in each set.
            let name=vec2f(which*steps,count*steps);
            let dice=vec2f(crowd_dice(name+vec2f(own*26.,5.)),crowd_dice(name.yx+vec2f(3.,own*34.)));
            let turns=select(-1.,1.,((countOneBits(u32(name.y))+u32(name.x))&1u)==1u);
            let angle=0.55+0.5*dice.x;
            let way=vec2f(cos(angle),turns*sin(angle));
            let sits=(FIRST+name.y*LEAVES)*least;
            // Its foot and its way on the sheet: aside, and from the point on.
            let at=vec2f(sits*turned,foot-LEANS*sits*turned);
            let goes=vec2f(way.x-LEANS*way.y,-LEANS*way.x-way.y)*turned;
            let room=min(crowd_room(dot(at,edge),dot(goes,edge)),min(crowd_room(s.size.x-at.y,-goes.y),crowd_room(at.x,goes.x)));
            // Where there is none for half of it, none grows.
            let grown=long*(0.8+0.4*dice.y);
            // Nor does one reach over the next side twig, where nobody looks for it.
            let fits=min(min(grown,room),0.95*apart*turned/abs(way.y))*saturate((room/grown-0.3)/0.15);
            if fits<=0. { continue; }
            let past=to-vec2f(sits,0.);
            best=crowd_over(best,crowd_leaf(dot(past,way),past.y*way.x-past.x*way.y,fits,dice,print));
            // The side twig as far as its leaves go.
            if past.x<0. && to.x>0. { best=crowd_over(best,CrowdLeaves(crowd_strip(to.y,0.012*long,print),vec2f(0.),0.5)); }
        }
    }
    return best;
}
/// All leaves of a sheet, in their true size near the eye.
fn crowd_twig(s:CrowdOut, least:f32, pixel:f32, print:f32)->CrowdLeaves {
    // No shorter than nine pixels. From one distance to the next three of four shrink
    // away while the fourth grows. None ever moves.
    let long=max(9.*pixel,least);
    let steps=exp2(floor(log2(long/least)+1e-4));
    let large=long/(least*steps);
    var best:CrowdLeaves;
    if large<1.001 {
        best=crowd_leaves(s,least,steps,long,false,print);
    } else {
        best=crowd_over(crowd_leaves(s,least,2.*steps,long,false,print),crowd_leaves(s,least,steps,(2.-large)*least*steps,true,print));
    }
    // One at the end, as near to the point as there is room for it, and the twig itself.
    let before=max(0.36*length(s.size.xy)/s.size.y-0.5,0.03);
    let last=min(1.1*long,s.size.x/(1.+before));
    let own=crowd_dice(vec2f(floor(4096.*s.more.w),9.));
    let past=(1.+before)*last-s.sheet.y;
    best=crowd_over(best,crowd_leaf(past,s.sheet.x,last,vec2f(own,fract(7.*own)),print));
    if past<0.15*last { best=crowd_over(best,CrowdLeaves(crowd_strip(s.sheet.x,0.018*long,print),vec2f(0.),0.5)); }
    return best;
}
/// How much of the pixel shoots on both sides of a larger one cover, how they lean
/// and how bright they are. Of those that grow `least` metres apart one in so many
/// `steps` is left, `large` times as broad as the way to the next. `odd` leaves out
/// every other one of these, which the set with twice as many steps has at the very
/// same place.
fn crowd_shoots(s:CrowdOut, brush:bool, least:f32, steps:f32, large:f32, odd:bool, print:f32)->vec3f {
    let out=abs(s.sheet.x);
    let side=select(-1.,1.,s.sheet.x>0.);
    let own=floor(4096.*s.more.w);
    let first=crowd_dice(vec2f(own,side))*least;
    let apart=least*steps;
    let third=0.33333*s.size.x;
    // Along the sheet from its middle to its point, or along a brush from there.
    let row=(select(2.*third-s.sheet.y,s.sheet.y,brush)-1.1*out-first)/apart;
    let which=round(row);
    let one=crowd_dice(vec2f(own+7.,which*steps+4096.*side));
    let two=crowd_dice(vec2f(which*steps+4096.*side,own+3.));
    // Where it begins, and how far out it meets the edge.
    let foot=which*apart+first;
    var room=s.size.y*(2.*third-foot)/(s.size.x+1.1*s.size.y)*saturate(1.+(foot+third)/(1.5*least));
    if brush { room=max(min(s.size.y*foot/max(s.size.x-1.1*s.size.y,0.1*s.size.x),0.6*(s.size.x-foot)),0.); }
    let t=out/max(room*(0.65+0.35*one),1e-3*least);
    var broad=0.32*sqrt(max(1.-t*t,0.))*large;
    if odd && fract(0.5*which)==0. { broad=0.; }
    let plain=1.-s.size.z;
    return vec3f(crowd_strip(0.67*abs(row-which)*apart,0.67*(broad+plain*plain)*apart,print),side*0.35,0.75+0.45*two);
}
/// A place on a sheet: how much of a pixel is covered there, how that leans to both
/// sides and how bright it is.
fn crowd_cut(s:CrowdOut, cut:f32)->vec4f {
    // On a sheet that is seen at a slant a pixel covers more.
    let fine=0.8*max(fwidth(s.sheet.x),fwidth(s.sheet.y));
    if s.size.z<=0. { return vec4f(1.,0.,0.,1.); }
    let pixel=crowd_pixel(s.p);
    let print=max(max(1.1*pixel,fine),1e-5);
    if cut>0. {
        let leaves=crowd_twig(s,0.001*floor(cut),clamp(fine,pixel,2.*pixel),print);
        return vec4f(mix(1.,leaves.cover,s.size.z),s.size.z*leaves.lean,mix(1.,leaves.bright,s.size.z));
    }
    // No closer together than six pixels, or four in a brush. From one distance to the next every other
    // shoot shrinks while those between them grow into the gaps. None ever moves.
    let brush=cut< -1.;
    let least=select(-cut,-1.-cut,brush);
    let apart=max(select(6.,4.,brush)*clamp(fine,pixel,2.5*pixel),least);
    let steps=exp2(floor(log2(apart/least)+1e-4));
    let large=apart/(least*steps);
    var shoot=crowd_shoots(s,brush,least,2.*steps,0.5*large,false,print);
    let small=crowd_shoots(s,brush,least,steps,2.-large,true,print);
    if small.x>shoot.x { shoot=small; }
    let axis=crowd_strip(abs(s.sheet.x),0.16*apart,print);
    // Many together differ less than single ones.
    let differs=s.size.z*sqrt(least/apart);
    return vec4f(max(shoot.x,axis),shoot.y*differs,0.,mix(1.,shoot.z,differs));
}
struct CrowdNear {
    @location(0) colour:vec4f,
    @builtin(sample_mask) mask:u32,
}
/// Cuts what sheets stand for out of them.
@fragment fn crowd_near_fs(s:CrowdOut)->CrowdNear {
    if (s.kind&3072u)==0u { return CrowdNear(crowd_lit(s,vec4f(1.,0.,0.,1.)),15u); }
    let cut=crowd_cut(s,coats[s.kind&255u].finish.w);
    // Not the same samples on each sheet, or many that lie behind one another would
    // never close the gaps.
    let few=(1u<<u32(round(cut.x*4.)))-1u;
    let turn=u32(s.more.w*64.)&3u;
    let mask=((few<<turn)|(few>>(4u-turn)))&15u;
    if mask==0u { discard; }
    return CrowdNear(crowd_lit(s,cut),mask);
}
@fragment fn crowd_fs(s:CrowdOut)->@location(0) vec4f {
    return crowd_lit(s,vec4f(1.,0.,0.,1.));
}
@fragment fn crowd_gbuf_fs(s:CrowdGbufOut)->GbufferOut {
    let base=CrowdOut(s.clip,s.p,s.normal,s.uv,s.height,s.kind,s.more,s.sheet,s.size);
    return gbuffer_out(crowd_material(base,vec4f(1.,0.,0.,1.)),s.p,s.prev_p,s.clip.xy,s.has_prev>0.5,1.);
}
@fragment fn crowd_near_gbuf_fs(s:CrowdGbufOut)->GbufferOut {
    let base=CrowdOut(s.clip,s.p,s.normal,s.uv,s.height,s.kind,s.more,s.sheet,s.size);
    if (s.kind&3072u)==0u {
        return gbuffer_out(crowd_material(base,vec4f(1.,0.,0.,1.)),s.p,s.prev_p,s.clip.xy,s.has_prev>0.5,1.);
    }
    let cut=crowd_cut(base,coats[s.kind&255u].finish.w);
    if cut.x<0.5 { discard; }
    return gbuffer_out(crowd_material(base,cut),s.p,s.prev_p,s.clip.xy,s.has_prev>0.5,1.);
}
fn crowd_material(s:CrowdOut, cut:vec4f)->Material {
    let coat=coats[s.kind&255u];
    let grid=s.uv/max(coat.grid.xy,vec2f(1e-4));
    let print=max(fwidth(grid.x),fwidth(grid.y));
    let face=cross(dpdy(s.p),dpdx(s.p));
    let eye=frame.eye.xyz-s.p;
    let far=length(eye);
    var n=normalize(s.normal);
    let side_way=normalize(cross(n,vec3f(0.13,0.31,0.94)));
    n=normalize(n+cut.y*side_way+cut.z*cross(n,side_way));
    var albedo:vec3f;
    var env=mix(0.3,1.,s.more.y);
    if coat.finish.y>0. {
        albedo=mix(coat.low.rgb,coat.high.rgb,clamp(s.uv.x+0.35*(s.more.x-0.5),0.,1.));
    } else {
        let turned=saturate((s.height-coat.low.w)/max(coat.high.w-coat.low.w,0.01));
        albedo=mix(coat.low.rgb,coat.high.rgb,turned);
        if coat.mark.w>0. {
            let fine=smoothstep(0.35,1.1,print);
            var marked=coat.mark.w;
            var crack=0.;
            if fine<1. {
                let bark=crowd_bark(grid,coat.mark.w,print);
                marked=mix(bark.x,marked,fine);
                crack=bark.y*(1.-fine);
                let lean=bark.zw*(1.-fine);
                n=normalize(n+lean.x*cross(vec3f(0.,1.,0.),n)+vec3f(0.,lean.y,0.));
                env*=1.-0.5*crack;
            }
            albedo=mix(albedo,coat.mark.rgb,marked)*(1.-0.55*crack);
        }
        albedo*=0.85+0.3*s.more.x;
    }
    var m=material(albedo,coat.finish.x,0.,n);
    m.owner=OCCLUDERS;
    m.kind=SURFACE_TREE;
    m.open=env;
    m.wet=rain_on(n.y);
    if coat.finish.z>0. {
        // Leaves: lit as a piece of the crown, darker the deeper they hang in it.
        let through=coat.grid.w;
        m.albedo*=mix(coat.grid.z,1.,saturate(s.uv.y))*cut.w;
        m.open*=mix(0.4,1.,saturate(s.uv.y));
        let white=s.more.z*smoothstep(0.25,0.75,n.y)*select(0.,0.8,through<0.9);
        m.albedo=mix(m.albedo,FRESH_SNOW,white);
        // Near by one sees from which side the sun shines on each.
        let near=1.-smoothstep(12.,40.,far);
        let side=dot(face,eye)*dot(face,frame.sun.xyz);
        let size=length(face)*length(eye)*length(face)+1e-20;
        let behind=near*(1.-smoothstep(-0.25,0.1,side/size));
        m.sun=1.-behind;
        m.kind=SURFACE_CROWN;
        if through>=0.001 {
            // What shines through is yellower, and shows on the far side of the sun.
            let past=saturate(dot(-n,frame.sun.xyz))*(1.-behind)+behind;
            m.through=m.albedo*vec3f(1.15,1.1,0.5)*through;
            m.through_sun=past*0.6;
        }
    }
    return m;
}
fn crowd_lit(s:CrowdOut, cut:vec4f)->vec4f {
    return shade_solid(crowd_material(s,cut),s.p,1.);
}
