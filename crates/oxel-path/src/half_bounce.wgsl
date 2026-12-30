// Half-resolution indirect bounce and full-resolution direct light split.
// Representative full-resolution pixel for half-res texel `hp`: odd half-res rows shift
// right by one pixel so vertical 1-pixel grass blades are sampled on both parities.
fn rep_pixel(hp: vec2i, full_size: vec2i) -> vec2i {
    let ox = i32(u32(hp.y) & 1u);
    return min(hp * 2 + vec2i(ox, 0), full_size - vec2i(1));
}

@fragment fn bounce_half(@builtin(position) xy: vec4f) -> @location(0) vec4f {
    let hp = vec2i(xy.xy);
    let full_size = textureDimensions(depth);
    let hsize = (full_size + vec2u(1u)) / 2u;
    if any(hp >= vec2i(hsize)) {
        return vec4f(0.);
    }
    let hindex = u32(hp.y) * hsize.x + u32(hp.x);
    let pixel = rep_pixel(hp, vec2i(full_size));
    let z = textureLoad(depth, pixel, 0);
    let g = textureLoad(normals, pixel, 0);
    let n = unpack_normal(g);
    let share = shares(g.w);
    let p = position(pixel, max(z, 1e-8));
    if z <= 0. || share.y == 0. || distance(p, view.eye) > view.reach {
        next_samples[hindex] = Sample();
        return vec4f(0.);
    }
    let actor = u32(share.x);
    let base = textureLoad(albedo, pixel, 0);
    let rough = base.w;
    let sky_limit = min(vec3f(65000.), (1.25 * sky_peak() * view.diffuse + view.direct) * INV_PI);
    let limit = select(sky_limit, vec3f(65000.), view.sources.count != 0u);
    let velocity = textureLoad(motion, pixel, 0).xy * prev.sampling.zw;
    let at_full = vec2f(pixel) + 0.5 + prev.sampling.xy - velocity;
    let replay = prev.frame >= 4u && prev.valid != 0u && g.z > 0.
        && all(hp == probe(hp, prev.frame))
        && dot(velocity, velocity) < 1e-4 && all(abs(prev.sampling.xy) < vec2f(1e-4));
    let sample_frame = select(prev.frame, prev.frame - 1u, replay);
    let origin = p + (view.bias + 2e-4 * distance(p, view.eye)) * geometric(pixel, p, n);
    let key = hindex + (sample_frame % 4096u) * 0x9e3779b9u;
    let cell = vec2u(hp) & vec2u(1u);
    let jitter = vec2f(dice(hindex), dice(hindex ^ 0x8da6b343u));
    let shift = (vec2f(cell) + jitter) * 0.5;
    let uv = fract(shift + f32(sample_frame % 4096u) * vec2f(0.754877666, 0.569840296));
    let what = mask(dice(key ^ 0xb5297a4du));
    let sky = vec2f(dice(key ^ 0x68e31da4u), dice(key ^ 0x1b56c4e9u));
    var incoming = incoming_light(origin, hemisphere(n, uv), what, key, sky);
    if FULL {
        let up_uv = fract(shift + vec2f(0.5) + f32(sample_frame % 4096u) * vec2f(0.381966011, 0.618033989));
        let up = hemisphere(n, up_uv);
        if up.y > 0. && open_budget(origin, up, what, 10., 96u, false) {
            incoming += sky_light(up) * 0.25;
        }
    }
    let fresh = clamp(incoming, vec3f(0.), limit);
    let y = luminance(fresh);
    var mean = fresh;
    var m2 = y * y;
    var count = 1.;
    var changed = false;
    let code = radiance_code(luminance(observation), sky_limit);
    if prev.valid != 0u && g.z > 0. && all(at_full >= vec2f(0.)) && all(at_full < vec2f(full_size)) {
        let facing = max(0.2, abs(dot(n, normalize(view.eye - p))));
        let fs = vec2i(full_size);
        let hi = vec2i(hsize);
        let row_pos = (at_full.y - 0.5) * 0.5;
        let qy0 = i32(floor(row_pos));
        let fy = fract(row_pos);
        var history = vec4f(0.);
        var age = 0.;
        var weights = 0.;
        for (var ry = 0; ry < 2; ry++) {
            let qy = qy0 + ry;
            let wy = select(1. - fy, fy, ry == 1);
            if wy > 0.001 && qy >= 0 && qy < hi.y {
                let ox = i32(u32(qy) & 1u);
                let col_pos = (at_full.x - 0.5 - f32(ox)) * 0.5;
                let qx0 = i32(floor(col_pos));
                var fx = fract(col_pos);
                if qx0 >= 0 && qx0 + 1 < hi.x {
                    let x0 = f32(rep_pixel(vec2i(qx0, qy), fs).x) + 0.5;
                    let x1 = f32(rep_pixel(vec2i(qx0 + 1, qy), fs).x) + 0.5;
                    if x1 > x0 {
                        fx = clamp((at_full.x - x0) / (x1 - x0), 0., 1.);
                    }
                }
                for (var rx = 0; rx < 2; rx++) {
                    let qx = qx0 + rx;
                    let wx = select(1. - fx, fx, rx == 1);
                    let weight = wx * wy;
                    let q = vec2i(qx, qy);
                    if weight > 0.001 && qx >= 0 && qx < hi.x {
                        let old = was[u32(q.y) * hsize.x + u32(q.x)];
                        let surface = old_surface(old);
                        if owner_of(old.z) == actor
                            && abs(unpack2x16float(old.z).x - g.z) * facing < 0.003 * g.z
                            && dot(n, surface.xyz) > 0.93
                            && abs(rough - surface.w) < 0.1
                        {
                            history += weight * old_light(old);
                            age += weight * (1. + f32((old.z >> 16u) & 31u));
                            weights += weight;
                            if replay && all(q == hp) {
                                changed = abs(i32(code) - i32(old.z >> 26u)) > 4;
                            }
                        }
                    }
                }
            }
        }
        if weights > 0.25 && !changed {
            let camera = prev.clip * vec4f(p, 1.);
            let projected = (camera.xy / max(camera.w, 1e-5) * vec2f(0.5, -0.5) + 0.5)
                * vec2f(full_size) + prev.jitter;
            let motion_px = select(1e6, distance(at_full, projected), camera.w > 0.);
            let fast = motion_px > 2.0;
            let gentle = motion_px > 0.5;
            let prev_qy = clamp(i32(floor(at_full.y * 0.5)), 0, hi.y - 1);
            let prev_ox = i32(u32(prev_qy) & 1u);
            let prev_qx = clamp(i32(round((at_full.x - 0.5 - f32(prev_ox)) * 0.5)), 0, hi.x - 1);
            let caster_changed = changed_near(vec2i(prev_qx, prev_qy), hsize, g.z, actor);
            let reactive = fast || caster_changed;
            let repeat = replay && !reactive && !gentle;
            let cap = select(select(32., 16., gentle), 4., reactive);
            count = min(round(age / weights) + select(1., 0., repeat), cap);
            let alpha = select(1. / count, 0., repeat);
            mean = mix(history.rgb / weights, fresh, alpha);
            m2 = mix(history.w / weights, m2, alpha);
        }
    }
    let state = pack2x16float(vec2f(z, 0.)) | ((u32(count) - 1u) << 16u) | ((actor & 15u) << 21u)
        | (u32(changed) << 25u) | (code << 26u);
    next_samples[hindex] = encode(mean, sqrt(m2), state, n, rough);
    let l = luminance(mean);
    let variance = max(m2 - l * l, 0.);
    let sigma = max(sqrt(variance / count), max(l, luminance(view.diffuse) * INV_PI) * 0.3 / count);
    return vec4f(mean, max(sigma, 1e-5));
}

