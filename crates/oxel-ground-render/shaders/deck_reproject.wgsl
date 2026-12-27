// Temporal reprojection and depth prepass for half-resolution volumetric clouds.
// Runs independently of `Style`, using only `Frame` camera/deck uniforms and the
// half/quarter-resolution cloud buffers (Nubis 2015, Hillaire 2016).

struct CloudReproj {
    drift_and_over: vec4f, // world wind drift since previous frame (x, 0, z), over_land flag in w
    state: vec4f,          // beat, valid, change_boost (0..1), camera turn angle (rad)
    half_size: vec4f,      // half-res dimensions (w, h, 1/w, 1/h)
    quarter_size: vec4f,   // quarter-res dimensions (w, h, 1/w, 1/h)
}

@group(1) @binding(0) var depth_msaa: texture_depth_multisampled_2d;
@group(1) @binding(0) var depth_single: texture_depth_2d;

@group(1) @binding(0) var<uniform> reproj: CloudReproj;
@group(1) @binding(1) var cloud_depth: texture_2d<f32>;
@group(1) @binding(2) var march_color: texture_2d<f32>;
@group(1) @binding(3) var march_meta: texture_2d<f32>;
@group(1) @binding(4) var prev_color: texture_2d<f32>;
@group(1) @binding(5) var prev_meta: texture_2d<f32>;

const REPROJ_EARTH: f32 = 6.371e6;
const REPROJ_RAIN_FAR: f32 = 5e4;
const REPROJ_SUB = array<vec2i, 4>(vec2i(0, 0), vec2i(1, 1), vec2i(1, 0), vec2i(0, 1));

@vertex fn reproj_vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(uv * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.);
}

/// Farthest (min reversed-Z) and nearest (max reversed-Z) opaque depth across the 2x2
/// full-resolution block (all 4 MSAA samples per pixel). Any uncovered sky sample makes min_z = 0.
@fragment fn depth_msaa_fs(@builtin(position) clip: vec4f) -> @location(0) vec2f {
    let h = vec2i(clip.xy);
    let full_max = vec2i(textureDimensions(depth_msaa)) - 1;
    var min_z = 1.;
    var max_z = 0.;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            let p = min(2 * h + vec2i(i, j), full_max);
            for (var s = 0; s < 4; s++) {
                let z = textureLoad(depth_msaa, p, s);
                min_z = min(min_z, z);
                max_z = max(max_z, z);
            }
        }
    }
    return vec2f(min_z, max_z);
}

/// Same min/max depth reduction for the 1-sample G-buffer depth target.
@fragment fn depth_single_fs(@builtin(position) clip: vec4f) -> @location(0) vec2f {
    let h = vec2i(clip.xy);
    let full_max = vec2i(textureDimensions(depth_single)) - 1;
    var min_z = 1.;
    var max_z = 0.;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            let p = min(2 * h + vec2i(i, j), full_max);
            let z = textureLoad(depth_single, p, 0);
            min_z = min(min_z, z);
            max_z = max(max_z, z);
        }
    }
    return vec2f(min_z, max_z);
}

fn reproj_far() -> f32 { return frame.deck[9].y; }

fn reproj_ends(t: f32) -> f32 {
    let far = 1. - smoothstep(0.6, 1., t / reproj_far());
    let high = 1. - frame.deck[12].z * smoothstep(3e4, 8e4, frame.deck[0].w);
    return far * high;
}

fn reproj_pass(here: f32, ray: vec3f, high: f32) -> vec2f {
    let a = max((1. - ray.y * ray.y) / (2. * REPROJ_EARTH), 1e-12);
    let c = here - high;
    let inside = ray.y * ray.y - 4. * a * c;
    if inside < 0. { return vec2f(1e9); }
    let q = -0.5 * (ray.y + select(-1., 1., ray.y >= 0.) * max(sqrt(inside), 1e-9));
    let ends = vec2f(q / a, c / q);
    return vec2f(min(ends.x, ends.y), max(ends.x, ends.y));
}

