// Everything solid in the air, one body at a time. The simulation
// flies parcels. A parcel of many holds its own list of bodies, each with a
// place, a size and a tumble that follow from its number and stay with it.
struct Parcel {
    place:vec4f,    // centre in the mesh frame, mean diameter
    strip:vec4f,    // three edges of the box it fills, random spread
    arc:vec4f,      // and seconds since launch
    fan:vec4f,      // and moisture
    velocity:vec4f, // and how many real bodies each drawn one stands for
    drift:vec4f,    // how far drag has held the mean body back
    rotation:vec4f, // pose of a single piece
    medium:vec4f,   // projected share by mineral
    lit:vec4f,      // depth of other bodies towards the sun and the sky, and
                    // around it, then the share of the sky the truck leaves
    tag:vec4u,      // identity, bodies drawn, 1 soil 2 snow, 1 alone
}
@group(2) @binding(0) var<storage,read> parcels:array<Parcel>;
@group(2) @binding(1) var<storage,read> shapes:array<vec4f>;
@group(2) @binding(2) var haze_light:texture_3d<f32>;
@group(2) @binding(3) var haze_sampler:sampler;
// Tiles across and down and their side in pixels, then from the fifth number on
// how many layers of bodies lie in each.
@group(2) @binding(4) var<storage,read> layers:array<f32>;
@group(2) @binding(7) var<storage,read> prev_parcels:array<Parcel>;

const CROWD=32u;       // bodies per instance
const ROUGH=60u;       // corners of the plain shape, stored first
const FINE=240u;       // corners of the finer shape, stored after it
const PUFF=0.25;       // of a pixel that many crumbs drawn as one may hide
const SNOW=vec3f(0.86,0.88,0.90);

struct Body {
    p:vec3f,
    r:f32,
    dice:vec4f,
}
fn body_dice(a:u32, b:u32)->vec4f {
    // PCG4D.
    var v=vec4u(a,b,a^0x5bd1e995u,b+0x27d4eb2fu)*1664525u+1013904223u;
    v+=v.yzxy*v.wxyz;
    v=v^(v>>vec4u(16u));
    v+=v.yzxy*v.wxyz;
    return vec4f(v>>vec4u(8u))*(1./16777216.);
}
fn body_bell(u:vec4f)->vec4f {
    let r=sqrt(-2.*log(max(u.xz,vec2f(1e-7))));
    let t=6.2831853*u.yw;
    return vec4f(r.x*cos(t.x),r.x*sin(t.x),r.y*cos(t.y),r.y*sin(t.y));
}
fn body_of(b:Parcel, index:u32)->Body {
    let dice=body_dice(b.tag.x,index);
    if b.tag.w==1u { return Body(b.place.xyz,0.5*b.place.w,dice); }
    let bell=body_bell(body_dice(b.tag.x+0x51f15e5u,index));
    let u=body_dice(b.tag.x^0x9e3779b9u,index).xyz-0.5;
    // Lognormal sizes that keep the parcel's volume.
    let s=0.35;
    let size=exp(s*bell.w-1.5*s*s);
    // Drag slows a body by its size to the power -1.3 between Stokes' law and
    // Newton's. Large ones fly on, small ones stay behind and are sorted out.
    let sorted=clamp(pow(size,-1.3)-1.,-0.6,0.8);
    let p=b.place.xyz+b.strip.xyz*u.x+b.arc.xyz*u.y+b.fan.xyz*u.z
        +bell.xyz*b.strip.w+b.drift.xyz*sorted;
    return Body(p,0.5*b.place.w*size,dice);
}
fn body_at(parcel:u32, index:u32)->Body {
    return body_of(parcels[parcel],index);
}
@group(1) @binding(0) var<storage,read_write> parcels_dark:array<Parcel>;
@compute @workgroup_size(64) fn body_sky_cs(@builtin(global_invocation_id) id:vec3u) {
    if id.x>=arrayLength(&parcels_dark) { return; }
    let up=vec3f(0.,1.,0.);
    let open=sky_irradiance(parcels_dark[id.x].place.xyz,up,up,9u);
    let whole=irradiance_term(incident_uv(up),0).rgb;
    parcels_dark[id.x].lit.w=dot(open,vec3f(1.))/max(dot(whole,vec3f(1.)),1e-8);
}
/// Shares of the sun and the sky that the bodies around this one let through.
/// Wet soil sends much of what it stops onward, so light reaches several
/// times deeper than one free path.
fn body_light(parcel:u32, p:vec3f, view:vec3f)->vec2f {
    let b=&parcels[parcel];
    // Of a dense cloud one sees the face towards the eye.
    let face=view*(0.5-0.5*exp(-0.5*(*b).lit.z));
    let d=(p-(*b).place.xyz)/0.3+face;
    let near=clamp(0.5-vec2f(dot(d,frame.sun.xyz),d.y),vec2f(0.),vec2f(2.));
    let depth=(*b).lit.xy+(*b).lit.z*near;
    return vec2f(exp(-0.3*depth.x),(0.3+0.7*exp(-0.35*depth.y))*(*b).lit.w);
}
/// Haze between the eye and a point, as light added and share let through.
fn haze_before(p:vec3f)->vec4f {
    let clip=frame.view_proj*vec4f(p,1.);
    return haze_until(clip.xy/clip.w*vec2f(0.5,-0.5)+0.5,clip.w);
}

