enable wgpu_ray_query;

// Whatever is asked for, one draw may not hold the card for ever.
const MOST_SAMPLES = 4096u;
const MOST_CANDIDATES = 256u;
struct View {
    clip: mat4x4f, inverse: mat4x4f,
    eye: vec3f, reach: f32,
    sun: vec3f, seed: u32,
    direct: vec3f, samples: u32,
    diffuse: vec3f, bias: f32,
    sources: Sources,
}
struct Surface { n: vec3f, colour: vec3f }
@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var scene: acceleration_structure;
@group(0) @binding(2) var depth: texture_depth_2d;
@group(0) @binding(3) var normals: texture_2d<f32>;
@group(0) @binding(4) var albedo: texture_2d<f32>;

@vertex fn triangle(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(vec2f(f32(i & 1u), f32(i >> 1u)) * 4. - 1., 0., 1.);
}

fn position(pixel: vec2i, z: f32) -> vec3f {
    let uv = (vec2f(pixel) + 0.5) / vec2f(textureDimensions(depth));
    let h = view.inverse * vec4f(uv * vec2f(2.,-2.) + vec2f(-1.,1.), z, 1.);
    return h.xyz / h.w;
}

// Choose the nearer continuation on each axis. Never form a plane
// across a depth jump. Winding always faces the shaded side of the seam.
fn tangent(pixel:vec2i,p:vec3f,axis:vec2i)->vec3f {
    let end=vec2i(textureDimensions(depth))-vec2i(1);
    let a=clamp(pixel-axis,vec2i(0),end);
    let b=clamp(pixel+axis,vec2i(0),end);
    let za=textureLoad(depth,a,0);
    let zb=textureLoad(depth,b,0);
    let da=p-position(a,max(za,1e-7));
    let db=position(b,max(zb,1e-7))-p;
    return select(da,db,za<=0. || (zb>0. && dot(db,db)<dot(da,da)));
}
fn geometric(pixel:vec2i,p:vec3f,n:vec3f)->vec3f {
    let x=tangent(pixel,p,vec2i(1,0));
    let y=tangent(pixel,p,vec2i(0,1));
    let size=0.002+4.*distance(p,view.eye)/f32(textureDimensions(depth).y);
    let face=cross(x,y);
    let outer=face*inverseSqrt(max(dot(face,face),1e-20));
    if max(length(x),length(y))>size || abs(dot(n,outer))<0.5 { return n; }
    return select(outer,-outer,dot(n,outer)<0.);
}

fn visible_surface(p: vec3f, incoming: vec3f, fallback: Surface) -> Surface {
    let clip = view.clip * vec4f(p,1.);
    if clip.w <= 0. { return fallback; }
    let uv = clip.xy / clip.w * vec2f(0.5,-0.5) + 0.5;
    if any(uv < vec2f(0.)) || any(uv >= vec2f(1.)) { return fallback; }
    let size = textureDimensions(depth);
    let pixel = vec2i(uv * vec2f(size));
    let z = textureLoad(depth,pixel,0);
    if z <= 0. { return fallback; }
    let n = unpack_normal(textureLoad(normals,pixel,0));
    if dot(n,n) < 0.5 || dot(n,incoming) >= 0. || distance(position(pixel,z),p) > view.bias + 2.*clip.w/f32(size.y) {
        return fallback;
    }
    return Surface(normalize(n),textureLoad(albedo,pixel,0).rgb);
}

// PCG permutation (Jarzynski and Olano, 2020). Rotate the sequence separately
// at each pixel. The first sample stays the same as the reference grows.
fn dice(i: u32) -> f32 {
    let state = i * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return f32(((word >> 22u) ^ word) >> 8u) / 16777216.;
}

fn hemisphere(n: vec3f, uv: vec2f) -> vec3f {
    let axis = select(vec3f(0.,1.,0.),vec3f(1.,0.,0.),abs(n.y)>0.9);
    let x = normalize(cross(axis,n));
    let theta = 6.2831853 * uv.x;
    return n*sqrt(1.-uv.y) + sqrt(uv.y)*(x*cos(theta)+cross(n,x)*sin(theta));
}

