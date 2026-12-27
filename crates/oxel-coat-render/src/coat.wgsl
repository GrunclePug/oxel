// Any thing with what sticks to it. The texture says how thick each material lies, so
// the shape swells by that, bends the light as it does, and shows the materials of the
// ground in their own colours. Wet ones are dark and shine, and water that lies on top
// stands in drops until they meet.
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
    @location(4) prev_p: vec3f,
    @location(5) @interpolate(flat) known: f32,
}
@vertex fn coat_shadow(a: CoatIn) -> @builtin(position) vec4f {
    return shadow_clip(rotate_frame(coat_place(a.position, a.lift, a.home, 0), a.turn) + a.offset);
}
fn coat_vertex(a: CoatIn) -> CoatOut {
    var o: CoatOut;
    o.p = rotate_frame(coat_place(a.position, a.lift, a.home, 0), a.turn) + a.offset;
    o.clip = frame.view_proj * vec4f(o.p, 1.);
    o.normal = rotate_frame(a.normal, a.turn);
    o.uv = a.uv;
    o.own = a.position;
    return o;
}

@vertex fn coat_vs(a: CoatIn) -> CoatOut {
    return coat_vertex(a);
}
@vertex fn coat_motion_vs(a: CoatIn, @location(7) turn: vec4f, @location(8) offset: vec4f) -> CoatOut {
    var o = coat_vertex(a);
    o.prev_p = rotate_frame(coat_place(a.position, a.lift, a.home, 3), turn) + offset.xyz;
    o.known = offset.w;
    return o;
}
fn coat_known(s: CoatOut) -> bool {
    // Clean parts of an overlay did not draw a fragment last time.
    let old = textureSampleLevel(coat_maps, coat_sampler, s.uv * thing.size.xy, 3, 0.);
    return s.known > 0.5 && (thing.size.z >= 0. || old.x > 0. || old.y > 0.);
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

/// Compact C1 isotropic radial kernel: 1 at the texel centre, 0 with zero slope at radius 1.
fn coat_radial(d: vec2f) -> f32 {
    let r = max(0., 1. - length(d));
    return r * r * (f32(3) - 2. * r);
}

struct CoatSurface {
    finish: Material,
    there: f32,
    alpha: f32,
}
fn coat_surface(s: CoatOut, front: bool) -> CoatSurface {
    let over = thing.size.z < 0.;
    let uv = s.uv * thing.size.xy;
    let range = distance(s.p, frame.eye.xyz);
    let pixel = max(length(fwidth(s.own)), 1e-5);
    var body = textureSampleLevel(coat_maps, coat_sampler, uv, 0, 0.);  // thickness, water on top, wet, snow
    var soil = textureSampleLevel(coat_maps, coat_sampler, uv, 1, 0.);  // shares of the area by mineral
    var more = textureSampleLevel(coat_maps, coat_sampler, uv, 2, 0.);  // ice, soil cover, soot cover, heat sear
    if over && body.x <= 0. && body.y <= 0. && body.w <= 0. && more.x <= 0. && more.y <= 0. && more.z <= 0. && more.w <= 0. {
        discard;
    }
    let near = 1. - smoothstep(0.0015, 0.006, pixel);
    let mid = 1. - smoothstep(0.006, 0.03, pixel);

    // Up close, blend the 2x2 texel neighbourhood with an isotropic radial kernel weighted
    // by thickness so mud edges form rounded organic lobes instead of square texel lines or
    // axis-aligned crosses, and wet mud keeps its colour all the way to the rim.
    if mid > 0. && (more.y > 0. || body.w > 0.) {
        let p = s.uv - vec2f(0.5);
        let base = floor(p);
        let f = p - base;
        let w00 = coat_radial(f);
        let w10 = coat_radial(f - vec2f(1., 0.));
        let w01 = coat_radial(f - vec2f(0., 1.));
        let w11 = coat_radial(f - vec2f(1., 1.));
        let u0 = (base + vec2f(0.5)) * thing.size.xy;
        let u1 = (base + vec2f(1. + 0.5)) * thing.size.xy;
        let b00 = textureSampleLevel(coat_maps, coat_sampler, vec2f(u0.x, u0.y), 0, 0.);
        let b10 = textureSampleLevel(coat_maps, coat_sampler, vec2f(u1.x, u0.y), 0, 0.);
        let b01 = textureSampleLevel(coat_maps, coat_sampler, vec2f(u0.x, u1.y), 0, 0.);
        let b11 = textureSampleLevel(coat_maps, coat_sampler, vec2f(u1.x, u1.y), 0, 0.);
        let s00 = textureSampleLevel(coat_maps, coat_sampler, vec2f(u0.x, u0.y), 1, 0.);
        let s10 = textureSampleLevel(coat_maps, coat_sampler, vec2f(u1.x, u0.y), 1, 0.);
        let s01 = textureSampleLevel(coat_maps, coat_sampler, vec2f(u0.x, u1.y), 1, 0.);
        let s11 = textureSampleLevel(coat_maps, coat_sampler, vec2f(u1.x, u1.y), 1, 0.);
        let m00 = textureSampleLevel(coat_maps, coat_sampler, vec2f(u0.x, u0.y), 2, 0.);
        let m10 = textureSampleLevel(coat_maps, coat_sampler, vec2f(u1.x, u0.y), 2, 0.);
        let m01 = textureSampleLevel(coat_maps, coat_sampler, vec2f(u0.x, u1.y), 2, 0.);
        let m11 = textureSampleLevel(coat_maps, coat_sampler, vec2f(u1.x, u1.y), 2, 0.);

        // Thickness-weighted material shares avoid dry/faded halos at mud rims.
        let tw00 = w00 * (b00.x + 1e-4 * m00.y + 1e-6);
        let tw10 = w10 * (b10.x + 1e-4 * m10.y + 1e-6);
        let tw01 = w01 * (b01.x + 1e-4 * m01.y + 1e-6);
        let tw11 = w11 * (b11.x + 1e-4 * m11.y + 1e-6);
        let tw_sum = max(tw00 + tw10 + tw01 + tw11, 1e-6);
        let soil_t = (s00 * tw00 + s10 * tw10 + s01 * tw01 + s11 * tw11) / tw_sum;
        let wet_t = (b00.z * tw00 + b10.z * tw10 + b01.z * tw01 + b11.z * tw11) / tw_sum;

        // Thicker texels bulge smoothly outward across the cell into circular organic lobes.
        let hb00 = w00 * (0.4 + 0.6 * smoothstep(0., 0.0025, b00.x) + min(b00.x, 0.01) * 140.);
        let hb10 = w10 * (0.4 + 0.6 * smoothstep(0., 0.0025, b10.x) + min(b10.x, 0.01) * 140.);
        let hb01 = w01 * (0.4 + 0.6 * smoothstep(0., 0.0025, b01.x) + min(b01.x, 0.01) * 140.);
        let hb11 = w11 * (0.4 + 0.6 * smoothstep(0., 0.0025, b11.x) + min(b11.x, 0.01) * 140.);
        let hb_sum = max(hb00 + hb10 + hb01 + hb11, 1e-6);
        let deep_t = (b00.x * hb00 + b10.x * hb10 + b01.x * hb01 + b11.x * hb11) / hb_sum;
        let snow_t = (b00.w * hb00 + b10.w * hb10 + b01.w * hb01 + b11.w * hb11) / hb_sum;
        let cov_t = (m00.y * hb00 + m10.y * hb10 + m01.y * hb01 + m11.y * hb11) / hb_sum;

        body.x = mix(body.x, deep_t, mid);
        body.z = mix(body.z, wet_t, mid);
        body.w = mix(body.w, snow_t, mid);
        soil = mix(soil, soil_t, mid);
        more.y = mix(more.y, cov_t, mid);
    }

    let lumps = coat_noise(s.own, 0.011, 3.);
    let clods = coat_noise(s.own, 0.037, 17.);
    let grit = coat_noise(s.own, 0.0032, 31.);
    let pitch_n = coat_noise(s.own, max(thing.size.w, 0.01) * 1.25, f32(7));
    let rough_n = (0.62 * lumps.w * mid + 0.66 * clods.w + 0.42 * grit.w * near);
    let edge_n = 0.75 * pitch_n.w * mid + 0.65 * clods.w + 0.55 * lumps.w * mid + 0.35 * grit.w * near;

    // Soil lies in patches where there is little of it, and closed where there is much. Dust
    // has no crumbs to make patches: thinner than a hair it is a veil.
    let crumbs = smoothstep(0.00004, 0.0004, body.x);
    let hidden = coat_cover(clamp(more.y, 0., 1.), mix(rough_n, edge_n, crumbs), mix(0.12, 0.94 * mid, crumbs));
    let white = coat_cover(clamp(body.w, 0., 1.), -edge_n, 0.8 * mid);
    let kinds = soil / max(1e-5, dot(soil, vec4f(1.)));
    let firm = 1. - 0.45 * body.z;
    let rim = smoothstep(0.05, 0.65, hidden);
    var high = body.x * mix(1., rim, crumbs * mid);
    // Its face is as lumpy as it is thick, and slurry is smooth.
    high += min(body.x, 0.02) * hidden * (0.28 * clods.w + 0.24 * lumps.w * mid) * firm;
    high += min(body.x, 0.004) * hidden * 0.14 * grit.w * near * firm * (0.4 + kinds.x + kinds.y);
    // The edge of a patch stands up from the surface with a physical mud rim.
    high += min(body.x, 0.008) * (hidden - more.y);

    var colour = mix(thing.paint.rgb, mineral_albedo(kinds, 0.) * (1. + 0.12 * clods.w + 0.10 * lumps.w * mid), hidden);
    let dark = mix(vec3f(1.), vec3f(0.41, 0.37, 0.34), clamp(body.z, 0., 1.));
    colour = mix(colour, colour * dark, hidden);
    var rough = mix(thing.paint.w, 0.93, hidden);
    var metal = max(thing.size.z, 0.) * (1. - hidden);
    // Permanent reentry heat marks and exhaust soot sit on the skin beneath snow and water.
    let sear = clamp(more.w, 0., 1.);
    let soot = clamp(more.z, 0., 1.);
    let scorch = max(sear, soot);
    if sear > 0. {
        let temper = vec3f(0.25, 0.1, 0.01) * (1. + 0.1 * clods.w);
        let char_col = vec3f(0.01, 0.01, 0.01) * (2. + clods.w);
        let burnt = mix(temper, char_col, smoothstep(0.25, 1., sear));
        let mark = sear * (1. - hidden);
        colour = mix(colour, burnt, mark);
        rough = mix(rough, 1. - 0.1, mark);
        metal *= 1. - mark;
    }
    if soot > 0. {
        let carbon = vec3f(0.01, 0.01, 0.01) * (2. + 0.5 * clods.w);
        let mask = soot * (1. - hidden);
        colour = mix(colour, carbon, mask);
        rough = mix(rough, 1. - 0.1, mask);
        metal *= 1. - mask;
    }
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
    let solid = max(max(hidden, white), scorch);
    let there = select(1., max(solid, film), over);
    if there < 0.004 { discard; }
    var m = material(clamp(colour / there, vec3f(0.), vec3f(0.95)), rough, metal, n);
    m.outer = normalize(mix(outer, n, 0.5));
    m.owner = OCCLUDERS;
    m.open = clamp(1. + 0.18 * min(0., rough_n) * hidden * smoothstep(0., 0.004, body.x), 0.6, 1.);
    m.coat = 0.9 * film;
    return CoatSurface(m, there, select(1., max(solid, 0.12 * film), over));
}

@fragment fn coat_fs(s: CoatOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let face = coat_surface(s, front);
    let light = shade_solid(face.finish, s.p, 1.);
    return select(light, vec4f(light.rgb * face.there, face.alpha), thing.size.z < 0.);
}

@fragment fn coat_gbuffer_fs(s: CoatOut, @builtin(front_facing) front: bool) -> GbufferOut {
    let face = coat_surface(s, front);
    if face.alpha < 0.5 { discard; }
    var out = gbuffer_out(face.finish, s.p, s.prev_p, s.clip.xy, coat_known(s), face.alpha);
    out.colour = vec4f(out.colour.rgb * face.there, out.colour.a);
    return out;
}

// The colour pass for a film only tints the paint below. Keep the paint's
// geometry targets, even when a drop or a veil of dust first appears.
@fragment fn coat_film_fs(s: CoatOut, @builtin(front_facing) front: bool) -> GbufferOut {
    let face = coat_surface(s, front);
    if face.alpha >= 0.5 { discard; }
    let light = shade_solid(face.finish, s.p, 1.);
    return GbufferOut(vec4f(light.rgb * face.there, face.alpha),vec2f(0.),vec4f(0.),vec4f(0.));
}

@fragment fn coat_motion_fs(s: CoatOut, @builtin(front_facing) front: bool) -> @location(0) vec2f {
    // Keep exactly the same holes in the coat as the pass that drew it.
    if coat_surface(s, front).alpha < 0.5 { discard; }
    return motion_px(s.clip.xy, s.prev_p, coat_known(s));
}
