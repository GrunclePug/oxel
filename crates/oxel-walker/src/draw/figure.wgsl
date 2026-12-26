// A person bent by screws, in the light of the renderer. Goes after its prelude.
struct Screw { turn:vec4f, dual:vec4f }
struct Person {
    // From the origin of the frame, metres.
    place:vec4f,
    // A point of the ground under the person and its normal, from `place`.
    // The normal is zero without any.
    ground:vec4f,
    slope:vec4f,
    joints:array<Screw,FIGURE_JOINTS>,
}
@group(1) @binding(0) var<storage,read> people:array<Person>;
@group(1) @binding(1) var figure_base:texture_2d_array<f32>;
@group(1) @binding(2) var figure_surface:texture_2d_array<f32>;
@group(1) @binding(3) var figure_sampler:sampler;
@group(1) @binding(4) var<storage,read> prev_people:array<Person>;

@group(1) @binding(5) var figure_weave:texture_2d_array<f32>;
@group(1) @binding(6) var figure_tiled:sampler;

struct FigureIn {
    @location(0) position:vec3f,
    // The last number is the layer of the textures.
    @location(1) normal:vec4f,
    @location(2) tangent:vec4f,
    @location(3) uv:vec2f,
    @location(4) joints_a:vec4u,
    @location(5) joints_b:vec4u,
    @location(6) weights_a:vec4f,
    @location(7) weights_b:vec4f,
    // Of the weave, parts of 128 tiles, as in `glb.py`.
    @location(8) weave:vec2f,
    // Open sky of 255, and which weave.
    @location(9) cover:vec4u,
}
// The same corners for the pass that bends them for rays, see `figure_skin_cs`.
@group(2) @binding(0) var<storage,read> skin_points:array<array<u32,14>>;
@group(2) @binding(1) var<storage,read_write> skin_places:array<vec4f>;
struct FigureOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(perspective,centroid) normal:vec3f,
    @location(2) @interpolate(perspective,centroid) tangent:vec4f,
    @location(3) @interpolate(perspective,centroid) uv:vec2f,
    // The layer of the textures and the number of the weave.
    @location(4) @interpolate(flat) kind:vec2u,
    // Coordinates of the weave, and the share of the sky that is open.
    @location(5) @interpolate(perspective,centroid) weave:vec3f,
}

fn figure_joint(who:u32, j:u32, prev:bool)->Screw {
    if prev { return prev_people[who].joints[j]; }
    return people[who].joints[j];
}
fn figure_bend_at(a:FigureIn, who:u32, prev:bool)->Screw {
    let first=figure_joint(who,a.joints_a.x,prev);
    var sum=Screw(first.turn*a.weights_a.x,first.dual*a.weights_a.x);
    // Two quaternions stand for each turn. Take the one on the first's side.
    for (var i=1u; i<8u; i++) {
        let w=select(a.weights_a[i&3u],a.weights_b[i&3u],i>3u);
        if w==0. { break; }
        let s=figure_joint(who,select(a.joints_a[i&3u],a.joints_b[i&3u],i>3u),prev);
        let side=select(-w,w,dot(s.turn,first.turn)>=0.);
        sum.turn+=side*s.turn;
        sum.dual+=side*s.dual;
    }
    let size=inverseSqrt(max(1.e-12,dot(sum.turn,sum.turn)));
    return Screw(sum.turn*size,sum.dual*size);
}
fn figure_bend(a:FigureIn, who:u32)->Screw { return figure_bend_at(a,who,false); }
fn figure_point(p:vec3f, s:Screw)->vec3f {
    let shift=2.*(s.turn.w*s.dual.xyz-s.dual.w*s.turn.xyz+cross(s.turn.xyz,s.dual.xyz));
    return rotate_frame(p,s.turn)+shift;
}
// A screw keeps a point as far from the joint as it was. That is right for a
// knee and swells an armpit, where the mean of the places is closer.
fn figure_place_at(a:FigureIn, who:u32, s:Screw, prev:bool)->vec3f {
    let whole=figure_point(a.position,s);
    let share=2.*abs(a.tangent.w)-1.;
    if share<0.01 { return whole; }
    var mean=vec3f(0.);
    for (var i=0u; i<8u; i++) {
        let w=select(a.weights_a[i&3u],a.weights_b[i&3u],i>3u);
        if w==0. { break; }
        mean+=w*figure_point(a.position,figure_joint(who,select(a.joints_a[i&3u],a.joints_b[i&3u],i>3u),prev));
    }
    return mix(whole,mean,share);
}
fn figure_place(a:FigureIn, who:u32, s:Screw)->vec3f { return figure_place_at(a,who,s,false); }