// Stones, clods, crumbs and lumps of snow. A few random cuts turn the shape
// into a broken piece.
struct CrumbOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(flat) albedo:vec3f,
    @location(2) @interpolate(flat) wet:f32,
}
struct Corner {
    p:vec3f,
    shown:bool,
    parcel:u32,
    tone:f32,
}
fn crumb_corner_of(p:Parcel, vertex:u32, cluster:vec2u)->Corner {
    let alone=p.tag.w==1u;
    let corners=select(ROUGH,FINE,alone);
    let index=cluster.y+vertex/corners;
    let shown=index<p.tag.y;
    if !shown { return Corner(vec3f(0.),false,cluster.x,1.); }
    let at=shapes[vertex%corners+select(0u,ROUGH,alone)].xyz;
    let b=body_of(p,index);
    let f=body_dice(p.tag.x*31u+7u,index);
    let cuts=array<vec3f,4>(
        normalize(f.xyz-vec3f(0.5)+vec3f(0.01)),normalize(f.zxy-vec3f(0.35)),
        normalize(vec3f(0.55)-f.yzx),normalize(vec3f(0.5-f.y,f.x-0.4,0.6-f.z)));
    var r=1.12;
    for(var i=0;i<4;i++) {
        let c=dot(at,cuts[i]);
        if c>0.05 { r=min(r,(0.58+0.11*f32(i))/c); }
    }
    let long=1.05+0.4*f.w;
    let local=at*r*vec3f(long,0.62+0.35*f.x,0.92+0.2*f.y)*b.r;
    var pose=p.rotation;
    if !alone {
        let axis=normalize(b.dice.xyz-0.5+vec3f(1e-4));
        let turn=0.5*(6.2831853*b.dice.w+(8.+32.*f.w)*p.arc.w);
        pose=vec4f(axis*sin(turn),cos(turn));
    }
    return Corner(rotate_frame(local,pose)+b.p,true,cluster.x,0.8+0.4*f.y);
}
fn crumb_corner(vertex:u32, cluster:vec2u)->Corner {
    return crumb_corner_of(parcels[cluster.x],vertex,cluster);
}
// The corners of all bodies that have a shape, for rays.
@group(1) @binding(1) var<storage,read> shaped_clusters:array<vec2u>;
@group(1) @binding(2) var<storage,read_write> shaped_places:array<vec4f>;
/// The first cluster, their count, corners of each and where its first one goes.
@group(1) @binding(3) var<uniform> shaped_kinds:array<vec4u,2>;
@compute @workgroup_size(64) fn crumb_places_cs(@builtin(global_invocation_id) id:vec3u) {
    let kind=shaped_kinds[id.z];
    if id.x>=kind.z || id.y>=kind.y { return; }
    let c=crumb_corner(id.x,shaped_clusters[kind.x+id.y]);
    // What does not show lies in one point.
    shaped_places[kind.w+id.y*kind.z+id.x]=vec4f(select(parcels[c.parcel].place.xyz,c.p,c.shown),1.);
}
fn crumb_albedo(parcel:u32)->vec3f {
    if parcels[parcel].tag.z==2u { return SNOW; }
    return mineral_albedo(parcels[parcel].medium,parcels[parcel].fan.w);
}
@vertex fn crumb_vs(@builtin(vertex_index) v:u32, @location(0) cluster:vec2u)->CrumbOut {
    let c=crumb_corner(v,cluster);
    if !c.shown { return CrumbOut(vec4f(0.,0.,-1.,1.),vec3f(0.),vec3f(0.),0.); }
    let snow=parcels[c.parcel].tag.z==2u;
    let tone=select(c.tone,0.5+0.5*c.tone,snow);
    return CrumbOut(frame.view_proj*vec4f(c.p,1.),c.p,crumb_albedo(c.parcel)*tone,
        parcels[c.parcel].fan.w);
}
fn crumb_material(s:CrumbOut)->Material {
    // Edge-on facets have no area. Any finite normal does for them.
    let facet=cross(dpdy(s.p),dpdx(s.p));
    let n=facet*inverseSqrt(max(1e-30,dot(facet,facet)));
    return material(s.albedo,mix(0.86,0.4,s.wet),0.,n);
}
struct CrumbGbufOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(flat) albedo:vec3f,
    @location(2) @interpolate(flat) wet:f32,
    @location(3) prev_p:vec3f,
    @location(4) @interpolate(flat) has_prev:f32,
}
@vertex fn crumb_gbuf_vs(@builtin(vertex_index) v:u32, @location(0) cluster:vec2u)->CrumbGbufOut {
    let c=crumb_corner(v,cluster);
    if !c.shown { return CrumbGbufOut(vec4f(0.,0.,-1.,1.),vec3f(0.),vec3f(0.),0.,vec3f(0.),0.); }
    let snow=parcels[c.parcel].tag.z==2u;
    let tone=select(c.tone,0.5+0.5*c.tone,snow);
    let prev=crumb_corner_of(prev_parcels[c.parcel],v,cluster);
    return CrumbGbufOut(frame.view_proj*vec4f(c.p,1.),c.p,crumb_albedo(c.parcel)*tone,
        parcels[c.parcel].fan.w,prev.p,select(0.,1.,prev.shown));
}
@fragment fn crumb_fs(s:CrumbOut)->@location(0) vec4f {
    if inspect_material() { return vec4f(s.albedo*1.4,1.); }
    // The haze goes over all that is solid afterwards, crumbs included. They are too small for
    // `shelter.wgsl`, which would give them the shade of what lies behind.
    return vec4f(shade_material(crumb_material(s),s.p),1.);
}
@fragment fn crumb_gbuf_fs(s:CrumbGbufOut)->GbufferOut {
    let base=CrumbOut(s.clip,s.p,s.albedo,s.wet);
    var out=gbuffer_out(crumb_material(base),s.p,s.prev_p,s.clip.xy,s.has_prev>0.5,1.);
    // Crumbs are absent from the four actor samples. A negative tag
    // would replace this crumb with the paint of an actor behind it.
    if frame.lens.w<0. { out.normal.w=abs(out.normal.w); }
    return out;
}

