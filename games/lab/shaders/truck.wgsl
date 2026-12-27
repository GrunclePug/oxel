// Only parts with holes in their paint may discard. For the others that would
// switch off the early depth test and shade every hidden layer.
override has_holes: bool = false;
@group(1) @binding(0) var paint_map: texture_2d<f32>;
@group(1) @binding(1) var grain_map: texture_2d<f32>;
@group(1) @binding(2) var paint_sampler: sampler;
@group(1) @binding(3) var tread_map: texture_2d_array<f32>;
@group(1) @binding(4) var tread_sampler: sampler;
@group(1) @binding(5) var track_map: texture_2d<f32>;

struct PrevModel {
    orientation: vec4f,
    offset: vec4f,
    contact: vec4f,
    transfer: vec4f,   // z = body 0 or wheel 1, w = 1 if known in last frame else 0
    suspension: vec4f,
    secondary: vec4f,
}
@group(2) @binding(0) var<uniform> prev_models: array<PrevModel, 5>;

struct ModelIn {
    @location(0) position:vec3f,
    @location(1) normal:vec3f,
    @location(2) uv:vec2f,
    @location(3) color:vec4f,
    @location(4) finish:vec4f,
    @location(5) orientation:vec4f,
    @location(6) offset:vec4f,
    @location(7) contact:vec4f,
    @location(8) transfer:vec4f,
    @location(9) suspension:vec4f,
    @location(10) secondary:vec4f,
    @location(11) rides:vec2f,
}
struct ModelOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    // Slivers narrower than a pixel must not extrapolate past their edge.
    @location(1) @interpolate(perspective,centroid) normal:vec3f,
    @location(2) @interpolate(perspective,centroid) uv:vec2f,
    @location(3) @interpolate(perspective,centroid) color:vec4f,
    @location(4) @interpolate(flat) finish:vec4f,
    @location(5) @interpolate(flat) transfer:vec4f,
    @location(6) wheel:vec3f,
    @location(7) displacement:vec3f,
    @location(8) @interpolate(flat) object:u32,
}

// Reconstruct the triangle containing the vertex, using the same TL to BR
// diagonal as the nested mesh. Return unnormalised plane normal and height.
fn track_plane(p:vec2f)->vec4f {
    let texel=(p-frame.track.xy)*frame.track.z+(frame.track.w-1.)*0.5;
    if any(texel<vec2f(0.)) || any(texel>=vec2f(frame.track.w-1.)) {return vec4f(0.);}
    let cell=vec2i(floor(texel));
    let uv=fract(texel);
    let right=uv.x>=uv.y;
    let tl=textureLoad(track_map,cell,0).rg;
    let br=textureLoad(track_map,cell+vec2i(1),0).rg;
    let mid=textureLoad(track_map,cell+select(vec2i(0,1),vec2i(1,0),right),0).rg;
    if min(tl.y,min(br.y,mid.y))<0.5 {return vec4f(0.);}
    let dh=vec2f(mid.x-tl.x,br.x-mid.x);
    let gradient=select(dh.yx,dh,right);
    return vec4f(-gradient.x*frame.track.z,1.,-gradient.y*frame.track.z,tl.x+dot(uv,gradient));
}

fn rubber_point(a:ModelIn,arm:vec3f)->vec3f {
    let size=a.offset.w;
    let radius=length(a.position.yz);
    // Measured metal radius. Keep the bead fixed to the rim and limit the
    // available inward deformation even when a steep bank clips the hub.
    let stroke=max(0.,radius-0.265538)*size;
    if stroke<=0. {return arm;}
    let n=a.contact.xyz;
    let m=a.secondary.xyz;
    let reach=-vec2f(dot(arm,n),dot(arm,m));
    let swelling=smoothstep(vec2f(0.18),vec2f(0.4),reach/size)*a.suspension.xy;
    let side=sign(a.position.x)*smoothstep(0.06,0.15,abs(a.position.x));
    let axle=rotate_frame(vec3f(1,0,0),a.orientation);
    let r=arm+axle*(side*0.25*min(stroke,max(swelling.x,swelling.y)));
    // Preserve clearance for the second projection. Opposing walls can
    // otherwise push back even when the vertex never reaches both.
    let raw=-vec2f(dot(r,n),dot(r,m))-vec2f(a.contact.w,a.secondary.w);
    let cut=max(vec2f(0.),raw);
    let p=r+a.offset.xyz;
    let ground=track_plane(p.xz);
    // Project onto both contact planes in each order. Averaging prevents
    // a sudden change of direction when the load ranking swaps in a rut.
    let first=n*cut.x;
    let other=m*cut.y;
    let response=0.5*(first+m*max(0.,raw.y-dot(first,m))+
                      other+n*max(0.,raw.x-dot(other,n)));
    var shift=response;
    if ground.y>0. {
        // The local face can tilt opposite to a support across a ridge.
        // Bound lateral motion by both measured compression and the local
        // penetration, then follow the receiving triangle in height.
        let depth=max(0.,ground.w-p.y);
        let lateral=response.xz*min(1.,min(depth,stroke)/max(length(response),1.e-8));
        let end=track_plane(p.xz+lateral);
        let height=select(ground.w,end.w,end.y>0.);
        shift=vec3f(lateral.x,max(0.,height-p.y),lateral.y);
    }
    return r+shift*min(1.,stroke/max(length(shift),1e-8));
}

