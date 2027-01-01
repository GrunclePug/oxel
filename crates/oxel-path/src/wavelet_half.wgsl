// Half-resolution power-of-two a-trous wavelet (steps 1, 2, 4 -> 2, 4, 8 full pixels,
// plus actor-only step 8 -> 16 full pixels to damp 40-80 px blotches on flat panels)
// followed by a full-resolution tight 3x3 bilateral depth/normal/actor upsample.
@group(0) @binding(0) var incident: texture_2d<f32>;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var paint: texture_2d<f32>;
@group(0) @binding(3) var geometry: texture_2d<f32>;

@vertex fn triangle(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(vec2f(f32(i & 1u), f32(i >> 1u)) * 4. - 1., 0., 1.);
}

fn rep_pixel(hp: vec2i, full_size: vec2i) -> vec2i {
    let ox = i32(u32(hp.y) & 1u);
    return min(hp * 2 + vec2i(ox, 0), full_size - vec2i(1));
}

fn slope(p: vec2i, z: f32, axis: vec2i, end: vec2i) -> f32 {
    let a = z - textureLoad(depth, max(p - axis, vec2i(0)), 0);
    let b = textureLoad(depth, min(p + axis, end), 0) - z;
    return select(a, b, abs(b) < abs(a));
}

fn wave_half(hp: vec2i, step: i32, panel_5x5: bool, actor_only: bool) -> vec4f {
    let center = textureLoad(incident, hp, 0);
    if center.w <= 0. {
        return center;
    }
    let full_size = vec2i(textureDimensions(depth));
    let hend = vec2i(textureDimensions(incident)) - vec2i(1);
    let pixel = rep_pixel(hp, full_size);
    let guide = textureLoad(geometry, pixel, 0);
    if actor_only && guide.w >= 0. {
        return center;
    }
    let n = unpack_oct(guide);
    let z = textureLoad(depth, pixel, 0);
    let base = textureLoad(paint, pixel, 0);
    let tag = shares(guide.w);
    let spread = select(0.005, 0.001, guide.w < 0.);
    let end = full_size - vec2i(1);
    let gradient = vec2f(slope(pixel, z, vec2i(1, 0), end), slope(pixel, z, vec2i(0, 1), end));
    var sum = center.rgb;
    var variance = center.w * center.w;
    var weights = 1.;
    let scale = spread * z * sqrt(f32(step * 2));
    // On actor panels steps 4 and 8 use a 5x5 footprint (power-of-two
    // continuation of steps 1 and 2, so no woven-grid stride gap).
    let panel = panel_5x5 && guide.w < 0.;
    let taps = select(8u, 24u, panel);
    let width = select(3, 5, panel);
    for (var i = 0u; i < 24u && i < taps; i++) {
        let slot = i32(i + select(0u, 1u, i >= taps / 2u));
        let tap = vec2i(slot % width, slot / width) - vec2i(width / 2);
        let hq = hp + tap * step;
        if all(hq >= vec2i(0)) && all(hq <= hend) {
            let sample = textureLoad(incident, hq, 0);
            if sample.w > 0. {
                let q = rep_pixel(hq, full_size);
                let gq = textureLoad(geometry, q, 0);
                if shares(gq.w).x == tag.x {
                    let d_px = vec2f(q - pixel);
                    let alignment = saturate(dot(n, unpack_oct(gq)));
                    let dz = abs(textureLoad(depth, q, 0) - z - dot(gradient, d_px));
                    let dr = abs(textureLoad(paint, q, 0).w - base.w);
                    let diff = abs(dot(sample.rgb - center.rgb, vec3f(0.2126, 0.7152, 0.0722)));
                    let base_l = dot(center.rgb, vec3f(0.2126, 0.7152, 0.0722));
                    let sigma = max(
                        max(center.w, sample.w),
                        select(0., select(0.08, 0.06, actor_only) * base_l, panel),
                    );
                    let luma_k = select(4., select(12., 6., actor_only), panel);
                    let range = exp2(-diff / (luma_k * sigma) - dz / scale - dr * 5.);
                    let kernel = exp2(-select(1., 0.18, panel) * dot(vec2f(tap), vec2f(tap)));
                    let weight = kernel * range * pow(alignment, 16.);
                    sum += sample.rgb * weight;
                    variance += sample.w * sample.w * weight * weight;
                    weights += weight;
                }
            }
        }
    }
    return vec4f(sum / weights, max(1e-5, sqrt(variance) / weights));
}

