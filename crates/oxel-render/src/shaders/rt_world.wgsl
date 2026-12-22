// The ray-traced tier's sun term (docs/rendering.md), appended to
// the world shaders in the `Rt` tier only (`rt::world_source`), which renames
// the raster `sun_shadow` to `sun_shadow_raster` and routes the world and
// terrain passes' dry land receivers through `sun_shadow_traced`.
//
// Within the ring around the eye a land receiver traces a fixed pattern of
// rays across the sun's (or moon's) disk against the caster scene (`rt_scene`,
// anchored to a coarsely snapped `f64` origin and shifted from camera-relative
// coordinates by `rt.eye_offset`). Each disk ray stops on the cutoff plane
// perpendicular to the light at `rt.ring.z` up-light from `p`, and shadows
// from casters beyond that plane come from the cascades through
// `sun_shadow_far`, which ignores blockers nearer than the cutoff plane
// (overlapped by the cascade bias so no sliver leaks). Across the band at the
// ring's edge it hands back to the cascades by a continuous weight; beyond,
// cascades only. Water, wet beds and foliage cards stay on the cascades.

// Matches `GpuRt` in rt.rs.
struct RtParams {
    // x: ring radius (m), y: handoff band (m), z: ray reach (m), w: rays.
    ring: vec4<f32>,
    // xyz: eye - tlas_origin (camera-relative to TLAS space); w: unused.
    eye_offset: vec4<f32>,
    // x: AO ring radius (m), y: AO handoff band (m), z: AO radius (m), w: AO rays.
    ao: vec4<f32>,
}

@group(0) @binding(13) var rt_scene: acceleration_structure;
@group(0) @binding(14) var<uniform> rt: RtParams;

const RT_GOLDEN_ANGLE: f32 = 2.39996323;
const MASK_VIEWMODEL: u32 = 2u;
const MASK_FOLIAGE: u32 = 16u;
const RT_MASK_SUN: u32 = 1u;
const RT_MASK_AO: u32 = 2u;

// Plane-safe ray origin in camera-relative coordinates, flat triangle normal,
// and minimum ray distance shared by sun and AO queries.
struct RtOrigin {
    origin_rel: vec3<f32>,
    flat_n: vec3<f32>,
    tmin: f32,
}

// Whether anything matching `mask` blocks the ray in [tmin, tmax].
fn rt_blocked(origin: vec3<f32>, dir: vec3<f32>, tmin: f32, tmax: f32, mask: u32) -> bool {
    var rq: ray_query;
    rayQueryInitialize(
        &rq,
        rt_scene,
        RayDesc(RAY_FLAG_TERMINATE_ON_FIRST_HIT, mask, tmin, tmax, origin, dir),
    );
    while rayQueryProceed(&rq) {}
    return rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE;
}

// Two unit vectors perpendicular to n and to each other (sun-disk frame).
fn rt_basis(n: vec3<f32>) -> mat2x3<f32> {
    let a = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.9);
    let t = normalize(cross(a, n));
    return mat2x3<f32>(t, cross(n, t));
}

// Orthonormal tangent basis for AO rays with a single pole at -Y (`n.y < -0.9999`),
// smooth across the vertical equator (`n.y = 0`) so walls, columns, trunks, and
// upright bodies never show a 180-degree hemisphere seam.
fn rt_ao_basis(n: vec3<f32>) -> mat2x3<f32> {
    if n.y < -0.9999 {
        let t = normalize(cross(vec3<f32>(0.0, 0.0, 1.0), n));
        return mat2x3<f32>(t, cross(n, t));
    }
    let a = -1.0 / (1.0 + n.y);
    let b = n.x * n.z * a;
    let t = vec3<f32>(1.0 + n.x * n.x * a, -n.x, b);
    let bt = vec3<f32>(b, -n.z, 1.0 + n.z * n.z * a);
    return mat2x3<f32>(t, bt);
}

// Flat triangle normal from unsnapped position derivatives, oriented with
// `geo_n` and falling back to `geo_n` on degenerate triangles.
fn rt_flat_normal(dp_dx: vec3<f32>, dp_dy: vec3<f32>, geo_n: vec3<f32>) -> vec3<f32> {
    let c = cross(dp_dx, dp_dy);
    let len2 = dot(c, c);
    if len2 <= 1e-12 {
        return geo_n;
    }
    let n = c * inverseSqrt(len2);
    return select(-n, n, dot(n, geo_n) >= 0.0);
}

