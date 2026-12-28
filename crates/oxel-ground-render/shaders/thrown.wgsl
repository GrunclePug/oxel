// Water in the air. Joined water is a mesh of patches in which holes open
// until threads are left. Loose water is drops: single ones where one can tell
// them apart. The finer ones are a veil, which takes as much light away as the drops
// cover that lie on the way to the eye. All veils have a coarser picture of their own.
struct Drops {
    place:vec4f,    // centre in the mesh frame, mean diameter of its drops
    strip:vec4f,    // three edges of the box it fills, random spread
    arc:vec4f,      // and seconds since launch
    fan:vec4f,      // and volume share of bubbles
    velocity:vec4f, // and the diameter by which the number of its drops falls e times
    drift:vec4f,    // how far drag has held the mean drop back, and metres of the edge that it left
    silt:vec4f,     // volume shares of sand, silt and clay, and share that has torn off a sheet
    crowd:vec4f,    // drops in all, diameter from which on they are single, square metres that the finer ones cover, and a typical one of those
    lit:vec4f,      // depth of other water towards the sun and the sky, and around it, and what gets past it to the eye
    sunny:vec4f,    // light it sends to the eye in full sun, and share of the sun where its arc begins
    open:vec4f,     // light it sends there from sky and ground, and share of the sun where its arc ends
    weave:vec4f,    // where its crest and its foot lay before it left, along the edge and down, in metres
    tag:vec4u,      // identity, seed that it shares with its row, place in the row, single drops
}
struct Sheet {
    corners:array<vec4f,4>, // place, thickness of the water
    normals:array<vec4f,4>, // normal, 2 whole to 1 threads to 0 drops
    weave:array<vec4f,2>,   // where each corner lay before it left: along the edge and down from the crest, in metres
}
@group(2) @binding(5) var<storage,read> thrown:array<Drops>;
@group(2) @binding(6) var<storage,read> sheets:array<Sheet>;
@group(1) @binding(0) var<storage,read_write> thrown_dark:array<Drops>;

const THROWN_CROWD=16u;   // quads per instance
/// Smoothing time in seconds for the noise in a veil of mist.
const VEIL_SMOOTH=0.0015;
/// Pixels of the picture for each of the veils', as in thrown.rs.
fn veil_pitch()->f32 { return max(1.,floor(frame.viewport.y/720.+0.5)); }
/// How fast something at `p` with this velocity passes an eye that goes and turns, m/s.
fn past_eye(p:vec3f, velocity:vec3f)->vec3f {
    let eye=vec3f(frame.falls[7].w,0.,frame.falls[8].w)-frame.falls[6].xyz;
    return velocity-eye-cross(frame.falls[10].xyz,p-frame.eye.xyz);
}
/// Light of one drop over that of all. One wider than a millimetre swings between flat
/// and long, so that it now shows the sun and now does not. How much that is, is by eye.
fn drop_glint(dice:f32)->f32 { return 0.4-0.6*log(max(1.-dice,0.01)); }

fn water_tint(load:vec3f, d:f32)->vec3f {
    let cross_section=max(load,vec3f(0.))*1.5/vec3f(0.00025,0.000056,0.000008);
    let mineral=dot(cross_section,vec3f(1.));
    let pigment=(cross_section.x*vec3f(0.60,0.41,0.23)+cross_section.y*vec3f(0.34,0.24,0.14)+
                 cross_section.z*vec3f(0.24,0.14,0.095))/max(1e-7,mineral);
    return mix(pigment,vec3f(1.),exp(-mineral*d));
}
/// Light a water sphere sends to the eye on average, per steradian. First
/// moment of geometric rays through a sphere, without diffraction.
fn drop_phase(mu:f32)->f32 {
    let g=0.76852;
    return (1.-g*g)/(12.5663706*pow(1.+g*g-2.*g*mu,1.5));
}
/// Sky and ground a clear drop shows on average. A ray turns by 28 degrees
/// in it, and half of its face looks up.
fn drop_scene(p:vec3f, ray:vec3f)->vec3f {
    let up=clamp(0.5+0.8*ray.y,0.1,0.9);
    let high=normalize(vec3f(ray.x,max(ray.y,0.)+0.35,ray.z));
    return mix(drop_floor(p),style_sky(high),up);
}
/// What lies under water in the air: the water it left, but for dry land that the chart
/// knows. A level surface mirrors 0.066 of light from all sides.
fn drop_floor(p:vec3f)->vec3f {
    var m=water_medium(0.,0.,0.);
    var dry=0.;
    let known=pool_known(p.xz);
    if known>0. {
        let pool=pool_at(p.xz);
        dry=known*clamp(-pool.w,0.,1.);
        m=water_medium(known*max(pool.y,0.),clamp(pool.z/max(pool.y,1e-6),0.,1.),0.);
    }
    let sent=m.shine+water_cloud(m.turn,m.absorb).sent*(1.-m.shine);
    let water=water_out(sent)*water_daylight()+0.066*(frame.ambient.rgb);
    return mix(water,ground_flux(),dry)*0.318309886;
}
/// Colour of light that a thick cloud of drops sends back, where one drop lets through
/// `one` of it. Drops turn light by a mean cosine of 0.77, so most of it crosses many
/// before it comes out again.
fn drop_crowd(one:vec3f)->vec3f {
    let whole=0.23*one/(1.-0.77*one);
    let left=sqrt(max(1.-whole,vec3f(0.)));
    return (1.-left)/(1.+left);
}