struct DirectOut {
    @location(0) direct: vec4f,
    @location(1) sun: vec4f,
}

@fragment fn direct_light(@builtin(position) xy: vec4f) -> DirectOut {
    let pixel = vec2i(xy.xy);
    let size = textureDimensions(depth);
    let index = u32(pixel.y) * size.x + u32(pixel.x);
    let z = textureLoad(depth, pixel, 0);
    let g = textureLoad(normals, pixel, 0);
    let n = unpack_normal(g);
    let share = shares(g.w);
    let seam = edge(pixel, z, g.w);
    let p = position(pixel, max(z, 1e-8));
    if z <= 0. || share.y == 0. || seam.a >= 1. || distance(p, view.eye) > view.reach {
        save_pick(pixel, size, Pick());
        return DirectOut(vec4f(seam.rgb, seam.a), vec4f(0., 0.5, seam.a, 0.));
    }
    let actor = u32(share.x);
    let base = textureLoad(albedo, pixel, 0);
    let velocity = textureLoad(motion, pixel, 0).xy * prev.sampling.zw;
    let at = xy.xy + prev.sampling.xy - velocity;
    let origin = p + (view.bias + 2e-4 * distance(p, view.eye)) * geometric(pixel, p, n);
    let key = index + (prev.frame % 4096u) * 0x9e3779b9u;
    let choices = choose(size, at, g.z, n, actor, key);
    var pick = choices.pick;
    let direct = primary(origin, n, share.z, choices, key, &pick);
    save_pick(pixel, size, pick);
    let beam = min(vec3f(65000.), share.y * base.rgb * direct.local);
    return DirectOut(
        vec4f(seam.rgb + (1. - seam.a) * beam, seam.a),
        vec4f(direct.vis, direct.tag, seam.a, 0.),
    );
}
