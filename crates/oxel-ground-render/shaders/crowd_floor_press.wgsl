// Presses plants down under whatever touches them, whatever that is, and lets them rise again.
// In a fine map around the eye, and in a wide one that keeps tracks for whoever comes back.
struct FloorMaps { fine: vec4f, wide: vec4f, pressed: array<vec4f,2>, under: vec4f, moved: vec4i }
@group(0) @binding(0) var<uniform> maps: FloorMaps;
@group(0) @binding(1) var ground: texture_2d_array<f32>;
@group(0) @binding(2) var sides: texture_depth_2d_array; // the undersides of all bodies, from below
@group(0) @binding(3) var was: texture_2d_array<f32>;
@group(0) @binding(4) var next: texture_storage_2d_array<rgba32float,write>;

/// Nothing on the ground is higher than that, m.
const FREE=1.;
/// Stems that bent rise within a second or two, s. Broken ones take as long as `under.w`.
const SPRINGS=1.3;
/// Something is over once it is so much higher than it was at its lowest, m.
const LEAVES=0.12;
/// What is added to the share that lies while something touches it, and twice that for
/// something broad.
const TOUCHED=2.;
/// The share of what still stands that lies after something came down to a height, m. A tyre
/// breaks most of it and a shoe less. A leg on its way through only pushes some aside.
fn lays(low:f32, broad:bool)->f32 {
    let whole=select(0.2*(1.-smoothstep(0.01,0.07,low)),0.6*(1.-smoothstep(0.03,0.12,low)),broad);
    return whole+0.07*(1.-smoothstep(0.1,0.25,low));
}

/// Metres of air between the ground and what is over it, or FREE.
fn gap_at(texel:vec2i, layer:i32)->f32 {
    let map=maps.pressed[layer];
    let size=i32(map.w);
    let t=clamp(texel,vec2i(0),vec2i(size-1));
    // The eye below the ground sees left and right the other way round.
    let depth=textureLoad(sides,vec2i(size-1-t.x,t.y),layer,0);
    if depth>=1. { return FREE; }
    let at=(vec2f(t)+0.5-0.5*map.w)/map.z+map.xy;
    var cell=vec2i(floor((at-maps.fine.xy)*maps.fine.z+0.5*maps.fine.w));
    var ground_layer=0;
    if any(cell<vec2i(0)) || any(cell>=vec2i(i32(maps.fine.w))) {
        cell=vec2i(floor((at-maps.wide.xy)*maps.wide.z+0.5*maps.wide.w));
        ground_layer=1;
    }
    let lies=textureLoad(ground,cell,ground_layer,0);
    if lies.w>=0. { return FREE; }
    let gap=maps.under.x+depth*maps.under.y-lies.x;
    // Roots and foundations are in the ground, and touch nothing on it.
    if gap<-1.2 { return FREE; }
    return clamp(gap,0.,FREE);
}
/// How low something is there, and how high the highest of it is close around. Legs, and the
/// bulge of a tyre, push aside what stands close to a sole, and stems that lie take the next
/// ones along. A shoe is hardly wider than a texel, and a tyre more than three.
const BESIDE=0.04;
fn around(texel:vec2i, layer:i32)->vec2f {
    let own=gap_at(texel,layer);
    if layer==1 { return vec2f(own); }
    let n=vec4f(gap_at(texel+vec2i(1,0),0),gap_at(texel-vec2i(1,0),0),
                gap_at(texel+vec2i(0,1),0),gap_at(texel-vec2i(0,1),0));
    let low=min(min(n.x,n.y),min(n.z,n.w));
    return vec2f(min(own,min(low+BESIDE,FREE)),max(max(n.x,n.y),max(n.z,n.w)));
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
@compute @workgroup_size(8,8) fn floor_press(@builtin(global_invocation_id) id:vec3u) {
    let texel=vec2i(id.xy);
    let layer=i32(id.z);
    var s=before(texel,layer);
    let dt=maps.under.z;
    var touched=floor(s.w/TOUCHED);
    s.w=(s.w-touched*TOUCHED)*exp(-dt/max(maps.under.w,1.));
    let near=around(texel,layer);
    let gap=near.x;
    // It counts once, as it goes, and by its lowest, so that a slow wheel does as much as one
    // that is gone in three pictures. Between two pictures nothing is seen: at 15 a second a wheel
    // at 20 m/s leaves out half of its way.
    if touched>0. && gap>=min(s.x+LEAVES,FREE) {
        s.w+=(1.-s.w)*lays(s.x,touched>1.);
        touched=0.;
    }
    // Stems rise as far as it lets them, which is no new touch.
    if touched==0. { s.x=max(s.x,min(FREE-(FREE-s.x)*exp(-dt/SPRINGS),gap)); }
    if gap<s.x {
        // It gives way to where the body is higher: ahead of a wheel, and to both sides.
        let e=select(2,1,layer==1);
        let slope=vec2f(rises(texel+vec2i(e,0),layer,gap)-rises(texel-vec2i(e,0),layer,gap),
                        rises(texel+vec2i(0,e),layer,gap)-rises(texel-vec2i(0,e),layer,gap));
        let far=length(slope);
        if far>0.02 {
            let way=slope/far;
            let share=saturate((s.x-gap)/max(s.x,0.05));
            s.y=mix(s.y,way.x,share);
            s.z=mix(s.z,way.y,share);
        }
        s.x=gap;
        touched=max(touched,1.);
    }
    if touched>0. && near.y<0.1 { touched=2.; }
    s.w+=touched*TOUCHED;
    textureStore(next,texel,layer,s);
}