@compute @workgroup_size(64) fn thrown_light_cs(@builtin(global_invocation_id) id:vec3u) {
    if id.x>=arrayLength(&thrown_dark) { return; }
    let d=&thrown_dark[id.x];
    let p=(*d).place.xyz;
    let up=vec3f(0.,1.,0.);
    let whole=irradiance_term(incident_uv(up),0).rgb;
    let sky=dot(sky_irradiance(p,up,up,9u),vec3f(1.))/max(dot(whole,vec3f(1.)),1e-8);
    // The mean chord through a sphere is 2D/3, and D here three times the scale.
    let one=water_tint((*d).silt.xyz,(*d).velocity.w*2.);
    let ray=normalize(p-frame.eye.xyz);
    // Dense spray sends light from drop to drop until it leaves evenly.
    let lit=(*d).lit;
    let mixed=1.-exp(-0.25*(lit.x+lit.y+lit.z));
    let tint=mix(one,drop_crowd(one),mixed);
    // Water takes nothing from the light, and what gets through falls with the
    // inverse of the depth (two-stream limit, with the 0.77 that a drop sends
    // forward).
    let above=(0.3+0.7/(1.+0.17*(lit.y+0.5*lit.z)))*sky;
    let even=mix(drop_scene(p,ray)*mix(0.4,1.,sky),frame.ambient.rgb*(above*0.318309886),mixed);
    let sun=frame.insolation.rgb*(frame.sun.w*(drop_phase(dot(ray,frame.sun.xyz))+0.16*mixed));
    let far=0.35*(*d).arc.xyz;
    let open=style_air(p,style_spray(tint,even));
    (*d).open=vec4f(open,visibility_at(p+far,frame.sun.xyz));
    (*d).sunny=vec4f(style_air(p,style_spray(tint,even+sun))-open,visibility_at(p-far,frame.sun.xyz));
}

