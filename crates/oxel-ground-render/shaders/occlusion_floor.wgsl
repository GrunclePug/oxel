// Compact each camera bin in its original order. The shadow bins are disjoint.
// Layouts match Picked, FloorKind, FloorCounts and FloorDraw in crowd_floor.
struct Plant { at:vec4f, more:vec4f, tilt:vec2f, bits:u32, bin:u32 }
struct Kind { size:vec4f, rest:array<vec4f,5> }
@group(0) @binding(7) var<storage,read> plants:array<Plant>;
@group(0) @binding(8) var<storage,read> kinds:array<Kind>;
@group(0) @binding(9) var<storage,read> counts:array<u32>;
@group(0) @binding(10) var<storage,read_write> order:array<u32>;
@group(0) @binding(11) var<storage,read_write> bins:array<Draw>;

fn behind_ground(p:Plant)->bool {
    let size=kinds[p.bits&63u].size;
    // Nearby flexible plants read the ground for every corner. Their feet
    // may straddle a cliff. Only test the ones on planes and the rigid ones.
    if size.z<=1.5 && (p.bits&192u)!=192u {return false;}
    let r=size.x*p.at.w;
    let h=max(size.y*p.more.y,0.01);
    let slope=length(p.tilt);
    let side=select(r,3.*r+h,size.z<0.5)+slope*h;
    let lift=select(0.,0.004+0.0012*distance(p.at.xyz,camera.eye.xyz),size.z==1.);
    return covered(p.at.xyz,vec3f(side,h+slope*r+lift,side)+0.05);
}

var<workgroup> total:u32;
var<workgroup> rank:array<u32,64>;
var<workgroup> kept:u32;
@compute @workgroup_size(64)
fn thin(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let bin=group.x;
    let first=counts[8u+512u+bin];
    if lane==0u {total=bins[bin].instances;kept=0u;}
    let n=workgroupUniformLoad(&total);
    for(var i=0u;i<n;i+=64u){
        let valid=i+lane<n;
        var id=0u;
        var show=false;
        if valid {
            id=order[first+i+lane];
            show=!behind_ground(plants[id]);
        }
        rank[lane]=u32(show);
        storageBarrier();
        workgroupBarrier();
        if lane==0u {
            for(var j=0u;j<64u;j++){
                let step=rank[j];
                rank[j]=kept;
                kept+=step;
            }
        }
        workgroupBarrier();
        if show {order[first+rank[lane]]=id;}
        workgroupBarrier();
    }
    if lane==0u && n!=0u {
        bins[bin].instances=kept;
        let triangles=bins[bin].count/3u;
        atomicAdd(&skipped.pieces,n-kept);
        atomicAdd(&skipped.triangles,(n-kept)*triangles);
    }
}
