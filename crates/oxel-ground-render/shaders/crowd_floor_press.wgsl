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
/// Stems that bent rise within a second or two, and crushed ones in a quarter of an hour. A
/// path that people walked once is seen for as long.
const SPRINGS=1.3;
const HEALS=900.;
/// How far a crushed plant still stands up by itself.
const LIES=0.12;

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
/// How it was there in the last picture. What the fine map comes to has been in the wide one.
fn before(texel:vec2i, layer:i32)->vec4f {
    // How high something may stand, which way it lies, and how much of it is crushed.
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
    s.w*=exp(-dt/HEALS);
    // Whatever was crushed well lies flat for some minutes before anything shows.
    let rises=mix(FREE,LIES,saturate(s.w/0.75));
    s.x=rises-(rises-s.x)*exp(-dt/SPRINGS);
    let gap=gap_at(texel,layer);
    if gap<s.x {
        // It gives way to where the body is higher: ahead of a wheel, and to both sides.
        let e=select(2,1,layer==1);
        let slope=vec2f(gap_at(texel+vec2i(e,0),layer)-gap_at(texel-vec2i(e,0),layer),
                        gap_at(texel+vec2i(0,e),layer)-gap_at(texel-vec2i(0,e),layer));
        let far=length(slope);
        if far>0.02 {
            let way=slope/far;
            let share=saturate((s.x-gap)/max(s.x,0.05));
            s.y=mix(s.y,way.x,share);
            s.z=mix(s.z,way.y,share);
        }
        s.x=gap;
        s.w=max(s.w,0.92*(1.-smoothstep(0.015,0.12,gap)));
    }
    textureStore(next,texel,layer,s);
}