fn reproj_span(here: f32, ray: vec3f) -> vec2f {
    let low = frame.deck[3].x;
    let high = frame.deck[3].y;
    let floor_at = reproj_pass(here, ray, low);
    let top_at = reproj_pass(here, ray, high);
    if here < low { return vec2f(floor_at.y, top_at.y); }
    let dips = select(1e9, floor_at.x, floor_at.x > 0.);
    if here <= high { return vec2f(0., min(top_at.y, dips)); }
    if top_at.x <= 0. || top_at.x >= 1e9 { return vec2f(1e9); }
    return vec2f(top_at.x, min(top_at.y, dips));
}

fn reproj_can_hit(ray: vec3f, z: f32, end_dist: f32, over_land: bool) -> bool {
    if z > 0. && !over_land { return false; }
    let ice=ice_span(ray,end_dist);
    if ice.x<ice.y || ice.z<ice.w { return true; }
    if frame.deck[2].w <= 0. { return false; }
    let here = frame.deck[0].w;
    if frame.deck[4].w > 0. {
        let top = reproj_pass(here, ray, frame.deck[3].y);
        let begins = select(0., top.x, here >= frame.deck[3].y);
        let to = min(min(end_dist, REPROJ_RAIN_FAR), top.y);
        if (here < frame.deck[3].y || top.x > 0.) && begins < to { return true; }
    }
    let span = reproj_span(here, ray);
    let end = min(span.y, min(end_dist, reproj_far()));
    return span.x < end && reproj_ends(span.x) > 0.;
}

fn reproj_end_dist(uv: vec2f, z: f32) -> f32 {
    if z <= 0. { return cloud_limit(); }
    return min(length(unproject(uv, z) - frame.eye.xyz), cloud_limit());
}

fn reproj_encode_km(z: f32, dist: f32) -> f32 {
    if z <= 0. { return -1.; }
    return clamp(dist * 0.001, 1e-4, 60000.);
}

/// Depth compatibility in kilometres: sky (-1) only matches sky; solids must agree within
/// 25 m or 10% of distance so foreground objects and distant hills never bleed across edges.
fn reproj_depth_ok(km_a: f32, km_b: f32) -> bool {
    if km_a < 0. || km_b < 0. {
        return km_a < 0. && km_b < 0.;
    }
    let tol = max(0.025, 0.10 * max(km_a, km_b));
    return abs(km_a - km_b) <= tol;
}

fn reproj_near_wakes(ray: vec3f) -> bool {
    let count = u32(frame.deck[12].y);
    if count == 0u { return false; }
    let here = vec3f(0., frame.deck[0].w, 0.);
    var hit = false;
    for (var i = 0u; i < 16u && i * 8u < count; i++) {
        let ball = frame.trail_groups[i];
        let to = ball.xyz - here;
        let along = dot(to, ray);
        let half = ball.w * ball.w - dot(to, to) + along * along;
        if half > 0. && along + sqrt(half) > 0. { hit = true; }
    }
    return hit;
}

fn project_prev_uv(ray: vec3f, far_km: f32, drift: vec3f) -> vec3f {
    var clip: vec4f;
    if far_km > 0. && far_km < 500. {
        let p = frame.eye.xyz + ray * (far_km * 1000.) - drift;
        clip = frame.prev_view_proj * vec4f(p, 1.);
    } else {
        clip = frame.prev_view_proj * vec4f(ray, 0.);
    }
    if clip.w <= 1e-4 { return vec3f(-1., -1., 0.); }
    let puv = clip.xy / clip.w * vec2f(0.5, -0.5) + 0.5;
    let margin = 0.5 * reproj.half_size.zw;
    let inside = all(puv >= margin) && all(puv <= vec2f(1.) - margin);
    return vec3f(puv, select(0., 1., inside));
}

struct HistSample {
    color: vec4f,
    far_km: f32,
    age: f32,
    valid: bool,
}