// Crumbs too small to show a shape. Each covers what its disc covers of the
// pixels, down to small parts of one. They come after the haze and so bring
// along what lies before them.
struct GrainOut {
    @builtin(position) clip:vec4f,
    @location(0) offset:vec2f,                     // pixels from the centre, or shares of the reach
    @location(1) @interpolate(flat) light:vec4f,   // mean light, radius in pixels
    @location(2) @interpolate(flat) haze:vec4f,
    @location(3) @interpolate(flat) centre:vec4f,  // position, sun's share
    @location(4) @interpolate(flat) form:vec4f,    // dice, reach in pixels, bodies in a pixel
    @location(5) @interpolate(flat) albedo:vec3f,
    @location(6) @interpolate(flat) sky:vec3f,     // irradiance from above
    @location(7) @interpolate(flat) previous:vec4f,
}
/// Share of a lit ball's disc that is sunlit, times its mean cosine.
fn ball_phase(mu:f32)->f32 {
    let alpha=acos(clamp(mu,-1.,1.));
    return max(0.,(sin(alpha)+(3.14159265-alpha)*mu)*0.21220659);
}
/// Root of the layers of bodies in the picture where a body is.
fn crowd_at(clip:vec4f)->f32 {
    // The last row and column are no part of the picture.
    let most=vec2f(layers[0],layers[1])-2.;
    let pixel=(vec2f(0.5,-0.5)*clip.xy/clip.w+0.5)*frame.viewport.xy;
    let at=clamp(pixel/layers[2]-0.5,vec2f(0.),most);
    let low=floor(at);
    let high=min(low+1.,most);
    let row=vec2f(low.y,high.y)*layers[0];
    let left=vec2u(row+low.x)+4u;
    let right=vec2u(row+high.x)+4u;
    let part=mix(vec2f(layers[left.x],layers[left.y]),vec2f(layers[right.x],layers[right.y]),at.x-low.x);
    return sqrt(max(0.,mix(part.x,part.y,at.y-low.y)));
}
@vertex fn grain_vs(@builtin(vertex_index) v:u32, @location(0) cluster:vec2u)->GrainOut {
    return grain_of(v,cluster);
}
@vertex fn grain_motion_vs(@builtin(vertex_index) v:u32,@location(0) cluster:vec2u)->GrainOut {
    var g=grain_of(v,cluster);
    let was=prev_parcels[cluster.x];
    let index=cluster.y+v/3u;
    if index<was.tag.y {
        g.previous=vec4f(body_of(was,index).p,1.);
    }
    return g;
}
fn grain_of(v:u32,cluster:vec2u)->GrainOut {
    var out:GrainOut;
    out.clip=vec4f(0.,0.,-1.,1.);
    let index=cluster.y+v/3u;
    let parcel=cluster.x;
    if index>=parcels[parcel].tag.y { return out; }
    let b=body_at(parcel,index);
    let clip=frame.view_proj*vec4f(b.p,1.);
    if clip.w<=LOOSE_NEAR { return out; }
    let row=vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y);
    let r=b.r*length(row)*frame.viewport.y*0.5/clip.w;
    // One that stands for many too small to see is a puff of them, as wide as
    // it takes to stay thin. Where few others are around it would show as a
    // flake, so there it is a single speck, and what it cannot hold is left out.
    let disc=3.14159265*r*r;
    let most=1.+3.*smoothstep(2.,6.,crowd_at(clip));
    let wide=select(1.,clamp(sqrt(parcels[parcel].velocity.w*disc/max(disc,PUFF)),1.,most),r<=1.);
    let many=min(parcels[parcel].velocity.w,max(1.,2.*PUFF*wide*wide/disc));
    let half=select(1.25*wide,1.35*r+0.75,r>1.);
    // One triangle around the square the body touches, or around the puff.
    let square=array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[v%3u];
    let circle=array<vec2f,3>(vec2f(0.,2.),vec2f(-1.732,-1.),vec2f(1.732,-1.))[v%3u];
    let offset=select(square,circle,wide>1.)*half;
    out.clip=clip+vec4f(offset*vec2f(2.,-2.)*frame.viewport.zw*clip.w,0.,0.);
    out.offset=offset/wide;
    out.form=vec4f(b.dice.xy,wide,min(many/(wide*wide),max(1.,1./disc)));
    let view=normalize(frame.eye.xyz-b.p);
    let open=body_light(parcel,b.p,view);
    let sun=visibility_at(b.p,frame.sun.xyz)*open.x;
    out.centre=vec4f(b.p,sun);
    out.haze=haze_before(b.p);
    out.sky=frame.ambient.rgb*open.y;
    out.albedo=crumb_albedo(parcel)*(0.8+0.4*b.dice.z);
    let incident=out.sky*0.65+frame.insolation.rgb*(frame.sun.w*sun*ball_phase(dot(view,frame.sun.xyz)));
    var light=style_grain(out.albedo,incident);
    if inspect_material() { light=out.albedo*1.4; }
    out.light=vec4f(style_air(b.p,light),r);
    return out;
}
@fragment fn grain_fs(s:GrainOut)->@location(0) vec4f { return grain_colour(s); }
@fragment fn grain_motion_fs(s:GrainOut)->@location(0) vec2f {
    if grain_colour(s).a<0.5 {discard;}
    return motion_px(s.clip.xy-s.offset*s.form.z,s.previous.xyz,s.previous.w>0.);
}
fn grain_colour(s:GrainOut)->vec4f {
    let r=s.light.w;
    var cover:f32;
    var color=s.light.rgb;
    if r<=1. {
        // Smaller than a pixel: its disc shared out over the nearest ones.
        // A puff of many is round.
        let near=max(vec2f(0.),1.-abs(s.offset));
        let puff=max(0.,1.-0.64*dot(s.offset,s.offset));
        let share=s.form.w*mix(near.x*near.y,0.61*puff*puff,clamp(s.form.z-1.,0.,1.));
        // Each pixel of the puff holds a whole number of crumbs, or none.
        let none=exp(-share);
        let cell=floor(s.offset*s.form.z)+19.*s.form.xy;
        let u=fract(sin(dot(cell,vec2f(12.9898,78.233)))*43758.547);
        let many=select(share,select(share/(1.-none),0.,u<none),s.form.z>1.5);
        cover=1.-exp(-3.14159265*r*r*many);
    } else {
        // Lit as the ball its disc belongs to.
        let u=s.offset/r;
        let d=length(u);
        cover=clamp((1.-d)*r+0.5,0.,1.);
        let flat_n=select(u,u/max(d,1e-4),d>0.995);
        let up=sqrt(max(0.,1.-dot(flat_n,flat_n)));
        let view=normalize(frame.eye.xyz-s.centre.xyz);
        let right=normalize(cross(vec3f(0.,1.,0.),view)+vec3f(1e-6,0.,0.));
        let n=normalize(right*flat_n.x-cross(view,right)*flat_n.y+view*up);
        if !inspect_material() {
            let direct=frame.insolation.rgb*(frame.sun.w*s.centre.w*max(0.,dot(n,frame.sun.xyz)));
            let ball=style_air(s.centre.xyz,style_grain(s.albedo,s.sky*(0.65+0.35*n.y)+direct));
            color=mix(color,ball,smoothstep(1.,1.8,r));
        }
    }
    if cover<0.002 { discard; }
    return vec4f(color*s.haze.a+s.haze.rgb,cover);
}
@vertex fn crumb_shadow(@builtin(vertex_index) v:u32, @location(0) cluster:vec2u)->@builtin(position) vec4f {
    let c=crumb_corner(v,cluster);
    if !c.shown { return vec4f(0.,0.,-1.,1.); }
    return shadow_clip(c.p);
}
