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

// The integer wall test matches orbit.rs. A pair holds low then high
// word, including the carry from each 16-bit partial product.
fn wide(a:u32,b:u32)->vec2u {
    let lo=(a&65535u)*(b&65535u);
    let x=(a>>16u)*(b&65535u)+(lo>>16u);
    let y=(a&65535u)*(b>>16u)+(x&65535u);
    return vec2u((lo&65535u)|(y<<16u),(a>>16u)*(b>>16u)+(x>>16u)+(y>>16u));
}
fn fixed_mul(a:i32,b:i32)->i32 {
    let p=wide(u32(abs(a)),u32(abs(b)));
    let v=i32((p.y<<3u)+(((p.x>>28u)+1u)>>1u));
    return select(v,-v,(a<0)!=(b<0));
}
fn square_add(sum:vec2u,a:i32)->vec2u {
    let sq=wide(u32(abs(a)),u32(abs(a)));
    let lo=sum.x+sq.x;
    return vec2u(lo,sum.y+sq.y+u32(lo<sum.x));
}
fn fixed_scale(x:vec3f,r:f32)->f32 {
    let a=abs(x);
    let top=max(max(a.x,a.y),max(a.z,r));
    return bitcast<f32>(clamp(282u-(bitcast<u32>(top)>>23u),1u,254u)<<23u);
}
fn wall(r:Ray,face:u32,axis:u32,end:f32,slope:f32,radius:f32,h:f32)->f32 {
    let one=536870912.;
    let m=fixed_scale(r.eye,max(radius,abs(h)));
    let v=fixed_scale(r.dir,0.);
    let a=vec3i(r.eye*m);
    let b=vec3i(r.dir*v);
    let ap=array<i32,6>(a.x,a.y,-a.x,-a.y,a.z,-a.z);
    let bp=array<i32,6>(b.x,b.y,-b.x,-b.y,b.z,-b.z);
    let s=i32(slope*one);
    var n=fixed_mul(s,ap[face])-ap[axis];
    var d=bp[axis]-fixed_mul(s,bp[face]);
    if abs(d)<33554432 {
        let ratio=end*(m/v);
        if !(ratio>=0. && ratio<8.) {return -1.;}
        n=i32(ratio*134217728.);
        d=134217728;
    } else {
        let shift=countLeadingZeros(u32(max(abs(n),abs(d))))-2u;
        n=n<<shift;
        d=d<<shift;
    }
    let rr=square_add(vec2u(0u),fixed_mul(d,i32(radius*m)+i32(h*m)));
    var pp=vec2u(0u);
    for(var k=0u;k<3u;k++) {
        pp=square_add(pp,fixed_mul(d,a[k])+fixed_mul(n,b[k]));
    }
    if rr.y<pp.y || (rr.y==pp.y && rr.x<=pp.x) {return 0.;}
    let diff=rr-pp;
    let delta=f32(diff.y-u32(rr.x<pp.x))*4294967296.+f32(diff.x);
    let unit=one/(m*f32(d));
    return delta*unit*unit;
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
    let roundoff=0.000003814697265625*radius*radius;
    var t=max(centre-sqrt(shell+roundoff/dd),0.);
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
                let h=bitcast<f32>(word&~1u);
                let q=chord(radius,impact,h,dd);
                let b=centre-end;
                var delta=-1.;
                if !coarsen && end<limit && b>0. && abs(b*b-q)*dd<=roundoff {
                    let slope=edge(cell[axis]+u32(forward[axis])*stride);
                    delta=wall(r,face,edges[axis],end,slope,radius,h);
                }
                var hit=end;
                if delta>=0. {
                    let gap=delta/dd;
                    hit=max(t,end-gap/(b+sqrt(b*b+gap)));
                } else if q>=0. && t<=centre+sqrt(q) {
                    hit=max(t,centre-sqrt(q));
                }
                if select((hit < end), (delta > 0.), (delta >= 0.)) {
                    out.hit=vec4u(face+1u,cell/stride,select(1u,255u,(word&1u)!=0u));
                    out.distance=hit*sqrt(dd);
                    out.level=level;
                    return out;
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