fn sample_prev_history(puv: vec2f, end_km: f32, half_size: vec2i) -> HistSample {
    let fcoord = puv * vec2f(half_size) - 0.5;
    let base = vec2i(floor(fcoord));
    let frac = fcoord - floor(fcoord);
    var col_sum = vec4f(0.);
    var far_sum = 0.;
    var far_w = 0.;
    var age_sum = 0.;
    var w_sum = 0.;
    for (var k = 0; k < 4; k++) {
        let off = vec2i(k & 1, k >> 1);
        let tap = base + off;
        if all(tap >= vec2i(0)) && all(tap < half_size) {
            let pm = textureLoad(prev_meta, tap, 0);
            if pm.z > 0. && reproj_depth_ok(end_km, pm.x) {
                let b = mix(1. - frac, frac, vec2f(off));
                let w = b.x * b.y;
                let pc = textureLoad(prev_color, tap, 0);
                col_sum += w * pc;
                age_sum += w * pm.z;
                w_sum += w;
                if pm.y > 0. {
                    far_sum += w * pm.y;
                    far_w += w;
                }
            }
        }
    }
    if w_sum < 0.25 {
        return HistSample(vec4f(0., 0., 0., 1.), -1., 0., false);
    }
    let far_km = select(-1., far_sum / max(far_w, 1e-6), far_w > 0.05 * w_sum);
    return HistSample(col_sum / w_sum, far_km, age_sum / w_sum, true);
}

struct ReprojOut {
    @location(0) color: vec4f,
    @location(1) info: vec4f, // (end_km, cloud_far_km, age, edge_flag)
}

