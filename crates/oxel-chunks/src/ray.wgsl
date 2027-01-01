// Match ray.rs. Positions and distance limits arrive in local cell units.
struct Node { lo: vec3f, kind: u32, hi: vec3f, ptr: u32 }
struct Ray { start: vec3f, width: f32, dir: vec3f, far: f32 }
struct Result { hit: vec4u, distance: f32, fog: f32, want: u32, steps: u32 }
@group(0) @binding(0) var<storage,read> nodes: array<Node>;
@group(0) @binding(1) var<storage,read> words: array<u32>;
@group(0) @binding(2) var<storage,read> rays: array<Ray>;
@group(0) @binding(3) var<storage,read_write> results: array<Result>;

fn face(k:u32,d:f32)->u32 {
    return select(vec3u(0,1,4)[k],vec3u(2,3,5)[k],d>0.);
}

fn cell(r:Ray,base:vec3f,t:f32)->vec3u {
    var pos=clamp(vec3i(floor(r.start+r.dir*t-base)),vec3i(0),vec3i(15));
    for(var k=0u;k<3u;k++) {
        let x=r.start[k];
        let d=r.dir[k];
        if d!=0. {
            let a=(base[k]+f32(pos[k])-x)/d;
            let b=(base[k]+f32(pos[k]+1)-x)/d;
            if (d<0. && t>=a) || (d>0. && t<a) {pos[k]--;}
            else if (d<0. && t<b) || (d>0. && t>=b) {pos[k]++;}
        }
    }
    return vec3u(clamp(pos,vec3i(0),vec3i(15)));
}

fn rank(p:vec3u,column:bool)->u32 {
    let axes=select(3u,2u,column);
    let s=axes-1u;
    let q=(p&vec3u(1u))|((p&vec3u(2u))<<vec3u(s))|((p&vec3u(4u))<<vec3u(2u*s))|((p&vec3u(8u))<<vec3u(3u*s));
    let m=q.x|(q.y<<1u)|select(q.z<<2u,0u,column);
    if m==0u { return 0u; }
    let shift=(countTrailingZeros(m)/axes+1u)*axes;
    return (1u<<(4u*axes-shift))+(m>>(shift-axes))-(m>>shift)-1u;
}

fn marked(data:u32,p:vec3u,edge:u32)->bool {
    let n=16u/edge;
    let q=p/edge;
    let offset=select(select(576u,512u,edge==4u),0u,edge==2u);
    let bit=offset+q.x+n*(q.y+n*q.z);
    return (words[data+bit/32u]&(1u<<(bit%32u)))!=0u;
}

fn gap(h:f32,level:f32,dh:f32)->f32 {
    return select((h-level)+dh,(h+dh)-level,abs(h)>32.);
}

fn walk(r:Ray)->Result {
    var out:Result;
    if nodes[0].hi.x==nodes[0].lo.x {return out;}
    var stack:array<u32,64>;
    var n=0u;
    var index=0u;
    // A walk meets each node once at most, so broken links end it too instead of hanging the card.
    for(var turn=0u;turn<arrayLength(&nodes);turn++) {
        let node=nodes[index];
        if out.steps>>16u<65535u {out.steps+=65536u;}
        var t=0.;
        var last=r.far;
        var side=6u;
        for(var k=0u;k<3u;k++) {
            let x=r.start[k];
            let d=r.dir[k];
            let lo=node.lo[k];
            let hi=node.hi[k];
            if d==0. {
                if x<lo || x>=hi {last=0.;}
            } else {
                let a=(select(hi,lo,d>0.)-x)/d;
                let b=(select(lo,hi,d>0.)-x)/d;
                if a>t || (a==t && side==6u) { t=a; side=face(k,d); }
                last=min(last,b);
            }
        }
        if t<last {
            if node.kind<3u {
                let forward=r.dir[node.kind]>=0.;
                stack[n]=select(index+1u,node.ptr,forward);
                n++;
                index=select(node.ptr,index+1u,forward);
                continue;
            }
            let slot=node.kind-2u;
            let flags=words[node.ptr];
            let step=flags&31u;
            let column=(flags&32u)!=0u;
            let uniform_block=(flags&64u)!=0u;
            let packed=(flags&128u)!=0u;
            var wanted=1u;
            for(var k=1u;k<5u;k++) {
                if f32(1u<<k)<=t*r.width {wanted=1u<<k;}
            }
            if out.want==0u && (step==0u || step>wanted) {out.want=(slot<<5u)|wanted;}
            let base=floor(node.lo/16.)*16.;
            // A straight line crosses at most 46 of the 16^3 cells, and rounding may name one twice.
            for(var cell_visit=0u;cell_visit<92u;cell_visit++) {
                if step==0u || t>=last {break;}
                if (out.steps&65535u)<65535u {out.steps++;}
                let p=cell(r,base,t);
                var edge=select(step,16u,uniform_block);
                var data=node.ptr+1u;
                if !uniform_block && !column {
                    for(var e=8u;e>=2u;e>>=1u) {
                        if e>step && marked(data,p,e) {edge=e;break;}
                    }
                    data+=19u;
                }
                var idx=0u;
                if !uniform_block {idx=rank(p/step*step,column);}
                var value=words[data+select(idx,idx/4u,packed)];
                if packed {value=(value>>(8u*(idx%4u)))&255u;}
                var end=last;
                var next=6u;
                for(var k=0u;k<select(3u,2u,column);k++) {
                    let d=r.dir[k];
                    if d==0. {continue;}
                    let plane=base[k]+f32((p[k]/edge+u32(d>0.))*edge);
                    let crossing=(plane-r.start[k])/d;
                    if crossing<end && crossing>t {end=crossing;next=face(k,d);}
                }
                var material=value&65535u;
                if column {
                    let ground=f32((value>>8u)&4095u)/128.;
                    let water=f32(value>>20u)/128.;
                    let top=max(ground,water);
                    let h=r.start.z-base.z;
                    let g=gap(h,ground,r.dir.z*t);
                    let w=gap(h,water,r.dir.z*t);
                    let above=gap(h,top,r.dir.z*t);
                    if ground>0. && (g<0. || (g==0. && r.dir.z<0.)) {material=value&255u;}
                    else if water>0. && (w<0. || (w==0. && r.dir.z<0.)) {material=255u;}
                    else {material=0u;}
                    if material!=0u && side==6u && above==0. {side=4u;}
                    if material==0u && r.dir.z<0. && top>0. {
                        let dt=above/(-r.dir.z);
                        if dt>=0. && gap(h,top,r.dir.z*end)<0. {
                            t+=dt;
                            side=4u;
                            material=select(value&255u,255u,water>ground);
                        }
                    }
                }
                if material!=0u {
                    var q=p;
                    if column && side==4u {
                        if edge!=1u {q=cell(r,base,t);}
                        let level=max((value>>8u)&4095u,value>>20u);
                        q.z=(level-1u)/128u;
                    }
                    out.hit=vec4u(slot,q.x|(q.y<<4u)|(q.z<<8u),material,side);
                    out.distance=t;
                    return out;
                }
                if !column {out.fog+=f32(value>>16u)*(end-t)*bitcast<f32>(words[0])/256.;}
                t=end;
                side=next;
            }
        }
        if n==0u {break;}
        n--;
        index=stack[n];
    }
    return out;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id:vec3u) {
    if id.x<arrayLength(&rays) {results[id.x]=walk(rays[id.x]);}
}
