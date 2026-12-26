// Any thing with what sticks to it. The texture says how thick each material lies, so
// the shape swells by that, bends the light as it does, and shows the materials of the
// ground in their own colours. Wet ones are dark and shine, and water that lies on top
// stands in drops until they meet.
struct Thing {
    paint: vec4f,  // colour, linear, and roughness
    // 1/width, 1/height of the picture in texels, metal, width of a texel in m. Metal below
    // zero means that somebody else draws the thing, and here comes only what lies on it.
    size: vec4f,
}
@group(1) @binding(0) var coat_maps: texture_2d_array<f32>;
@group(1) @binding(1) var coat_sampler: sampler;
@group(1) @binding(2) var<uniform> thing: Thing;

struct CoatIn {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) lift: vec3f,    // the way out that all corners at one place share
    @location(3) uv: vec2f,      // in texels
    @location(4) home: vec2f,    // where all corners at one place look up how thick it is
    @location(5) turn: vec4f,
    @location(6) offset: vec3f,
}
struct CoatOut {
    @builtin(position) clip: vec4f,
    @location(0) p: vec3f,
    @location(1) @interpolate(perspective,centroid) normal: vec3f,
    @location(2) @interpolate(perspective,centroid) uv: vec2f,
    @location(3) @interpolate(perspective,centroid) own: vec3f,
    @location(4) @interpolate(flat) turn: vec4f,
}
fn coat_place(a: CoatIn) -> vec3f {
    let deep = textureSampleLevel(coat_maps, coat_sampler, a.home * thing.size.xy, 0, 0.).x;
    return a.position + a.lift * (deep + select(0., 2e-4, thing.size.z < 0.));
}
@vertex fn coat_shadow(a: CoatIn) -> @builtin(position) vec4f {
    return shadow_clip(rotate_frame(coat_place(a), a.turn) + a.offset);
}
@vertex fn coat_vs(a: CoatIn) -> CoatOut {
    var o: CoatOut;
    o.p = rotate_frame(coat_place(a), a.turn) + a.offset;
    o.clip = frame.view_proj * vec4f(o.p, 1.);
    o.normal = rotate_frame(a.normal, a.turn);
    o.uv = a.uv;
    o.own = a.position;
    o.turn = a.turn;
    return o;
}

/// Noise that stays on the thing: slope, and value with a variance of one, for features
/// about so many metres wide.
fn coat_noise(own: vec3f, wide: f32, shift: f32) -> vec4f {
    return textureSampleLevel(noise_volume, pack_sampler, (own / wide + shift) * (1. / 32.), 0.);
}
/// A share of the area as spots and holes with the same mean.
fn coat_cover(share: f32, n: f32, sharp: f32) -> f32 {
    if share <= 0.002 { return 0.; }
    if share >= 0.998 { return 1.; }
    return 1. / (1. + exp(-(log(share / (1. - share)) + 1.7 * sharp * n) * inverseSqrt(max(0.02, 1. - 0.9 * sharp * sharp))));
}

struct Drops { cover: f32, high: f32 }
/// Water of this many metres on average as drops in cells of a width, each with its share
/// of it. A drop on paint is a cap a third as high as it is wide.
fn coat_drops(q: vec2f, film: f32, wide: f32, salt: u32) -> Drops {
    let at = q / wide;
    let base = floor(at);
    var d = Drops(0., 0.);
    for (var k = 0; k < 9; k++) {
        let cell = base + vec2f(f32(k % 3 - 1), f32(k / 3 - 1));
        let c = vec2u(vec2i(cell) + 32768);
        let dice = fall_dice(c.x + 65536u * c.y + salt * 0x1f123bb5u);
        // Some are large and most are small.
        let volume = film * wide * wide * (0.25 + 2.4 * dice.z * dice.z * dice.z + 0.15);
        let radius = min(pow(volume * 0.86, 1. / 3.) * 1.1, 0.72 * wide);
        let off = length(at - cell - 0.2 - 0.6 * dice.xy) * wide;
        let x = 1. - off * off / (radius * radius);
        if x > 0. {
            d.cover = 1.;
            d.high = max(d.high, 0.62 * radius * sqrt(x));
        }
    }
    return d;
}