// Deterministic zero-memory alpha acceptance for distant cutouts where single leaves
// are smaller than the integration cone or solar disc.
fn far_accept(hit:RayIntersection)->bool {
    let q=vec2u(clamp(hit.barycentrics,vec2f(0.),vec2f(1.))*16.);
    let h=(hit.instance_index*747796405u)^(hit.primitive_index*2654435761u)
        ^(q.x*374761393u)^(q.y*668265263u);
    let w=((h>>((h>>28u)+4u))^h)*277803737u;
    return (((w>>22u)^w)&255u)<136u;
}

// Opaque triangles commit in hardware. A cutout only commits on the
// painted part of a leaf, for the continuation and both light rays.
fn trace_ray(p:vec3f,way:vec3f,what:u32,flags:u32)->RayIntersection {
    return trace_to(p,way,what,flags,view.reach);
}
const MAX_UNDERSIDE_EXIT = 1.;
const UNDERSIDE_STEP = 0.001;
const MAX_UNDERSIDE_STEPS = 4u;
fn trace_to(p:vec3f,way:vec3f,what:u32,flags:u32,end:f32)->RayIntersection {
    return trace_to_budget(p,way,what,flags,end,1e9,MOST_CANDIDATES);
}
fn trace_to_budget(p:vec3f,way:vec3f,what:u32,flags:u32,end:f32,far_cutout:f32,max_cand:u32)->RayIntersection {
    var hit:RayIntersection;
    if !(end>0.) { return hit; }
    var start=0.;
    var mode=flags;
    // Declare outside the loop: naga zero-initializes loop-local vars with
    // OpConstantNull, which is invalid SPIR-V for opaque ray_query handles.
    var q:ray_query;
    // A relief hollow or deep print can sit below the coarse ray-scene triangles.
    // Advance `t_min` past immediate back-facing ground hits in one query site so
    // `hit.t` stays measured from `p`, closer actors are honoured, and register use stays flat.
    for (var step=0u; step<MAX_UNDERSIDE_STEPS; step++) {
        rayQueryInitialize(&q,scene,RayDesc(mode,what,start,end,p,way));
        var i=0u;
        for (; i<MOST_CANDIDATES && i<max_cand; i++) {
            if !rayQueryProceed(&q) { break; }
            let cand=rayQueryGetCandidateIntersection(&q);
            var ok=false;
            if cand.t>far_cutout {
                ok=far_accept(cand);
            } else {
                ok=accept(cand);
            }
            if ok { rayQueryConfirmIntersection(&q); }
        }
        // A dense stack of transparent leaves may exhaust the traversal budget.
        if i>=min(max_cand,MOST_CANDIDATES) { rayQueryTerminate(&q); }
        hit=rayQueryGetCommittedIntersection(&q);
        if hit.kind!=RAY_QUERY_INTERSECTION_TRIANGLE
            || !(hit.t>=0. && hit.t<MAX_UNDERSIDE_EXIT) || !ground_underside(hit) {
            return hit;
        }
        if mode!=0u {
            // Switch to closest-hit from `start` so no closer actor is ever skipped.
            mode=0u;
        } else {
            start=hit.t+UNDERSIDE_STEP;
            if !(start>0. && start<end) {
                var miss:RayIntersection;
                return miss;
            }
        }
    }
    return hit;
}
fn open(p: vec3f, way: vec3f, what: u32) -> bool {
    return trace_ray(p,way,what,4u).kind == RAY_QUERY_INTERSECTION_NONE;
}
fn open_budget(p: vec3f, way: vec3f, what: u32, far_cutout: f32, max_cand: u32, opaque_far: bool) -> bool {
    let flags = select(4u, 5u, opaque_far);
    return trace_to_budget(p,way,what,flags,view.reach,far_cutout,max_cand).kind == RAY_QUERY_INTERSECTION_NONE;
}

const INV_PI = 0.318309886;
fn sunlight(p: vec3f, n: vec3f, what: u32) -> vec3f {
    let cosine = dot(n,view.sun);
    if cosine > 0. && view.sun.y > 0. && open(p,view.sun,what) {
        return view.direct * (cosine * INV_PI * select(1.,view.sources.clear,FULL));
    }
    return vec3f(0.);
}

// The gradient test compares only repeatable observations. Reservoir
// selection and cache averaging both vary even in an unchanged scene.
var<private> observation:vec3f;

