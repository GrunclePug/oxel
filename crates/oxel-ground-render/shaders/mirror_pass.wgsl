// Deferred glossy, clearcoat and glazing reflections in a compute pass.
// Matte 8x8 tiles exit after reading the 4-byte mirror mask; active tiles write
// signed reflection deltas into `delta_out` and emit indirect quads for additive apply.
struct Surface { n: vec3f, colour: vec3f }
struct DrawIndirect {
    vertex_count: u32,
    instance_count: atomic<u32>,
    first_vertex: u32,
    first_instance: u32,
}

@group(0) @binding(30) var<storage, read> ray_posts: array<LaidPost>;
@group(0) @binding(31) var<storage, read> records: array<u32>;
@group(0) @binding(33) var leaves: texture_2d_array<f32>;
@group(0) @binding(34) var grass: texture_2d<f32>;

@group(1) @binding(0) var depth_in: texture_depth_2d;
@group(1) @binding(1) var normal_in: texture_2d<f32>;
@group(1) @binding(2) var mirror_in: texture_2d<f32>;
@group(1) @binding(3) var delta_out: texture_storage_2d<rgba16float, write>;
@group(1) @binding(4) var<storage, read_write> indirect: DrawIndirect;
@group(1) @binding(5) var<storage, read_write> tiles: array<u32>;

const MIRROR_STEPS: u32 = 256u;
const GLAZING_TAPS: u32 = 8u;
const MIRROR_GLASS_WAVES: f32 = 0.004;

var<workgroup> tile_has_mirror: atomic<u32>;

fn mirror_normal_raw(g: vec4f) -> vec3f {
    if frame.picture.bounce_samples == 1u
        && frame.picture.reuse_bounce != 0u
        && frame.picture.filter_bounce != 0u
    {
        let z = 1. - abs(g.x) - abs(g.y);
        let oct = g.xy + select(vec2f(-1.), vec2f(1.), g.xy >= vec2f(0.)) * min(z, 0.);
        return vec3f(oct, z);
    }
    return g.xyz;
}

fn mirror_finite(v: vec3f) -> bool {
    return all(v == v) && all(abs(v) < vec3f(1e6));
}

fn mirror_fallback_sky(p: vec3f, way: vec3f, is_coat: bool, r: f32) -> vec3f {
    if is_coat {
        return sky_smeared(p, way, 0.02);
    }
    var seen = style_sky(way);
    if r < 0.5 {
        seen = mix(sky_smeared(p, way, r * r), seen, smoothstep(0.3, 0.5, r));
    }
    return seen;
}

fn mirror_reflected_grass(ground_colour: vec3f, p: vec3f) -> vec3f {
    let uv = grass_uv(p);
    let edge = max(abs(uv.x - 0.5), abs(uv.y - 0.5));
    let size = textureDimensions(grass);
    if edge >= 0.5 || size.x <= 1u { return ground_colour; }
    let pos = uv * vec2f(size) - 0.5;
    let lo = floor(pos);
    let f = pos - lo;
    let base = vec2i(lo);
    let last = vec2i(size) - vec2i(1);
    var col = vec3f(0.);
    var cover = 0.;
    for (var dy = 0; dy < 2; dy++) {
        for (var dx = 0; dx < 2; dx++) {
            let w = select(1. - f.x, f.x, dx == 1) * select(1. - f.y, f.y, dy == 1);
            let px = clamp(base + vec2i(dx, dy), vec2i(0), last);
            let blade = textureLoad(grass, px, 0);
            let high = blade.a + frame.eye.y - p.y;
            if any(blade.rgb > vec3f(0.)) && high > 0. && high < 2.5 {
                col += blade.rgb * w;
                cover += w;
            }
        }
    }
    if cover <= 0. { return ground_colour; }
    let fade = 1. - smoothstep(0.375, 0.5, edge);
    return mix(ground_colour, col / cover, cover * fade);
}

