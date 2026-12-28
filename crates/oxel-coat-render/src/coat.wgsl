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
    @location(9) plane: vec4f,   // for a tyre that the ground presses, see `Rubber`
    @location(10) other: vec4f,
    @location(11) pressed: vec4f, // how far by each, 1 if it is pressed, and its size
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
@group(1) @binding(3) var track_map: texture_2d<f32>;

/// From its middle to a corner of a thing that is turned and stands there.
fn coat_arm(a: CoatIn, layer: i32, turn: vec4f, offset: vec3f) -> vec3f {
    let own = coat_place(a.position, a.lift, a.home, layer);
    if a.pressed.z == 0. { return rotate_frame(own, turn); }
    let size = a.pressed.w;
    let tyre = Rubber(turn, vec4f(offset, size), a.plane, a.other, a.pressed.xy);
    let bent = rubber_point(tyre, a.position, rotate_frame(a.position * size, turn));
    return bent + rotate_frame(own - a.position, turn);
}
@vertex fn coat_shadow(a: CoatIn) -> @builtin(position) vec4f {
    return shadow_clip(rotate_frame(coat_place(a.position, a.lift, a.home, 0), a.turn) + a.offset);
}
fn coat_vertex(a: CoatIn) -> CoatOut {
    var o: CoatOut;
    o.p = coat_arm(a, 0, a.turn, a.offset) + a.offset;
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
    o.prev_p = coat_arm(a, 3, turn, offset.xyz) + offset.xyz;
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
    var more = textureSampleLevel(coat_maps, coat_sampler, uv, 2, 0.);  // ice, soil cover, soot cover, heat sear
    if over && body.x <= 0. && body.y <= 0. && body.w <= 0. && more.x <= 0. && more.y <= 0. && more.z <= 0. && more.w <= 0. {
        discard;
    }
    var soil = textureSampleLevel(coat_maps, coat_sampler, uv, 1, 0.);  // shares of the area by mineral
    let near = 1. - smoothstep(0.0015, 0.006, pixel);
    let mid = 1. - smoothstep(0.018, 0.075, pixel);

    // Reconstruct thickness, water and wetness smoothly with a 4-tap rotated bilinear kernel
    // (RGSS offsets <= 0.44 texel so every tap stays strictly inside the 1-texel chart alias
    // border). Unlike cubic Hermite weights, shifted bilinear taps have no flat texel plateaus
    // and no C0/C1 seams at cell edges, turning the 2 cm grid into an isotropic continuous field.
    let edge = (body.x > 0. && body.x < 0.004) || (body.w > 0. && body.w < 0.98);
    if mid > 0. && edge {
        let t = thing.size.xy;
        let b0 = textureSampleLevel(coat_maps, coat_sampler, uv + vec2f(0.44, 0.18) * t, 0, 0.);
        let b1 = textureSampleLevel(coat_maps, coat_sampler, uv + vec2f(-0.18, 0.44) * t, 0, 0.);
        let b2 = textureSampleLevel(coat_maps, coat_sampler, uv + vec2f(-0.44, -0.18) * t, 0, 0.);
        let b3 = textureSampleLevel(coat_maps, coat_sampler, uv + vec2f(0.18, -0.44) * t, 0, 0.);

        let deep_t = 0.25 * (b0.x + b1.x + b2.x + b3.x);
        let water_t = 0.25 * (b0.y + b1.y + b2.y + b3.y);
        let snow_t = 0.25 * (b0.w + b1.w + b2.w + b3.w);

        // Thickness-weighted wetness keeps wet mud dark and glossy right to its height-blended edge.
        let tw0 = b0.x + 1e-6;
        let tw1 = b1.x + 1e-6;
        let tw2 = b2.x + 1e-6;
        let tw3 = b3.x + 1e-6;
        let wet_t = (b0.z * tw0 + b1.z * tw1 + b2.z * tw2 + b3.z * tw3) / (tw0 + tw1 + tw2 + tw3);

        body.x = mix(body.x, deep_t, mid);
        body.y = mix(body.y, water_t, mid);
        body.z = mix(body.z, wet_t, mid);
        body.w = mix(body.w, snow_t, mid);
    }

    // Gently domain-warped, rotated 3D object-space mud height texture so splatter outlines form
    // smooth rounded clods and droplets instead of texel squares or scratchy shear filaments.
    let warp = coat_noise(s.own, 0.055, 11.).xyz * 0.007;
    let warped = s.own + warp;
    // Rotate octaves by distinct angles so the 3D noise lattice never aligns with panel axes.
    let q_macro = vec3f(
        0.866 * warped.x - 0.5 * warped.y,
        0.5 * warped.x + 0.866 * warped.y,
        warped.z,
    );
    let q_clod = vec3f(
        warped.x,
        0.707 * warped.y - 0.707 * warped.z,
        0.707 * warped.y + 0.707 * warped.z,
    );
    let q_speck = vec3f(
        0.809 * warped.x + 0.588 * warped.z,
        warped.y,
        -0.588 * warped.x + 0.809 * warped.z,
    );
    let macro_n = coat_noise(q_macro, 0.042, 17.);
    let clods = coat_noise(q_clod, 0.017, 3.);
    let specks = select(vec4f(0.), coat_noise(q_speck, 0.0065, 29.), mid > 0.);
    let grit = select(vec4f(0.), coat_noise(s.own, 0.0032, 31.), near > 0.);
    let rough_n = 0.62 * clods.w * mid + 0.66 * macro_n.w + 0.42 * grit.w * near;
    let edge_n = 0.85 * macro_n.w + 0.65 * clods.w * mid + 0.35 * grit.w * near;

    // Separate soil thickness when snow or ice shares the same texel.
    let soil_share = select(
        1.,
        more.y / max(more.y + body.w + min(more.x, 1.), 1e-5),
        body.w > 0. || more.x > 0.,
    );
    let soil_deep = body.x * soil_share;

    // Height blending for mud: compare smoothly reconstructed thickness against the rounded mud
    // height texture so thin splatter breaks into round specks and thick patches form crisp rounded
    // rims. Genuine dry dust (< 0.05 mm and dry) stays a smooth translucent veil without bleeding
    // square halos around wet mud splats.
    let dry_dust = (1. - smoothstep(0.00003, 0.00010, soil_deep)) * (1. - smoothstep(0.05, 0.25, body.z));
    let crumbs = 1. - dry_dust;
    let thick_h = 1. - exp(-soil_deep * 1200.);
    let mud_grain = clamp(0.5 + 0.30 * (0.48 * macro_n.w + 0.36 * clods.w + 0.16 * specks.w), 0., 1.);
    let grain_amp = 0.62 * smoothstep(0.00002, 0.00012, soil_deep);
    let mud_excess = thick_h + grain_amp * mud_grain - 0.56;
    let aa = max(fwidth(mud_excess), 0.014);
    let mud_mask = smoothstep(0., aa * 1.4, mud_excess);
    let veil = coat_cover(clamp(more.y, 0., 1.), rough_n, 0.12);
    let hidden = mix(veil, mud_mask, crumbs * mid);
    let white = coat_cover(clamp(body.w, 0., 1.), -0.55 * edge_n, 0.65 * mid);
    let kinds = soil / max(1e-5, dot(soil, vec4f(1.)));
    let firm = 1. - 0.65 * body.z;
    let above = max(mud_excess, 0.);
    let bevel = above / (0.10 + above);
    // Keep clean paint strictly flat (`high == 0`) wherever neither mud nor dust covers it.
    var high = soil_deep * mix(veil, bevel, crumbs * mid);
    // Its face is as lumpy as it is thick, and slurry is smooth.
    high += min(soil_deep, 0.02) * bevel * (0.26 * clods.w + 0.22 * macro_n.w * mid) * firm;
    high += min(soil_deep, 0.004) * bevel * 0.14 * grit.w * near * firm * (0.4 + kinds.x + kinds.y);
    // The rounded rim of a mud clod rises steeply from the height-blended boundary for a 3D bevel normal.
    high += min(soil_deep, 0.006) * bevel * 0.35 * crumbs * mid;

    var colour = mix(thing.paint.rgb, mineral_albedo(kinds, 0.) * (1. + 0.12 * macro_n.w + 0.10 * clods.w * mid), hidden);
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
    var film = hidden * smoothstep(0.68, 0.98, body.z);
    if white > 0. {
        colour = mix(colour, FRESH_SNOW * mix(1., 0.82, clamp(body.z, 0., 1.)), white);
        rough = mix(rough, 0.86, white);
        metal *= 1. - white;
        film *= 1. - white;
        high += white * 0.0015 * (clods.w * mid + 0.4 * grit.w * near);
    }
    if more.x > 0. {
        // Ice of a millimetre is clear, thicker or with air in it is white.
        let ice = 1. - exp(-more.x * 1.5);
        colour = mix(colour, vec3f(0.55, 0.60, 0.63), 0.35 * ice);
        rough = mix(rough, 0.14, ice * (1. - white));
        film = max(film, 0.8 * ice * (1. - white));
        high += 0.0006 * ice * (clods.w * mid + macro_n.w);
    }
    // Water on top, metres. Keep free water carried by wet mud inside the mud outline so it does
    // not cast a square wet halo onto clean neighbouring paint, while rain on clean paint stays intact.
    let water = max(body.y, 0.) * 1e-3 * mix(1., hidden, smoothstep(0.000005, 0.00004, soil_deep));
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
        rough = mix(rough, mix(0.1, 0.34, hidden), covers);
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
    if there < 0.015 { discard; }
    var m = material(clamp(colour / max(there, 0.06), vec3f(0.), vec3f(0.95)), rough, metal, n);
    m.outer = normalize(mix(outer, n, 0.5));
    m.owner = OCCLUDERS;
    m.open = clamp(1. + 0.18 * min(0., rough_n) * hidden * smoothstep(0., 0.004, soil_deep), 0.6, 1.);
    m.coat = mix(0.85, 0.22, hidden) * film;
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
