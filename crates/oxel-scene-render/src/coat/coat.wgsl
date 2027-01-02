// Any thing with what sticks to it. The texture says how thick each material lies, so
// the shape swells by that, bends the light as it does, and shows the materials of the
// ground in their own colours. Wet ones are dark and shine, and water that lies on top
// stands in drops until they meet.
struct CoatIn {
    @builtin(vertex_index) vertex: u32,
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) lift: vec3f,    // the way out that all corners at one place share
    @location(3) uv: vec2f,      // in texels
    @location(4) home: vec2f,    // where all corners at one place look up how thick it is
    @location(5) turn: vec4f,
    @location(6) offset: vec3f,
    @location(7) last_turn: vec4f,
    @location(8) last: vec4f,
    @location(12) contact: vec3f,
    @location(9) plane: vec4u,   // a pair of full precision planes or two frames of fleet supports
    @location(10) other: vec4u,
    @location(11) pressed: vec4f, // depths, mode (1 pickup, -1 fleet), size
}
struct CoatOut {
    @builtin(position) clip: vec4f,
    @location(0) p: vec3f,
    @location(1) @interpolate(perspective,centroid) normal: vec3f,
    @location(2) @interpolate(perspective,centroid) uv: vec2f,
    @location(3) @interpolate(perspective,centroid) own: vec3f,
    @location(4) prev_p: vec3f,
    @location(5) @interpolate(flat) known: f32,
    @location(6) @interpolate(flat) contact: vec3f,
    @location(7) drive: vec3f,
}
@group(1) @binding(3) var track_map: texture_2d<f32>;

/// From its middle to a corner of a thing that is turned and stands there.
fn coat_arm(a: CoatIn, layer: i32, turn: vec4f, offset: vec3f) -> vec3f {
    let own = coat_place(a.position, a.lift, a.home, layer);
    if a.pressed.z == 0. { return rotate_frame(own, turn); }
    if a.pressed.z < 0. {
        let plane = select(a.plane, a.other, layer == 3);
        let arm = pressed_arm(a.position, rotate_frame(a.position, turn), plane);
        return arm + rotate_frame(own - a.position, turn);
    }
    let size = a.pressed.w;
    let tyre = Rubber(turn, vec4f(offset, size), bitcast<vec4f>(a.plane), bitcast<vec4f>(a.other), a.pressed.xy);
    let bent = rubber_point(tyre, a.position, rotate_frame(a.position * size, turn));
    return bent + rotate_frame(own - a.position, turn);
}
@vertex fn coat_shadow(a: CoatIn) -> @builtin(position) vec4f {
    if thing.skinned > 0. {
        let bend = coat_bend(a.vertex, false);
        let pos = coat_place(bend.p, rotate_frame(a.lift, bend.turn), a.home, 0);
        return shadow_clip(pos + a.offset);
    }
    if a.pressed.z < 0. {
        let own = coat_place(a.position, a.lift, a.home, 0);
        let arm = pressed_arm(a.position, rotate_frame(a.position, a.turn), a.plane);
        return shadow_clip(arm + rotate_frame(own - a.position, a.turn) + a.offset);
    }
    return shadow_clip(rotate_frame(coat_place(a.position, a.lift, a.home, 0), a.turn) + a.offset);
}
fn coat_vertex(a: CoatIn) -> CoatOut {
    var o: CoatOut;
    var turn = a.turn;
    var position = rotate_frame(a.position, turn);
    var before = rotate_frame(a.position, a.last_turn);
    o.own = a.position;
    if thing.skinned > 0. {
        let bent = coat_bend(a.vertex, false);
        // Attached panels have different local origins. Sample the grain
        // of their mud in the one reference garment shared by the pins.
        o.own = pins[a.vertex].position;
        turn = bent.turn;
        position = bent.p;
        o.p = coat_place(position, rotate_frame(a.lift, turn), a.home, 0) + a.offset;
        if a.last.w > 0. {
            let old = coat_bend(a.vertex, true);
            before = old.p;
            o.prev_p = coat_place(before, rotate_frame(a.lift, old.turn), a.home, 3) + a.last.xyz;
        }
    } else {
        o.p = coat_arm(a, 0, turn, a.offset) + a.offset;
    }
    o.clip = frame.view_proj * vec4f(o.p, 1.);
    o.normal = rotate_frame(a.normal, turn);
    o.uv = a.uv;
    o.contact = a.contact;
    // Shear on a 0.5 mm rivulet, from the same drag coefficient as the film.
    var air = vec3f(frame.falls[7].w, 0., frame.falls[8].w);
    let dt = frame.previous_origin.w;
    if a.last.w > 0. && dt > 0.0001 {
        air -= (position + a.offset - (before + a.last.xyz)) / dt;
    }
    let drive = vec3f(0., -9.80665, 0.) + 0.0048 * length(air) * air;
    o.drive = rotate_frame(drive, vec4f(-turn.xyz, turn.w));
    return o;
}

