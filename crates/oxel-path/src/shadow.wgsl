// Temporal reuse and variance-guided clamping for scalar direct sun visibility,
// plus the first edge-aware spatial step for dappled tree-crown shadows.
// Solid blockers (tag ~0.5) bypass both passes so hard solid shadows stay 1-pixel sharp.
// History packs (vis, actor*2 + crown, age, reverse_z) in Rgba16Float so validation is
// self-contained at full resolution regardless of indirect bounce resolution.
struct ViewHead {
    clip: mat4x4f,
    inverse: mat4x4f,
    eye: vec3f, reach: f32,
    sun: vec3f, seed: u32,
    direct: vec3f, samples: u32,
    diffuse: vec3f, bias: f32,
}
struct Previous {
    clip: mat4x4f,
    sampling: vec4f,
    frame: u32, valid: u32, jitter: vec2f,
}

@group(0) @binding(0) var shadow_raw: texture_2d<f32>;
@group(0) @binding(1) var shadow_prev: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_depth_2d;
@group(0) @binding(3) var geometry: texture_2d<f32>;
@group(0) @binding(4) var motion: texture_2d<f32>;
@group(0) @binding(5) var<uniform> prev: Previous;
@group(0) @binding(6) var<uniform> view: ViewHead;

@vertex fn triangle(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(vec2f(f32(i & 1u), f32(i >> 1u)) * 4. - 1., 0., 1.);
}

fn position(pixel: vec2i, z: f32, size: vec2u) -> vec3f {
    let uv = (vec2f(pixel) + 0.5) / vec2f(size);
    let h = view.inverse * vec4f(uv * vec2f(2., -2.) + vec2f(-1., 1.), z, 1.);
    return h.xyz / h.w;
}

fn slope(p: vec2i, z: f32, axis: vec2i, end: vec2i) -> f32 {
    let a = z - textureLoad(depth, max(p - axis, vec2i(0)), 0);
    let b = textureLoad(depth, min(p + axis, end), 0) - z;
    return select(a, b, abs(b) < abs(a));
}

fn is_solid(tag: f32) -> bool { return tag > 0.25 && tag < 0.75; }
fn is_crown(tag: f32) -> bool { return tag > 0.75; }
fn pack_meta(actor: u32, crown: bool) -> f32 { return f32((actor & 15u) * 2u + u32(crown)); }
fn unpack_actor(bits: f32) -> u32 { return u32(round(max(bits, 0.))) >> 1u; }
fn unpack_crown(bits: f32) -> bool { return (u32(round(max(bits, 0.))) & 1u) != 0u; }