@fragment fn coat_fs(s: CoatOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let over = thing.size.z < 0.;
    let uv = s.uv * thing.size.xy;
    let range = distance(s.p, frame.eye.xyz);
    let pixel = max(length(fwidth(s.own)), 1e-5);
    let body = textureSampleLevel(coat_maps, coat_sampler, uv, 0, 0.);  // thickness, water on top, wet, snow
    let soil = textureSampleLevel(coat_maps, coat_sampler, uv, 1, 0.);  // shares of the area by mineral
    let more = textureSampleLevel(coat_maps, coat_sampler, uv, 2, 0.);  // ice, share of the area under soil
    let near = 1. - smoothstep(0.0015, 0.006, pixel);
    let mid = 1. - smoothstep(0.006, 0.03, pixel);

    let lumps = coat_noise(s.own, 0.011, 3.);
    let clods = coat_noise(s.own, 0.037, 17.);
    let grit = coat_noise(s.own, 0.0032, 31.);
    let rough_n = (0.62 * lumps.w * mid + 0.66 * clods.w + 0.42 * grit.w * near);

    // Soil lies in patches where there is little of it, and closed where there is much. Dust
    // has no crumbs to make patches: thinner than a hair it is a veil.
    let crumbs = smoothstep(0.00004, 0.0004, body.x);
    let hidden = coat_cover(clamp(more.y, 0., 1.), rough_n, mix(0.12, 0.85 * mid, crumbs));
    let white = coat_cover(clamp(body.w, 0., 1.), -rough_n, 0.7 * mid);
    let kinds = soil / max(1e-5, dot(soil, vec4f(1.)));
    let firm = 1. - 0.45 * body.z;
    var high = body.x;
    // Its face is as lumpy as it is thick, and slurry is smooth.
    high += min(body.x, 0.02) * hidden * (0.26 * clods.w + 0.22 * lumps.w * mid) * firm;
    high += min(body.x, 0.004) * hidden * 0.12 * grit.w * near * firm * (0.4 + kinds.x + kinds.y);
    // The edge of a patch stands up from the surface.
    high += min(body.x, 0.006) * (hidden - more.y);

    var colour = mix(thing.paint.rgb, mineral_albedo(kinds, 0.) * (1. + 0.12 * clods.w + 0.10 * lumps.w * mid), hidden);
    let dark = mix(vec3f(1.), vec3f(0.41, 0.37, 0.34), clamp(body.z, 0., 1.));
    colour = mix(colour, colour * dark, hidden);
    var rough = mix(thing.paint.w, 0.93, hidden);
    var metal = max(thing.size.z, 0.) * (1. - hidden);
    // Paste that is full of water has a skin of it.
    var film = hidden * smoothstep(0.55, 0.95, body.z);
    if white > 0. {
        colour = mix(colour, FRESH_SNOW * mix(1., 0.82, clamp(body.z, 0., 1.)), white);
        rough = mix(rough, 0.86, white);
        metal *= 1. - white;
        film *= 1. - white;
        high += white * 0.0015 * (lumps.w * mid + 0.4 * grit.w * near);
    }
    if more.x > 0. {
        // Ice of a millimetre is clear, thicker or with air in it is white.
        let ice = 1. - exp(-more.x * 1.5);
        colour = mix(colour, vec3f(0.55, 0.60, 0.63), 0.35 * ice);
        rough = mix(rough, 0.14, ice * (1. - white));
        film = max(film, 0.8 * ice * (1. - white));
        high += 0.0006 * ice * (lumps.w * mid + clods.w);
    }
    // Water on top, metres.
    let water = max(body.y, 0.) * 1e-3;
    if water > 2e-6 {
        let joined = smoothstep(0.00035, 0.0009, water) ;
        let open = 1. - max(hidden, white);
        let seen = near * open * (1. - joined);
        var drops = Drops(1. - exp(-water * 4500.), 0.);
        if seen > 0. {
            let q = s.uv * thing.size.w;
            let small = coat_drops(q, 0.35 * water, 0.0026, 1u);
            let large = coat_drops(q, 0.65 * water, 0.0068, 2u);
            drops.cover = mix(drops.cover, max(small.cover, large.cover), seen);
            drops.high = max(small.high, large.high) * seen;
        }
        let covers = mix(drops.cover, 1., joined);
        high += drops.high + joined * open * water;
        // Water between grains or on dull paint takes the light in.
        colour *= 1. - 0.30 * covers * smoothstep(0.3, 0.9, rough) * (1. - 0.5 * open);
        film = max(film, covers);
        rough = mix(rough, 0.1, covers);
    }

    // Bend the normal by the slope of all that (Mikkelsen 2010).
    var n = normalize(s.normal);
    let view = normalize(frame.eye.xyz - s.p);
    if !front && dot(n, view) < 0. { n = -n; }
    let outer = n;
    let dx = dpdx(s.p);
    let dy = dpdy(s.p);
    let a = cross(dy, n);
    let b = cross(n, dx);
    let det = dot(dx, a);
    var slope = (dpdx(high) * a + dpdy(high) * b) / select(det, 1e-12, abs(det) < 1e-12);
    slope *= min(1., 1.8 / max(1e-4, length(slope)));
    n = normalize(n - slope);
    if dot(n, view) < 0.02 { n = normalize(n + view * (0.02 - dot(n, view))); }

    // What lies on a thing that somebody else has drawn leaves holes where that is clean,
    // and water shows it through.
    let solid = max(hidden, white);
    let there = select(1., max(solid, film), over);
    if there < 0.004 { discard; }
    var m = material(clamp(colour / there, vec3f(0.), vec3f(0.95)), rough, metal, n);
    m.outer = normalize(mix(outer, n, 0.5));
    m.owner = OCCLUDERS;
    m.open = clamp(1. + 0.18 * min(0., rough_n) * hidden * smoothstep(0., 0.004, body.x), 0.6, 1.);
    m.coat = 0.9 * film;
    let light = shade_solid(m, s.p, 1.);
    return select(light, vec4f(light.rgb * there, max(solid, 0.12 * film)), over);
}