fn figure_to_sun(a:FigureIn, who:u32)->vec4f {
    return shadow_clip(figure_place(a,who,figure_bend(a,who))+people[who].place.xyz);
}
@vertex fn figure_shadow(a:FigureIn,@builtin(instance_index) who:u32)->@builtin(position) vec4f {
    return figure_to_sun(a,who);
}
/// Where every point of an outfit is on each person, one person after the other.
@compute @workgroup_size(64) fn figure_skin_cs(@builtin(global_invocation_id) id:vec3u) {
    let count=arrayLength(&skin_points);
    if id.x>=count { return; }
    let raw=skin_points[id.x];
    var a:FigureIn;
    a.position=bitcast<vec3f>(vec3u(raw[0],raw[1],raw[2]));
    a.tangent=vec4f(0.,0.,unpack2x16snorm(raw[6]));
    a.joints_a=unpack4xU8(raw[8]);
    a.joints_b=unpack4xU8(raw[9]);
    a.weights_a=unpack4x8unorm(raw[10]);
    a.weights_b=unpack4x8unorm(raw[11]);
    skin_places[id.y*count+id.x]=vec4f(figure_place(a,id.y,figure_bend(a,id.y))+people[id.y].place.xyz,1.);
}
struct ShadowOut {
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
    @location(1) @interpolate(flat) layer:u32,
}
@vertex fn figure_hair_shadow(a:FigureIn,@builtin(instance_index) who:u32)->ShadowOut {
    return ShadowOut(figure_to_sun(a,who),a.uv,u32(a.normal.w*32767.+0.5));
}
@fragment fn figure_hair_hole(s:ShadowOut) {
    if textureSample(figure_base,figure_sampler,s.uv,s.layer).a<0.5 { discard; }
}

fn figure_eval(a:FigureIn, who:u32)->FigureOut {
    let s=figure_bend(a,who);
    var o:FigureOut;
    o.p=figure_place(a,who,s)+people[who].place.xyz;
    o.clip=frame.view_proj*vec4f(o.p,1.);
    o.normal=rotate_frame(a.normal.xyz,s.turn);
    o.tangent=vec4f(rotate_frame(a.tangent.xyz,s.turn),sign(a.tangent.w));
    o.uv=a.uv;
    o.kind=vec2u(u32(a.normal.w*32767.+0.5),a.cover.y);
    o.weave=vec3f(a.weave*128.,f32(a.cover.x)/255.);
    return o;
}
@vertex fn figure_vs(a:FigureIn,@builtin(instance_index) who:u32)->FigureOut {
    return figure_eval(a,who);
}
struct FigureGbufOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(perspective,centroid) normal:vec3f,
    @location(2) @interpolate(perspective,centroid) tangent:vec4f,
    @location(3) @interpolate(perspective,centroid) uv:vec2f,
    @location(4) @interpolate(flat) kind:vec2u,
    @location(5) @interpolate(perspective,centroid) weave:vec3f,
    @location(6) prev_p:vec3f,
    @location(7) @interpolate(flat) has_prev:f32,
}
@vertex fn figure_gbuf_vs(a:FigureIn,@builtin(instance_index) who:u32)->FigureGbufOut {
    let o=figure_eval(a,who);
    let has_prev=prev_people[who].place.w;
    var prev_p=o.p;
    if has_prev>0.5 {
        let ps=figure_bend_at(a,who,true);
        prev_p=figure_place_at(a,who,ps,true)+prev_people[who].place.xyz;
    }
    return FigureGbufOut(o.clip,o.p,o.normal,o.tangent,o.uv,o.kind,o.weave,prev_p,has_prev);
}

