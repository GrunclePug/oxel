// The ray-traced tier's spike (docs/raytracing.md): per pixel, a camera ray
// into the scene, then from its hit a fixed sun-disk pattern of shadow rays
// and a fixed hemisphere of short ambient occlusion rays about the hit
// triangle's normal, written as a debug image. Fixed patterns: every pixel
// traces the same directions, so there is no noise to judge, only banding.
// With `opts.y` set the scene is split: static geometry in `scene` and
// moving bodies in `bodies`, and every ray queries both.

enable wgpu_ray_query;

struct Params {
    // xyz: camera position; w: tan of half the vertical field of view.
    cam: vec4<f32>,
    // xyz: forward; w: width over height.
    fwd: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    // xyz: towards the sun; w: tan of the sun disk's angular radius.
    sun: vec4<f32>,
    // width, height, sun rays, ambient occlusion rays.
    dims: vec4<u32>,
    // x: 1 to count rays; y: 1 when bodies are a second top level.
    opts: vec4<u32>,
}

@group(0) @binding(0) var scene: acceleration_structure;
@group(0) @binding(1) var<uniform> p: Params;
@group(0) @binding(2) var out_img: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(3) var<storage, read_write> rays: array<atomic<u32>, 1>;
@group(0) @binding(4) var bodies: acceleration_structure;
// Every mesh's positions (x, y, z flat) and triangle indices, and per mesh
// (an instance's custom data) where its positions and indices start.
@group(0) @binding(5) var<storage, read> positions: array<f32>;
@group(0) @binding(6) var<storage, read> indices: array<u32>;
@group(0) @binding(7) var<storage, read> meshes: array<vec2<u32>>;

const GOLDEN_ANGLE: f32 = 2.39996323;

struct Hit {
    t: f32,
    n: vec3<f32>,
}

fn vertex(base: u32, i: u32) -> vec3<f32> {
    let k = (base + i) * 3u;
    return vec3<f32>(positions[k], positions[k + 1u], positions[k + 2u]);
}

// The hit triangle's world normal, facing the ray's origin.
fn normal(hit: RayIntersection, dir: vec3<f32>) -> vec3<f32> {
    let m = meshes[hit.instance_custom_data];
    let first = m.y + hit.primitive_index * 3u;
    let a = vertex(m.x, indices[first]);
    let b = vertex(m.x, indices[first + 1u]);
    let c = vertex(m.x, indices[first + 2u]);
    var n = normalize(hit.object_to_world * vec4<f32>(cross(b - a, c - a), 0.0));
    if dot(n, dir) > 0.0 {
        n = -n;
    }
    return n;
}

fn nearest_scene(origin: vec3<f32>, dir: vec3<f32>, tmax: f32) -> Hit {
    var rq: ray_query;
    rayQueryInitialize(&rq, scene, RayDesc(RAY_FLAG_NONE, 0xFFu, 0.0, tmax, origin, dir));
    while rayQueryProceed(&rq) {}
    let hit = rayQueryGetCommittedIntersection(&rq);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        return Hit(-1.0, vec3<f32>(0.0));
    }
    return Hit(hit.t, normal(hit, dir));
}

fn nearest_bodies(origin: vec3<f32>, dir: vec3<f32>, tmax: f32) -> Hit {
    var rq: ray_query;
    rayQueryInitialize(&rq, bodies, RayDesc(RAY_FLAG_NONE, 0xFFu, 0.0, tmax, origin, dir));
    while rayQueryProceed(&rq) {}
    let hit = rayQueryGetCommittedIntersection(&rq);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        return Hit(-1.0, vec3<f32>(0.0));
    }
    return Hit(hit.t, normal(hit, dir));
}

