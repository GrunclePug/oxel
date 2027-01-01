// Rocks, signs and benches: many copies of a few textured shapes. Where each stands lies
// on the card, and only one that moves is written again.
struct Thing {
    turn: vec4f,
    place: vec4f,     // from the base of all things, and its size
    was_turn: vec4f,  // the same a frame ago
    was_place: vec4f,
    ground: vec4f,    // normal of the ground around it, and how far its origin is below that, m
    soil: vec4f,      // shares of the loose soil there, as in `mineral_albedo`
    more: vec4f,      // share of asphalt, moisture, level of the water over its origin, radius, m
    size: vec4f,      // how high it is, m
}
struct Things {
    base: vec4f,      // of all of them in the scene, and snow on their level tops, kg/m2
    fades: vec4f,     // pixels across a thing where the next detail takes over, twice, where the
                      // last one goes, and the factor to both sides over which that happens
    lens: vec4f,      // metres that a pixel covers a metre away
}
@group(1) @binding(0) var<uniform> all_things: Things;
@group(1) @binding(1) var<storage,read> things: array<Thing>;
@group(1) @binding(2) var thing_base: texture_2d<f32>;  // colour, roughness
@group(1) @binding(3) var thing_fine: texture_2d<f32>;  // normal along u and up, occlusion, metal
@group(1) @binding(4) var thing_tile: sampler;