@fragment fn fine(@builtin(position) xy: vec4f) -> @location(0) vec4f {
    return wave_half(vec2i(xy.xy), 1, false, false);
}
@fragment fn medium(@builtin(position) xy: vec4f) -> @location(0) vec4f {
    return wave_half(vec2i(xy.xy), 2, false, false);
}
@fragment fn wide(@builtin(position) xy: vec4f) -> @location(0) vec4f {
    return wave_half(vec2i(xy.xy), 4, true, false);
}
@fragment fn wider(@builtin(position) xy: vec4f) -> @location(0) vec4f {
    return wave_half(vec2i(xy.xy), 8, true, true);
}

struct Finished { @location(0) colour: vec4f, @location(1) normal: vec4f }

@fragment fn finish(@builtin(position) xy: vec4f) -> Finished {
    let pixel = vec2i(xy.xy);
    let g = textureLoad(geometry, pixel, 0);
    let n = unpack_oct(g);
    let sh = textureLoad(sun_shadow, pixel, 0);
    let seam_a = sh.b;
    let z = textureLoad(depth, pixel, 0);
    let tag = shares(g.w);
    if z <= 0. || tag.y == 0. || seam_a >= 0.999 {
        return Finished(vec4f(0.), vec4f(n, g.z));
    }
    let full_size = vec2i(textureDimensions(depth));
    let end = full_size - vec2i(1);
    let hend = vec2i(textureDimensions(incident)) - vec2i(1);
    let base = textureLoad(paint, pixel, 0);
    let spread = select(0.005, 0.001, g.w < 0.);
    let gradient = vec2f(slope(pixel, z, vec2i(1, 0), end), slope(pixel, z, vec2i(0, 1), end));
    let hp0 = pixel / 2;
    var sum = vec3f(0.);
    var w_sum = 0.;
    var best_rgb = vec3f(0.);
    var best_score = -1.;
    for (var i = 0u; i < 9u; i++) {
        let tap = vec2i(i32(i % 3u) - 1, i32(i / 3u) - 1);
        let hq = hp0 + tap;
        if all(hq >= vec2i(0)) && all(hq <= hend) {
            let sample = textureLoad(incident, hq, 0);
            if sample.w > 0. {
                let q = rep_pixel(hq, full_size);
                let gq = textureLoad(geometry, q, 0);
                let d_px = vec2f(q - pixel);
                let dz = abs(textureLoad(depth, q, 0) - z - dot(gradient, d_px));
                let align = saturate(dot(n, unpack_oct(gq)));
                let same_actor = shares(gq.w).x == tag.x;
                let dr = abs(textureLoad(paint, q, 0).w - base.w);
                if same_actor {
                    if align > 0.5 && dz < 8. * spread * z {
                        let score = (0.05 + align) / (1. + dz / (spread * z) + 0.1 * dot(d_px, d_px));
                        if score > best_score {
                            best_score = score;
                            best_rgb = sample.rgb;
                        }
                    }
                    let w = exp2(-0.5 * dot(d_px, d_px) - dz / (spread * z) - dr * 5.) * pow(align, 16.);
                    sum += sample.rgb * w;
                    w_sum += w;
                }
            }
        }
    }
    var indirect = select(best_rgb, sum / max(w_sum, 1e-6), w_sum >= 1e-4);
    if w_sum < 1e-4 && best_score < 0. && tag.x == 11. && g.w > 0. {
        // For ground between blades with no receiver, integrate uniform
        // sky over the open hemisphere. sky_share narrows it below.
        // A measured zero under a foot or wheel still has positive weight.
        indirect = view.diffuse * (0.318309886 * (0.5 + 0.5 * n.y));
    }
    let ind_rgb = indirect * base.rgb * (tag.y * sky_share(g.w, base.w));
    let sun_rgb = sun_finish(pixel, g, seam_a);
    return Finished(vec4f((1. - seam_a) * ind_rgb + sun_rgb, 0.), vec4f(n, g.z));
}