fn nearest(origin: vec3<f32>, dir: vec3<f32>, tmax: f32) -> Hit {
    var hit = nearest_scene(origin, dir, tmax);
    if p.opts.y == 1u {
        let far = select(tmax, hit.t, hit.t >= 0.0);
        let body = nearest_bodies(origin, dir, far);
        if body.t >= 0.0 {
            hit = body;
        }
    }
    return hit;
}

fn blocked_scene(origin: vec3<f32>, dir: vec3<f32>, tmax: f32) -> bool {
    var rq: ray_query;
    rayQueryInitialize(&rq, scene, RayDesc(RAY_FLAG_TERMINATE_ON_FIRST_HIT, 0xFFu, 0.0, tmax, origin, dir));
    while rayQueryProceed(&rq) {}
    return rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE;
}

fn blocked_bodies(origin: vec3<f32>, dir: vec3<f32>, tmax: f32) -> bool {
    var rq: ray_query;
    rayQueryInitialize(&rq, bodies, RayDesc(RAY_FLAG_TERMINATE_ON_FIRST_HIT, 0xFFu, 0.0, tmax, origin, dir));
    while rayQueryProceed(&rq) {}
    return rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE;
}

fn blocked(origin: vec3<f32>, dir: vec3<f32>, tmax: f32) -> bool {
    if blocked_scene(origin, dir, tmax) {
        return true;
    }
    return p.opts.y == 1u && blocked_bodies(origin, dir, tmax);
}

// Two unit vectors perpendicular to n and to each other.
fn basis(n: vec3<f32>) -> mat2x3<f32> {
    let a = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.9);
    let t = normalize(cross(a, n));
    return mat2x3<f32>(t, cross(n, t));
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= p.dims.x || id.y >= p.dims.y {
        return;
    }
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(p.dims.xy) * 2.0 - 1.0;
    let dir = normalize(
        p.fwd.xyz + p.right.xyz * (uv.x * p.cam.w * p.fwd.w) - p.up.xyz * (uv.y * p.cam.w),
    );
    var count = 1u;
    var color = vec4<f32>(0.45, 0.6, 0.85, 1.0);
    let hit = nearest(p.cam.xyz, dir, 4000.0);
    if hit.t >= 0.0 {
        let origin = p.cam.xyz + dir * hit.t + hit.n * 0.01;
        let sb = basis(p.sun.xyz);
        var lit = 0.0;
        let facing = dot(hit.n, p.sun.xyz) > 0.0;
        if facing {
            for (var k = 0u; k < p.dims.z; k++) {
                let f = (f32(k) + 0.5) / f32(p.dims.z);
                let a = f32(k) * GOLDEN_ANGLE;
                let d = sqrt(f) * p.sun.w * vec2<f32>(cos(a), sin(a));
                let sd = normalize(p.sun.xyz + sb[0] * d.x + sb[1] * d.y);
                if !blocked(origin, sd, 400.0) {
                    lit += 1.0;
                }
                count += 1u;
            }
            lit /= f32(max(p.dims.z, 1u));
        }
        let ab = basis(hit.n);
        var open = 0.0;
        for (var k = 0u; k < p.dims.w; k++) {
            let f = (f32(k) + 0.5) / f32(p.dims.w);
            let a = f32(k) * GOLDEN_ANGLE;
            let r = sqrt(f);
            let ad = normalize(hit.n * sqrt(1.0 - f) + (ab[0] * cos(a) + ab[1] * sin(a)) * r);
            if !blocked(origin, ad, 1.0) {
                open += 1.0;
            }
            count += 1u;
        }
        open /= f32(max(p.dims.w, 1u));
        let sun = max(dot(hit.n, p.sun.xyz), 0.0) * lit;
        let fade = 0.4 + 0.6 * exp(-hit.t / 300.0);
        color = vec4<f32>(vec3<f32>((0.18 + 0.82 * sun) * (0.35 + 0.65 * open) * fade), 1.0);
    }
    textureStore(out_img, id.xy, color);
    if p.opts.x == 1u {
        atomicAdd(&rays[0], count);
    }
}