// The share of the sun's (or moon's) disk visible from `p` (camera-relative)
// up to the cutoff plane `rt.ring.z` metres up-light from `p`, over a fixed
// Vogel pattern the same for every texel.
fn rt_sun(p: vec3<f32>, origin_rel: vec3<f32>, tmin: f32) -> f32 {
    let rays = max(u32(rt.ring.w), 1u);
    let reach = rt.ring.z;
    let ld = frame.sun_dir.xyz;
    let origin = origin_rel + rt.eye_offset.xyz;
    let along_shift = dot(origin_rel - p, ld);
    let b = rt_basis(ld);
    var lit = 0.0;
    for (var k = 0u; k < rays; k++) {
        let f = (f32(k) + 0.5) / f32(rays);
        let a = f32(k) * RT_GOLDEN_ANGLE;
        let d = sqrt(f) * frame.sun_params.x * vec2<f32>(cos(a), sin(a));
        let dir = normalize(ld + b[0] * d.x + b[1] * d.y);
        let tmax = max((reach - along_shift) / max(dot(dir, ld), 1e-4), tmin);
        if !rt_blocked(origin, dir, tmin, tmax, RT_MASK_SUN) {
            lit += 1.0;
        }
    }
    return lit / f32(rays);
}

// The far-caster cascade filter follows
// `sun_filter` for dry land, except blockers nearer along the light than the
// receiver's cutoff plane (`q.z - reach`, overlapped by `bias` so no sliver
// leaks) are ignored so near casters are never counted twice.
fn sun_far_filter(c: u32, q: vec3<f32>, r: f32, n: vec3<f32>, reach: f32) -> f32 {
    let texel = 2.0 * r / SUN_SIZE;
    let nl = vec3<f32>(
        dot(n, frame.sun_right.xyz), dot(n, frame.sun_up.xyz), dot(n, frame.sun_along.xyz)
    );
    let facing = max(-nl.z, 0.15);
    let bias = texel * 1.5 / facing + 0.02;
    var slope = vec2<f32>(0.0);
    if -nl.z > 0.05 {
        slope = clamp(-nl.xy / nl.z, vec2<f32>(-8.0), vec2<f32>(8.0));
    }
    let tan_r = frame.sun_params.x;
    let search = clamp(tan_r * 30.0, texel * 1.5, texel * 12.0);
    let far_limit = q.z - reach + bias;
    var blockers = 0.0;
    var blocker_sum = 0.0;
    for (var i = 0u; i < BLOCKER_TAPS; i++) {
        let o = vogel(2u * i, SHADOW_TAPS) * search;
        let s = sun_stored(c, q.xy + o, r, vec2<f32>(0.0), false);
        if s.depth + bias < q.z + dot(slope, o) && s.depth <= far_limit {
            blockers += 1.0;
            blocker_sum += s.depth;
        }
    }
    if blockers == 0.0 {
        return 1.0;
    }
    let blocker = blocker_sum / blockers;
    let radius = clamp(tan_r * (q.z - blocker), texel, search);
    var lit = 0.0;
    var first = 0u;
    var step = 1u;
    if radius == search {
        lit = f32(BLOCKER_TAPS) - blockers;
        first = 1u;
        step = 2u;
    }
    for (var i = first; i < SHADOW_TAPS; i += step) {
        let o = vogel(i, SHADOW_TAPS) * radius;
        let s = sun_stored(c, q.xy + o, r, vec2<f32>(0.0), false);
        if !(s.depth + bias < q.z + dot(slope, o) && s.depth <= far_limit) {
            lit += 1.0;
        }
    }
    return lit / f32(SHADOW_TAPS);
}

fn sun_shadow_far(p: vec3<f32>, n: vec3<f32>, reach: f32) -> f32 {
    for (var i = 0u; i < CASCADES; i++) {
        let receiver = sun_cascade_sample(p, i, SUN_LAND);
        if receiver.w < 1.0 {
            return sun_far_filter(i, receiver.xyz, frame.cascades[i].w, n, reach);
        }
    }
    return 1.0;
}

// Plane-safe ray origin for world and skinned body receivers: lifts any
// behind-plane texel-snapped point back onto the exterior triangle plane
// (constant across each texel since dot(raw_p, flat_n) is invariant on a
// triangle) and clears it by at least `lift >= 0.004`.
fn rt_world_origin(
    p: vec3<f32>,
    raw_p: vec3<f32>,
    geo_n: vec3<f32>,
    dp_dx: vec3<f32>,
    dp_dy: vec3<f32>,
    footprint: f32,
    pom_depth: f32,
) -> RtOrigin {
    let flat_n = rt_flat_normal(dp_dx, dp_dy, geo_n);
    let behind = max(-dot(p - raw_p, flat_n), 0.0);
    let p_safe = p + flat_n * behind;
    let lift = clamp(0.004 + 0.15 * footprint + 0.5 * pom_depth, 0.004, 0.08);
    let tmin = clamp(0.002 + 0.15 * footprint + 0.5 * pom_depth, 0.002, 0.06);
    return RtOrigin(p_safe + flat_n * lift, flat_n, tmin);
}