// How each weave shapes the cloth: bumps, how dark its hollows are, fuzz that
// catches light at the edge, and gloss. Bare things, canvas, knit, twill,
// leather and skin.
const FIGURE_WEAVES=array<vec4f,6>(
    vec4f(0.),
    vec4f(0.55,0.45,0.30,0.),
    vec4f(0.45,0.40,0.75,0.),
    vec4f(0.50,0.40,0.35,0.),
    vec4f(0.30,0.25,0.04,0.10),
    vec4f(0.28,0.10,0.10,0.),
);
fn figure_material(s:FigureOut, front:bool, texel:vec4f, solid:bool)->Material {
    let layer=s.kind.x;
    let weave=FIGURE_WEAVES[min(s.kind.y,5u)];
    let surface=textureSample(figure_surface,figure_sampler,s.uv,layer);
    let tile=textureSample(figure_weave,figure_tiled,s.weave.xy,max(s.kind.y,1u)-1u);
    // Threads finer than a pixel are a grey that the smaller levels know.
    let near=1.-smoothstep(0.06,0.30,length(fwidth(s.weave.xy)));
    let outer=normalize(select(-s.normal,s.normal,front));
    let bump=surface.xy*2.-1.+(tile.xy*2.-1.)*weave.x*near;
    let up=sqrt(max(0.05,1.-dot(bump,bump)));
    let along=normalize(s.tangent.xyz-outer*dot(s.tangent.xyz,outer));
    let n=normalize(along*bump.x+cross(outer,along)*(s.tangent.w*bump.y)+outer*up);
    let hollow=mix(1.,0.72+0.56*tile.z,weave.y*near*2.);
    let bare=layer==1u;
    let skin=solid && s.kind.y==5u;
    // The short hairs of cloth and skin stand up and catch light at the edge.
    let view=normalize(frame.eye.xyz-s.p);
    let edge=pow(1.-clamp(abs(dot(outer,view)),0.,1.),3.);
    let grey=dot(texel.rgb,vec3f(0.2126,0.7152,0.0722));
    var albedo=texel.rgb*hollow;
    albedo+=weave.z*edge*(0.6*texel.rgb+0.4*vec3f(sqrt(grey)))*0.5;
    let rough=clamp(surface.w-weave.w,0.03,1.);
    // Skin stays above the gloss that flat looks paint white.
    var m=material(albedo*select(0.35,1.,front),select(rough,max(rough,0.50),skin),select(texel.a,0.,bare),n);
    m.outer=outer;
    // Light that comes in between folds has touched cloth before.
    m.open=surface.z*s.weave.z;
    m.sun=smoothstep(0.02,0.35,s.weave.z);
    if skin { m.kind=SURFACE_SKIN; }
    return m;
}
@fragment fn figure_fs(s:FigureOut,@builtin(front_facing) front:bool)->@location(0) vec4f {
    let m=figure_material(s,front,textureSample(figure_base,figure_sampler,s.uv,s.kind.x),true);
    return shade_solid(m,s.p,1.);
}
@fragment fn figure_gbuf_fs(s:FigureGbufOut,@builtin(front_facing) front:bool)->GbufferOut {
    let base=FigureOut(s.clip,s.p,s.normal,s.tangent,s.uv,s.kind,s.weave);
    let m=figure_material(base,front,textureSample(figure_base,figure_sampler,s.uv,s.kind.x),true);
    return gbuffer_out(m,s.p,s.prev_p,s.clip.xy,s.has_prev>0.5,1.);
}
struct HairOut {
    @location(0) color:vec4f,
    @builtin(sample_mask) mask:u32,
}
// Strands are finer than a pixel. Cover as many samples as they fill.
@fragment fn figure_hair_fs(s:FigureOut,@builtin(front_facing) front:bool)->HairOut {
    let base=textureSample(figure_base,figure_sampler,s.uv,s.kind.x);
    let slope=max(1.e-3,fwidth(base.a));
    let filled=clamp((base.a-0.5)/slope+0.5,0.,1.);
    let count=u32(filled*4.+0.5);
    if count==0u { discard; }
    return HairOut(shade_solid(figure_material(s,front,base,false),s.p,1.),(1u<<count)-1u);
}
@fragment fn figure_hair_gbuf_fs(s:FigureGbufOut,@builtin(front_facing) front:bool)->GbufferOut {
    let base=textureSample(figure_base,figure_sampler,s.uv,s.kind.x);
    let slope=max(1.e-3,fwidth(base.a));
    let filled=clamp((base.a-0.5)/slope+0.5,0.,1.);
    if filled<0.5 { discard; }
    let f=FigureOut(s.clip,s.p,s.normal,s.tangent,s.uv,s.kind,s.weave);
    return gbuffer_out(figure_material(f,front,base,false),s.p,s.prev_p,s.clip.xy,s.has_prev>0.5,1.);
}

