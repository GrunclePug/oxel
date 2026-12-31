// The ground comes in pieces of 16 by 16 squares, see `Piece` in the crate `oxel-ground`. A
// piece lies still, and its vertices change only when the ground does. Here each vertex
// goes to the next level, by how far it is from the observer. `Mesh::post` does the same
// for a single question, so change both together.

/// The vertices of all pieces, 289 for each and 11 vectors for each of those.
@group(3) @binding(0) var<storage,read> posts:array<vec4u>;

/// A corner of a triangle, and the piece that it belongs to.
struct PostCorner {
    @builtin(vertex_index) at:u32, // row by row along Z, 17 in each
    @location(0) place:vec4f,      // its lowest corner, and how far its vertices are apart
    @location(1) away:vec4f,       // that corner from the observer in such steps, at which
                                   // distance it begins to turn, and over how many
    @location(2) ids:vec4u,        // its number, that of the piece it turns into, its sides
                                   // beside coarser ones and its place in that, its rim
}
struct Post {
    point:vec4f,
    solid:vec4f,
    water:vec4f,
    mineral:vec4f,
    soil:vec4f,
    sediment:vec4f,
    travel:vec4f,
    snow:vec4f, // its depth, nothing, its water, and what is in the pores of the ground
    flow:vec4f,
    substrate_snow:vec4f,
    label:vec3f,
    coverage:vec2f,
    turf:vec4f, // shares under grass, dry grass, moss and litter
    crowns:f32, // and under trees
    last:vec2f, // liquid, until when it knows the weather
}
// A short vector means the transported faces partly cancel. Preserve
// amplitude through raster interpolation, including at a parent fold.
fn label_direction(packed:u32) -> vec3f {
    let v=bitcast<i32>(packed);
    return vec3f(vec3i(extractBits(v,0u,11u),extractBits(v,11u,10u),
                       extractBits(v,21u,11u)))/vec3f(1023.,511.,1023.);
}
fn post_row(i:u32)->vec4f { return bitcast<vec4f>(posts[i]); }
fn post_at(piece:u32, at:vec2u)->Post {
    let i=(piece*289u+at.y*17u+at.x)*11u;
    let last=posts[i+10u];
    let snow=posts[i+7u];
    return Post(post_row(i),post_row(i+1u),post_row(i+2u),post_row(i+3u),post_row(i+4u),
        post_row(i+5u),post_row(i+6u),bitcast<vec4f>(vec4u(snow.x,0u,snow.zw)),post_row(i+8u),post_row(i+9u),
        label_direction(last.x),unpack2x16unorm(last.y),vec4f((vec4u(snow.y)>>vec4u(0u,6u,12u,18u))&vec4u(63u))/63.,f32((snow.y>>24u)&63u)/63.,bitcast<vec2f>(last.zw));
}
fn post_upright(v:vec3f)->vec3f {
    let long=dot(v,v);
    return select(vec3f(0.,1.,0.),v*inverseSqrt(max(long,1e-12)),long>1e-12);
}
/// A direction on its way to the middle of two others.
fn turned_to(a:vec3f, p:vec3f, q:vec3f, w:f32)->vec3f {
    return post_upright(a*(1.-w)+post_upright(p+q)*w);
}
/// A vertex on its way to the middle of two of the next level, which lie `delta` metres
/// before and after it. `blend` in `pieces.rs` is the same.
fn blended(a:Post, p:Post, q:Post, w:f32, delta:vec2f)->Post {
    let own=1.-w;
    let half=0.5*w;
    // Water is less than nothing on a dry bank, as far as that lies above it, and nothing
    // where none is near. There the water of the others goes on as it slopes.
    var h=vec3f(a.point.w,p.point.w,q.point.w);
    var na=a.water.xyz;
    var np=p.water.xyz;
    var nq=q.water.xyz;
    if any(h==vec3f(0.)) && any(h!=vec3f(0.)) {
        let on=vec3f(a.point.y,p.point.y,q.point.y);
        if h.y==0. && h.z!=0. {
            h.y=min(0.,on.z-on.y+h.z+2.*dot(nq.xz,delta)/max(nq.y,0.05));
            np=nq;
        } else if h.z==0. && h.y!=0. {
            h.z=min(0.,on.y-on.z+h.y-2.*dot(np.xz,delta)/max(np.y,0.05));
            nq=np;
        } else if h.y==0. {
            let rise=-dot(na.xz,delta)/max(na.y,0.05);
            h.y=min(0.,on.x-on.y+h.x-rise);
            h.z=min(0.,on.x-on.z+h.x+rise);
            np=na;
            nq=na;
        }
        if h.x==0. {
            h.x=min(0.,0.5*((on.y-on.x+h.y)+(on.z-on.x+h.z)));
            na=post_upright(np+nq);
        }
    }
    // What hangs in the water goes by its volume.
    let load=vec3f(a.last.x*own,p.last.x*half,q.last.x*half);
    let liquid=load.x+load.y+load.z;
    var b:Post;
    b.point=vec4f(a.point.x,a.point.y*own+(p.point.y+q.point.y)*half,a.point.z,h.x*own+(h.y+h.z)*half);
    b.solid=vec4f(turned_to(a.solid.xyz,p.solid.xyz,q.solid.xyz,w),a.solid.w*own+(p.solid.w+q.solid.w)*half);
    b.water=vec4f(turned_to(na,np,nq,w),a.water.w*own+(p.water.w+q.water.w)*half);
    b.mineral=a.mineral*own+(p.mineral+q.mineral)*half;
    b.soil=a.soil*own+(p.soil+q.soil)*half;
    b.sediment=(a.sediment*load.x+p.sediment*load.y+q.sediment*load.z)/max(liquid,1e-30);
    b.travel=a.travel*own+(p.travel+q.travel)*half;
    b.snow=a.snow*own+(p.snow+q.snow)*half;
    b.flow=a.flow*own+(p.flow+q.flow)*half;
    b.substrate_snow=a.substrate_snow*own+(p.substrate_snow+q.substrate_snow)*half;
    b.label=a.label*own+(p.label+q.label)*half;
    b.coverage=a.coverage*own+(p.coverage+q.coverage)*half;
    b.turf=a.turf*own+(p.turf+q.turf)*half;
    b.crowns=a.crowns*own+(p.crowns+q.crowns)*half;
    b.last=vec2f(liquid,a.last.y*own+(p.last.y+q.last.y)*half);
    return b;
}
fn post_of(c:PostCorner)->Post {
    let rim=(vec4u(c.ids.w)>>vec4u(0u,5u,10u,15u))&vec4u(31u);
    let sides=((vec4u(c.ids.z)>>vec4u(0u,1u,2u,3u))&vec4u(1u))==vec4u(1u);
    var at=clamp(vec2u(c.at%17u,c.at/17u),rim.xz,rim.yw);
    // Beside a coarser piece every other vertex falls together with the one before it, and
    // the triangles there have the same edges as those of the other piece.
    let across=(sides.x && at.x==0u) || (sides.y && at.x==16u);
    let along=(sides.z && at.y==0u) || (sides.w && at.y==16u);
    at=select(at,at&vec2u(~1u),vec2<bool>(along,across));
    let away=abs(c.away.xy+vec2f(at));
    let t=saturate((max(away.x,away.y)-c.away.z)/c.away.w);
    let w=select(t*t*(3.-2.*t),1.,across||along);
    var a=post_at(c.ids.x,at);
    if w>0. {
        let first=(vec2u(c.ids.z)>>vec2u(4u,8u))&vec2u(15u);
        let p=post_at(c.ids.y,first+(at>>vec2u(1u)));
        if w<1. || any((at&vec2u(1u))!=vec2u(0u)) {
            let q=post_at(c.ids.y,first+((at+1u)>>vec2u(1u)));
            var weight=w;
            // Same height-error bound as Piece::relief_weight. The pinned
            // stitch vertices still take the full parent value.
            if c.place.z==0.140625 && c.away.z*c.place.z>=9.5 && w<1. {
                let error=abs(a.point.y-0.5*(p.point.y+q.point.y));
                let pixel=length(away)*c.place.z*(1.5*0.4452287/1440.);
                weight=mix(min(w,pixel/max(1e-6,error)),w,smoothstep(0.45,1.,w));
            }
            a=blended(a,p,q,weight,vec2f(at&vec2u(1u))*c.place.z);
        } else {
            let own=a.point.xz;
            a=p;
            a.point.x=own.x;
            a.point.z=own.y;
        }
    }
    a.point.x+=c.place.x;
    a.point.z+=c.place.y;
    return a;
}