// Plane-safe ray origin for terrain receivers: `p` already lies in the flat
// triangle plane.
fn rt_terrain_origin(
    p: vec3<f32>,
    geo_n: vec3<f32>,
    plane: vec3<f32>,
    footprint: f32,
) -> RtOrigin {
    let flat_n = select(geo_n, plane, dot(plane, plane) > 0.25);
    let offset = clamp(0.006 + 0.2 * footprint, 0.006, 0.06);
    let tmin = clamp(0.003 + 0.15 * footprint, 0.003, 0.05);
    return RtOrigin(p + flat_n * offset, flat_n, tmin);
}

// A land receiver's sun term in the ray-traced tier.
fn sun_shadow_traced(
    p: vec3<f32>,
    n: vec3<f32>,
    origin_rel: vec3<f32>,
    tmin: f32,
    foliage: bool,
) -> f32 {
    if foliage || rt.ring.x <= 0.0 {
        return sun_shadow_raster(p, n);
    }
    let band = max(min(rt.ring.y, rt.ring.x), 1e-4);
    let w = 1.0 - smoothstep(rt.ring.x - band, rt.ring.x, length(p.xz));
    if w <= 0.0 {
        return sun_shadow_raster(p, n);
    }
    let near_vis = rt_sun(p, origin_rel, tmin);
    var traced = near_vis;
    if traced > 0.0 {
        traced *= sun_shadow_far(p, n, rt.ring.z);
    }
    if w >= 1.0 {
        return traced;
    }
    return mix(sun_shadow_raster(p, n), traced, w);
}

// World and skinned body land receivers: lift texel-snapped/POM origins clear
// of the flat triangle plane without leaking across concave corners.
fn sun_shadow_world_rt(
    p: vec3<f32>,
    raw_p: vec3<f32>,
    geo_n: vec3<f32>,
    dp_dx: vec3<f32>,
    dp_dy: vec3<f32>,
    footprint: f32,
    pom_depth: f32,
    foliage: bool,
) -> f32 {
    let o = rt_world_origin(p, raw_p, geo_n, dp_dx, dp_dy, footprint, pom_depth);
    return sun_shadow_traced(p, geo_n, o.origin_rel, o.tmin, foliage);
}

// Terrain dry land receivers: `p` already lies in the flat triangle plane.
fn sun_shadow_terrain_rt(
    p: vec3<f32>,
    geo_n: vec3<f32>,
    plane: vec3<f32>,
    footprint: f32,
) -> f32 {
    let o = rt_terrain_origin(p, geo_n, plane, footprint);
    return sun_shadow_traced(p, geo_n, o.origin_rel, o.tmin, false);
}

// Fallback signature for any caller that didn't pass flat-normal parameters.
fn sun_shadow(p: vec3<f32>, n: vec3<f32>) -> f32 {
    return sun_shadow_traced(p, n, p + n * 0.02, 0.005, false);
}

// Fixed world-frame 16-ray cosine-weighted hemisphere ambient occlusion over
// `rt.ao.z` (1 m). Returns `(open, w)` where `open` is the unoccluded ray
// share `[0, 1]` and `w` is the continuous handoff weight (`0` = SSAO, `1` = RTAO).
fn rt_ao_traced(
    p: vec3<f32>,
    origin_rel: vec3<f32>,
    ao_n: vec3<f32>,
    flat_n: vec3<f32>,
    tmin: f32,
) -> vec2<f32> {
    if rt.ao.x <= 0.0 {
        return vec2<f32>(1.0, 0.0);
    }
    let r_ao = max(length(p.xz), length(origin_rel.xz));
    let band = max(min(rt.ao.y, rt.ao.x), 1e-4);
    let w = 1.0 - smoothstep(rt.ao.x - band, rt.ao.x, r_ao);
    if w <= 0.0 {
        return vec2<f32>(1.0, 0.0);
    }
    let rays = max(u32(rt.ao.w), 1u);
    let radius = rt.ao.z;
    let origin = origin_rel + rt.eye_offset.xyz;
    let b = rt_ao_basis(ao_n);
    var open = 0.0;
    for (var k = 0u; k < rays; k++) {
        let f = (f32(k) + 0.5) / f32(rays);
        let r = sqrt(f);
        let a = f32(k) * RT_GOLDEN_ANGLE;
        let up = sqrt(max(1.0 - f, 0.0));
        var dir = normalize(b[0] * (cos(a) * r) + b[1] * (sin(a) * r) + ao_n * up);
        let df = dot(dir, flat_n);
        if df < 0.05 {
            dir = normalize(dir + flat_n * (0.05 - df));
        }
        if !rt_blocked(origin, dir, tmin, radius, RT_MASK_AO) {
            open += 1.0;
        }
    }
    return vec2<f32>(open / f32(rays), w);
}