/// Half-resolution temporal resolve combining quarter-res freshly marched samples with
/// depth-validated reprojected cloud history.
@fragment fn resolve_fs(@builtin(position) clip: vec4f) -> ReprojOut {
    let h = vec2i(clip.xy);
    let half_size = vec2i(textureDimensions(cloud_depth));
    let uv = (vec2f(h) + 0.5) * reproj.half_size.zw;
    let d = textureLoad(cloud_depth, h, 0);
    let end_z = d.x;
    let near_z = d.y;
    let over_land = reproj.drift_and_over.w > 0.5;
    let ray = normalize(unproject(uv, 0.001) - frame.eye.xyz);
    let end_dist = reproj_end_dist(uv, end_z);
    let end_km = reproj_encode_km(end_z, end_dist);
    let edge = select(0., 1., (end_z <= 0. && near_z > 0.) || (end_z > 0. && near_z > end_z * 1.15));

    if !reproj_can_hit(ray, end_z, end_dist, over_land) {
        return ReprojOut(vec4f(0., 0., 0., 1.), vec4f(end_km, -1., 0., edge));
    }

    let q = h / 2;
    let q_max = vec2i(textureDimensions(march_color)) - 1;
    var is_fresh = false;
    var fresh_col = vec4f(0., 0., 0., 1.);
    var fresh_far_km = -1.;

    var box_min = vec4f(1e9);
    var box_max = vec4f(-1e9);
    var spatial_col = vec4f(0.);
    var spatial_w = 0.;
    var spatial_far_num = 0.;
    var spatial_far_w = 0.;
    var has_spatial = false;

    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let nq = q + vec2i(dx, dy);
            if all(nq >= vec2i(0)) && all(nq <= q_max) {
                let m = textureLoad(march_meta, nq, 0);
                if m.z >= 0.5 && reproj_depth_ok(end_km, m.x) {
                    let c = textureLoad(march_color, nq, 0);
                    let pick_idx = u32(clamp(round(m.w), 0., 3.));
                    let sample_h = min(2 * nq + REPROJ_SUB[pick_idx], half_size - 1);
                    if all(sample_h == h) {
                        is_fresh = true;
                        fresh_col = c;
                        fresh_far_km = m.y;
                    }
                    box_min = min(box_min, c);
                    box_max = max(box_max, c);
                    let diff = vec2f(sample_h - h);
                    let w = exp(-0.9 * dot(diff, diff));
                    spatial_col += w * c;
                    spatial_w += w;
                    if m.y > 0. {
                        let opac = max(1. - c.a, 0.05);
                        spatial_far_num += w * opac * m.y;
                        spatial_far_w += w * opac;
                    }
                    has_spatial = true;
                }
            }
        }
    }
    if spatial_w > 0. {
        spatial_col /= spatial_w;
    }
    let est_far_km = select(
        select(-1., spatial_far_num / max(spatial_far_w, 1e-6), spatial_far_w > 0.),
        fresh_far_km,
        is_fresh
    );

    let drift = reproj.drift_and_over.xyz;
    var hist = HistSample(vec4f(0., 0., 0., 1.), -1., 0., false);
    var prev_uv = uv;
    if reproj.state.y > 0.5 {
        let r1 = project_prev_uv(ray, est_far_km, drift);
        if r1.z > 0.5 {
            prev_uv = r1.xy;
            hist = sample_prev_history(r1.xy, end_km, half_size);
            // Refine parallax once if previous cloud distance differs substantially from spatial estimate.
            if !is_fresh && hist.valid && hist.far_km > 0. && (est_far_km <= 0. || abs(hist.far_km - est_far_km) > 0.25 * max(hist.far_km, est_far_km)) {
                let r2 = project_prev_uv(ray, hist.far_km, drift);
                if r2.z > 0.5 {
                    let h2 = sample_prev_history(r2.xy, end_km, half_size);
                    if h2.valid {
                        prev_uv = r2.xy;
                        hist = h2;
                    }
                }
            }
        }
    }

    let rainy = frame.deck[4].w > 0.;
    let near_wake = reproj_near_wakes(ray);
    let motion_px = select(0., length((prev_uv - uv) * reproj.half_size.xy), hist.valid);
    let motion_boost = saturate((motion_px - 1.5) / 16.) * 0.35 + saturate(reproj.state.w / 0.25) * 0.35;
    let dyn_boost = max(reproj.state.z, select(0., 0.45, near_wake));
    let min_alpha = clamp(select(0.12, 0.20, rainy) + motion_boost + dyn_boost, 0.12, 0.85);
    let max_age = select(select(10., 6., rainy), 2., near_wake);

    var clamped_hist = hist.color;
    var clamp_err = 0.;
    if hist.valid && has_spatial {
        let margin = select(0.20, 0.05, near_wake || dyn_boost > 0.25 || motion_px > 6.);
        let pad = (box_max - box_min) * margin + vec4f(0.015, 0.015, 0.015, 0.03);
        let lo = max(box_min - pad, vec4f(0.));
        let hi = min(box_max + pad, vec4f(1e4, 1e4, 1e4, 1.));
        clamped_hist = clamp(hist.color, lo, hi);
        let diff_vec = abs(hist.color - clamped_hist);
        let luma_scale = max(dot(spatial_col.rgb, vec3f(0.2126, 0.7152, 0.0722)), 0.1);
        clamp_err = max(max(diff_vec.r, max(diff_vec.g, diff_vec.b)) / luma_scale, diff_vec.a * 4.);
    }

    if is_fresh {
        if hist.valid {
            let eff_age = min(hist.age, max_age) * exp(-2. * clamp_err);
            let alpha = max(1. / (eff_age + 1.), min_alpha);
            let out_col = mix(clamped_hist, fresh_col, alpha);
            let out_age = min(eff_age + 1., max_age);
            let out_far = select(fresh_far_km, mix(hist.far_km, fresh_far_km, alpha), hist.far_km > 0. && fresh_far_km > 0.);
            return ReprojOut(out_col, vec4f(end_km, out_far, out_age, edge));
        }
        return ReprojOut(fresh_col, vec4f(end_km, fresh_far_km, 1., edge));
    }

    if hist.valid {
        if has_spatial {
            var out_col = clamped_hist;
            if near_wake || dyn_boost > 0.25 || clamp_err > 0.35 {
                let nudge = clamp(dyn_boost * 0.5 + saturate(clamp_err - 0.35) * 0.6, 0., 0.75);
                out_col = mix(clamped_hist, spatial_col, nudge);
            }
            let out_age = select(hist.age, max(hist.age * exp(-2. * clamp_err), 0.5), clamp_err > 0.1);
            let out_far = select(hist.far_km, est_far_km, hist.far_km <= 0. && est_far_km > 0.);
            return ReprojOut(out_col, vec4f(end_km, out_far, out_age, edge));
        }
        return ReprojOut(hist.color, vec4f(end_km, hist.far_km, hist.age, edge));
    }

    if has_spatial {
        return ReprojOut(spatial_col, vec4f(end_km, est_far_km, 0.25, edge));
    }
    return ReprojOut(vec4f(0., 0., 0., 1.), vec4f(end_km, -1., 0., edge));
}