// The sky that a person keeps from the ground around the feet.
struct ShadeOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(flat) who:u32,
}
const SHADE_REACH=1.1;
@vertex fn figure_shade_vs(@builtin(vertex_index) i:u32,@builtin(instance_index) who:u32)->ShadeOut {
    let n=people[who].slope.xyz;
    let corner=vec2f(select(-1.,1.,(i&1u)==1u),select(-1.,1.,i==2u || i==3u || i==5u));
    let x=normalize(cross(vec3f(0.,0.,1.),n));
    var o:ShadeOut;
    o.p=people[who].place.xyz+people[who].ground.xyz+SHADE_REACH*(x*corner.x+cross(x,n)*corner.y);
    // The ground is rough. Come forward over its grains, but not the boots.
    let lift=normalize(frame.eye.xyz-o.p)*min(0.02,0.02*distance(frame.eye.xyz,o.p));
    o.clip=frame.view_proj*vec4f(o.p+lift,1.);
    o.who=who;
    return o;
}
// Share of the light on `n` that a capsule stops, as a ball at its nearest point.
fn figure_stops(p:vec3f, n:vec3f, a:vec3f, b:vec3f, r:f32)->f32 {
    let ab=b-a;
    let t=clamp(dot(p-a,ab)/max(1.e-6,dot(ab,ab)),0.,1.);
    let d=a+t*ab-p;
    let l=max(length(d),1.e-4);
    let sine=min(1.,r/l);
    return clamp(dot(d/l,n)+0.35*sine,0.,1.)*sine*sine;
}
@fragment fn figure_shade_fs(s:ShadeOut)->@location(0) vec4f {
    let place=people[s.who].place.xyz;
    let n=people[s.who].slope.xyz;
    let edge=1.-smoothstep(0.55,1.,distance(s.p,place+people[s.who].ground.xyz)/SHADE_REACH);
    var open=1.;
    for (var i=0u; i<9u; i++) {
        // Boots, shins, thighs, the trunk and the arms, in the bind shape.
        let c=FIGURE_SHAPE[i];
        let bone=people[s.who].joints[u32(c[1].w)];
        let a=place+figure_point(c[0].xyz,bone);
        let b=place+figure_point(c[1].xyz,bone);
        open*=1.-figure_stops(s.p,n,a,b,c[0].w);
    }
    // Ask the style what less sky means, so that a flat look stays flat.
    let kept=mix(1.,shade_keep(s.p,n,open),edge);
    return vec4f(vec3f(kept),1.);
}