fn rt_ao_world(
    p: vec3<f32>,
    raw_p: vec3<f32>,
    geo_n: vec3<f32>,
    ao_n: vec3<f32>,
    dp_dx: vec3<f32>,
    dp_dy: vec3<f32>,
    footprint: f32,
    pom_depth: f32,
) -> vec2<f32> {
    let o = rt_world_origin(p, raw_p, geo_n, dp_dx, dp_dy, footprint, pom_depth);
    return rt_ao_traced(p, o.origin_rel, ao_n, o.flat_n, o.tmin);
}

fn rt_ao_terrain(
    p: vec3<f32>,
    geo_n: vec3<f32>,
    plane: vec3<f32>,
    footprint: f32,
) -> vec2<f32> {
    let o = rt_terrain_origin(p, geo_n, plane, footprint);
    return rt_ao_traced(p, o.origin_rel, geo_n, o.flat_n, o.tmin);
}

// Depth-only prepass coverage for models, foliage and skinned bodies in the RT
// tier (docs/rendering.md). Opaque non-fading surfaces return without
// texture fetches; cutout, dithered and fading surfaces match `shade_world`'s
// texel-snapped and parallax-marched discard test exactly.
@fragment
fn fs_rt_depth(in: VertexOut) {
    if in.layer == NO_TEXTURE {
        return;
    }
    let has_coverage = (in.surface & (SURFACE_CUTOUT | SURFACE_DITHER)) != 0u
        || in.fade != 0u
        || (in.flags & (1u << 27u)) != 0u;
    if !has_coverage {
        return;
    }
    let pbr = (in.surface & SURFACE_PBR) != 0u;
    var lod = 0u;
    if frame.settings.y != 0u {
        let rho = view_footprint(in.rel_pos, normalize(in.normal), in.tangent, in.bitangent, frame.sun_params.y);
        lod = min(
            u32(max(floor(log2(max(rho, 1e-6)) + MIP_BIAS + 0.5), 0.0)),
            select(MAX_LOD, MATERIAL_MAX_LOD, pbr),
        );
    }
    var uv_seen = in.uv;
    if pbr && frame.settings.z != 0u {
        let dist = length(in.rel_pos);
        let px = depths[in.layer] * frame.sun_params.y / max(dist, 1e-3);
        let depth = depths[in.layer] * clamp((px - POM_FADE_START) / POM_FADE_RANGE, 0.0, 1.0);
        let d = in.rel_pos / max(dist, 1e-6);
        let geo_n = normalize(in.normal);
        let cos_v = -dot(d, geo_n);
        if depth > 0.0 && cos_v > 0.0 {
            let offs = pom_texels(d - geo_n * dot(d, geo_n), in.tangent, in.bitangent)
                * depth / max(cos_v, POM_MIN_COS);
            uv_seen = pom_march(in.uv, offs, in.layer, lod).xy;
        }
    }
    let cell = floor(uv_seen / f32(1u << lod));
    let center = (cell + 0.5) * f32(1u << lod);
    if (in.surface & SURFACE_CUTOUT) != 0u {
        var alpha = 1.0;
        if pbr {
            alpha = textureSampleLevel(base_maps, point_repeat, center / MATERIAL_SIZE, in.layer, f32(lod)).a;
        } else {
            alpha = textureSampleLevel(textures, point_repeat, center / LAYER_SIZE, in.layer, f32(lod)).a;
        }
        if alpha < 0.5 {
            discard;
        }
    }
    let threshold = bayer(vec2<i32>(cell));
    if (in.surface & SURFACE_DITHER) != 0u
        && threshold >= f32((in.surface >> DITHER_SHIFT) & 15u) / 16.0
    {
        discard;
    }
    let coverage = f32(16u - min(in.fade, 16u)) / 16.0;
    if select(threshold >= coverage, threshold < 1.0 - coverage, (in.flags & FLAG_INCOMING) != 0u) {
        discard;
    }
    if !angular_coverage(in.flags, vec2<i32>(cell)) {
        discard;
    }
}