struct ThrownOut {
    @builtin(position) clip:vec4f,
    // Drops: place in the quad along and across in pixels, and half their way and
    // their half width.
    // Sheets: metres along the edge and down from the crest before it left,
    // thickness, how well it hangs together.
    @location(0) at:vec4f,
    @location(1) haze:vec4f,
    @location(2) p:vec3f,
    @location(3) color:vec4f,   // mean light, and share of a pixel hidden or share of bubbles
    @location(4) normal:vec3f,
    // Sheets: metres now per metre along the edge, and what gets past other water to the
    // eye. Veils: depth of other water towards the sun and the sky, and metres along and
    // across the way it passes the eye.
    @location(5) strip:vec4f,
    @location(6) arc:vec3f,                        // and per metre down from the crest. Veils: place at launch
    @location(7) @interpolate(flat) tag:vec4u,     // 0 drop 2 sheet, parcel, seed
    @location(8) tint:vec4f,    // colour of the water, share of the sun. Veils: its light in the sun, own depth
}
fn thrown_none()->ThrownOut {
    var out:ThrownOut;
    out.clip=vec4f(0.,0.,-1.,1.);
    return out;
}
/// How much light a place `t` of the way along the arc of a parcel gets, from
/// -0.5 to 0.5, and which share of the sun that is.
fn thrown_light(parcel:u32, p:vec3f, t:f32)->vec4f {
    let d=&thrown[parcel];
    let lit=(*d).lit;
    // Of dense spray one sees the face towards the eye.
    let view=normalize(frame.eye.xyz-p);
    let face=view*(0.5-0.5*exp(-0.5*lit.z));
    let near=clamp(0.5-dot((p-(*d).place.xyz)/0.3+face,frame.sun.xyz),0.,2.);
    let sun=mix((*d).sunny.w,(*d).open.w,clamp(t+0.5,0.,1.))/(1.+0.17*(lit.x+lit.z*near));
    return vec4f((*d).open.rgb+(*d).sunny.rgb*sun,sun);
}
/// Share of what a drop shows that comes from beyond the crowd around it.
fn thrown_alone(parcel:u32)->f32 {
    let lit=thrown[parcel].lit;
    return exp(-0.25*(lit.x+lit.y+lit.z));
}
/// What one drop or a few show: the light of the crowd around them, and as far
/// as they are alone, what lies behind. A sphere turns light by 28 degrees on
/// average, to a side that `dice` picks.
fn thrown_look(parcel:u32, p:vec3f, light:vec4f, dice:f32)->vec3f {
    let d=&thrown[parcel];
    let alone=thrown_alone(parcel);
    if alone<0.02 || inspect_material() { return light.rgb; }
    let q=water_project(p);
    let z=behind_depth(q.xy);
    let away=clamp(select(9.,frame.phase.w/z-q.z,z>0.),0.05,9.);
    let ray=normalize(p-frame.eye.xyz);
    let right=normalize(cross(ray,vec3f(0.,1.,0.))+vec3f(1e-6,0.,0.));
    let turn=6.2831853*dice;
    let seen=scene_along(p,normalize(ray+0.53*(cos(turn)*right+sin(turn)*cross(right,ray))),away);
    let tint=water_tint((*d).silt.xyz,(*d).velocity.w*2.);
    return mix(light.rgb,style_spray(tint,seen)+(*d).sunny.rgb*light.w,alone);
}
/// Drops wider than this burst in the air (Villermaux and Bossa 2009), in m.
const LARGEST_DROP=0.006;
/// Ropes that a parcel tears into, how much of its width they wind through, the share of
/// drops on them, and the time in s after which these have strayed from them.
const ROPES=5u;
const WINDS=0.35;
const ROPED=0.8;
const STRAYS=0.5;
/// Smooth numbers from -0.7 to 0.7 along the row in which rope `j` leaves.
fn rope_winds(row:u32, j:u32, along:f32)->vec4f {
    let step=floor(along);
    let t=along-step;
    let seed=row^(j*0x2f6e2b1u);
    let a=body_dice(seed,u32(i32(step)+64));
    let b=body_dice(seed,u32(i32(step)+65));
    return mix(a,b,t*t*(3.-2.*t))*1.4-0.7;
}
/// Where drop `i` of a parcel is. A sheet tears into ropes along the way it flies, from
/// crest to foot, that go on through all the parcels of a row. They pinch into drops,
/// which stray from them.
fn drop_place(parcel:u32, i:u32)->vec3f {
    let d=&thrown[parcel];
    let seed=(*d).tag.x;
    let own=body_dice(seed,i);
    let bell=body_bell(body_dice(seed+0x51f15e5u,i)).xyz;
    let row=(*d).tag.y;
    let j=(i*7u)%ROPES;
    let knot=body_dice(row^0x51f3u,j);
    let strip=(*d).strip.xyz;
    let arc=(*d).arc.xyz;
    let wide=(*d).strip.w;
    // Beads sit closer in some places of a rope than in others.
    let v=own.x-0.5+0.06*sin(6.2831853*(3.*own.x+knot.w));
    let winds=rope_winds(row,j,2.*(f32((*d).tag.z)+v));
    // Some come from the film between the ropes and lie anywhere from the start.
    let roped=own.w<ROPED;
    let strays=select(1.,clamp((*d).arc.w/STRAYS,0.05,0.7),roped);
    let u=mix((f32(j)+knot.x)/f32(ROPES)-0.5+WINDS*winds.x,own.y-0.5,strays*strays);
    return (*d).place.xyz+strip*u+arc*v+(*d).fan.xyz*mix(knot.y-0.5,own.z-0.5,strays)
        +wide*(1.2*winds.yzw*(1.-strays)+strays*bell);
}
fn pixels_at(p:vec3f)->f32 {
    let row=vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y);
    return length(row)*frame.viewport.y*0.5/dot(vec4f(p,1.),transpose(frame.view_proj)[3]);
}
/// A quad along the way from `a` to `b`, `out` pixels longer at both ends and
/// `half` pixels wide to both sides.
struct Bar { clip:vec4f, at:vec4f, along:vec2f }
fn bar(corner:u32, a:vec3f, b:vec3f, longer:f32, half:f32)->Bar {
    let ends=array<vec4f,2>(frame.view_proj*vec4f(a,1.),frame.view_proj*vec4f(b,1.));
    if min(ends[0].w,ends[1].w)<=LOOSE_NEAR { return Bar(vec4f(0.,0.,-1.,1.),vec4f(0.,0.,1.,1.),vec2f(1.,0.)); }
    let scale=vec2f(0.5,-0.5)*frame.viewport.xy;
    let way=(ends[1].xy/ends[1].w-ends[0].xy/ends[0].w)*scale;
    let long=length(way);
    let along=select(vec2f(1.,0.),way/max(long,1e-6),long>1e-4);
    let side=vec2f(f32(corner&1u),f32(corner>>1u))*2.-1.;
    let off=along*(side.x*longer)+vec2f(-along.y,along.x)*(side.y*half);
    var clip=ends[corner&1u];
    clip+=vec4f(off/scale*clip.w,0.,0.);
    return Bar(clip,vec4f(side*vec2f(0.5*long+longer,half),0.5*long+longer,half),along);
}
@vertex fn thrown_vs(@builtin(vertex_index) v:u32, @location(0) batch:vec2u)->ThrownOut {
    if batch.y>>31u==1u { return sheet_corner(v,batch.x,batch.y&0x7fffffffu); }
    return drop_corner(batch.x,batch.y+v/4u,v%4u);
}
@vertex fn veil_vs(@builtin(vertex_index) v:u32, @location(0) batch:vec2u)->ThrownOut {
    if v/4u>=batch.y { return thrown_none(); }
    return veil_corner(batch.x+v/4u,v%4u);
}
fn drop_corner(parcel:u32, i:u32, corner:u32)->ThrownOut {
    let d=&thrown[parcel];
    if i>=(*d).tag.w { return thrown_none(); }
    let dice=body_dice((*d).tag.x+0x3d2c1b7u,i);
    // A falling drip or row of drips already has a measured size.
    // Only spray from the breakup of a sheet needs the size distribution.
    var wet=(*d).place.w;
    var shown=(*d).silt.w;
    var p=(*d).place.xyz;
    if (*d).crowd.y==0. {
        if (*d).crowd.x>1. { p=drop_place(parcel,i); }
    } else {
        // Their number falls e times with each third of the mean size. The
        // largest comes first, so a closer look only adds smaller ones.
        wet=min(-(*d).velocity.w*log(min((f32(i)+dice.y)/(*d).crowd.x,1.)),LARGEST_DROP);
        shown*=smoothstep((*d).crowd.y,1.5*(*d).crowd.y,wet);
        if shown<=0. { return thrown_none(); }
        // Drag slows a drop by its size to the power -1.3 between Stokes'
        // law and Newton's. Large ones fly on, small ones stay behind.
        let sorted=clamp(pow(max(wet,1e-6)/(*d).place.w,-1.3)-1.,-0.6,0.8);
        p=drop_place(parcel,i)+(*d).drift.xyz*sorted;
    }
    let px=pixels_at(p);
    if px<=0. { return thrown_none(); }
    let r=0.5*wet*px;
    let way=past_eye(p,(*d).velocity.xyz)*(0.5*water_exposure());
    // Keep the entire last pixel in the quad. Only the physical radius
    // enters the coverage in thrown_fs.
    let pad=max(1.415,r+0.75);
    let quad=bar(corner,p-way,p+way,pad,pad);
    var out:ThrownOut;
    out.clip=quad.clip;
    out.at=vec4f(quad.at.xy,quad.at.z-pad,r);
    out.strip=vec4f(quad.along,0.,0.);
    out.p=p;
    out.haze=haze_before(p);
    let light=thrown_light(parcel,p,clamp(dot(p-(*d).place.xyz,(*d).arc.xyz)/max(dot((*d).arc.xyz,(*d).arc.xyz),1e-6),-0.5,0.5));
    let share=shown*(*d).lit.w;
    var mean=light.rgb;
    if r<1. { mean=thrown_look(parcel,p,light,dice.z); }
    out.color=vec4f(mean,share);
    out.normal=vec3f(r,thrown_alone(parcel),0.);
    out.tag=vec4u(0u,parcel,0u,0u);
    out.tint=vec4f(water_tint((*d).silt.xyz,(*d).velocity.w*2.),light.w);
    if inspect_material() { out.color=vec4f(vec3f(0.05,0.53,0.96)+(*d).silt.xyz,share); }
    return out;
}
/// Torn water lies in ropes along the way it flies. Width in m of the widest in the water
/// before it left, their length in the air over that, and how uneven the logarithm of its
/// density is among those and among each half as wide. Read by eye from photographs of
/// cars in fords.
const ROPE_M=0.28;
const ROPE_LONG=1.8;
const ROPE_SIZES=6;
const ROPE_DEEP=0.35;
/// Least depth of a torn sheet over its length. It flaps before it tears.
const FLAPPED=0.05;
/// Reach of the veil of a parcel over the standard deviation of its drops.
const VEIL_REACH=2.4;
/// The veil faces the eye. It is an ellipse as wide as the parcel looks from there.
fn veil_corner(parcel:u32, corner:u32)->ThrownOut {
    let d=&thrown[parcel];
    // Fine drops fall behind the others.
    let at=(*d).place.xyz+0.2*(*d).drift.xyz;
    let far=distance(at,frame.eye.xyz);
    let px=pixels_at(at)/veil_pitch();
    if (*d).crowd.z<=0. || px<=0. || far<LOOSE_NEAR { return thrown_none(); }
    let ray=(at-frame.eye.xyz)/far;
    let right=normalize(cross(ray,vec3f(0.,1.,0.))+vec3f(1e-6,0.,0.));
    let high=cross(right,ray);
    // How its drops spread across the view and along it.
    let edges=array<vec3f,4>((*d).strip.xyz/3.,(*d).arc.xyz/3.,(*d).fan.xyz/3.,(*d).drift.xyz*0.4);
    let flaps=FLAPPED*(length((*d).strip.xyz)+length((*d).arc.xyz))+0.015;
    let own=(*d).strip.w*(*d).strip.w+flaps*flaps;
    var spread=vec3f(own,own,0.);
    var deep=own;
    for(var k=0;k<4;k++) {
        let e=vec2f(dot(edges[k],right),dot(edges[k],high));
        spread+=vec3f(e*e,e.x*e.y);
        deep+=pow(dot(edges[k],ray),2.);
    }
    let mean=0.5*(spread.x+spread.y);
    let off=length(vec2f(0.5*(spread.x-spread.y),spread.z));
    let turn=0.5*atan2(2.*spread.z,spread.x-spread.y+1e-12);
    let half=max(VEIL_REACH*sqrt(vec2f(mean+off,max(mean-off,0.))),vec2f(1./px));
    let side=vec2f(f32(corner&1u),f32(corner>>1u))*2.-1.;
    let q=side*half;
    let flat=vec2f(cos(turn)*q.x-sin(turn)*q.y,sin(turn)*q.x+cos(turn)*q.y);
    let p=at+right*flat.x+high*flat.y;
    var out:ThrownOut;
    out.clip=frame.view_proj*vec4f(p,1.);
    if out.clip.w<=LOOSE_NEAR { return thrown_none(); }
    deep=max(sqrt(deep),1e-3);
    // An eye among the drops has only some of them before it.
    let before=smoothstep(0.,1.,far/(2.*max(half.x,half.y)));
    out.at=vec4f(side,3.*(*d).crowd.z/(3.14159265*half.x*half.y)*before,deep);
    out.p=p;
    out.haze=haze_before(p);
    let light=thrown_light(parcel,p,clamp(dot(p-(*d).place.xyz,(*d).arc.xyz)/max(dot((*d).arc.xyz,(*d).arc.xyz),1e-6),-0.5,0.5));
    out.color=vec4f((*d).open.rgb,(*d).crowd.w);
    out.tint=vec4f((*d).sunny.rgb*light.w,(*d).lit.z);
    if inspect_material() {
        out.color=vec4f(vec3f(0.05,0.53,0.96)+(*d).silt.xyz,(*d).crowd.w);
        out.tint=vec4f(0.);
    }
    let v=(*d).velocity.xyz;
    // The place in the sheet that it was. Neighbours agree on it, so ropes go on from one
    // to the next. Where the parcel is seen edge on nothing tells the places apart.
    let s2=vec2f(dot((*d).strip.xyz,right),dot((*d).strip.xyz,high));
    let a2=vec2f(dot((*d).arc.xyz,right),dot((*d).arc.xyz,high));
    let least=own;
    let ss=dot(s2,s2)+least;
    let aa=dot(a2,a2)+least;
    let sa=dot(s2,a2);
    let to=vec2f(dot(s2,flat),dot(a2,flat));
    let uv=vec2f(aa*to.x-sa*to.y,ss*to.y-sa*to.x)/max(ss*aa-sa*sa,1e-12);
    let crest=(*d).weave.xy;
    let foot=(*d).weave.zw;
    let longer=clamp(length((*d).arc.xyz)/max(foot.y-crest.y,1e-3),0.5,3.0);
    // How far it has strayed from the sheet counts as well. Drops without one, as from a
    // panel, have nothing else.
    let beside=flat-s2*uv.x-a2*uv.y;
    out.arc=vec3f(mix(crest,foot,uv.y+0.5)+vec2f(uv.x*(*d).drift.w,0.)
        +beside*vec2f(1.,1./longer),log2(longer));
    // Metres along the way on which it passes the eye and beside it.
    let past=past_eye(at,v);
    let goes=vec2f(dot(past,right),dot(past,high));
    let pace=length(goes);
    let drawn=select(vec2f(1.,0.),goes/max(pace,1e-6),pace>1e-3);
    out.strip=vec4f((*d).lit.xy,dot(flat,drawn),dot(flat,vec2f(-drawn.y,drawn.x)));
    out.normal=vec3f(px,pace*VEIL_SMOOTH*px,(*d).strip.w);
    out.tag=vec4u(1u,parcel,(*d).tag.x,0u);
    return out;
}
fn sheet_corner(v:u32, parcel:u32, index:u32)->ThrownOut {
    // Four by four quads. Between the corners the sheet curves as their
    // normals say (Boubekeur and Alexa 2008).
    let s=&sheets[index];
    let quad=v/4u;
    let a=vec2f(f32(quad%4u+(v&1u)),f32(quad/4u+((v>>1u)&1u)))*0.25;
    let w=array<f32,4>((1.-a.x)*(1.-a.y),a.x*(1.-a.y),(1.-a.x)*a.y,a.x*a.y);
    var level=vec4f(0.);
    var lean=vec4f(0.);
    for(var i=0;i<4;i++) {
        level+=w[i]*(*s).corners[i];
        lean+=w[i]*(*s).normals[i];
    }
    var bent=vec3f(0.);
    for(var i=0;i<4;i++) {
        let n=(*s).normals[i].xyz;
        bent+=w[i]*(level.xyz-n*dot(level.xyz-(*s).corners[i].xyz,n));
    }
    let p=mix(level.xyz,bent,0.5);
    let d=&thrown[parcel];
    var out:ThrownOut;
    out.clip=frame.view_proj*vec4f(p,1.);
    out.p=p;
    out.haze=haze_before(p);
    out.normal=lean.xyz;
    let was=array<vec2f,4>((*s).weave[0].xy,(*s).weave[0].zw,(*s).weave[1].xy,(*s).weave[1].zw);
    out.at=vec4f(w[0]*was[0]+w[1]*was[1]+w[2]*was[2]+w[3]*was[3],level.w,lean.w);
    // How the patch has been drawn out since: its two edges now, by the same then.
    let strip=mix((*s).corners[1].xyz-(*s).corners[0].xyz,(*s).corners[3].xyz-(*s).corners[2].xyz,a.y);
    let arc=mix((*s).corners[2].xyz-(*s).corners[0].xyz,(*s).corners[3].xyz-(*s).corners[1].xyz,a.x);
    let strip_was=mix(was[1]-was[0],was[3]-was[2],a.y);
    let arc_was=mix(was[2]-was[0],was[3]-was[1],a.x);
    let part=strip_was.x*arc_was.y-strip_was.y*arc_was.x;
    let over=select(-1.,1.,part>=0.)/max(abs(part),1e-6);
    out.strip=vec4f((strip*arc_was.y-arc*strip_was.y)*over,(*d).lit.w);
    out.arc=(arc*strip_was.x-strip*arc_was.x)*over;
    out.tag=vec4u(2u,parcel,select((*d).tag.x,0u,(*d).tag.y>>31u==0u),0u);
    let light=thrown_light(parcel,(*d).place.xyz,0.);
    // The same way in all patches, or each shows the same shades again, like scales.
    let sent=0.5*(thrown_look(parcel,p,light,0.25)+thrown_look(parcel,p,light,0.75));
    out.color=vec4f(sent,(*d).fan.w);
    out.tint=vec4f(water_tint((*d).silt.xyz,0.004),light.w);
    if inspect_material() { out.color=vec4f(vec3f(0.05,0.53,0.96)+(*d).silt.xyz,0.); }
    return out;
}

