// Presses plants down under whatever touches them, whatever that is, and lets them rise again.
// In a fine map around the eye, and in a wide one that keeps tracks for whoever comes back.
struct FloorMaps { fine: vec4f, wide: vec4f, pressed: array<vec4f,2>, under: vec4f, moved: vec4i }
@group(0) @binding(0) var<uniform> maps: FloorMaps;
@group(0) @binding(1) var ground: texture_2d_array<f32>;
@group(0) @binding(2) var sides: texture_depth_2d_array; // the undersides of all bodies, from below
@group(0) @binding(3) var was: texture_2d_array<f32>;
@group(0) @binding(4) var next: texture_storage_2d_array<rgba32float,write>;
/// A bit for each block of texels of the wide map: whether anything is pressed there or within
/// `BLOCK_NEAR` around it.
@group(0) @binding(5) var<storage,read_write> trodden: array<atomic<u32>,BLOCKS*BLOCKS/32>;

/// Stems that bent rise within a second or two, s. Broken ones take as long as `under.w`.
const SPRINGS=1.3;
/// Inverse of floor_height. Keep actual metres for the body and its
/// neighbours, switch scale only where we write to the pressure map.
fn floor_room(h:f32)->f32 {
    if h<=0.75 { return h; }
    return 0.75+(sqrt(1.+4.*CURVE*(h-0.75))-1.)/(2.*CURVE);
}
/// Something is over once it is so much higher than it was at its lowest, m.
const LEAVES=0.12;
/// What is added to the share that lies while something touches it, and twice that for
/// something broad.
const TOUCHED=2.;
/// The share of what still stands that lies after something came down to a height, m. A tyre
/// breaks most of it and a shoe less. A leg on its way through only pushes some aside.
fn lays(low:f32, broad:bool)->f32 {
    let whole=select(0.12*(1.-smoothstep(0.01,0.07,low)),0.6*(1.-smoothstep(0.03,0.12,low)),broad);
    return whole+0.03*(1.-smoothstep(0.1,0.25,low));
}

