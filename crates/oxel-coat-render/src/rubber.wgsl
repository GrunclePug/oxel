// How a loaded tyre gives way to the ground. The tyre and what sticks to it both ask
// here, so that neither comes out through the other. `track_map` is the height of the
// drawn ground.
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

struct Rubber {
    orientation:vec4f,
    offset:vec4f,      // of the hub, and size over that of the model
    contact:vec4f,     // normal and distance of the plane that carries most
    secondary:vec4f,   // and of the next one
    pressed:vec2f,     // how far each of them presses it in, m
}
fn rubber_point(a:Rubber,position:vec3f,arm:vec3f)->vec3f {
    let size=a.offset.w;
    let radius=length(position.yz);
    // Measured metal radius. Keep the bead fixed to the rim and limit the
    // available inward deformation even when a steep bank clips the hub.
    let stroke=max(0.,radius-0.265538)*size;
    if stroke<=0. {return arm;}
    let n=a.contact.xyz;
    let m=a.secondary.xyz;
    let reach=-vec2f(dot(arm,n),dot(arm,m));
    let swelling=smoothstep(vec2f(0.18),vec2f(0.4),reach/size)*a.pressed;
    let side=sign(position.x)*smoothstep(0.06,0.15,abs(position.x));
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
