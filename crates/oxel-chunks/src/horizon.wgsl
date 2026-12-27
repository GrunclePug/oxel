// Same half-open intervals and child order as Horizon::walk.
struct Node { base: vec2f, pitch: f32, child: u32, low: f32, high: f32, stride: u32, id: u32 }
struct Ray { eye: vec3f, width: f32, d: vec3f, far: f32 }
struct Result { hit: vec4u, distance: f32, stride: u32, want: u32, steps: u32 }
@group(0) @binding(0) var<storage,read> nodes: array<Node>;
@group(0) @binding(1) var<storage,read> words: array<u32>;
@group(0) @binding(2) var<storage,read> rays: array<Ray>;
@group(0) @binding(3) var<storage,read_write> results: array<Result>;

fn plane(node:Node,k:u32,i:i32)->f32 {
    return (node.base[k]+f32(i*i32(node.stride)))*node.pitch;
}

// Index of (x,y) in a 16-square hierarchical Z block, as in Layout.
fn rank(uv:vec2u)->u32 {
    var m=0u;
    for(var b=0u;b<4u;b++) {
        m|=(((uv.x>>b)&1u)|(((uv.y>>b)&1u)<<1u))<<(2u*b);
    }
    if m==0u {return 0u;}
    let shift=countTrailingZeros(m)&~1u;
    let child=m>>shift;
    return (64u>>shift)+3u*(child>>2u)+(child&3u)-1u;
}

fn walk(r:Ray)->Result {
    var out:Result;
    let norm=length(r.d);
    let order=u32(r.d.x<0.) | (u32(r.d.y<0.)<<1u);
    var stack:array<u32,64>;
    var size=1u;
    // A valid tree visits each node at most once, including culled children.
    for(var turn=0u;turn<arrayLength(&nodes);turn++) {
        if size==0u {break;}
        size--;
        let node=nodes[stack[size]];
        if node.stride==0u {continue;}
        if out.steps>>16u<65535u {out.steps+=65536u;}
        var near=0.;
        var last=r.far/norm;
        for(var k=0u;k<2u;k++) {
            let low=plane(node,k,0);
            let high=plane(node,k,16);
            if r.d[k]==0. {
                if r.eye[k]<low || r.eye[k]>=high {last=0.;}
            } else {
                let a=(low-r.eye[k])/r.d[k];
                let b=(high-r.eye[k])/r.d[k];
                near=max(near,min(a,b));
                last=min(last,max(a,b));
            }
        }
        let horizontal_entry=near;
        if r.d.z<0. {near=max(near,(node.high-r.eye.z)/r.d.z);}
        else if r.eye.z+near*r.d.z>node.high {continue;}
        if near>=last {continue;}
        if node.child!=0u {
            for(var q=0u;q<4u;q++) {
                stack[size]=node.child+((3u-q)^order);
                size++;
            }
            continue;
        }
        let banded=(words[0]&0x80000000u)!=0u;
        var ptr0=words[node.id-1u];
        var base=0u;
        var prefix=0u;
        var minimum=1;
        if banded {
            let descriptor=words[node.id];
            base=descriptor&0xfffffffu;
            let shift=descriptor>>28u;
            prefix=256u>>(2u*shift);
            ptr0=words[(words[0]&0x7fffffffu)+node.id];
            if ptr0==0u {minimum=1<<shift;}
        } else if ptr0==0u {out.want=node.id;return out;}
        let dx=node.pitch*f32(node.stride);
        var s=1;
        for(var power=0u;power<4u;power++) {
            if f32(2*s)*dx>horizontal_entry*norm*r.width {break;}
            s*=2;
        }
        if s<minimum {
            if out.want==0u {out.want=node.id|0x80000000u;}
            s=minimum;
        }
        let edge=f32(s)*dx;
        let cells=16/s;
        var ij=vec2i(0);
        var next=vec2f(3.402823e38);
        for(var k=0u;k<2u;k++) {
            let d=r.d[k];
            let p=((r.eye[k]-plane(node,k,0))+near*d)/edge;
            ij[k]=clamp(select(i32(floor(p)),i32(ceil(p))-1,d<0.),0,cells-1);
            if d!=0. {next[k]=(plane(node,k,(ij[k]+i32(d>0.))*s)-r.eye[k])/d;}
        }
        // Each step crosses an x or y line. At most 15 in each direction
        // lie inside a page, plus the final cell.
        for(var visit=0u;visit<31u;visit++) {
            let end=min(last,min(next.x,next.y));
            if (out.steps&65535u)<65535u {out.steps++;}
            let uv=vec2u(ij*s);
            var address=ptr0+uv.x+16u*uv.y;
            if banded {
                let index=rank(uv);
                address=select(ptr0+index-prefix,base+index,index<prefix);
            }
            let w=words[address];
            let top=bitcast<f32>(w & ~1u);
            var hit=last;
            if r.d.z<0. {hit=max(near,(top-r.eye.z)/r.d.z);}
            else if r.eye.z+near*r.d.z<=top {hit=near;}
            if hit<end {
                out.hit=vec4u(node.id,uv,select(1u,255u,(w&1u)!=0u));
                out.distance=hit*norm;
                out.stride=node.stride*u32(s);
                return out;
            }
            if end>=last {break;}
            near=max(near,end);
            for(var k=0u;k<2u;k++) {
                if next[k]<=end {
                    let d=r.d[k];
                    ij[k]+=select(-1,1,d>0.);
                    next[k]=(plane(node,k,(ij[k]+i32(d>0.))*s)-r.eye[k])/d;
                }
            }
            if any(ij<vec2i(0)) || any(ij>=vec2i(cells)) {break;}
        }
    }
    return out;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id:vec3u) {
    if id.x<arrayLength(&rays) {results[id.x]=walk(rays[id.x]);}
}
