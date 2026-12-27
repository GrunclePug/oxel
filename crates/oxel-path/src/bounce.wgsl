enable wgpu_ray_query;

// Whatever is asked for, one draw may not hold the card for ever.
const MOST_SAMPLES = 4096u;
struct View {
    clip: mat4x4f, inverse: mat4x4f,
    eye: vec3f, reach: f32,
    sun: vec3f, seed: u32,
    direct: vec3f, samples: u32,
    diffuse: vec3f, bias: f32,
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

fn visible_surface(p: vec3f, incoming: vec3f, fallback: Surface) -> Surface {
    let clip = view.clip * vec4f(p,1.);
    if clip.w <= 0. { return fallback; }
    let uv = clip.xy / clip.w * vec2f(0.5,-0.5) + 0.5;
    if any(uv < vec2f(0.)) || any(uv >= vec2f(1.)) { return fallback; }
    let size = textureDimensions(depth);
    let pixel = vec2i(uv * vec2f(size));
    let z = textureLoad(depth,pixel,0);
    if z <= 0. { return fallback; }
    let n = textureLoad(normals,pixel,0).xyz;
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

// All triangles in this scene are opaque. Visibility can stop at any hit.
fn open(p: vec3f, way: vec3f, what: u32) -> bool {
    var q: ray_query;
    rayQueryInitialize(&q,scene,RayDesc(5u,what,0.,view.reach,p,way));
    rayQueryProceed(&q);
    return rayQueryGetCommittedIntersection(&q).kind == RAY_QUERY_INTERSECTION_NONE;
}

const INV_PI = 0.318309886;
fn sunlight(p: vec3f, n: vec3f, what: u32) -> vec3f {
    let cosine = dot(n,view.sun);
    if cosine > 0. && view.sun.y > 0. && open(p,view.sun,what) {
        return view.direct * (cosine * INV_PI);
    }
    return vec3f(0.);
}

fn incoming_light(p: vec3f, way: vec3f, what: u32, key: u32, sky: vec2f) -> vec3f {
    var q: ray_query;
    rayQueryInitialize(&q,scene,RayDesc(1u,what,0.,view.reach,p,way));
    rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);
    // A miss below the horizon is never a light source.
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        return select(vec3f(0.),view.diffuse*INV_PI,way.y>0.);
    }
    let point = p + way*hit.t;
    let material = surface(hit,point,way);
    let n = faceForward(material.n,way,material.n);
    let start = point + n*(view.bias + 2e-4*distance(point,view.eye));
    var light = sunlight(start,n,mask(dice(key ^ 0x75d9543bu)));
    let up = hemisphere(n,sky);
    if up.y > 0. && open(start,up,mask(dice(key ^ 0xcc312e91u))) { light += view.diffuse*INV_PI; }
    return material.colour * light;
}

@fragment fn bounce(@builtin(position) xy: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(xy.xy);
    let z = textureLoad(depth,pixel,0);
    let guide = textureLoad(normals,pixel,0);
    let normal = guide.xyz;
    let share = select(1.,guide.w,INDIRECT_ONLY);
    if share <= 0. { discard; }
    if z <= 0. || dot(normal,normal) < 0.5 { discard; }
    let p = position(pixel,z);
    if distance(p,view.eye) > view.reach { discard; }
    let n = normalize(normal);
    let origin = p + (view.bias + 2e-4*distance(p,view.eye))*n;
    let index = u32(pixel.y)*textureDimensions(depth).x + u32(pixel.x) + view.seed;
    let shift = vec2f(dice(index),dice(index ^ 0x8da6b343u));
    var total = vec3f(0.);
    for (var i=0u; i<view.samples && i<MOST_SAMPLES; i++) {
        let key = index + i*0x9e3779b9u;
        let what = mask(dice(key ^ 0xb5297a4du));
        let uv = fract(shift + f32(i)*vec2f(0.754877666,0.569840296));
        let sky = vec2f(dice(key ^ 0x68e31da4u),dice(key ^ 0x1b56c4e9u));
        // One cosine-weighted continuation. Its pdf cancels the Lambertian
        // cosine / pi. The sun and sky use separate visibility queries.
        if !INDIRECT_ONLY { total += sunlight(origin,n,what); }
        total += incoming_light(origin,hemisphere(n,uv),what,key,sky);
    }
    return vec4f(textureLoad(albedo,pixel,0).rgb * (total*(share/f32(min(view.samples,MOST_SAMPLES)))),1.);
}
