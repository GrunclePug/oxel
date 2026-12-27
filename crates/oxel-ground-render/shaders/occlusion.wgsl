// Reverse Z. A hole in even one sample makes the whole tile a poor occluder.
// The levels are packed as 4, 8, 16 and 32 pixel tiles. Pad the viewport
// with clear depth so the last row and column can never hide a silhouette.
struct Camera {
    clip:mat4x4f,
    eye:vec4f,
    size:vec2u,
    count:u32,
    history:u32,
}
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<storage,read_write> pyramid: array<f32>;
@group(0) @binding(2) var depth: texture_depth_multisampled_2d;
var<workgroup> tile: array<f32,64>;

fn sample_depth(xy:vec2u)->f32 {
    if any(xy>=camera.size) { return 0.; }
    var z=1.;
    for(var i=0;i<SAMPLES;i++) { z=min(z,textureLoad(depth,xy,i)); }
    return z;
}

@compute @workgroup_size(8,8)
fn reduce(@builtin(workgroup_id) block:vec3u, @builtin(local_invocation_id) lid:vec3u) {
    let p=block.xy*8u+lid.xy;
    var z=1.;
    for(var y=0u;y<4u;y++){
        for(var x=0u;x<4u;x++){
            z=min(z,sample_depth(p*4u+vec2u(x,y)));
        }
    }
    let i=lid.x+lid.y*8u;
    tile[i]=z;
    var size=((camera.size+31u)/32u)*8u;
    var first=0u;
    for(var level=0u;level<4u;level++){
        let s=1u<<level;
        workgroupBarrier();
        if all((lid.xy % vec2u(s))==vec2u(0u)){
            if level>0u {
                let h=s/2u;
                tile[i]=min(min(tile[i],tile[i+h]),min(tile[i+8u*h],tile[i+9u*h]));
            }
            let at=p/s;
            pyramid[first+at.x+size.x*at.y]=tile[i];
        }
        first+=size.x*size.y;
        size=size/2u;
    }
}

// Each box may include empty space. A box meeting the near plane, escaping
// the screen, or covering too many coarse tiles is always submitted.
fn covered(centre:vec3f, half_width:vec3f)->bool {
    var lo=vec3f(1.);
    var hi=vec3f(-1.);
    for(var i=0u;i<8u;i++){
        let sign=select(vec3f(-1.),vec3f(1.),(vec3u(i)&vec3u(1,2,4))!=vec3u(0u));
        let q=camera.clip*vec4f(centre+sign*half_width,1.);
        if q.w<=q.z || q.z<=0. { return false; }
        let ndc=q.xyz/q.w;
        lo=min(lo,ndc);
        hi=max(hi,ndc);
    }
    let a=(0.5+0.5*vec2f(lo.x,-hi.y))*vec2f(camera.size)-2.;
    let b=(0.5+0.5*vec2f(hi.x,-lo.y))*vec2f(camera.size)+2.;
    if any(a<vec2f(0.)) || any(b>=vec2f(camera.size)) { return false; }
    var size=((camera.size+31u)/32u)*8u;
    var first=0u;
    var low=vec2u(a)/4u;
    var high=vec2u(b)/4u;
    for(var level=0u;level<3u;level++){
        if all(high-low<=vec2u(2u)){ break; }
        first+=size.x*size.y;
        size=size/2u;
        low=low/2u;
        high=high/2u;
    }
    if any(high-low>=vec2u(8u)) {return false;}
    let nearest=hi.z*1.0001+1e-7;
    for(var y=low.y;y<=high.y;y++){
        for(var x=low.x;x<=high.x;x++){
            if pyramid[first+x+size.x*y]<=nearest {return false;}
        }
    }
    return true;
}
struct BoxDraw { centre:vec4f, half_width:vec4f, args:vec4u }
struct Draw { count:u32, instances:u32, start:u32, base:u32, instance:u32 }
struct Totals { pieces:atomic<u32>, triangles:atomic<u32> }
@group(0) @binding(3) var<storage,read> boxes:array<BoxDraw>;
@group(0) @binding(4) var<storage,read_write> early:array<Draw>;
@group(0) @binding(5) var<storage,read_write> late:array<Draw>;
@group(0) @binding(6) var<storage,read_write> skipped:Totals;

// Yesterday's depths are a prediction only. No history of object indices,
// camera or animation is needed for the decision that affects the picture.
@compute @workgroup_size(64)
fn predict(@builtin(global_invocation_id) id:vec3u) {
    if id.x>=camera.count {return;}
    let b=boxes[id.x];
    let show=camera.history==0u || b.half_width.x<0. || !covered(b.centre.xyz,b.half_width.xyz);
    early[id.x]=Draw(b.args.x,u32(show),b.args.y,b.args.z,b.args.w);
}
@compute @workgroup_size(64)
fn confirm(@builtin(global_invocation_id) id:vec3u) {
    if id.x>=camera.count {return;}
    var draw=early[id.x];
    let b=boxes[id.x];
    let held=draw.instances==0u;
    let hidden=held && covered(b.centre.xyz,b.half_width.xyz);
    draw.instances=u32(held && !hidden);
    late[id.x]=draw;
    if hidden {
        atomicAdd(&skipped.pieces,u32(b.centre.w));
        atomicAdd(&skipped.triangles,u32(b.half_width.w));
    }
}
