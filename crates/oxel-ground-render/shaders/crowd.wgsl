// Thousands of copies of a few shapes, each made of small pieces that shrink
// away one by one where a pixel covers more than they are worth.
struct Coat {
    low: vec4f,    // colour below the first height, and that height in metres
    high: vec4f,   // colour above the second, and that
    sheet: vec4f,  // brightness inside a crown, light let through over light sent back, share of the foot under moss
    finish: vec4f, // roughness, 1 if the colour goes by the tone of a piece and not by height, 1 for sheets, 1 for pigment at corners
    skin: vec4f,   // the tiles of bark below and above and how wide they are, m, or a page. Below zero there is none
    deep: vec4f,   // depth of the cracks in both tiles, m, and 0 for a picture that shows once, 1 for ones that repeat
}
struct Joint {
    at: vec4f,     // its lower end, and the height on the shape that is there
    turn: vec4f,
    more: vec4f,   // height at its upper end, share of the pieces on it that are left, how far they
                   // reach, and how far the sides of `press` are turned
    bow: vec4f,    // along x and z, what it is set back there, and with each metre
    press: array<vec4f,8>, // by how much the tips on eight sides are pushed aside; [0].w is leaf share kept, [1].w selects the crown alone
}
struct PrevCrowdInstance {
    turn: vec4f,
    offset: vec4f,
    show: vec4f,
    sway: vec4f,
    more: vec4f,
    breeze: vec4f, // xy = breeze, z = known, w = previous share of shoots
}
@group(1) @binding(0) var<storage,read> coats: array<Coat>;
@group(1) @binding(1) var<storage,read> crowd_joints: array<Joint>;
@group(1) @binding(2) var<storage,read> prev_crowd_instances: array<PrevCrowdInstance>;
@group(1) @binding(3) var<storage,read> prev_crowd_joints: array<Joint>;
// Colour and height, or on pages what is covered. Then slopes to the right and up, 128/255 is level.
@group(1) @binding(4) var crowd_tiles: texture_2d_array<f32>;
@group(1) @binding(5) var crowd_tile_slopes: texture_2d_array<f32>;
@group(1) @binding(6) var crowd_pages: texture_2d_array<f32>;
@group(1) @binding(7) var crowd_page_slopes: texture_2d_array<f32>;
@group(1) @binding(8) var crowd_sampler: sampler;
struct CrowdIn {
    @location(0) position:vec3f,
    @location(1) arm:vec4f,     // from the middle of its piece, and the rank at which the piece goes
    @location(2) normal:vec4f,  // and how much the piece grows as others go
    @location(3) uv:vec2f,
    @location(4) hangs:f32,
    @location(5) dice:vec4f,    // flutter, dice of what carries it, tone, how far out in the crown it hangs
    @location(6) kind:u32,      // coat, 256 for the core, 512 for what lies on it, 1024 if it is cut out of a page,
                                // 2048 for a second leader, 4096 if rays find its shadow, 8192 if wind does not move it
    @location(7) turn:vec4f,
    @location(8) offset:vec4f,  // and its size along Y
    @location(9) show:vec4f,    // size across, share of pieces kept, growth of the rest, how laden
    @location(10) sway:vec4f,   // way of the top along X and Z, 1/height
    @location(11) more:vec4f,   // first joint, count of joints, tint, share of the sky
    @location(12) breeze:vec2f, // wind along X and Z in m/s
    @location(13) foot:vec4f, // local origin and scale, or -share of sheets replaced
    @location(14) axis:vec4f,
    @location(15) limb:vec4f, // height, limb, openness, rank
}
struct CrowdOut {
    @builtin(position) @invariant clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(perspective,centroid) normal:vec3f,
    @location(2) @interpolate(perspective,centroid) uv:vec2f,
    @location(3) @interpolate(perspective,centroid) height:f32,
    @location(4) @interpolate(flat) kind:u32,
    @location(5) @interpolate(flat) more:vec4f,  // tint, share of the sky, how laden, tone of the piece
    @location(6) @interpolate(perspective,centroid) open:f32, // how far out in the crown, 0 to 1
}
struct CrowdPlace {
    p:vec3f,
    n:vec3f,
    tan:vec3f,
}
struct Attached {
    v:CrowdIn,
    tan:vec3f,
    side:f32,
}
struct BladeExpanded {
    p:vec3f,
    n:vec3f,
    coverage:f32,
}
const CROWD_SOFT=0.12;
fn crowd_put(j:Joint, p:vec3f)->vec3f {
    let up=p.y-j.at.w;
    let back=j.bow.xy+up*j.bow.zw;
    return j.at.xyz+rotate_frame(vec3f(p.x-back.x,up,p.z-back.y),j.turn);
}
/// By how much something at a place on a limb is pushed aside: the tips most, as a rod bends
/// that is held at the stem, and nowhere so little that it stays in what pushes them.
fn crowd_aside(j:Joint, p:vec3f)->vec3f {
    if j.more.z<=0. { return vec3f(0.); }
    let up=p.y-j.at.w;
    let out=p.xz-j.bow.xy-up*j.bow.zw;
    let side=fract((atan2(out.y,out.x+1e-6)+j.more.w)/6.2831853+1.)*8.;
    let k=u32(side)%8u;
    let tip=mix(j.press[k].xyz,j.press[(k+1u)%8u].xyz,fract(side));
    let deep=length(tip);
    if deep<1e-4 { return vec3f(0.); }
    let share=min(length(out)/j.more.z,1.2);
    return tip*max(share*share,1.-(1.-share)*j.more.z/deep);
}
fn crowd_joint(k:u32, prev:bool)->Joint {
    if prev { return prev_crowd_joints[k]; }
    return crowd_joints[k];
}
fn crowd_piece_size(a:CrowdIn)->f32 {
    if (a.kind&256u)!=0u { return 1.; }
    var size=saturate((a.show.y*(1.+CROWD_SOFT)-a.arm.w)/CROWD_SOFT);
    if (a.kind&512u)!=0u { size*=saturate(a.show.w); }
    return size*mix(1.,a.show.z,a.normal.w);
}
fn crowd_place_at(a:CrowdIn, local_tan:vec3f, time:f32, prev:bool)->CrowdPlace {
    // Which joint holds it.
    let high=a.hangs*a.offset.w;
    let count=u32(a.more.y);
    var k=u32(max(a.more.x,0.));
    let first=k;
    let last=first+max(count,1u)-1u;
    if count>0u {
        for(;k<last && high>crowd_joint(k,prev).more.x;k++) {}
    }
    let scale=vec3f(a.show.x,a.offset.w,a.show.x);
    let size=crowd_piece_size(a);
    let core=(a.kind&256u)!=0u;
    var p=(a.position-a.arm.xyz*(1.-size))*scale;
    var n=normalize(a.normal.xyz/scale);
    var tan=local_tan*scale*min(size,1.);
    if count>0u {
        let ends=vec2f(crowd_joint(first,prev).at.w,crowd_joint(last,prev).more.x);
        let h=clamp(high,ends.x,ends.y);
        let own=crowd_joint(k,prev);
        // A section and its end grain are one mesh. Of the shared tree
        // keep just the branches. All old stem and root triangles must
        // vanish at one point even when carried by different joints.
        if own.press[1].w>0.5 && (a.kind&(256u|8192u))!=0u {
            return CrowdPlace(a.offset.xyz,n,vec3f(0.));
        }
        if !core && (h!=high || a.dice.y>own.more.y || (((a.kind&1024u)!=0u || a.foot.w>0.) && own.press[0].w<1. && a.arm.w>=own.press[0].w)) {
            // Gone, with all of its corners in one point.
            return CrowdPlace(a.offset.xyz+own.at.xyz,n,vec3f(0.));
        }
        var folded=vec3f(0.);
        if own.more.z<0. && (a.kind&1024u)!=0u {
            // A released palm leaf follows the frame the stalk had
            // when it parted. Only the stem still sways in the wind.
            let i=u32(round(a.dice.y*255.));
            let ribs=crowd_joint(last+1u+i/2u,prev);
            let j=4u*(i%2u);
            let s=min(2.*a.dice.x,1.);
            folded=ribs.press[j].xyz*(s*s*(1.5-0.5*s));
            let release=ribs.press[j+3u].xyz;
            if release.z>0. {
                let turn=vec4f(ribs.press[j+2u].xyz,release.x);
                p=rotate_frame(p,turn)+ribs.press[j+1u].xyz+folded;
                let slope=select(ribs.bow.xy,ribs.bow.zw,j>0u);
                p.y=max(p.y,release.y-dot(slope,p.xz)+0.015+0.04*s);
                return CrowdPlace(p+a.offset.xyz,rotate_frame(n,turn),rotate_frame(tan,turn));
            }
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
        let aside=mix(crowd_aside(own,p),crowd_aside(next,p),share)*select(1.,0.,core);
        p=mix(crowd_put(own,p),crowd_put(next,p),share)+aside+folded;
        n=normalize(mix(rotate_frame(n,own.turn),rotate_frame(n,next.turn),share));
        tan=mix(rotate_frame(tan,own.turn),rotate_frame(tan,next.turn),share);
    } else {
        p=rotate_frame(p,a.turn);
        n=rotate_frame(n,a.turn);
        tan=rotate_frame(tan,a.turn);
    }
    // The core bends like a rod that is held at its foot, the more the thinner it gets, and
    // carries the rest.
    let t=max(high*a.sway.z,1e-4);
    let bows=max(a.sway.w,1.);
    let bend=a.sway.xy*pow(t,bows);
    let slope=a.sway.xy*a.sway.z*bows*pow(t,bows-1.);
    let about=vec3f(slope.y,0.,-slope.x);
    let arm=p-vec3f(0.,high,0.);
    if count==0u {
        p+=cross(about,arm);
        n=normalize(n+cross(about,n));
        tan+=cross(about,tan);
    }
    p+=vec3f(bend.x,-0.6*dot(a.sway.xy,a.sway.xy)*a.sway.z*t*t*t,bend.y);
    // Limbs turn out of the wind, the farther the longer they are, and thrash about
    // that, each with a beat of its own. Whatever hangs on a limb goes along, for its
    // way depends on nothing but the place where it grew. How far is set by eye: a
    // twig of 1.5 m and 12 mm in 20 m/s bends by about half its length.
    let wind=length(a.breeze);
    if wind>0. && (a.kind&(256u|8192u))==0u && a.show.z<4. {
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
    return CrowdPlace(p+a.offset.xyz,n,tan);
}
fn crowd_place(a:CrowdIn, local_tan:vec3f)->CrowdPlace {
    return crowd_place_at(a,local_tan,frame.settings.z,false);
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
    bent_places[id.x]=vec4f(crowd_place_at(a,vec3f(0.),0.,false).p,1.);
}
fn crowd_shade(a:CrowdIn)->vec4f { return shadow_clip(crowd_place(a,vec3f(0.)).p); }
/// The same for leaves. A map begins so far towards the sun, and that place goes along with the
/// eye. The next map has what lies beyond it, and half of what lies before it as well. There
/// they leave the map one by one, or the shade of a tree top would leap.
fn crowd_shade_leaf(a:CrowdIn)->vec4f {
    let clip=crowd_shade(a);
    let i=cascade_index.x;
    if i>=u32(CASCADES)-1u { return clip; }
    let m=frame.light[i];
    let metre=length(vec3f(m[0].z,m[1].z,m[2].z));
    let fades=0.5*haze_reach(i32(i),vec3f(1.)).x;
    if clip.z>metre*(fades+3.) { return clip; }
    // All corners of a leaf have to agree.
    var middle=a;
    middle.position-=a.arm.xyz;
    middle.arm=vec4f(0.,0.,0.,a.arm.w);
    var less=a;
    less.show.y*=saturate(crowd_shade(middle).z/(metre*fades));
    return crowd_shade(less);
}
/// Rays find the shadow of some of it, and a map of crowns has the rest.
fn crowd_shade_crown(a:CrowdIn, clip:vec4f)->vec4f {
    return select(clip,vec4f(0.,0.,2.,1.),(a.kind&4096u)!=0u);
}
@vertex fn crowd_shadow(a:CrowdIn)->@builtin(position) vec4f { return crowd_shade(a); }
@vertex fn crowd_crown_shadow(a:CrowdIn)->@builtin(position) vec4f { return crowd_shade_crown(a,crowd_shade(a)); }
struct CrowdShade {
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
    @location(1) @interpolate(flat) kind:u32,
}
@vertex fn crowd_shadow_cut(a:CrowdIn)->CrowdShade { return CrowdShade(crowd_shade_leaf(a),a.uv,a.kind); }
@vertex fn crowd_crown_shadow_cut(a:CrowdIn)->CrowdShade { return CrowdShade(crowd_shade_crown(a,crowd_shade_leaf(a)),a.uv,a.kind); }
/// How far leaves are smaller than what one pixel sees of their page, 0 to 1. Up to there
/// they have edges, from there on they are a haze that covers a share of it.
fn crowd_haze(uv:vec2f)->f32 {
    let size=vec2f(textureDimensions(crowd_pages));
    let dx=dpdx(uv)*size; let dy=dpdy(uv)*size;
    return smoothstep(1.,3.,max(length(dx),length(dy)));
}
/// What a leaf must cover to be there, where a pixel can only be all or nothing. Chance has
/// its say in a haze, and holds on to places of the page: it stays put as the eye moves
/// (hashed alpha testing, Wyman and McGuire 2017).
fn crowd_least(uv:vec2f, haze:f32)->f32 {
    let size=vec2f(textureDimensions(crowd_pages));
    let wide=max(length(dpdx(uv)*size),length(dpdy(uv)*size));
    let at=floor(uv*size/exp2(ceil(log2(max(wide,1.)))));
    let dice=fract(52.982919*fract(dot(at,vec2f(0.06711056,0.00583715))));
    return mix(0.5,clamp(dice,0.02,0.98),haze);
}
@fragment fn crowd_shade_fs(s:CrowdShade) {
    let least=crowd_least(s.uv,crowd_haze(s.uv));
    if textureSample(crowd_pages,crowd_sampler,s.uv,i32(coats[s.kind&255u].skin.x)).a<least { discard; }
}
// Work in the parent tree before applying the same sway and joint
// deformation to a twig, its needles and their previous positions.
fn crowd_attached(input:CrowdIn)->Attached {
    var a=input;
    var tan=vec3f(0.);
    var side=0.;
    if input.foot.w>0. {
        let arm=rotate_frame(input.position*input.foot.w,input.axis);
        a.position=input.foot.xyz+arm;
        a.arm=vec4f(arm,input.limb.w);
        a.normal=vec4f(rotate_frame(input.normal.xyz,input.axis),1.);
        a.hangs=input.limb.x;
        a.dice.y=input.limb.y;
        a.dice.w*=input.limb.z;
        a.kind|=65536u;
        if (input.kind&1024u)!=0u {
            // Needle ribbons carry 100 * half_width * tangent in `arm.xyz`
            // and their signed side (-1, 0, +1) in `arm.w`.
            tan=rotate_frame(input.arm.xyz*(0.01*input.foot.w),input.axis);
            side=input.arm.w;
        }
    }
    return Attached(a,tan,side);
}
// Expand cylindrical needle ribbons to at least 1 pixel wide and convert
// excess width into coverage so subpixel needles thin smoothly without flicker.
fn crowd_blade_expand(
    p:vec3f,
    n:vec3f,
    tan:vec3f,
    side:f32,
    view_proj:mat4x4f,
    view_dir:vec3f,
)->BladeExpanded {
    let true_half_w=length(tan);
    if true_half_w<=1e-7 {
        return BladeExpanded(p,n,1.);
    }
    let axis=tan/true_half_w;
    var across=cross(axis,view_dir);
    if dot(across,across)<1e-4 {
        across=cross(axis,n);
        if dot(across,across)<1e-4 {
            across=cross(axis,vec3f(0.,1.,0.));
            if dot(across,across)<1e-4 {
                across=cross(axis,vec3f(1.,0.,0.));
            }
        }
    }
    across=normalize(across);
    let clip_c=view_proj*vec4f(p,1.);
    let dclip=view_proj*vec4f(across,0.);
    let inv_w=1./max(clip_c.w,1e-4);
    let dndc=(dclip.xy-clip_c.xy*inv_w*dclip.w)*inv_w;
    let px_per_m=length(dndc*frame.viewport.xy*0.5);
    let true_half_px=true_half_w*px_per_m;
    let drawn_half_px=max(true_half_px,0.50);
    let drawn_half_w=drawn_half_px/max(px_per_m,1e-4);
    let coverage=saturate(true_half_px/drawn_half_px);
    let pos=p+across*(side*drawn_half_w);
    // Keep the botanical upward/outward normal for sunlit upper sides and dark
    // undersides, adding a modest cylindrical roll across the needle width.
    let normal=normalize(n+across*(side*0.42));
    return BladeExpanded(pos,normal,coverage);
}
fn crowd_eye_dir(eye:vec3f, p:vec3f, fallback:vec3f)->vec3f {
    let d=eye-p;
    let d2=dot(d,d);
    return select(fallback,d*inverseSqrt(d2),d2>1e-8);
}
fn crowd_eval(att:Attached)->CrowdOut {
    let a=att.v;
    var o:CrowdOut;
    let at=crowd_place(a,att.tan);
    let view_dir=crowd_eye_dir(frame.eye.xyz,at.p,at.n);
    let blade=crowd_blade_expand(at.p,at.n,at.tan,att.side,frame.view_proj,view_dir);
    o.p=blade.p;
    o.normal=blade.n;
    o.clip=frame.view_proj*vec4f(blade.p,1.);
    if (a.kind&1024u)!=0u && a.foot.w<0. && a.arm.w < -a.foot.w {
        o.clip=vec4f(0.,0.,2.,1.);
    }
    o.uv=a.uv;
    let is_blade=(a.kind&65536u)!=0u && (a.kind&1024u)!=0u;
    o.height=select(a.hangs*a.offset.w,blade.coverage,is_blade);
    if (a.kind&256u)!=0u { o.height=a.position.y*a.offset.w; }
    o.kind=a.kind;
    o.more=vec4f(a.more.zw,a.show.w,a.dice.z);
    o.open=a.dice.w;
    return o;
}
@vertex fn crowd_vs(a:CrowdIn)->CrowdOut {
    return crowd_eval(crowd_attached(a));
}
struct CrowdGbufOut {
    @builtin(position) @invariant clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(perspective,centroid) normal:vec3f,
    @location(2) @interpolate(perspective,centroid) uv:vec2f,
    @location(3) @interpolate(perspective,centroid) height:f32,
    @location(4) @interpolate(flat) kind:u32,
    @location(5) @interpolate(flat) more:vec4f,
    @location(6) @interpolate(perspective,centroid) open:f32,
    @location(7) prev_p:vec3f,
    @location(8) @interpolate(flat) has_prev:f32,
}
@vertex fn crowd_gbuf_vs(input:CrowdIn, @builtin(instance_index) id:u32)->CrowdGbufOut {
    let att=crowd_attached(input);
    let a=att.v;
    let o=crowd_eval(att);
    let prev=prev_crowd_instances[id];
    var prev_p=o.p;
    var known=0.;
    if prev.breeze.z>0.5 && frame.prev_info.x>0.5 {
        var pa=a;
        pa.turn=prev.turn;
        pa.offset=prev.offset;
        pa.show=prev.show;
        pa.sway=prev.sway;
        pa.more=prev.more;
        pa.breeze=prev.breeze.xy;
        // A sheet and the blades it represents have different surfaces.
        let blade=a.foot.w>0.;
        let same=select((a.kind&1024u)==0u || a.arm.w>=prev.breeze.w, a.arm.w<prev.breeze.w, blade);
        if same && crowd_piece_size(pa)>0. {
            let pat=crowd_place_at(pa,att.tan,frame.prev_info.y,true);
            let prev_center=pat.p+frame.previous_origin.xyz;
            // Row 3 of `prev_view_proj` holds the previous camera's forward axis.
            let prev_fwd=vec3f(frame.prev_view_proj[0].w,frame.prev_view_proj[1].w,frame.prev_view_proj[2].w);
            let prev_dir=normalize(select(pat.n,-prev_fwd,dot(prev_fwd,prev_fwd)>1e-8));
            prev_p=crowd_blade_expand(prev_center,pat.n,pat.tan,att.side,frame.prev_view_proj,prev_dir).p;
            known=1.;
        }
    }
    let kind=o.kind|select(0u,131072u,a.more.x<0.);
    return CrowdGbufOut(o.clip,o.p,o.normal,o.uv,o.height,kind,o.more,o.open,prev_p,known);
}
/// The ways on a surface along which its pictures go right and up. `flat` is its normal.
struct CrowdWays { right:vec3f, up:vec3f }
fn crowd_ways(p:vec3f, uv:vec2f, flat:vec3f)->CrowdWays {
    // Schüler 2006, for either side of a sheet.
    let a=dpdx(p); let b=dpdy(p);
    let da=dpdx(uv); let db=dpdy(uv);
    let across=cross(b,flat); let along=cross(flat,a);
    let right=across*da.x+along*db.x;
    let up=across*da.y+along*db.y;
    let side=select(-1.,1.,dot(cross(a,b),flat)>0.);
    let size=side*inverseSqrt(max(max(dot(right,right),dot(up,up)),1e-20));
    return CrowdWays(right*size,up*size);
}
/// Bark at a place: colour, height from 0 in a crack to 1, and slopes to the right and up.
// Keep the second moment through interpolation. Subtract the square of
// the mean only at the final footprint, including along an oblique view.
fn crowd_rough(rough:f32, slope:vec2f, square:f32, scale:f32)->f32 {
    let spread=max(0.,square-dot(slope,slope));
    let a=rough*rough;
    return sqrt(sqrt(min(1.,a*a+0.5*scale*scale*spread)));
}
struct CrowdBark { colour:vec3f, high:f32, slope:vec2f, square:f32, shadow:f32 }
fn crowd_tile(at:vec2f, dx:vec2f, dy:vec2f, tile:i32, wide:f32)->CrowdBark {
    let size=vec2f(1.,-1.)/wide;
    let c=textureSampleGrad(crowd_tiles,crowd_sampler,at*size,tile,dx*size,dy*size);
    let n=textureSampleGrad(crowd_tile_slopes,crowd_sampler,at*size,tile,dx*size,dy*size);
    return CrowdBark(c.rgb,c.a,(255.*n.xy-128.)/127.,2.*n.z,n.w);
}
fn crowd_blend(a:CrowdBark, b:CrowdBark, t:f32)->CrowdBark {
    return CrowdBark(mix(a.colour,b.colour,t),mix(a.high,b.high,t),mix(a.slope,b.slope,t),mix(a.square,b.square,t),mix(a.shadow,b.shadow,t));
}
/// The bark of the foot, which goes over to that of the stem from its highest places on.
/// `turned` is how far that is, 0 to 1.
fn crowd_bark(coat:Coat, at:vec2f, dx:vec2f, dy:vec2f, turned:f32)->CrowdBark {
    var foot:CrowdBark; var stem:CrowdBark;
    if turned<1. { foot=crowd_tile(at,dx,dy,i32(coat.skin.x),coat.skin.z); }
    if turned<=0. { return foot; }
    stem=crowd_tile(at,dx,dy,i32(coat.skin.y),coat.skin.w);
    if turned>=1. { return stem; }
    let lead=stem.high-foot.high+3.*turned-1.5;
    return crowd_blend(foot,stem,smoothstep(-0.25,0.25,lead));
}
/// Even patches between 0 and 1, so many metres wide.
fn crowd_patches(p:vec3f, wide:f32)->f32 {
    return saturate(0.5+0.25*textureSampleLevel(noise_volume,pack_sampler,p/(32.*wide),0.).w);
}
/// A place on the skin of a stem, m, for patterns that meet where the picture does.
fn crowd_round(s:CrowdOut, coat:Coat)->vec3f {
    let turn=6.2831853*s.uv.x/coat.skin.z;
    return vec3f(cos(turn),0.,sin(turn))*coat.skin.z/6.2831853+vec3f(0.,s.uv.y,0.)+31.*s.more.x;
}
/// Colour of what is cut out of a page, and how much of the pixel that covers.
fn crowd_page(uv:vec2f, kind:u32, haze:f32)->vec4f {
    // Four samples can resolve a sharp edge. Once a pixel spans
    // several texels it needs the full footprint: all four samples
    // get their colour and coverage from this one lookup.
    let c=textureSampleBias(crowd_pages,crowd_sampler,uv,i32(coats[kind&255u].skin.x),mix(-0.6,0.,haze));
    // Close by an edge is as sharp as the pixels.
    let edge=saturate((c.a-0.5)/max(fwidth(c.a),0.05)+0.5);
    return vec4f(saturate(c.rgb/max(c.a,1./255.)),mix(edge,c.a,haze));
}
/// Stable object-space hash per needle so coverage rounding does not crawl in motion.
fn crowd_blade_seed(s_uv:vec2f, tone:f32)->f32 {
    return fract(sin(dot(s_uv,vec2f(127.1,311.7))+tone*74.7)*43758.5453);
}
/// Only where leaves are. Those that are hidden behind others are never lit after that.
@fragment fn crowd_cover_fs(s:CrowdOut)->@builtin(sample_mask) u32 {
    if (s.kind&65536u)!=0u {
        let cov=saturate(s.height);
        if cov>=0.99 { return 15u; }
        let seed=crowd_blade_seed(s.uv,s.more.w);
        let k=min(u32(floor(cov*4.+seed)),4u);
        if k==0u { discard; }
        let few=(1u<<k)-1u;
        let turn=u32(seed*4.)&3u;
        return ((few<<turn)|(few>>(4u-turn)))&15u;
    }
    // A share between two counts of samples is the one on some sheets, the other on others.
    // Not the same samples on each, or many that lie behind one another would never close
    // the gaps.
    let size=vec2f(textureDimensions(crowd_pages));
    let span=max(length(dpdx(s.uv)*size),length(dpdy(s.uv)*size));
    let near=1.-smoothstep(12.,20.,length(frame.eye.xyz-s.p));
    // A single sample supplies all four coverage bits. Reduce rounding
    // noise on minified nearby pages, keeping full dither on distant sheets.
    let haze=smoothstep(1.,3.,span);
    let jitter=haze*(1.-0.65*near*smoothstep(3.,6.,span));
    let few=(1u<<u32(crowd_page(s.uv,s.kind,haze).a*4.+mix(0.5,s.more.w,jitter)))-1u;
    // A byte became that share, and what is left over from fours of it is as good as chance.
    let turn=u32(s.more.w*255.+0.5)&3u;
    let mask=((few<<turn)|(few>>(4u-turn)))&15u;
    if mask==0u { discard; }
    return mask;
}
@fragment fn crowd_cover_gbuf_fs(s:CrowdGbufOut) {
    if (s.kind&65536u)!=0u {
        let cov=saturate(s.height);
        if cov<crowd_blade_seed(s.uv,s.more.w) { discard; }
        return;
    }
    let haze=crowd_haze(s.uv);
    if crowd_page(s.uv,s.kind,haze).a<crowd_least(s.uv,haze) { discard; }
}
// With only one colour sample, keep the continuous integral of the cut-out.
// The opaque pass stops hidden layers before they need lighting. The holes
// transmit the product of all uncovered shares, in any order.
const CROWD_SOLID=0.995;
fn crowd_fraction(s:CrowdGbufOut)->vec4f {
    if (s.kind&65536u)!=0u {
        return vec4f(1.,1.,1.,saturate(s.height));
    }
    // At rest the sixteen projection phases cover a four by four grid.
    // A full pixel footprint here would integrate across the grid twice.
    // In motion we may keep only one frame. Widen the footprint then.
    let delta=motion_px(s.clip.xy,s.prev_p,s.has_prev>0.5);
    let moving=select(smoothstep(0.03,0.6,length(clamp(delta,vec2f(-1.),vec2f(1.)))),0.,frame.prev_info.x<0.5);
    let near=1.-smoothstep(12.,19.,length(frame.eye.xyz-s.p));
    let still=mix(-2.7,-2.5,smoothstep(1.,1.5,frame.sampling.z))-log2(frame.sampling.z);
    let bias=select(mix(-0.6,mix(still,-1.1,moving),near),0.25,(s.kind&131072u)!=0u);
    let c=textureSampleBias(crowd_pages,crowd_sampler,s.uv,i32(coats[s.kind&255u].skin.x),bias);
    let size=vec2f(textureDimensions(crowd_pages));
    let texels=max(length(dpdx(s.uv)*size),length(dpdy(s.uv)*size))*exp2(bias);
    let edge=1.-smoothstep(1.,2.5,texels);
    let a=c.a;
    // Recover the edge of a magnified texel without hardening flat
    // translucent material or changing the ends of the coverage curve.
    let sharpen=1.25*smoothstep(0.01,0.15,fwidth(a))*edge*near*(1.-moving);
    let coverage=a+sharpen*(a-0.5)*a*(1.-a);
    return vec4f(saturate(c.rgb/max(c.a,1./255.)),coverage);
}
fn crowd_solid_limit(kind:u32)->f32 {
    if (kind&131072u)!=0u { return 1.01; }
    // Near 3D needles write depth once resolved so back shoots never bleed over
    // front sunlit needles in unordered alpha blending; subpixel needles blend.
    return select(CROWD_SOLID,0.80,(kind&65536u)!=0u);
}
@fragment fn crowd_solid_fs(s:CrowdGbufOut) {
    if crowd_fraction(s).a<crowd_solid_limit(s.kind) { discard; }
}
struct LeafLight {
    @location(0) light:vec4f,
    @location(1) cover:vec4f,
}
@fragment fn crowd_edge_fs(s:CrowdGbufOut)->LeafLight {
    let page=crowd_fraction(s);
    if page.a<=0. || page.a>=crowd_solid_limit(s.kind) { discard; }
    let base=CrowdOut(s.clip,s.p,s.normal,s.uv,s.height,s.kind,s.more,s.open);
    return LeafLight(vec4f(crowd_lit(base,page.rgb).rgb,page.a),vec4f(page.a));
}
@fragment fn crowd_edge_gbuf_fs(s:CrowdGbufOut)->GbufferOut {
    let page=crowd_fraction(s);
    // Only cut-outs use this pipeline. Their otherwise unused bark binding
    // holds the combined cover (1 - product of the holes) from LeafLight.
    let cover=textureLoad(crowd_tiles,vec2i(s.clip.xy),0,0).r;
    if cover<0.5 || page.a<=0. || page.a>=crowd_solid_limit(s.kind) { discard; }
    let base=CrowdOut(s.clip,s.p,s.normal,s.uv,s.height,s.kind,s.more,s.open);
    let m=surface_material(crowd_material(base,page.rgb));
    let motion=vertex_motion(s.clip.xy,s.prev_p,s.has_prev>0.5);
    return GbufferOut(vec4f(0.),motion.xy,surface_guide(m,m.n,motion.z,0.),vec4f(m.albedo,packed_finish(m)),vec4f(0.));
}
@fragment fn crowd_cut_fs(s:CrowdOut)->@location(0) vec4f {
    let page=select(crowd_page(s.uv,s.kind,crowd_haze(s.uv)).rgb,vec3f(1.),(s.kind&65536u)!=0u);
    return crowd_lit(s,page);
}
// Distant sheets and the gaps in them each subtend a fraction of a
// pixel. Rounding that fraction to a four-bit mask makes a mountain
// sparkle against the sky. Integrate each sheet over the light behind it.
@fragment fn crowd_distant_fs(s:CrowdOut)->@location(0) vec4f {
    let page=textureSampleBias(crowd_pages,crowd_sampler,s.uv,i32(coats[s.kind&255u].skin.x),0.25);
    if page.a<=0. { discard; }
    let colour=saturate(page.rgb/max(page.a,1./255.));
    return vec4f(crowd_lit(s,colour).rgb,page.a);
}
@fragment fn crowd_fs(s:CrowdOut)->@location(0) vec4f {
    return crowd_lit(s,vec3f(1.));
}
@fragment fn crowd_gbuf_fs(s:CrowdGbufOut)->GbufferOut {
    let base=CrowdOut(s.clip,s.p,s.normal,s.uv,s.height,s.kind,s.more,s.open);
    return gbuffer_out(crowd_material(base,vec3f(1.)),s.p,s.prev_p,s.clip.xy,s.has_prev>0.5,1.);
}
@fragment fn crowd_cut_gbuf_fs(s:CrowdGbufOut)->GbufferOut {
    let base=CrowdOut(s.clip,s.p,s.normal,s.uv,s.height,s.kind,s.more,s.open);
    let page=select(crowd_page(s.uv,s.kind,crowd_haze(s.uv)).rgb,vec3f(1.),(s.kind&65536u)!=0u);
    return gbuffer_out(crowd_material(base,page),s.p,s.prev_p,s.clip.xy,s.has_prev>0.5,1.);
}
@fragment fn crowd_solid_gbuf_fs(s:CrowdGbufOut)->GbufferOut {
    let base=CrowdOut(s.clip,s.p,s.normal,s.uv,s.height,s.kind,s.more,s.open);
    let page=crowd_fraction(s);
    return gbuffer_out(crowd_material(base,page.rgb),s.p,s.prev_p,s.clip.xy,s.has_prev>0.5,1.);
}
/// `page` is what a cut-out shows there.
fn crowd_material(s:CrowdOut, page:vec3f)->Material {
    let coat=coats[s.kind&255u];
    let face=cross(dpdy(s.p),dpdx(s.p));
    let eye=frame.eye.xyz-s.p;
    let far=length(eye);
    var n=normalize(s.normal);
    let outer=n;
    let ways=crowd_ways(s.p,s.uv,n);
    let dx=dpdx(s.uv); let dy=dpdy(s.uv);
    let cut=(s.kind&1024u)!=0u;
    var albedo:vec3f;
    var env=mix(0.3,1.,s.more.y);
    var rough=coat.finish.x;
    var hides=0.;
    // Which of its two colours and tiles it has here, from the first to the second.
    var turned=0.;
    if coat.finish.w>0. {
        albedo=vec3f(s.uv,s.more.w);
    } else if coat.finish.y>0. {
        albedo=mix(coat.low.rgb,coat.high.rgb,clamp(s.more.w+0.35*(s.more.x-0.5),0.,1.))*page;
    } else {
        turned=saturate((s.height-coat.low.w)/max(coat.high.w-coat.low.w,0.01));
        // One bark reaches up into the other in tongues, not to one height all around.
        if turned>0. && turned<1. && coat.skin.x>=0. {
            let tongues=crowd_patches(crowd_round(s,coat)*vec3f(1.,0.35,1.),0.09);
            turned=saturate(turned+3.6*turned*(1.-turned)*(tongues-0.5));
        }
        albedo=mix(coat.low.rgb,coat.high.rgb,turned)*(0.85+0.3*s.more.x);
    }
    if cut && (s.kind&65536u)==0u {
        let layer=i32(coat.skin.x);
        let solid=max(textureSampleGrad(crowd_pages,crowd_sampler,s.uv,layer,dx,dy).a,1./255.);
        let detail=textureSampleGrad(crowd_page_slopes,crowd_sampler,s.uv,layer,dx,dy);
        let slope=clamp((255.*detail.xy-128.)/(127.*solid),vec2f(-1.),vec2f(1.));
        rough=crowd_rough(rough,slope,2.*detail.z/solid,0.7);
        env*=1.-saturate(detail.w/solid);
        n=normalize(n+0.7*(slope.x*ways.right-slope.y*ways.up));
    } else if coat.skin.x>=0. {
        // No two trees show the same places, and tiles above one another do not either.
        let own=vec2f(7.31,3.77)*floor(255.*s.more.x+0.5)*coat.deep.z;
        let deep=mix(coat.deep.x,coat.deep.y,turned)*frame.picture.woods_cracks_in_bark;
        var at=s.uv+own;
        // Cracks have a depth where one stands beside them: the line of sight goes on
        // below the surface until it meets the bark.
        let near=1.-smoothstep(1.5,5.,far);
        if near>0. && deep>0.002 && (s.kind&256u)!=0u {
            let to=eye/far;
            let slant=vec2f(dot(to,ways.right),dot(to,ways.up))/max(dot(to,n),0.25);
            const STEPS=10;
            var below=0.;
            var was=1.;
            for(var i=1;i<=STEPS;i++) {
                let down=f32(i)/f32(STEPS);
                let high=1.-crowd_bark(coat,at-slant*deep*near*down,dx,dy,turned).high;
                if high<=down {
                    let past=down-high; let before=was;
                    below=down-past/max(past+before,1e-4)/f32(STEPS);
                    break;
                }
                was=high-down;
                below=down;
            }
            at-=slant*deep*near*below;
        }
        var bark=crowd_bark(coat,at,dx,dy,turned);
        // A second look elsewhere hides that tiles repeat. From afar nobody sees that.
        let close=1.-smoothstep(25.,45.,far);
        if close>0. {
            let other=crowd_bark(coat,at+vec2f(0.37,0.61)*coat.skin.z*coat.deep.z,dx,dy,turned);
            let patches=crowd_patches(crowd_round(s,coat),0.35);
            bark=crowd_blend(bark,other,close*smoothstep(-0.12,0.12,patches-0.5+0.35*(other.high-bark.high)));
        }
        albedo*=bark.colour;
        n=normalize(n+1.2*(bark.slope.x*ways.right+bark.slope.y*ways.up));
        rough=crowd_rough(rough,bark.slope,bark.square,1.2);
        env*=1.-bark.shadow;
        // Moss climbs from the ground, higher where it is shady, in cushions between the
        // ridges first. The foot is damp.
        let shady=0.5+0.5*dot(outer,vec3f(-0.6,0.2,-0.77));
        let climbs=frame.picture.woods_moss_on_trunks*(0.2+0.7*shady*shady);
        // It dries out where much of the sky is open.
        let damp=coat.sheet.z*(1.2-0.9*s.more.y);
        let foot=damp*(1.2*climbs-s.height);
        // No chance lets it grow higher than that.
        if damp>0. && climbs>0. && (foot>-0.55*climbs || s.height<0.35) {
            let own_moss=vec3f(s.uv+7.31*s.more.x,3.);
            let grown=crowd_patches(own_moss,0.16);
            let grain=crowd_patches(own_moss,0.012);
            let moss=foot/climbs+0.8*(grown-0.5)+0.3*(grain-0.5)-0.45*bark.high;
            hides=smoothstep(0.,0.25,moss);
            albedo=mix(albedo*mix(0.72,1.,smoothstep(0.,0.35,s.height)),
                       mix(vec3f(0.016,0.022,0.006),vec3f(0.062,0.076,0.018),
                           saturate(0.2+0.5*grain+0.4*(grown-0.5)+0.3*bark.high)),0.9*hides);
            n=normalize(mix(n,outer,0.35*hides));
            rough=mix(rough,1.,hides);
        }
    }
    // On a fresh face, how much light a bar-width slot admits.
    if coat.finish.y>0. && (s.kind&256u)!=0u && (coat.skin.x>=0. || coat.finish.w>0.) {
        albedo*=s.open;
        env*=s.open;
    }
    // A blade carries its own linear pigment in the two unused texture
    // coordinates and the tone byte. Wood still uses the ordinary coat.
    let attached_shoot=(s.kind&65536u)!=0u;
    if attached_shoot {
        // Geometric specular anti-aliasing (Tokuyoshi & Kaplanyan 2021) prevents
        // 1-pixel white glints on thin twigs and curved needles while keeping waxy sheen.
        let dndx=dpdx(n);
        let dndy=dpdy(n);
        let var_n=min(dot(dndx,dndx)+dot(dndy,dndy),1.);
        let a_r=rough*rough;
        rough=sqrt(sqrt(min(1.,a_r*a_r+0.65*var_n)));
        if coat.finish.z>0. {
            // Exact match to baked-sheet per-tree tint mix(0.85, 1.15, 0.5 + 0.35*(tint - 0.5)).
            // Blue is stored sRGB-encoded in the 8-bit `tone` channel for low-light precision.
            let bs=saturate(s.more.w);
            let blue=select(pow((bs+0.055)/1.055,2.4),bs/12.92,bs<=0.04045);
            albedo=vec3f(s.uv,blue)*(0.9475+0.105*s.more.x);
            if cut {
                rough=mix(0.65,rough,saturate(s.height));
            }
        }
    }
    var m=material(albedo,rough,0.,n);
    m.owner=OCCLUDERS;
    m.kind=SURFACE_TREE;
    m.outer=outer;
    m.open=env;
    m.wet=rain_on(n.y);
    if coat.finish.z>0. {
        // Leaves: lit as a piece of the crown, darker the deeper they hang in it.
        let through=coat.sheet.y;
        let inside=(1.-saturate(s.open))*frame.picture.woods_darkness_in_crowns;
        m.albedo*=max(1.-(1.-coat.sheet.x)*inside,0.);
        m.open*=max(1.-select(0.6,0.68,attached_shoot)*inside,0.);
        let white=s.more.z*smoothstep(0.25,0.75,n.y)*select(0.,0.8,through<0.9);
        m.albedo=mix(m.albedo,FRESH_SNOW,white);
        m.kind=SURFACE_CROWN;
        if attached_shoot {
            // A 3D cylindrical needle is lit directly on its sunlit side and glows
            // warm green along backlit edges when looking toward the sun.
            m.sun=1.;
            if through>=0.001 {
                let vb=saturate(dot(-eye/max(far,1e-4),frame.sun.xyz));
                let view_back=vb*vb;
                let rim=1.-saturate(dot(n,frame.sun.xyz));
                let past=saturate(0.10*rim+0.95*view_back);
                m.through=m.albedo*vec3f(1.30,1.25,0.40)*through*frame.picture.woods_light_through_leaves;
                m.through_sun=past*0.85;
            }
        } else {
            // Near by one sees from which side the sun shines on each.
            let near=1.-smoothstep(12.,40.,far);
            let side=dot(face,eye)*dot(face,frame.sun.xyz);
            let size=length(face)*length(eye)*length(face)+1e-20;
            let behind=near*(1.-smoothstep(-0.25,0.1,side/size));
            m.sun=1.-behind;
            if through>=0.001 {
                // What shines through is yellower, and shows on the far side of the sun.
                let past=saturate(dot(-n,frame.sun.xyz))*(1.-behind)+behind;
                m.albedo=saturate(m.albedo);
                let tint=leaf_light();
                let passed=m.albedo*tint.rgb*through*frame.picture.woods_light_through_leaves;
                m.through=min(passed,vec3f(1.)-m.albedo);
                m.through_sun=past*tint.w;
            }
        }
    }
    return m;
}
fn crowd_lit(s:CrowdOut, page:vec3f)->vec4f {
    return shade_solid(crowd_material(s,page),s.p,1.);
}