@vertex fn coat_vs(a: CoatIn) -> CoatOut {
    return coat_vertex(a);
}
@vertex fn coat_motion_vs(a: CoatIn) -> CoatOut {
    var o = coat_vertex(a);
    if thing.skinned == 0. {
        o.prev_p = coat_arm(a, 3, a.last_turn, a.last.xyz) + a.last.xyz;
    }
    o.known = a.last.w;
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

struct Drops { cover: f32, high: f32, slope: vec2f }

// Join the caps through a rounded neck where they meet. A smooth
// maximum of their heights also gives the weights of the two slopes.
fn join_caps(a: Drops, b: Drops) -> Drops {
    let neck = max(1e-8, 0.47 * min(a.high, b.high));
    let t = clamp(0.5 + 0.5 * (b.high - a.high) / neck, 0., 1.);
    let high = mix(a.high, b.high, t) + neck * t * (1. - t);
    return Drops(a.cover + b.cover * (1. - a.cover), high, mix(a.slope, b.slope, t));
}

/// Sessile caps in object metres. Most of the water is in a few big drops.
/// The two sizes overlap. Unresolved satellites contribute to the sheen.
fn coat_drops(q: vec2f, depth: f32, pitch: f32, pixel: f32, cap: f32, salt: u32) -> Drops {
    let at = q / pitch;
    let base = floor(at);
    var d = Drops(0., 0., vec2f(0.));
    // V = pi r³ t (3+t²)/6, t = tan(theta/2) and r the wetted radius.
    let volume = depth * pitch * pitch * 1.91 / (cap * (3. + cap * cap));
    let radius = min(0.39 * pitch, pow(volume * 9., 1. / 3.));
    let side = vec2f(sign(fract(at) - 0.5));
    for (var k = 0; k < 4; k++) {
        let cell = base + side * vec2f(f32(k & 1), f32(k >> 1));
        let c = vec2u(vec2i(cell));
        let dice = fall_dice(c.x * 0x1f123bb5u + c.y * 0x9e3779b9u + salt);
        let r = radius * exp2(5.8 * (dice.z - 1.));
        let delta = (at - cell - 0.25 - 0.5 * dice.xy) * pitch;
        let off = length(delta);
        let edge = max(0.62 * pixel, 0.09 * r);
        let cover = (1. - smoothstep(r - edge, r + edge, off)) * smoothstep(0.18 * pixel, 0.93 * pixel, r);
        let x = max(0., 1. - (off * off) / (r * r + 1e-15));
        let h = cap * r * mix(x, sqrt(x), smoothstep(0.3, 1., cap));
        if cover > 0. {
            // An analytic slope avoids bright 2x2 derivative blocks on
            // curved drops. The normal flattens as the cap falls below a pixel.
            let curvature = mix(2., inverseSqrt(max(0.17, x)), smoothstep(0.3, 1., cap));
            let slope = (-cap * curvature * cover * smoothstep(0.5, 2., r / pixel) / r) * delta;
            d = join_caps(d, Drops(cover, h * cover, slope));
        }
    }
    return d;
}

/// A winding track grows downhill behind its head. Each track starts at
/// a fixed point on the panel. A change of wind can bend the end, without
/// sliding the whole pattern over the surface.
fn coat_streaks(q: vec2f, pull: vec2f, excess: f32, cap: f32, pixel: f32) -> Drops {
    let force = length(pull);
    let dir = pull / max(force, 0.001);
    let side = vec2f(-dir.y, dir.x);
    let drawn = smoothstep(0.9, 6., force);
    // Compare the resolved amount with what this finish can hold under
    // the current pull. A patch that has stopped leaves its old tracks.
    let held = excess * sqrt(force / 9.80665);
    let slides = smoothstep(1., 1.36, held);
    let pitch = 0.04;
    let at = q / pitch;
    let turn = sign(fract(at) - 0.5);
    var drops = Drops(0., 0., vec2f(0.));
    for (var k = 0; k < 4; k++) {
        let cell = floor(at) + turn * vec2f(f32(k & 1), f32(k >> 1));
        let c = vec2u(vec2i(cell));
        let dice = fall_dice(c.x * 0x94d049bbu + c.y * 0x65d200ceu);
        let offset = (at - cell - 0.25 - 0.5 * dice.xy) * pitch;
        let span = 0.017 + 0.034 * dice.z;
        let along = dot(offset, dir) / span + 0.5;
        let phase = fract(frame.settings.z * (0.71 + 1.1 * dice.x) + dice.y);
        let head = phase;
        let bends = sin(9. * along + 6. * dice.x);
        let across = dot(offset, side) + 0.00066 * bends + 0.00029 * sin(15. * along + 6. * dice.y);
        // A fresh passage darkens the old trail. Fade the width behind it,
        // so neither the track nor the head snaps at the next cycle.
        let age = fract(phase - along);
        let wake = smoothstep(0., 0.08, age) * (1. - smoothstep(0.25, 1., age));
        let tail = smoothstep(-0.06, 0.16, along) * (1. - smoothstep(0.78, 1., along));
        let trail = mix(0.66, 0.79 + 0.21 * wake, slides);
        let width = (0.0008 + 0.0015 * dice.z) * mix(0.67, 1., trail);
        let veil = 1. - smoothstep(width - pixel * 0.6, width + pixel * 0.6, abs(across));
        let rad = 0.00105 + 0.00195 * dice.z;
        let x = vec2f(across, 0.75 * span * (along - head)) / rad;
        let bulb = max(0., 1. - dot(x, x));
        let strength = drawn * smoothstep(0.28, 0.99, held) * smoothstep(0.22, 0.77, dice.z);
        let flow = strength * slides * smoothstep(0., 0.14, phase) * (1. - smoothstep(0.8, 1., phase));
        let ridge = flow * sqrt(bulb);
        let mark = strength * tail * veil * trail;
        let height = 0.00022 * mark + cap * rad * 0.55 * ridge;
        if height > drops.high {
            let cap_slope = -(side * x.x + 0.75 * dir * x.y) * (cap * 0.55 * flow * inverseSqrt(max(bulb, 0.17)));
            let tail_slope = -side * clamp(across / width, -1., 1.) * 0.83 * mark;
            drops.slope = mix(tail_slope, cap_slope, smoothstep(0., 0.21, ridge));
            drops.high = height;
        }
        drops.cover = max(drops.cover, max(mark, ridge));
    }
    return drops;
}

struct CoatSurface {
    finish: Material,
    there: f32,
    alpha: f32,
    clear: f32,
    reflection: f32,
    spread: f32,
}
fn coat_surface(s: CoatOut, front: bool) -> CoatSurface {
    let over = thing.size.z < 0.;
    let uv = s.uv * thing.size.xy;
    let range = distance(s.p, frame.eye.xyz);
    let pixel = max(length(fwidth(s.own)), 1e-5);
    // A spare tyre can share the coat of the body. Its cap ratio
    // carries the one-sided flag per triangle in that case.
    if !front && (thing.size.z == -2. || s.contact.x < 0.) { discard; }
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
    // The height of the continuous layers. Differentiate the rounded
    // clod separately using its smooth slopes, even on a thin edge.
    var high = soil_deep * veil * (1. - crumbs*mid);
    // The noise volume already contains filtered slopes. Rotate back to
    // the surface frame before projecting them onto the triangle.
    let lumps = vec3f(clods.x, 0.707*(clods.y+clods.z), 0.707*(clods.z-clods.y));
    let broad = vec3f(0.866*macro_n.x+0.5*macro_n.y, 0.866*macro_n.y-0.5*macro_n.x, macro_n.z);
    // Its face is as lumpy as it is thick, and slurry is smooth.
    let bank = (0.26 / 0.017 * lumps + 0.22 / 0.042 * broad * mid) * min(soil_deep, 0.02);
    let sand = (0.14 / 0.0032) * grit.xyz * near * (0.4 + kinds.x + kinds.y) * min(soil_deep, 0.004);
    let flecks = vec3f(0.809*specks.x-0.588*specks.z, specks.y, 0.588*specks.x+0.809*specks.z);
    let grain = (0.48/0.042)*broad + (0.36/0.017)*lumps + (0.16/0.0065)*flecks;
    let relief = (soil_deep + min(soil_deep, 0.006) * 0.35) * crumbs * mid;
    let rim = relief * (0.10 / ((0.10 + above) * (0.10 + above)));
    let soil_slope = bevel * firm * (bank + sand) + rim * 0.30 * grain_amp * grain;
    let lift = bevel * vec2f(dpdx(relief), dpdy(relief))
        + rim * (vec2f(dpdx(thick_h), dpdy(thick_h)) + mud_grain * vec2f(dpdx(grain_amp), dpdy(grain_amp)));

    var colour = mix(thing.paint.rgb, mineral_albedo(kinds, 0.) * (1. + 0.12 * macro_n.w + 0.10 * clods.w * mid), hidden);
    let dark = mix(vec3f(1.), vec3f(0.315, 0.276, 0.241), clamp(body.z, 0., 1.));
    colour = mix(colour, colour * dark, hidden);
    let saturated = smoothstep(0.13, 0.98, body.z);
    var rough = mix(thing.paint.w, mix(0.93, 0.355, saturated), hidden);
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
    // Water on top, in metres. A splash confined to mud follows its outline.
    let water = max(body.y, 0.) * 1e-3 * mix(1., hidden, smoothstep(0.000005, 0.00004, soil_deep));
    let along_x=dpdx(s.own);
    let along_y=dpdy(s.own);
    let own_n = cross(along_x,along_y);
    var water_slope = vec3f(0.);
    let axis = abs(own_n);
    let local = own_n * inverseSqrt(max(1e-27, dot(own_n, own_n)));
    let slides = s.drive - local * dot(s.drive, local);
    var clear = 0.;
    var gloss = 0.;
    var polish = 0.;
    if water > 0. {
        // Retreat around local roughness. Thinner areas break up first.
        let open = 1. - max(hidden, white);
        let cap = abs(s.contact.x);
        let porous = s.contact.y;
        let damp = water * clamp(1. + 0.28 * clods.w * mid + 0.17 * grit.w * near, 0.23, 2.1);
        let sheet = smoothstep(0.00010, 0.0005, damp / max(cap, 0.32));
        let film_edge = smoothstep(0.000002, 0.000040, damp);
        // A film hanging below a lip draws into separate pendant drops.
        // The amount between them falls as the surface turns under.
        let hanging = smoothstep(0.12, 0.82, -normalize(s.normal).y);
        let veil_water = mix(0.43, 0.76, porous) * film_edge * (1. - 0.86 * hanging);
        var cover = 0.;
        // Principal projection in undeformed object metres. No packing seams,
        // and no dependence on where the viewer or the world origin moved.
        let seen = (1. - smoothstep(0.0024, 0.008, pixel)) * open * (1. - sheet);
        if seen > 0. {
            var q = s.own.xy;
            var drive = slides.xy;
            if axis.x > axis.y && axis.x > axis.z {
                q = s.own.yz;
                drive = slides.yz;
            } else if axis.y > axis.z {
                q = s.own.xz;
                drive = slides.xz;
            }
            let larger = coat_drops(q, 0.63 * damp, 0.0107, pixel, cap, 373u);
            var small = Drops(0., 0., vec2f(0.));
            if pixel < 0.0024 {
                let rotated = vec2f(0.8 * q.x + 0.6 * q.y, 0.8 * q.y - 0.6 * q.x);
                small = coat_drops(rotated, 0.27 * damp, 0.0025, pixel, cap, 997u);
            }
            var track = Drops(0., 0., vec2f(0.));
            if damp > 0.000015 && dot(drive, drive) > 0.81 {
                let excess = water / max(0.00001, s.contact.z);
                track = coat_streaks(q, drive, excess, cap, pixel);
            }
            small.slope = vec2f(0.8 * small.slope.x - 0.6 * small.slope.y, 0.6 * small.slope.x + 0.8 * small.slope.y);
            let beads = join_caps(larger, small);
            let runs = join_caps(beads, track);
            cover = seen * runs.cover;
            let gradient = seen * runs.slope;
            water_slope = vec3f(gradient, 0.);
            if axis.x > axis.y && axis.x > axis.z {
                water_slope = vec3f(0., gradient);
            } else if axis.y > axis.z {
                water_slope = vec3f(gradient.x, 0., gradient.y);
            }
        }
        let covers = mix(mix(veil_water, 1., cover), 1., sheet);
        // The sheet follows the resolved film. Differentiating the
        // subpixel coverage here would facet the sun highlight into quads.
        high += open * water * smoothstep(0.00010, 0.0005, water / max(cap, 0.32));
        // Most of a wetted rough surface darkens. The water-air interface
        // still shows the sky and the sun when the substrate is transparent.
        colour *= 1. - covers * mix(0.035 + 0.4 * porous, 0.22, hidden);
        film = max(film, covers);
        polish = max(sheet, cover);
        gloss = mix(0.32 + 0.45 * porous, 1., polish);
        clear = covers * open;
        rough = mix(rough, mix(0.15, 0.28, hidden), covers);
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
    let gx = lift.x + dpdx(high) + dot(water_slope + soil_slope, along_x);
    let gy = lift.y + dpdy(high) + dot(water_slope + soil_slope, along_y);
    var slope = (gx * a + gy * b) / select(det, 1e-12, abs(det) < 1e-12);
    slope *= min(1., 1.8 / max(1e-4, length(slope)));
    n = normalize(n - slope);
    if dot(n, view) < 0.02 { n = normalize(n + view * (0.02 - dot(n, view))); }

    // A clear film tints the substrate but keeps its geometry and motion.
    // Only the opaque part owns a second diffuse and specular response.
    let solid = max(max(hidden, white), scorch);
    let there = select(1., solid, over);
    if max(there, clear) < 0.01 { discard; }
    var m = material(clamp(colour / max(there, 0.06), vec3f(0.), vec3f(0.95)), rough, metal, n);
    m.outer = normalize(mix(outer, n, mix(0.5, 0.18, hidden)));
    m.owner = OCCLUDERS;
    m.open = clamp(1. + 0.18 * min(0., rough_n) * hidden * smoothstep(0., 0.004, soil_deep), 0.6, 1.);
    m.coat = mix(0.53, 0.11, hidden) * film;
    let wet = clear * (1. - there);
    // At grazing angles roughness masks the thin water between the
    // high spots. Rounded caps and a deep sheet stay in view.
    let nv = clamp(dot(n, view), 0., 1.);
    let a2 = 0.19 * (1. - polish);
    let visible = 2. * nv / max(0.001, nv + sqrt(a2 + (1. - a2) * nv * nv));
    let reflection = visible * fresnel_schlick(nv, vec3f(0.0204)).x;
    // A curved meniscus also turns light from the substrate away
    // from the eye. Keep that contrast on clear paint and glass.
    let meniscus = polish * smoothstep(0.012, 0.20, 1. - dot(n, outer));
    let absorb = mix(0.028 + 0.21 * meniscus, 0.43, s.contact.y);
    let alpha = there + wet * min(0.49, absorb + (1. - absorb) * reflection);
    return CoatSurface(m, there, alpha, wet * gloss, reflection, mix(0.038, 0.025, polish));
}

fn coat_light(face: CoatSurface, p: vec3f) -> vec4f {
    var result = vec3f(0.);
    if face.there > 0. {
        result = shade_solid(face.finish, p, 1.).rgb * face.there;
    }
    if face.clear > 0. {
        let n = face.finish.n;
        let way = reflect(normalize(p - frame.eye.xyz), n);
        let sky = sky_smeared(p, way, face.spread);
        // Water has about half the reflectance of the varnish in film_sun.
        let sun = film_sun(n, p, sun_on(face.finish, p), 0.105);
        result += face.clear * (face.reflection * sky + 0.51 * sun);
    }
    return vec4f(result, face.alpha);
}

@fragment fn coat_fs(s: CoatOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return coat_light(coat_surface(s, front), s.p);
}

@fragment fn coat_glass_fs(s: CoatOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return veiled_pane(s.p, coat_light(coat_surface(s, front), s.p));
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
    return GbufferOut(coat_light(face, s.p), vec2f(0.), vec4f(0.), vec4f(0.), vec4f(0.));
}

@fragment fn coat_motion_fs(s: CoatOut, @builtin(front_facing) front: bool) -> @location(0) vec2f {
    // Keep exactly the same holes in the coat as the pass that drew it.
    let alpha = coat_surface(s, front).alpha;
    if !pane_moves(s.p, alpha) { discard; }
    return motion_px(s.clip.xy, s.prev_p, coat_known(s));
}
