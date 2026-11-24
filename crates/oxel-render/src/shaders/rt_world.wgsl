// The ray-traced tier's sun term (docs/raytracing.md, step 2), appended to
// the world shaders in the `Rt` tier only (`rt::world_source`), which renames
// the raster `sun_shadow` to `sun_shadow_raster` and routes the world pass's
// land receivers through `sun_shadow_traced`.
//
// Within the ring around the eye a land receiver traces a fixed pattern of
// rays across the sun's disk against the caster scene (`rt_scene`, rebuilt
// every frame in camera-relative coordinates). Until bodies and the
// far-caster filter join the traced volume, the traced term is kept no
// lighter than the cascades', which still carry those casters. Across the
// band at the ring's edge it hands back to the cascades by a continuous
// weight; beyond, cascades only. Water, wet beds and foliage cards stay on
// the cascades.

// Matches `GpuRt` in rt.rs.
struct RtParams {
    // x: ring radius (m), y: handoff band (m), z: ray reach (m), w: rays.
    ring: vec4<f32>,
}

@group(0) @binding(13) var rt_scene: acceleration_structure;
@group(0) @binding(14) var<uniform> rt: RtParams;

const RT_GOLDEN_ANGLE: f32 = 2.39996323;
// How far a ray starts off the surface (m): clear of the texel-snapped
// shading point's distance from its triangle.
const RT_OFFSET: f32 = 0.03;

// Whether anything blocks the ray before tmax.
fn rt_blocked(origin: vec3<f32>, dir: vec3<f32>, tmax: f32) -> bool {
    var rq: ray_query;
    rayQueryInitialize(
        &rq,
        rt_scene,
        RayDesc(RAY_FLAG_TERMINATE_ON_FIRST_HIT, 0xFFu, 0.0, tmax, origin, dir),
    );
    while rayQueryProceed(&rq) {}
    return rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE;
}

// Two unit vectors perpendicular to n and to each other.
fn rt_basis(n: vec3<f32>) -> mat2x3<f32> {
    let a = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.9);
    let t = normalize(cross(a, n));
    return mat2x3<f32>(t, cross(n, t));
}

// The share of the sun's disk visible from p (camera-relative), over a
// fixed Vogel pattern the same for every texel.
fn rt_sun(p: vec3<f32>, n: vec3<f32>) -> f32 {
    let rays = max(u32(rt.ring.w), 1u);
    let ld = frame.sun_dir.xyz;
    let origin = p + n * RT_OFFSET;
    let b = rt_basis(ld);
    var lit = 0.0;
    for (var k = 0u; k < rays; k++) {
        let f = (f32(k) + 0.5) / f32(rays);
        let a = f32(k) * RT_GOLDEN_ANGLE;
        let d = sqrt(f) * frame.sun_params.x * vec2<f32>(cos(a), sin(a));
        let dir = normalize(ld + b[0] * d.x + b[1] * d.y);
        if !rt_blocked(origin, dir, rt.ring.z) {
            lit += 1.0;
        }
    }
    return lit / f32(rays);
}

// A land receiver's sun term in the ray-traced tier.
fn sun_shadow_traced(p: vec3<f32>, n: vec3<f32>, foliage: bool) -> f32 {
    let raster = sun_shadow_raster(p, n);
    if foliage || raster <= 0.0 {
        return raster;
    }
    let w = 1.0 - smoothstep(rt.ring.x - rt.ring.y, rt.ring.x, length(p.xz));
    if w <= 0.0 {
        return raster;
    }
    return mix(raster, min(rt_sun(p, n), raster), w);
}

// Terrain's land term goes through the traced path too.
fn sun_shadow(p: vec3<f32>, n: vec3<f32>) -> f32 {
    return sun_shadow_traced(p, n, false);
}