@fragment fn shadow(@builtin(position) xy: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(xy.xy);
    let size = textureDimensions(depth);
    let end = vec2i(size) - 1;
    let raw = textureLoad(shadow_raw, pixel, 0).rg;
    let z = textureLoad(depth, pixel, 0);
    let g = textureLoad(geometry, pixel, 0);
    let share = shares(g.w);
    if z <= 0. || share.y == 0. {
        return vec4f(0.);
    }
    let actor = u32(share.x);
    // Any pixel with a solid blocker (truck, railing, building) stays 1-pixel sharp.
    if is_solid(raw.y) {
        return vec4f(raw.x, pack_meta(actor, false), 1., z);
    }
    let velocity = textureLoad(motion, pixel, 0).xy * prev.sampling.zw;
    let at = xy.xy + prev.sampling.xy - velocity;
    let reproject_ok = prev.valid != 0u && g.z > 0. && all(at >= vec2f(0.)) && all(at < vec2f(size));
    var prev_crown = false;
    if reproject_ok {
        let ph = textureLoad(shadow_prev, clamp(vec2i(at), vec2i(0), end), 0);
        prev_crown = unpack_crown(ph.g) && unpack_actor(ph.g) == actor;
    }
    // Fast path: open sunlit pixels with no crown in 3x3 and no prior crown history.
    var any_crown = is_crown(raw.y);
    if !any_crown && !prev_crown {
        for (var i = 0u; i < 9u; i++) {
            let tap = vec2i(i32(i % 3u) - 1, i32(i / 3u) - 1);
            let q = clamp(pixel + tap, vec2i(0), end);
            if is_crown(textureLoad(shadow_raw, q, 0).g) {
                any_crown = true;
            }
        }
        if !any_crown {
            return vec4f(raw.x, pack_meta(actor, false), 1., z);
        }
    }
    let n = unpack_oct(g);
    let spread = select(0.005, 0.001, g.w < 0.);
    let gradient = vec2f(slope(pixel, z, vec2i(1, 0), end), slope(pixel, z, vec2i(0, 1), end));
    // 5x5 surface-validated neighborhood gives a low-variance local mean so stationary
    // dappled shadows reach full temporal age while wind-moved branches snap fast.
    var sum_v = 0.;
    var sum_v2 = 0.;
    var count_v = 0.;
    var crown_near = is_crown(raw.y);
    for (var i = 0u; i < 25u; i++) {
        let tap = vec2i(i32(i % 5u) - 2, i32(i / 5u) - 2);
        let q = pixel + tap;
        if all(q >= vec2i(0)) && all(q <= end) {
            let rv = textureLoad(shadow_raw, q, 0).rg;
            if !is_solid(rv.y) {
                let gq = textureLoad(geometry, q, 0);
                let zq = textureLoad(depth, q, 0);
                let dz = abs(zq - z - dot(gradient, vec2f(tap)));
                let nq = unpack_oct(gq);
                if u32(shares(gq.w).x) == actor && dz < spread * z && dot(n, nq) > 0.93 {
                    sum_v += rv.x;
                    sum_v2 += rv.x * rv.x;
                    count_v += 1.;
                    if abs(tap.x) <= 1 && abs(tap.y) <= 1 && is_crown(rv.y) {
                        crown_near = true;
                    }
                }
            }
        }
    }
    if !crown_near && !prev_crown {
        return vec4f(raw.x, pack_meta(actor, false), 1., z);
    }
    let mu = sum_v / max(count_v, 1.);
    let sigma = sqrt(max(sum_v2 / max(count_v, 1.) - mu * mu, 0.));
    let binom_std = sqrt(max(mu * (1. - mu), 0.04) / max(2. * count_v, 2.));
    let band = max(2. * sigma, max(3.5 * binom_std, 0.16));
    var vis_out = raw.x;
    var age = 1.;
    if reproject_ok {
        let p = position(pixel, max(z, 1e-8), size);
        let facing = max(0.2, abs(dot(n, normalize(view.eye - p))));
        let start = vec2i(floor(at - 0.5));
        let f = fract(at - 0.5);
        var hist_vis = 0.;
        var hist_age = 0.;
        var weights = 0.;
        for (var i = 0u; i < 4u; i++) {
            let corner = vec2i(i32(i & 1u), i32(i >> 1u));
            let q = start + corner;
            let w = select(1. - f, f, corner == vec2i(1));
            let weight = w.x * w.y;
            if weight > 0.001 && all(q >= vec2i(0)) && all(q < vec2i(size)) {
                let prev_sh = textureLoad(shadow_prev, q, 0);
                if unpack_actor(prev_sh.g) == actor
                    && abs(prev_sh.a - g.z) * facing < 0.003 * g.z
                {
                    hist_vis += weight * prev_sh.x;
                    hist_age += weight * max(prev_sh.z, 1.);
                    weights += weight;
                }
            }
        }
        if weights > 0.25 {
            let h_vis = hist_vis / weights;
            let clamped = abs(h_vis - mu) > band;
            let base_vis = clamp(h_vis, max(0., mu - band), min(1., mu + band));
            let cleared = !crown_near && mu >= 0.999;
            let max_age = select(32., 2., clamped || cleared);
            age = min(round(hist_age / weights) + 1., max_age);
            vis_out = mix(base_vis, raw.x, 1. / age);
        }
    }
    let crown_out = crown_near || vis_out < 0.99;
    return vec4f(vis_out, pack_meta(actor, crown_out), age, z);
}

// Step-1 edge-aware spatial filter outside the temporal feedback path.
// Outputs (vis, crown_flag, seam_a, 0) in Rgba8Unorm.
@fragment fn smooth_shadow(@builtin(position) xy: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(xy.xy);
    let sh = textureLoad(shadow_prev, pixel, 0);
    let seam_a = textureLoad(shadow_raw, pixel, 0).b;
    let crown = unpack_crown(sh.g);
    if !crown {
        return vec4f(sh.x, 0., seam_a, 0.);
    }
    let z = textureLoad(depth, pixel, 0);
    let g = textureLoad(geometry, pixel, 0);
    if z <= 0. || g.w == 0. {
        return vec4f(sh.x, 0., seam_a, 0.);
    }
    let end = vec2i(textureDimensions(depth)) - 1;
    let n = unpack_oct(g);
    let actor = u32(shares(g.w).x);
    let spread = select(0.005, 0.001, g.w < 0.);
    let gradient = vec2f(slope(pixel, z, vec2i(1, 0), end), slope(pixel, z, vec2i(0, 1), end));
    var s_sum = sh.x;
    var s_w = 1.;
    for (var i = 0u; i < 8u; i++) {
        let slot = i32(i + select(0u, 1u, i >= 4u));
        let tap = vec2i(slot % 3, slot / 3) - vec2i(1);
        let at = pixel + tap;
        if all(at >= vec2i(0)) && all(at <= end) {
            let ns = textureLoad(shadow_prev, at, 0);
            if unpack_crown(ns.g) {
                let gq = textureLoad(geometry, at, 0);
                if u32(shares(gq.w).x) == actor {
                    let dz = abs(textureLoad(depth, at, 0) - z - dot(gradient, vec2f(tap)));
                    let align = saturate(dot(n, unpack_oct(gq)));
                    let w = exp2(-0.5 * dot(vec2f(tap), vec2f(tap)) - dz / (spread * z)) * pow(align, 16.);
                    s_sum += ns.x * w;
                    s_w += w;
                }
            }
        }
    }
    return vec4f(s_sum / s_w, 1., seam_a, 0.);
}