fn incoming_light(p: vec3f, way: vec3f, what: u32, key: u32, sky: vec2f) -> vec3f {
    var hit:RayIntersection;
    if FILTERED || HALF {
        hit = trace_to_budget(p,way,what,0u,view.reach,12.,128u);
    } else {
        hit = trace_ray(p,way,what,0u);
    }
    let miss=hit.kind==RAY_QUERY_INTERSECTION_NONE;
    let lake=across_water(p,way,select(hit.t,view.reach,miss),what);
    if miss {
        // Only upward sky misses also have a direct sky sample.
        observation=select(lake.rgb*lake.w,sky_light(way),way.y>0.);
        return observation*select(1.,0.75,FULL && FILTERED && way.y>0.);
    }
    let point = p + way*hit.t;
    let material = surface(hit,point,way);
    var n = faceForward(material.n,way,material.n);
    var colour = material.colour;
    var sunlight_gain = 1.;
    let through = leaf_ratio(hit);
    if through > 0. {
        // A thin leaf scatters light from either side. Sample one cosine
        // lobe with probability proportional to its energy. Keep the sum
        // of reflection and transmission below one in every channel.
        let reflected = saturate(colour);
        let passed = min(vec3f(1.)-reflected, reflected * (view.sources.leaf_light.rgb * through));
        let y = vec3f(0.2126,0.7152,0.0722);
        let chance = dot(y,passed) / max(dot(y,reflected+passed),1e-8);
        let back = dice(key ^ 0x3395ab49u) < chance;
        colour = select(reflected,passed,back) / max(select(1.-chance,chance,back),1e-8);
        if back {
            n = -n;
            sunlight_gain = view.sources.leaf_light.w;
        }
    }
    let dist_eye = distance(point,view.eye);
    let start = point + n*(view.bias + 2e-4*dist_eye);
    let far_second = (FILTERED || HALF) && dist_eye > 18.;
    var light = vec3f(0.);
    let sun_cos = dot(n,view.sun);
    if sun_cos > 0. && view.sun.y > 0. {
        var sun_ok = false;
        let sun_mask = mask(dice(key ^ 0x75d9543bu));
        if FILTERED || HALF {
            sun_ok = open_budget(start,view.sun,sun_mask,8.,64u,far_second);
        } else {
            sun_ok = open(start,view.sun,sun_mask);
        }
        if sun_ok {
            light = view.direct * (sun_cos * INV_PI * select(1.,view.sources.clear,FULL) * sunlight_gain);
        }
    }
    let up = hemisphere(n,sky);
    if up.y > 0. {
        var sky_ok = false;
        let sky_mask = mask(dice(key ^ 0xcc312e91u));
        if FILTERED || HALF {
            sky_ok = open_budget(start,up,sky_mask,8.,64u,far_second);
        } else {
            sky_ok = open(start,up,sky_mask);
        }
        if sky_ok { light += sky_light(up); }
    }
    observation=mix(colour*light,lake.rgb,lake.w);
    light=cached(point,n,light);
    if FULL { light+=local_sum(start,n,what); }
    return mix(colour*light,lake.rgb,lake.w);
}

fn integrate(pixel:vec2i,p:vec3f,n:vec3f,seed:u32,first:u32,shade:f32,aperture:f32)->vec3f {
    let origin = p + (view.bias + 2e-4*distance(p,view.eye))*geometric(pixel,p,n);
    let index = u32(pixel.y)*textureDimensions(depth).x + u32(pixel.x) + seed;
    let shift = vec2f(dice(index),dice(index ^ 0x8da6b343u));
    var total = vec3f(0.);
    for (var i=0u; i<view.samples && i<MOST_SAMPLES; i++) {
        let key = index + (first+i)*0x9e3779b9u;
        let what = mask(dice(key ^ 0xb5297a4du));
        let uv = fract(shift + f32(first+i)*vec2f(0.754877666,0.569840296));
        let sky = vec2f(dice(key ^ 0x68e31da4u),dice(key ^ 0x1b56c4e9u));
        // One cosine-weighted continuation. Its pdf cancels the Lambertian
        // cosine / pi. The sun and sky use separate visibility queries.
        if !INDIRECT_ONLY { total += sunlight(origin,n,what); }
        if FULL && !HALF {
            total+=solar(origin,n,shade,sky,what)+local_sum(origin,n,what);
        }
        total += aperture*incoming_light(origin,hemisphere(n,uv),what,key,sky);
    }
    return total/f32(min(view.samples,MOST_SAMPLES));
}