/// Metres of air between the ground and what is over it, or ROOM.
fn gap_at(texel:vec2i, layer:i32)->f32 {
    let map=maps.pressed[layer];
    let size=i32(map.w);
    let t=clamp(texel,vec2i(0),vec2i(size-1));
    // The eye below the ground sees left and right the other way round.
    let depth=textureLoad(sides,vec2i(size-1-t.x,t.y),layer,0);
    if depth>=1. { return ROOM; }
    let at=(vec2f(t)+0.5-0.5*map.w)/map.z+map.xy;
    var cell=vec2i(floor((at-maps.fine.xy)*maps.fine.z+0.5*maps.fine.w));
    var ground_layer=0;
    if any(cell<vec2i(0)) || any(cell>=vec2i(i32(maps.fine.w))) {
        cell=vec2i(floor((at-maps.wide.xy)*maps.wide.z+0.5*maps.wide.w));
        ground_layer=1;
    }
    let lies=textureLoad(ground,cell,ground_layer,0);
    if lies.w>=0. { return ROOM; }
    let gap=maps.under.x+depth*maps.under.y-lies.x;
    // Roots and foundations are in the ground, and touch nothing on it.
    if gap<-1.2 { return ROOM; }
    return clamp(gap,0.,ROOM);
}
/// How low something is there, and how high the highest of it is close around. Legs, and the
/// bulge of a tyre, push aside what stands close to a sole, and stems that lie take the next
/// ones along. A shoe is hardly wider than a texel, and a tyre more than three. The wide map asks
/// only for what is far from the eye, and there it takes all for tyres.
const BESIDE=0.04;
fn around(texel:vec2i, layer:i32)->vec2f {
    let own=gap_at(texel,layer);
    if layer==1 { return vec2f(own); }
    let n=vec4f(gap_at(texel+vec2i(1,0),0),gap_at(texel-vec2i(1,0),0),
                gap_at(texel+vec2i(0,1),0),gap_at(texel-vec2i(0,1),0));
    var low=min(min(n.x,n.y),min(n.z,n.w));
    // Round and angled rims (lander footpads, fallen logs, hulls) also press diagonal neighbours.
    let d=vec4f(gap_at(texel+vec2i(1,1),0),gap_at(texel+vec2i(-1,1),0),
                gap_at(texel+vec2i(1,-1),0),gap_at(texel+vec2i(-1,-1),0));
    let diag=min(min(d.x,d.y),min(d.z,d.w));
    if diag<BESIDE { low=min(low,diag); }
    return vec2f(min(own,min(low+BESIDE,ROOM)),max(max(n.x,n.y),max(n.z,n.w)));
}
/// What the fine map had there in the last picture, for a texel of the wide one. That one cannot
/// tell a shoe from a tyre, and a shoe misses the middle of most of its texels. The last number
/// is less than 0 where the fine map does not reach.
fn gathered(texel:vec2i)->vec4f {
    let fine=maps.pressed[0];
    let wide=maps.pressed[1];
    let many=i32(round(fine.z/wide.z));
    let corner=(vec2f(texel)-0.5*wide.w)/wide.z+wide.xy;
    let first=vec2i(round((corner-fine.xy)*fine.z+0.5*fine.w))+maps.moved.xy;
    if maps.under.w<=0. || any(first<vec2i(0)) || any(first+many>vec2i(i32(fine.w))) { return vec4f(-1.); }
    var high=0.; var share=0.; var way=vec2f(0.); var all=1e-6; var touched=0.;
    for(var i=0;i<many*many;i++) {
        let s=textureLoad(was,first+vec2i(i%many,i/many),0,0);
        let touches=floor(s.w/TOUCHED);
        let lies=s.w-touches*TOUCHED;
        let counts=lies+FREE-s.x;
        high+=s.x;
        share+=lies;
        way+=counts*s.yz;
        all+=counts;
        touched=max(touched,touches);
    }
    let one=1./f32(many*many);
    let heals=exp(-maps.under.z/max(maps.under.w,1.));
    return vec4f(high*one,way/all,share*one*heals+touched*TOUCHED);
}
/// The same beside a gap. The upright side of a tyre pushes less than its round, so that grass
/// lies along a track and not across it.
fn rises(texel:vec2i, layer:i32, own:f32)->f32 {
    let gap=gap_at(texel,layer);
    return select(gap,own+0.03,gap>own+0.2);
}
/// How it was there in the last picture. What the fine map comes to has been in the wide one.
fn before(texel:vec2i, layer:i32)->vec4f {
    // How high something may stand, which way it lies, and the share that lies for long.
    let free=vec4f(FREE,0.,0.,0.);
    if maps.under.w<=0. { return free; }
    let size=vec2i(i32(maps.pressed[layer].w));
    let old=texel+select(maps.moved.xy,maps.moved.zw,layer==1);
    if all(old>=vec2i(0)) && all(old<size) { return textureLoad(was,old,layer,0); }
    if layer==1 { return free; }
    let fine=maps.pressed[0];
    let wide=maps.pressed[1];
    let at=(vec2f(texel)+0.5-0.5*fine.w)/fine.z+fine.xy;
    let far=vec2i(floor((at-wide.xy)*wide.z+0.5*wide.w))+maps.moved.zw;
    if any(far<vec2i(0)) || any(far>=vec2i(i32(wide.w))) { return free; }
    return textureLoad(was,far,1,0);
}
fn pressed(texel:vec2i, layer:i32)->vec4f {
    if layer==1 {
        let s=gathered(texel);
        if s.w>=0. { return s; }
    }
    var s=before(texel,layer);
    let dt=maps.under.z;
    var touched=floor(s.w/TOUCHED);
    s.w=(s.w-touched*TOUCHED)*exp(-dt/max(maps.under.w,1.));
    let near=around(texel,layer);
    let gap=floor_room(near.x);
    // It counts once, as it goes, and by its lowest, so that a slow wheel does as much as one
    // that is gone in three pictures. Between two pictures nothing is seen: at 15 a second a wheel
    // at 20 m/s leaves out half of its way.
    if touched>0. && near.x>=min(floor_height(s.x)+LEAVES,ROOM) {
        s.w+=(1.-s.w)*lays(s.x,touched>1.);
        touched=0.;
    }
    // Stems rise as far as it lets them, which is no new touch.
    if touched==0. { s.x=max(s.x,min(FREE-(FREE-s.x)*exp(-dt/SPRINGS),gap)); }
    if gap<s.x {
        // It gives way to where the body is higher: ahead of a wheel, and to both sides.
        let e=select(2,1,layer==1);
        let slope=vec2f(rises(texel+vec2i(e,0),layer,near.x)-rises(texel-vec2i(e,0),layer,near.x),
                        rises(texel+vec2i(0,e),layer,near.x)-rises(texel-vec2i(0,e),layer,near.x));
        let far=length(slope);
        let way=slope/max(far,1e-6);
        // What a wheel laid ahead of it stays so when the next picture shows it past its axle.
        // By then it is low.
        if far>0.02 && (s.x>0.2 || dot(way,s.yz)>=0.) {
            let share=saturate((s.x-gap)/max(s.x,0.05));
            s.y=mix(s.y,way.x,share);
            s.z=mix(s.z,way.y,share);
        }
        s.x=gap;
        touched=max(touched,1.);
    }
    if touched>0. && near.y<0.1 { touched=2.; }
    s.w+=touched*TOUCHED;
    return s;
}
var<workgroup> some:atomic<u32>;
@compute @workgroup_size(8,8) fn floor_press(@builtin(global_invocation_id) id:vec3u,
    @builtin(workgroup_id) group:vec3u, @builtin(local_invocation_index) own:u32) {
    let layer=i32(id.z);
    let s=pressed(vec2i(id.xy),layer);
    textureStore(next,vec2i(id.xy),layer,s);
    if s.x<0.97*FREE || s.w>0.01 { atomicStore(&some,1u); }
    workgroupBarrier();
    if own>0u || atomicLoad(&some)==0u { return; }
    let map=maps.pressed[layer];
    let wide=maps.pressed[1];
    let corner=(vec2f(8u*group.xy)-0.5*map.w)/map.z+map.xy-wide.xy;
    let low=vec2i(floor((corner-BLOCK_NEAR)*wide.z/BLOCK))+BLOCKS/2;
    let high=vec2i(floor((corner+8./map.z+BLOCK_NEAR)*wide.z/BLOCK))+BLOCKS/2;
    for(var y=max(low.y,0);y<=min(high.y,BLOCKS-1);y++) {
        for(var x=max(low.x,0);x<=min(high.x,BLOCKS-1);x++) {
            atomicOr(&trodden[(y*BLOCKS+x)/32],1u<<u32(x%32));
        }
    }
}
