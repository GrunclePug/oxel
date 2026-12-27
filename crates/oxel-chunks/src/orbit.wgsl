// Match orbit.rs. Positions and distances are metres in the cube's frame.
struct Ray { eye: vec3f, width: f32, dir: vec3f, far: f32 }
struct Result { hit: vec4u, distance: f32, level: u32, want: u32, steps: u32 }
@group(0) @binding(0) var<storage,read> nodes: array<u32>;
@group(0) @binding(1) var<storage,read> words: array<u32>;
@group(0) @binding(2) var<storage,read> rays: array<Ray>;
@group(0) @binding(3) var<storage,read_write> results: array<Result>;

const EDGES = array<vec4u,6>(
    vec4u(1,4,3,5), vec4u(2,4,0,5), vec4u(3,4,1,5),
    vec4u(0,4,2,5), vec4u(1,2,3,0), vec4u(1,0,3,2)
);

fn projections(p:vec3f)->array<f32,6> {
    return array<f32,6>(p.x,p.y,-p.x,-p.y,p.z,-p.z);
}

fn edge(k:u32)->f32 {
    return bitcast<f32>(nodes[8u+k]);
}

fn locate(u:f32,w:f32,n:u32)->u32 {
    var lo=0u;
    var hi=n;
    // Orbit admits at most 2^14 cells per axis.
    for(var bisect=0u;bisect<14u;bisect++) {
        if hi-lo<=1u {break;}
        let mid=(lo+hi)/2u;
        if u<edge(mid)*w {hi=mid;} else {lo=mid;}
    }
    return lo;
}

fn chord(radius:f32,impact:f32,h:f32,dd:f32)->f32 {
    return ((radius-impact)+h)*((radius+impact)+h)/dd;
}

fn product(a:vec3f,b:vec3f)->f32 {
    return a.x*b.x+a.y*b.y+a.z*b.z;
}

fn walk(r:Ray)->Result {
    var out:Result;
    out.steps=65536u;
    let dd=product(r.dir,r.dir);
    if dd==0. || r.far<=0. {return out;}
    let centre=-product(r.eye,r.dir)/dd;
    let p=r.eye+centre*r.dir;
    let impact=sqrt(product(p,p));
    let radius=bitcast<f32>(nodes[0]);
    let n=nodes[2];
    let shell=chord(radius,impact,bitcast<f32>(nodes[1]),dd);
    if shell<0. {return out;}
    var t=max(centre-sqrt(shell),0.);
    let last=centre+sqrt(shell);
    let limit=r.far/sqrt(dd);
    if t>last || t>=limit {return out;}
    var stride=1u;
    var level=nodes[3];
    var widen=limit;
    if r.width>0. {widen=2.*bitcast<f32>(nodes[4])/(r.width*sqrt(dd));}
    let a=projections(r.eye);
    let d=projections(r.dir);
    var face=0u;
    for(var k=1u;k<6u;k++) {
        if a[k]+t*d[k]>=a[face]+t*d[face] {face=k;}
    }
    for(var visit=0u;visit<6u;visit++) {
        out.steps+=65536u;
        let edges=EDGES[face];
        var cell:vec2u;
        var forward:vec2<bool>;
        for(var k=0u;k<2u;k++) {
            let u=edges[k];
            cell[k]=locate(a[u]+t*d[u],a[face]+t*d[face],n);
            forward[k]=d[u]*a[face]>a[u]*d[face];
        }
        // Within a face the angular coordinates are monotone. Each turn
        // crosses one of at most 2n grid lines or doubles the stride.
        let turns=2u*min(n,16384u)+14u;
        for(var turn=0u;turn<turns;turn++) {
            for(var power=0u;power<14u;power++) {
                if stride>=n || t<widen {break;}
                stride*=2u;
                level--;
                widen*=2.;
            }
            cell&=vec2u(~(stride-1u));
            var end=limit;
            var axis=0u;
            for(var k=0u;k<2u;k++) {
                let slope=edge(cell[k]+u32(forward[k])*stride);
                let u=edges[k];
                let rate=d[u]-slope*d[face];
                if rate==0. || (rate>0.)!=forward[k] {continue;}
                let crossing=(slope*a[face]-a[u])/rate;
                if crossing<end {end=crossing;axis=k;}
            }
            let coarsen=stride<n && widen<end;
            if coarsen {end=widen;}
            if t<end {
                let word=words[(face*n+cell.y)*n+cell.x];
                if (out.steps&65535u)<65535u {out.steps++;}
                let q=chord(radius,impact,bitcast<f32>(word&~1u),dd);
                if q>=0. {
                    let hit=max(t,centre-sqrt(q));
                    if hit<end && hit<=centre+sqrt(q) {
                        out.hit=vec4u(face+1u,cell/stride,select(1u,255u,(word&1u)!=0u));
                        out.distance=hit*sqrt(dd);
                        out.level=level;
                        return out;
                    }
                }
            }
            if end>=limit || end>last {return out;}
            t=max(t,end);
            if coarsen {continue;}
            if cell[axis]==select(0u,n-stride,forward[axis]) {
                face=edges[axis+select(2u,0u,forward[axis])];
                break;
            }
            if forward[axis] {cell[axis]+=stride;} else {cell[axis]-=stride;}
        }
    }
    return out;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id:vec3u) {
    if id.x<arrayLength(&rays) {results[id.x]=walk(rays[id.x]);}
}