/// A drop can be millimetres in front of a panel, even when looking up.
/// At the depth of the background, try the picture along the bent ray.
/// A ray that goes back out of view sees the sky or the ground.
fn drop_ray(p:vec3f,ray:vec3f,away:f32,blur:f32)->vec3f {
    let step=dot(ray,transpose(frame.view_proj)[3].xyz);
    if step>0. {
        let q=water_project(p+ray*(away/max(step,0.01)));
        if all(q.xy>=vec2f(0.)) && all(q.xy<=vec2f(1.)) {
            let z=behind_depth(q.xy);
            if z>0. && frame.phase.w>=(q.z-away)*z { return behind_at(q.xy); }
        }
    }
    if ray.y>=0.05 { return sky_smeared(p,ray,blur); }
    let floor=drop_floor(p);
    if ray.y<=-0.05 { return floor; }
    return mix(floor,style_sky(ray),smoothstep(-0.05,0.05,ray.y));
}
/// Radiance through and off a smooth body of water whose far side curves as
/// the near one does, as in a drop or a thread. `r` is its radius in pixels.
fn water_traced(p:vec3f, n:vec3f, view:vec3f, tint:vec3f, sun_share:f32, r:f32, drop:bool)->vec3f {
    let nv=clamp(dot(n,view),0.02,1.);
    let mirror=0.02+0.98*pow(1.-nv,5.);
    let sun=frame.insolation.rgb*(frame.sun.w*sun_share);
    // One pixel sees this spread of normals. Both images of the sun widen by it.
    let blur=0.8/max(r,1.);
    let bounce=reflect(-view,n);
    let shine=exp((dot(bounce,frame.sun.xyz)-1.)/(2.*blur*blur))/(12.566*blur*blur);
    let away=behind_away(p,1.6);
    var reflected:vec3f;
    if drop { reflected=drop_ray(p,bounce,away,blur); }
    else { reflected=style_sky(bounce); }
    var light=(reflected+sun*min(shine,40.))*mirror;
    // Into the drop, across it and out at the far side.
    let within=refract(-view,n,1./1.333);
    let far=n-2.*dot(n,within)*within;
    var beyond=refract(within,-far,1.333);
    if dot(beyond,beyond)<0.5 { beyond=reflect(within,-far); }
    let glow=exp((dot(beyond,frame.sun.xyz)-1.)/(1.2*blur*blur+0.01))/(3.77*blur*blur+0.0314);
    var through:vec3f;
    if drop { through=drop_ray(p,beyond,away,blur); }
    else { through=scene_along(p,beyond,away); }
    light+=tint*(through+sun*min(glow,12.))*(1.-mirror)*(1.-mirror);
    return style_spray(vec3f(1.),light);
}
/// Metres from a point to what the picture shows behind it, at most `far`.
fn behind_away(p:vec3f, far:f32)->f32 {
    let q=water_project(p);
    let z=behind_depth(q.xy);
    return clamp(select(far,frame.phase.w/z-q.z,z>0.),0.03,far);
}
/// What the picture behind shows `away` metres along a ray, or the sky.
fn scene_along(p:vec3f, ray:vec3f, away:f32)->vec3f {
    let sky=style_sky(ray);
    if ray.y>=0.05 { return sky; }
    let q=frame.view_proj*vec4f(p+ray*away,1.);
    let uv=q.xy/q.w*vec2f(0.5,-0.5)+0.5;
    if q.w<=0.1 || any(uv<=vec2f(0.)) || any(uv>=vec2f(1.)) { return mix(drop_floor(p),sky,smoothstep(-0.05,0.05,ray.y)); }
    return mix(behind_at(uv),sky,smoothstep(-0.05,0.05,ray.y));
}
/// How many drops there are where `mean` are to be expected.
fn poisson(mean:f32, dice:vec2f)->f32 {
    if mean>6. {
        return max(0.,mean+sqrt(mean)*sqrt(-2.*log(max(dice.x,1e-7)))*cos(6.2831853*dice.y));
    }
    var left=dice.x;
    var p=exp(-mean);
    var n=0.;
    for(;n<16. && left>p;n+=1.) {
        left-=p;
        p*=mean/(n+1.);
    }
    return n;
}
/// Noise in the plane, one wide.
fn noise_flat(q:vec2f, layer:f32)->vec4f {
    return textureSampleLevel(noise_volume,pack_sampler,vec3f(q,layer+0.5)*(1./32.),0.);
}
/// The veil of a parcel: all its drops that are too fine to be told apart.
@fragment fn veil_fs(s:ThrownOut)->@location(0) vec4f {
    let q2=s.arc.xy;
    let apart=vec2f(length(vec2f(dpdx(q2.x),dpdy(q2.x))),length(vec2f(dpdx(q2.y),dpdy(q2.y))));
    let inner=max(1.-dot(s.at.xy,s.at.xy),0.);
    if s.at.z*inner*inner<0.002 { return vec4f(0.); }
    // Only what lies strictly in front of the opaque surface counts; never let spray
    // behind the outboard cowlings or transom bleed onto their foreground faces.
    let q=water_project(s.p);
    let z=behind_depth(q.xy);
    let ahead=frame.phase.w/z-q.z;
    let before=select(1.,smoothstep(0.0,0.75*s.at.w,ahead),z>0.);
    if before<=0. { return vec4f(0.); }
    let px=s.normal.x;
    let seed=s.tag.z;
    let own=body_dice(seed,0x7e11u);
    // Water tears unevenly, on all scales. What is finer than a pixel does not show.
    var lumps=0.;
    var uneven=0.;
    // It has been drawn out since, and they have broken up on the way.
    let drawn_out=min(floor(s.arc.z),1.5);
    let more=smoothstep(0.,1.,s.arc.z-drawn_out);
    let tall=min(exp2(drawn_out)/ROPE_LONG,1.8);
    let bends=0.25*ROPE_M*noise_flat(vec2f(q2.x,q2.y*tall*2.)/(0.75*ROPE_M),2.).x;
    for(var k=0;k<ROPE_SIZES;k++) {
        let wide=ROPE_M*exp2(-f32(k));
        let seen=smoothstep(1.,3.,wide/max(apart.x,apart.y*tall));
        if seen<=0. { break; }
        // The random speeds that the break-up left have mixed the small ones.
        let size=ROPE_DEEP*wide/(wide+0.05*s.normal.z)*seen;
        let across=(q2.x+bends)/wide;
        // The finer they are the shorter: what is left of the last ones are drops.
        let down=q2.y*tall*exp2(0.3*f32(k))/wide;
        var here=noise_flat(vec2f(across,down*select(1.,2.,k>2 && more>0.5)),7.*f32(k)).w;
        // One does not see the small ones change over.
        if k<3 { here=mix(here,noise_flat(vec2f(across,2.*down),7.*f32(k)).w,more); }
        lumps+=size*here;
        uneven+=size*size;
    }
    // Fine local breakup ensures small or stretched spray parcels stay gossamer mist
    // rather than solid opaque white blots or zebra bars against dark cowlings.
    let local_q=s.at.xy*2.4+own.xy*11.;
    let wisp=0.55*noise_flat(local_q,13.).w+0.45*noise_flat(local_q*2.5+own.zw*7.,23.).w;
    lumps+=0.45*wisp;
    uneven+=0.20;
    // Near the rim only the thick ropes are left. Bound the log-normal tail and keep single-parcel
    // optical depth in the translucent mist regime; overlapping parcels still build a dense plume.
    let edge=1.+0.45*(1.-inner);
    let tau0=0.55*(1.-exp(-s.at.z*0.18));
    let feather=inner*inner*inner;
    let clump=exp(clamp(edge*lumps-0.5*edge*edge*uneven,-3.0,1.0));
    var thick=tau0*feather*before*clump;
    // Fine sub-pixel mist keeps mild stochastic grain without single-drop disc blowups.
    let pitch=exp2(ceil(log2(1./px)));
    let drawn=1.+min(0.6*s.normal.y/(pitch*px),2.5);
    let grid=s.strip.zw/(pitch*vec2f(drawn,1.))+64.*own.zw;
    let cell=vec2i(floor(grid));
    let dice=body_dice(seed^u32(cell.x*7919),u32(cell.y)+0x51e7u);
    let expected=max(thick*pitch*pitch*drawn/s.color.w,1e-6);
    let few=exp(-0.6*expected);
    let grain=clamp(poisson(expected,dice.xy)/expected,0.,1.8);
    thick*=mix(grain,1.,few*0.85);
    let rim=smoothstep(0.0,0.48,inner+0.20*wisp);
    let cover=(1.-exp(-thick))*rim;
    let deep=s.tint.w*exp(clamp(0.6*lumps,-2.,1.5));
    let above=(0.3+0.7/(1.+0.17*(s.strip.y+0.5*deep)))/(0.3+0.7/(1.+0.17*(s.strip.y+0.5*s.tint.w)));
    let light=(s.color.rgb*above+s.tint.rgb*((1.+0.17*(s.strip.x+s.tint.w))/(1.+0.17*(s.strip.x+deep))))*mix(1.,drop_glint(dice.w),few);
    // Between the ropes one looks at others farther in, which stand in their shade.
    let front=mix(1.,clamp(0.85+0.3*lumps,0.5,1.25),cover);
    return vec4f(light*front*s.haze.a+s.haze.rgb,1.)*cover;
}
/// The picture of all veils over the finer one. Each of its pixels counts by how near
/// to the place seen here its own one lies, so that nothing shines around the edge of
/// what stands before the spray.
@fragment fn veil_over_fs(f:Fullscreen)->@location(0) vec4f {
    let last=vec2i(textureDimensions(behind_clouds))-1;
    let at=f.uv*vec2f(last+1)-0.5;
    let first=vec2i(floor(at));
    let part=at-floor(at);
    let here=behind_depth(f.uv);
    var sum=vec4f(0.);
    var all=0.;
    for(var k=0;k<4;k++) {
        let by=vec2i(k&1,k>>1);
        let cell=clamp(first+by,vec2i(0),last);
        let there=behind_depth((vec2f(cell)+0.5)/vec2f(last+1));
        let near=mix(1.-part,part,vec2f(by));
        let share=near.x*near.y*(exp(-40.*abs(here-there)/max(max(here,there),1e-9))+1e-4);
        sum+=share*textureLoad(behind_clouds,cell,0);
        all+=share;
    }
    return sum/all;
}
/// A drop smaller than a pixel shares its actual area between neighbouring
/// pixels. Integrate the linear filter over its path along the longer axis,
/// then share each column between the two rows beside the centreline.
/// These weights still add to one at a slant and between pixel centres.
fn fine_disc(at:vec4f,along:vec2f)->f32 {
    let pixel=along*at.x+vec2f(-along.y,along.x)*at.y;
    let vertical=abs(along.y)>abs(along.x);
    let p=select(pixel,pixel.yx,vertical);
    let d=select(along,along.yx,vertical);
    let span=max(abs(d.x)*at.z,1e-4);
    let u=clamp(p.x+vec2f(span,-span),vec2f(-1.),vec2f(1.));
    let area=u*(1.-0.5*abs(u));
    let w=(area.x-area.y)/(2.*span);
    let y=p.y-(d.y/d.x)*clamp(p.x,-span,span);
    return 3.14159265*at.w*at.w*w*max(0.,1.-abs(y));
}
/// Integral from zero to x of a one-pixel box swept from -way to +way.
/// The density is constant in the middle, with two linear ramps at the ends.
fn shutter(x:vec2f,way:f32)->vec2f {
    let big=max(0.5,way);
    let small=clamp(way,1e-5,0.5);
    let t=min(abs(x),vec2f(big+small));
    let ramp=max(t-(big-small),vec2f(0.));
    return sign(x)*(t-ramp*ramp/(4.*small))/(2.*big);
}
/// The part of this pixel covered by a moving disc, averaged over the
/// exposure. Across the streak use the RMS chord over the part of the pixel
/// within the disc. Along it integrate the time spent over that chord.
fn swept_disc(at:vec4f)->f32 {
    let y=abs(at.y);
    let lo=max(y-0.5,-at.w);
    let hi=min(y+0.5,at.w);
    let width=max(hi-lo,0.);
    let mid=0.5*(lo+hi);
    let half=sqrt(max(at.w*at.w-mid*mid-width*width/12.,0.));
    let share=shutter(at.x+vec2f(half,-half),at.z);
    return width*(share.x-share.y);
}
@fragment fn thrown_fs(s:ThrownOut)->@location(0) vec4f {
    if s.tag.x==2u { return sheet_seen(s); }
    let r=s.at.w;
    var area=swept_disc(s.at);
    if r<1. { area=mix(fine_disc(s.at,s.strip.xy),area,smoothstep(0.5,1.,r)); }
    let cover=min(area,1.)*s.color.w;
    if cover<=0. { return vec4f(0.); }
    var color=s.color.rgb;
    if r>0.5 && !inspect_material() {
        // Trace from the midpoint of the chord that passes this pixel.
        let x=sign(s.at.x)*max(abs(s.at.x)-s.at.z,0.);
        let q=vec2f(x,s.at.y);
        let flat=q/max(r,length(q)+0.05);
        let along=s.strip.xy;
        let e=flat.x*along+flat.y*vec2f(-along.y,along.x);
        let view=normalize(frame.eye.xyz-s.p);
        let right=normalize(cross(vec3f(0.,1.,0.),view)+vec3f(1e-6,0.,0.));
        let n=normalize(right*e.x-cross(view,right)*e.y+view*sqrt(max(0.,1.-dot(e,e))));
        let traced=water_traced(s.p,n,view,s.tint.rgb,s.tint.w,r,true);
        color=mix(color,style_air(s.p,traced),smoothstep(0.5,1.,r)*s.normal.y);
    }
    return vec4f(color*s.haze.a+s.haze.rgb,1.)*cover;
}