fn mirror_reflected_face(hit: RayIntersection, p: vec3f, way: vec3f) -> Surface {
    if (hit.instance_custom_data & RAY_IS_GROUND) != 0u {
        var ground = ray_ground(hit);
        ground.colour = mirror_reflected_grass(ground.colour, p);
        return ground;
    }
    if hit.instance_custom_data == 0u { return Surface(-way, vec3f(0.18)); }
    let at = record_at(hit);
    let face = face_material(hit, at);
    return Surface(face.n, face.colour * page_at(hit, at).rgb);
}

@compute @workgroup_size(8, 8)
fn trace_mirrors(
    @builtin(global_invocation_id) gid: vec3u,
    @builtin(workgroup_id) wg: vec3u,
    @builtin(local_invocation_index) lidx: u32,
) {
    if lidx == 0u { atomicStore(&tile_has_mirror, 0u); }
    workgroupBarrier();

    let size = textureDimensions(mirror_in);
    let in_bounds = gid.x < size.x && gid.y < size.y;
    let px = vec2i(gid.xy);
    var m = vec4f(0.);
    var code = 0.;
    var shiny = false;
    if in_bounds {
        m = textureLoad(mirror_in, px, 0);
        code = round(m.a * 255.);
        shiny = code != 0. && any(m.rgb > vec3f(0.));
        if shiny { atomicStore(&tile_has_mirror, 1u); }
    }
    workgroupBarrier();
    if atomicLoad(&tile_has_mirror) == 0u { return; }

    if lidx == 0u {
        let slot = atomicAdd(&indirect.instance_count, 1u);
        if slot < arrayLength(&tiles) {
            tiles[slot] = (wg.x & 0xffffu) | (wg.y << 16u);
        }
    }
    if !in_bounds { return; }
    if !shiny {
        textureStore(delta_out, px, vec4f(0.));
        return;
    }

    let z = textureLoad(depth_in, px, 0);
    if z <= 0. {
        textureStore(delta_out, px, vec4f(0.));
        return;
    }
    let uv = (vec2f(px) + 0.5) / vec2f(size);
    let h = frame.inv_view_proj * vec4f(uv * vec2f(2., -2.) + vec2f(-1., 1.), z, 1.);
    if !(abs(h.w) > 1e-6) {
        textureStore(delta_out, px, vec4f(0.));
        return;
    }
    let p = h.xyz / h.w;
    let to_eye = frame.eye.xyz - p;
    let eye2 = dot(to_eye, to_eye);
    if frame.lens.w >= 0. || !mirror_finite(p) || !(eye2 > 1e-10) || eye2 >= 36. * 36. {
        textureStore(delta_out, px, vec4f(0.));
        return;
    }
    let g = textureLoad(normal_in, px, 0);
    let raw_n = mirror_normal_raw(g);
    let n2 = dot(raw_n, raw_n);
    if !mirror_finite(raw_n) || !(n2 > 1e-12) {
        textureStore(delta_out, px, vec4f(0.));
        return;
    }
    let eye = sqrt(eye2);
    let n = raw_n * inverseSqrt(n2);
    let v = to_eye / eye;
    let way = reflect(-v, n);
    let is_coat = code >= 240.;
    let glazed = code < 120.;
    let rough = clamp(select((code - 128.) / 100., (code - 1.) / 100., glazed), 0.01, 1.);
    let sky = mirror_fallback_sky(p, way, is_coat, rough);

    var spread = 0.;
    var axes = array<vec3f, 2>(vec3f(0.), vec3f(0.));
    if glazed {
        let scale = smoothstep(1.8, 2.4, eye) * (1. - smoothstep(18., 24., eye));
        let pixel = 0.89 * frame.focus.w * frame.viewport.w;
        spread = scale * sqrt(pixel * pixel + 0.25 * MIRROR_GLASS_WAVES * MIRROR_GLASS_WAVES);
        if spread > 0. { axes = ray_sides(way); }
    }
    let taps = array<vec2f, 8>(
        vec2f(-7., 1.), vec2f(7., -1.), vec2f(-1., -7.), vec2f(1., 7.),
        vec2f(-5., -3.), vec2f(5., 3.), vec2f(-3., 5.), vec2f(3., -5.),
    );

    const REACH = 48.;
    let mask = RAY_GROUND | ray_group(0) | RAY_CROWNS;
    let start = p + n * (0.004 + 0.0002 * eye);

    // Single hoisted ray_query reused across all taps and water-sky checks.
    var ray: ray_query;
    var sum = vec3f(0.);
    var count = 0.;
    var low = 1e30;
    var high = 0.;
    for (var i = 0u; i < GLAZING_TAPS; i++) {
        var dir = way;
        if spread > 0. {
            let q = (axes[0] * taps[i].x + axes[1] * taps[i].y) * (spread / 12.);
            let raw_dir = way + q;
            let d2 = dot(raw_dir, raw_dir);
            if d2 > 1e-12 { dir = raw_dir * inverseSqrt(d2); }
        }
        var sample = sky;
        if mirror_finite(dir) && dot(dir, dir) > 0.5 && dot(n, dir) > 0. {
            rayQueryInitialize(&ray, casters, RayDesc(0u, mask, 0.002, REACH, start, dir));
            var step = 0u;
            for (; step < MIRROR_STEPS; step++) {
                if !rayQueryProceed(&ray) { break; }
                if accept(rayQueryGetCandidateIntersection(&ray)) { rayQueryConfirmIntersection(&ray); }
            }
            if step == MIRROR_STEPS { rayQueryTerminate(&ray); }
            let hit = rayQueryGetCommittedIntersection(&ray);
            let miss = hit.kind == RAY_QUERY_INTERSECTION_NONE;
            let end = select(hit.t, REACH, miss);
            let lake = water_hit(pool_chart, frame.pools, start, dir, end);
            if !miss || lake.w > 0. {
                var light = vec3f(0.);
                if !miss {
                    let face = mirror_reflected_face(hit, start + dir * end, dir);
                    let outer = faceForward(face.n, dir, face.n);
                    let nl = max(0., dot(outer, frame.sun.xyz));
                    var sun = 0.;
                    if nl > 0. { sun = nl * frame.sun.w * visibility_at(start + dir * end, outer); }
                    let above = 0.5 + 0.5 * outer.y;
                    light = face.colour * 0.318309886 * (above * frame.ambient.rgb + sun * frame.insolation.rgb);
                }
                var depth = end;
                if lake.w > 0. {
                    depth = lake.w;
                    let back = reflect(dir, lake.xyz);
                    let top = start + dir * depth + lake.xyz * 0.008;
                    let share = water_share(lake, dir, end);
                    if share > 0. && back.y > 0. && mirror_finite(top) && mirror_finite(back) && dot(back, back) > 0.5 {
                        rayQueryInitialize(&ray, casters, RayDesc(RAY_ANY, RAY_GROUND | ray_group(0), 0.002, REACH, top, back));
                        rayQueryProceed(&ray);
                        if rayQueryGetCommittedIntersection(&ray).kind == RAY_QUERY_INTERSECTION_NONE {
                            light = mix(light, sky_mirrored(top, back), share);
                        }
                    }
                }
                let fade = max(smoothstep(24., 36., eye), smoothstep(32., REACH, depth));
                sample = mix(light, sky, fade);
            }
        }
        sum += sample;
        count += 1.;
        if !glazed || spread == 0. { break; }
        let value = dot(sample, vec3f(0.2126, 0.7152, 0.0722));
        low = min(low, value);
        high = max(high, value);
        if i == 3u && high - low <= 0.2 * high { break; }
    }
    let reflected = sum / count;
    textureStore(delta_out, px, vec4f((reflected - sky) * m.rgb, 0.));
}