// What of the body turns with a front wheel, about the upright axis through its hub.
fn steered(a:ModelIn, v:vec3f)->vec3f {
    let angle=select(a.secondary.x,a.secondary.y,a.position.x>0.)*a.rides.y;
    let c=cos(angle);
    let s=sin(angle);
    return vec3f(v.x*c+v.z*s,v.y,v.z*c-v.x*s);
}
fn model_point(a:ModelIn)->vec3f {
    var local=a.position;
    let part=u32(a.finish.w);
    if a.transfer.z==0. && a.rides.x>0. {
        let i=select(2u,0u,local.z>0.)+select(0u,1u,local.x>0.);
        let hub=vec3f(sign(local.x)*0.84,0.,sign(local.z)*1.32);
        local=hub+steered(a,local-hub)+vec3f(0.,a.suspension[i]*a.rides.x,0.);
    }
    var r=rotate_frame(local*a.offset.w,a.orientation);
    let rubber=part==19u || part==20u || part==48u || part==49u;
    if a.transfer.z==1. && rubber && a.suspension.z>0. {
        r=rubber_point(a,r);
    }
    return r+a.offset.xyz;
}
@vertex fn model_shadow(a:ModelIn)->@builtin(position) vec4f {
    return shadow_clip(model_point(a));
}
fn model_eval(a:ModelIn, id:u32)->ModelOut {
    var o:ModelOut;
    o.object=id;
    o.p=model_point(a);
    o.displacement=vec3f(0.);
    if a.transfer.z==1. && a.suspension.z>0. {
        o.displacement=o.p-(rotate_frame(a.position*a.offset.w,a.orientation)+a.offset.xyz);
    }
    let turns=a.transfer.z==0. && a.rides.y>0.;
    o.normal=rotate_frame(select(a.normal,steered(a,a.normal),turns),a.orientation);
    o.clip=frame.view_proj*vec4f(o.p,1.);
    o.uv=a.uv;
    o.color=a.color;
    // Part 59 is the painted body.
    if u32(a.finish.w)==59u { o.color=vec4f(a.contact.xyz,a.color.w); }
    o.finish=a.finish;
    o.transfer=a.transfer;
    // The GLB uses one mesh for both sides. Its X/Z rotation on the left
    // gives the physical, uncompressed wheel coordinates. Spin is in q.
    o.wheel=a.position*vec3f(a.transfer.y,1.,a.transfer.y);
    return o;
}
@vertex fn model_vs(a:ModelIn,@builtin(instance_index) id:u32)->ModelOut {
    return model_eval(a,id);
}
struct ModelGbufOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(perspective,centroid) normal:vec3f,
    @location(2) @interpolate(perspective,centroid) uv:vec2f,
    @location(3) @interpolate(perspective,centroid) color:vec4f,
    @location(4) @interpolate(flat) finish:vec4f,
    @location(5) @interpolate(flat) transfer:vec4f,
    @location(6) wheel:vec3f,
    @location(7) displacement:vec3f,
    @location(8) @interpolate(flat) object:u32,
    @location(9) prev_p:vec3f,
    @location(10) @interpolate(flat) has_prev:f32,
}
@vertex fn model_gbuf_vs(a:ModelIn,@builtin(instance_index) id:u32)->ModelGbufOut {
    let o=model_eval(a,id);
    let prev=prev_models[id];
    var prev_p=o.p;
    if prev.transfer.w>0.5 {
        var pa=a;
        pa.orientation=prev.orientation;
        pa.offset=prev.offset;
        pa.contact=prev.contact;
        pa.transfer=prev.transfer;
        pa.suspension=prev.suspension;
        pa.secondary=prev.secondary;
        prev_p=model_point(pa);
    }
    return ModelGbufOut(o.clip,o.p,o.normal,o.uv,o.color,o.finish,o.transfer,o.wheel,o.displacement,o.object,prev_p,prev.transfer.w);
}
fn tread_grad(p:vec3f, d:vec3f)->vec2f {
    // Differentiate atan2 locally so the branch cut cannot select a coarser mip.
    let dt=(p.y*d.z-p.z*d.y)/max(1e-8,dot(p.yz,p.yz));
    return vec2f(d.x/0.34,dt/6.28318530718);
}
fn tread_film(rubber:vec4f, layer:i32, p:vec3f, dx:vec3f, dy:vec3f)->vec4f {
    let uv=vec2f(0.5+p.x/0.34,atan2(-p.z,-p.y)/6.28318530718);
    let u=tread_grad(p,dx);
    let v=tread_grad(p,dy);
    let rock=textureSampleGrad(tread_map,tread_sampler,uv,layer,u,v);
    let state=textureSampleGrad(tread_map,tread_sampler,uv,layer+1,u,v);
    let solid=dot(rock,vec4f(1.));
    let weight=solid+state.x;
    let wet=clamp(state.z/max(1.e-6,solid),0.,1.);
    let density=917.*state.y/max(1.e-6,state.x);
    let compact=clamp((density-150.)/400.,0.,1.);
    let ice=smoothstep(550.,917.,density);
    let white=mix(vec3f(0.804,0.851,0.902),vec3f(0.455,0.574,0.649),compact);
    let snow=mix(white,vec3f(0.125,0.225,0.298),ice);
    let rgb=mineral_albedo(rock,wet)+snow*state.x;
    let finish=mix(0.93*solid-0.09*rock.x,0.31*solid,wet*wet)+state.x*mix(0.90-0.32*compact,0.11,ice);
    let combined=rubber*max(0.,1.-weight)+vec4f(rgb,finish)/max(1.,weight);
    return mix(combined,vec4f(combined.rgb,0.09),state.w);
}
// Transport the authored shading normal by the shortest rotation between
// the original triangle and the deformed face. Preserve smooth bead normals
// and the stock tread creases. A collapsed face has no unique rotation.
fn bent_normal(n:vec3f, before:vec3f, after:vec3f)->vec3f {
    let l0=dot(before,before);
    let l1=dot(after,after);
    if min(l0,l1)<1.e-24 {return n;}
    let a=before*inverseSqrt(l0);
    let b=after*inverseSqrt(l1);
    let c=dot(a,b);
    if c < -0.9999 {return n;}
    let axis=cross(a,b);
    let step=cross(axis,n);
    return normalize(n+step+cross(axis,step)/(1.+c));
}
fn model_material(s:ModelOut, front:bool)->Material {
    let tex=textureSample(paint_map,paint_sampler,s.uv);
    let part=u32(s.finish.w);
    // The clear binder sits above the flake layer. Its reflection follows
    // the body normal. Integrate small flakes over a wider specular footprint.
    let tangent_norm=textureSampleBias(grain_map,paint_sampler,s.uv,select(0.,1.15,part==59u)).xyz*2.-1.;
    let du=dpdx(s.uv);
    let dv=dpdy(s.uv);
    let dx=dpdx(s.p);
    let dy=dpdy(s.p);
    let wheel_dx=dpdx(s.wheel);
    let wheel_dy=dpdy(s.wheel);
    let bend_dx=dpdx(s.displacement);
    let bend_dy=dpdy(s.displacement);
    let det=du.x*dv.y-du.y*dv.x;
    var n=normalize(s.normal);
    if s.transfer.z==1. && (any(bend_dx!=vec3f(0.)) || any(bend_dy!=vec3f(0.))) {
        n=bent_normal(n,cross(dx-bend_dx,dy-bend_dy),cross(dx,dy));
    }
    // Some bevel slivers are wound backwards. Their authored normal is right.
    if !front && dot(n,frame.eye.xyz-s.p)<0. {n=-n;}
    let outer=n;
    if abs(det)>1.e-12 {
        let t=normalize((dx*dv.y-dy*du.y)*sign(det));
        let b=normalize((dy*du.x-dx*dv.x)*sign(det));
        n=normalize(n*(1.+(tangent_norm.z-1.)*s.finish.z)+(t*tangent_norm.x+b*tangent_norm.y)*s.finish.z);
    }
    if has_holes && tex.a<0.5 {discard;}
    var albedo=s.color.rgb*tex.rgb;
    var rough=s.finish.x;
    let metal=s.finish.y;
    // 0.39156 m is the minimum measured radial extent of a tread block.
    // The sidewall closer to the hub and all metal are outside the tread grid.
    let running_surface=part==48u || part==49u || (part==19u && length(s.wheel.yz)>=0.39156);
    if s.transfer.z==1. && s.transfer.x>=0. && running_surface {
        let film=tread_film(vec4f(albedo,rough),i32(s.transfer.x),s.wheel,wheel_dx,wheel_dy);
        albedo=film.rgb;
        rough=film.a;
    }
    // On the body `transfer.x` is the snow that has fallen on it.
    var snow=0.;
    if s.transfer.z==0. { snow=snow_on(s.p,outer,s.transfer.x,s.object); }
    n=normalize(mix(n,outer,snow));
    var wet=0.;
    if frame.weather[2].z>0. && s.transfer.z==0. { wet=rain_on(outer.y)*falls_on(s.p,outer,s.object); }
    var m=material(albedo,rough,metal,n);
    m.outer=outer;
    m.owner=s.object;
    m.wet=wet;
    m.snow=snow;
    if wet>0. && outer.y>0.6 { m.burst=0.8*wet; }
    if part==52u && s.transfer.w>0.5 { m.emissive=vec3f(2.5,0.03,0.012); }
    if part==59u { m.coat=1.-snow; }
    return m;
}
@fragment fn model_fs(s:ModelOut,@builtin(front_facing) front:bool)->@location(0) vec4f {
    return shade_solid(model_material(s,front),s.p,1.);
}
@fragment fn model_gbuf_fs(s:ModelGbufOut,@builtin(front_facing) front:bool)->GbufferOut {
    let base=ModelOut(s.clip,s.p,s.normal,s.uv,s.color,s.finish,s.transfer,s.wheel,s.displacement,s.object);
    return gbuffer_out(model_material(base,front),s.p,s.prev_p,s.clip.xy,s.has_prev>0.5,1.);
}
fn pane_alpha(tint:f32,snow:f32,reflection:f32)->f32 {
    return mix(mix(tint,1.,snow),1.,reflection);
}
fn pane_reflection(view:vec3f,n:vec3f)->f32 {
    return 0.045+0.955*pow(1.-clamp(dot(view,n),0.,1.),5.);
}
@fragment fn model_glass_fs(s:ModelOut,@builtin(front_facing) front:bool)->@location(0) vec4f {
    var m=model_material(s,front);
    let burst=m.burst;
    m.burst=0.;
    var light=light_material(m,s.p);
    let view=normalize(frame.eye.xyz-s.p);
    let f=pane_reflection(view,m.n);
    light=mix(light,style_sky(reflect(-view,m.n)),f*(1.-m.snow));
    let alpha=pane_alpha(s.color.w,m.snow,f);
    if burst>0. { light=mix(light,drops_light(),burst*drops_burst(s.p,view,length(frame.eye.xyz-s.p))); }
    return vec4f(style_air(s.p,light),alpha);
}

@fragment fn model_motion_fs(s:ModelGbufOut,@builtin(front_facing) front:bool)->@location(0) vec2f {
    // One vector per pixel. Keep the view through a clear pane.
    let base=ModelOut(s.clip,s.p,s.normal,s.uv,s.color,s.finish,s.transfer,s.wheel,s.displacement,s.object);
    let m=model_material(base,front);
    let f=pane_reflection(normalize(frame.eye.xyz-s.p),m.n);
    if pane_alpha(s.color.w,m.snow,f)<0.5 { discard; }
    return motion_px(s.clip.xy,s.prev_p,s.has_prev>0.5);
}