struct ThingIn {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) colour: vec4f, // and 0 where bare material has that colour, without the texture
    @location(4) id: u32,     // which thing, and from bit 24 and 26 on the `fades` where this detail
                              // begins, or 3, and where it ends
}
struct ThingOut {
    @builtin(position) clip: vec4f,
    @location(0) p: vec3f,
    // Slivers narrower than a pixel must not extrapolate past their edge.
    @location(1) @interpolate(perspective,centroid) normal: vec3f,
    @location(2) @interpolate(perspective,centroid) uv: vec2f,
    @location(3) @interpolate(perspective,centroid) colour: vec4f,
    @location(4) own: vec3f,  // in metres in its own axes
    @location(5) @interpolate(flat) id: u32,
    @location(6) @interpolate(flat) shown: vec2f, // which part of the samples it has
    @location(7) was: vec3f,
}
fn thing_at(position: vec3f, turn: vec4f, place: vec4f) -> vec3f {
    return rotate_frame(position * place.w, turn) + place.xyz + all_things.base.xyz;
}
/// How much of a detail and all finer ones has gone where it is so many pixels wide.
fn thing_gone(pixels: f32, until: f32) -> f32 {
    return smoothstep(-1., 1., log(until / max(pixels, 1e-3)) / log(all_things.fades.w));
}
@vertex fn thing_shadow(a: ThingIn) -> @builtin(position) vec4f {
    let own = things[a.id & 0xffffffu];
    return shadow_clip(thing_at(a.position, own.turn, own.place));
}
@vertex fn thing_vs(a: ThingIn) -> ThingOut {
    let own = things[a.id & 0xffffffu];
    var o: ThingOut;
    o.p = thing_at(a.position, own.turn, own.place);
    o.clip = frame.view_proj * vec4f(o.p, 1.);
    o.normal = rotate_frame(a.normal, own.turn);
    o.uv = a.uv;
    o.colour = a.colour;
    o.own = a.position * own.place.w;
    o.id = a.id & 0xffffffu;
    o.was = thing_at(a.position, own.was_turn, own.was_place);
    // `Props::pixels` has the same.
    let at = own.place.xyz + all_things.base.xyz;
    let depth = max((frame.view_proj * vec4f(at, 1.)).w, 0.1);
    let stretch = max(distance(at, frame.eye.xyz), depth) / depth;
    let pixels = 2. * own.more.w * stretch / (all_things.lens.x * depth);
    // It has those samples that finer details have given up and it has not yet.
    let begins = (a.id >> 24u) & 3u;
    o.shown = vec2f(thing_gone(pixels, all_things.fades[(a.id >> 26u) & 3u]), 1.);
    if begins < 3u { o.shown.y = thing_gone(pixels, all_things.fades[begins]); }
    return o;
}
/// Evenly spread over neighbouring pixels (Jimenez 2014, interleaved gradient noise).
fn thing_dice(pixel: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(floor(pixel), vec2f(0.06711056, 0.00583715))));
}
fn thing_samples(clip: vec2f, shown: vec2f) -> u32 {
    let dice = thing_dice(clip);
    var mask = 0u;
    for (var i = 0u; i < 4u; i++) {
        let own = (f32(i) + dice) * 0.25;
        if own >= shown.x && own < shown.y { mask |= 1u << i; }
    }
    return mask;
}
fn thing_hash(at: vec3f) -> f32 {
    var h = bitcast<vec3u>(vec3i(at)) * vec3u(1597334677u, 3812015801u, 2798796415u);
    let q = (h.x ^ h.y ^ h.z) * 1597334677u;
    return f32((q ^ (q >> 15u)) * 2654435769u) / 4294967296.;
}
/// Smooth, from 0 to 1, with bumps one wide.
fn thing_noise(at: vec3f) -> f32 {
    let home = floor(at);
    let t = at - home;
    let s = t * t * (3. - 2. * t);
    var sum = 0.;
    for (var i = 0u; i < 8u; i++) {
        let to = vec3f(f32(i & 1u), f32((i >> 1u) & 1u), f32(i >> 2u));
        let share = mix(1. - s, s, to);
        sum += share.x * share.y * share.z * thing_hash(home + to);
    }
    return sum;
}
fn thing_material(s: ThingOut, front: bool) -> Material {
    let own = things[s.id];
    let base = textureSample(thing_base, thing_tile, s.uv);
    let fine = textureSample(thing_fine, thing_tile, s.uv);
    let du = dpdx(s.uv);
    let dv = dpdy(s.uv);
    let dx = dpdx(s.p);
    let dy = dpdy(s.p);
    var n = normalize(s.normal);
    if !front && dot(n, frame.eye.xyz - s.p) < 0. { n = -n; }
    let outer = n;
    let det = du.x * dv.y - du.y * dv.x;
    if abs(det) > 1e-14 {
        // glTF counts v down and the green of a normal map up.
        let t = normalize((dx * dv.y - dy * du.y) * sign(det));
        let b = normalize((dy * du.x - dx * dv.x) * sign(det));
        let bump = fine.xy * 2. - 1.;
        let up = sqrt(max(1. - dot(bump, bump), 0.04));
        n = normalize(outer * up + t * bump.x - b * bump.y);
    }
    let bare = 1. - s.colour.a;
    n = normalize(mix(n, outer, bare));
    var albedo = mix(base.rgb, vec3f(1.), bare) * s.colour.rgb;
    var rough = mix(max(base.a, 0.06), 0.9, bare);
    var metal = fine.a * (1. - bare);
    var open = mix(1., fine.b, 0.8 * (1. - bare));

    // What rain has splashed up and roots and hands have rubbed in. It ends in tongues, not
    // in a line, and keeps to hollows. Moss grows over it.
    let arm = s.p - own.place.xyz - all_things.base.xyz;
    let high = dot(own.ground.xyz, arm) - own.ground.w;
    let noise = 0.6 * thing_noise(s.own * 9.) + 0.4 * thing_noise(s.own * 31.);
    // Low things such as a kerb would be all dirt.
    let band = clamp(min(0.09 * own.more.w, 0.2 * own.size.x), 0.012, 0.11);
    let green = smoothstep(0.01, 0.05, albedo.g - max(albedo.r, albedo.b)) * smoothstep(0.1, 0.6, outer.y);
    let splash = 1. - smoothstep(0.15, 1.9, high / (band * (0.35 + 1.6 * noise)));
    let deep = 1. - smoothstep(0., 0.9 * band, high);
    let dirt = max(0.82 * splash * (0.55 + 0.45 * noise), 0.9 * deep) * (1. - green);
    let damp = saturate(own.more.y * 1.4);
    var soil = mineral_albedo(own.soil / max(dot(own.soil, vec4f(1.)), 1e-6), max(damp, 0.35));
    if dot(own.soil, vec4f(1.)) < 0.01 { soil = 0.45 * albedo; }
    // On a paved place it is dust and rubber, and less of it.
    soil = mix(soil, vec3f(0.055, 0.052, 0.048), own.more.x);
    let stained = dirt * mix(1., 0.6, own.more.x);
    albedo = mix(albedo, soil, stained);
    rough = mix(rough, 0.95, stained);
    metal *= 1. - stained;
    // The ground takes half of the sky from the foot of a wall.
    let shut = mix(0.5, 0., smoothstep(0., 0.55 * own.more.w, max(high, 0.))) * (1. - 0.6 * saturate(outer.y));
    open *= 1. - shut * (1. - 0.6 * frame.prev_info.w);

    var m = material(albedo, rough, metal, n);
    m.outer = outer;
    m.open = open;
    m.owner = OCCLUDERS;
    // Waves keep a stone wet up to a hand over the water.
    let shore = 1. - smoothstep(0.02, 0.14 + 0.1 * noise, arm.y - own.more.z);
    m.wet = max(rain_on(outer.y), shore);
    m.snow = snow_hides(all_things.base.w * smoothstep(0.6, 0.85, outer.y));
    if frame.weather[2].z > 0. && outer.y > 0.6 { m.burst = 0.8; }
    return m;
}
@fragment fn thing_fs(s: ThingOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return shade_solid(thing_material(s, front), s.p, 1.);
}
struct ThingPart {
    @location(0) colour: vec4f,
    @builtin(sample_mask) samples: u32,
}
/// For one that turns into another detail. This costs the early depth test.
@fragment fn thing_part_fs(s: ThingOut, @builtin(front_facing) front: bool) -> ThingPart {
    let samples = thing_samples(s.clip.xy, s.shown);
    let light = shade_solid(thing_material(s, front), s.p, 1.);
    return ThingPart(light, samples);
}
@fragment fn thing_gbuf_fs(s: ThingOut, @builtin(front_facing) front: bool) -> GbufferOut {
    let m = thing_material(s, front);
    let dice = thing_dice(s.clip.xy);
    if dice < s.shown.x || dice >= s.shown.y { discard; }
    return gbuffer_out(m, s.p, s.was, s.clip.xy, thing_known(s.id), 1.);
}
fn thing_known(id: u32) -> bool { return things[id].was_place.w > 0.; }