/// Metres between the holes in a sheet, along the edge it left and down from the
/// crest.
const HOLES_M=vec2f(0.05,0.14);
/// How far its two faces lean, whole and torn. A film pulled tight is smooth.
const LEANS=vec2f(0.05,0.12);
/// Radius of the rim around a hole over the width of the hole, at most. A thicker one sheds
/// drops as it runs back, by assumption, and between the rims the film stays clear.
const RIM=0.09;
/// Share of its light that a churned sheet scatters at ripples too fine to draw, when it
/// leaves and when it tears, and the brightest that it mirrors the sun. By eye.
const CHURNED=vec2f(0.05,0.25);
const GLINTS=8.;
fn sheet_noise(q:vec2f, k:f32, seed:f32)->vec4f {
    return textureSampleLevel(noise_volume,pack_sampler,vec3f(q*k,seed*0.37+9.*k)*(1./32.),0.);
}
fn sheet_seen(s:ThrownOut)->vec4f {
    let view=normalize(frame.eye.xyz-s.p);
    let strip=length(s.strip.xyz);
    let arc=length(s.arc);
    let size=max(vec2f(strip,arc)*HOLES_M,vec2f(1e-4));
    let q=s.at.xy/HOLES_M;
    let seed=f32(s.tag.z&1023u);
    let across=max(vec2f(length(vec2f(dpdx(q.x),dpdy(q.x))),length(vec2f(dpdx(q.y),dpdy(q.y)))),vec2f(1e-5));
    let pixel=max(length(across*size)*0.7,1e-5);
    // Eddies have twisted the threads.
    let twist=sheet_noise(q,0.6,seed);
    let border=border_at(q+0.35*twist.xw,size,seed);
    let whole=s.at.w;
    let thick=max(s.at.z,1e-5);
    // The water of a hole gathers in the threads around it.
    let wide=sqrt(size.x*size.y);
    let thread=min(0.8*sqrt(thick*min(size.x,size.y)*0.318),RIM*wide)*(0.7+0.6*twist.y*twist.y);
    // Each hole opens at a time of its own, and its rim runs back until only
    // the thread between it and the next one is left.
    let begins=1.5-0.5*border.dice;
    let opened=clamp((begins-whole)/0.35,0.,1.);
    var half=mix(1.2*wide,thread,sqrt(opened));
    // Then the thread pinches into beads nine of its radii apart.
    let pinch=clamp(1.-whole,0.,1.);
    half*=1.-pinch*(0.45+0.5*cos(6.2831853*border.along/(9.*thread)+20.*border.dice));
    let cover=clamp((min(border.away+0.5*pixel,half)-max(border.away-0.5*pixel,-half))/pixel,0.,1.)
        *smoothstep(0.45,1.05,whole)*s.strip.w;
    if cover<0.003 { return vec4f(0.); }
    if inspect_material() { return vec4f(s.color.rgb*s.haze.a+s.haze.rgb,1.)*cover; }
    let along=s.strip.xyz/max(strip,1e-6);
    let down=s.arc/max(arc,1e-6);
    var n=normalize(s.normal);
    if dot(n,view)<0. { n=-n; }
    // The rim is round, the film behind it only rippled.
    let rim=max(min(thread,half),1e-5);
    let edge=clamp(1.-(half-border.away)/rim,-1.,1.);
    let round=select(0.,edge,(half-border.away)<2.*rim)*0.93;
    let steep=mix(LEANS.x,LEANS.y,clamp(2.-whole,0.,1.));
    let fine=sheet_noise(q,1.7,seed+3.);
    let broad=sheet_noise(q,0.5,seed+5.);
    let front=steep*(0.3*fine.xz*smoothstep(1.,3.,0.6*wide/pixel)+broad.xz);
    let back=steep*(0.3*fine.zx*smoothstep(1.,3.,0.6*wide/pixel)-0.6*broad.zx);
    let lean=border.toward*round;
    let up=sqrt(max(1.-round*round,0.05));
    let bump=along*(lean.x-front.x)+down*(lean.y-front.y);
    let face=normalize(n*up+bump);
    let resolved=smoothstep(0.7,1.8,thread/pixel);
    let tint=s.tint.rgb;
    let sun=frame.insolation.rgb*(frame.sun.w*s.tint.w);
    // The thread and the rim bend light as a drop does.
    let beads=water_traced(s.p,face,view,tint,s.tint.w,rim/pixel,false);
    // The film lets it through, turned a little by its wedges. Ripples too fine to see
    // keep it from being a mirror where it is seen from the edge.
    let nv=clamp(dot(face,view),0.3,1.);
    let mirror=0.02+0.98*pow(1.-nv,5.);
    let both=2.*mirror/(1.+mirror);
    let bounce=reflect(-view,face);
    let blur=0.09;
    let shine=min(exp((dot(bounce,frame.sun.xyz)-1.)/(2.*blur*blur))/(12.566*blur*blur),GLINTS);
    let turned=0.333*(back-front);
    let beyond=normalize(-view+along*turned.x+down*turned.y);
    let glow=min(exp((dot(beyond,frame.sun.xyz)-1.)/(1.2*blur*blur+0.01))/(3.77*blur*blur+0.0314),0.5*GLINTS);
    let film=(scene_along(s.p,bounce,1.6)+sun*shine)*both+tint*(scene_along(s.p,beyond,behind_away(s.p,1.6))+sun*glow)*(1.-both);
    let bead=smoothstep(0.05,0.4,abs(round));
    var light=mix(film,beads,bead);
    // Threads thinner than a pixel, and bubbles, send light on as drops do.
    light=style_air(s.p,style_spray(vec3f(1.),light));
    let milk=1.-exp(-0.25*1.5*s.color.w/BUBBLE_M*thick/max(abs(dot(normalize(s.normal),view)),0.2));
    let churned=mix(CHURNED.x,CHURNED.y,clamp(2.-whole,0.,1.));
    light=mix(light,s.color.rgb,max(max(milk,churned),(1.-resolved)*bead*smoothstep(0.,1.,opened)));
    return vec4f(light*s.haze.a+s.haze.rgb,1.)*cover;
}
