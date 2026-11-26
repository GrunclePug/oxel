// The world pass (SPEC 7.6, docs/look.md): physically based light on
// material maps, text textures and flat colours, evaluated at texel centres
// from each texel's own normal, roughness and metalness, with soft shadows.
// Writes HDR direct light, the indirect light (for the composite's ambient
// occlusion), the normal and texel distance, and the debug outputs the crawl
// metric reads. skin.wgsl and world_skin.wgsl append to it.

const NO_TEXTURE: u32 = 0xffffffffu;
const MAX_LIGHTS: u32 = 8u;
const LAYER_SIZE: f32 = 32.0;
const MAX_LOD: u32 = 5u;
// Matches MATERIAL_SIZE and MATERIAL_MIPS in oxel-asset's pbr.rs.
const MATERIAL_SIZE: f32 = 512.0;
const MATERIAL_MAX_LOD: u32 = 9u;
const FLAG_STATIC: u32 = 1u;
// Surface flags; match FLAG_* and DITHER_SHIFT in oxel-asset's mesh.rs.
const SURFACE_CUTOUT: u32 = 1u;
const SURFACE_EMISSIVE: u32 = 2u;
const SURFACE_DITHER: u32 = 4u;
const SURFACE_PBR: u32 = 8u;
const SURFACE_SKIN: u32 = 16u;
const SURFACE_FOLIAGE: u32 = 32u;
// Renderer-private visual LOD flag; foliage shadow proxies never carry it.
const FLAG_INCOMING: u32 = 1u << 30u;
// How far skin's diffuse light wraps past the terminator, per channel (as a
// cosine), and its specular's scale (docs/bodies.md).
const SKIN_WRAP: vec3<f32> = vec3<f32>(0.45, 0.2, 0.1);
const SKIN_SPECULAR: f32 = 0.7;
const DITHER_SHIFT: u32 = 8u;
const ROUGHNESS_SHIFT: u32 = 16u;
const METALLIC_SHIFT: u32 = 24u;
// Matches SHADOW_SIZE in shadow.rs.
const SHADOW_SIZE: f32 = 256.0;
const PI: f32 = 3.14159265;
// Roughness of surfaces without maps whose roughness byte is 0 (the default).
const PLAIN_ROUGHNESS: f32 = 0.6;
const SHADOW_TAPS: u32 = 16u;
const BLOCKER_TAPS: u32 = 8u;

// Matches `GpuLight` in renderer.rs.
struct Light {
    // xyz: camera-relative position; w: radius.
    pos_radius: vec4<f32>,
    // rgb: colour times intensity; w: shadow slot, or -1.
    color: vec4<f32>,
}

// Matches `GpuFrame` in renderer.rs.
struct Frame {
    clip_from_rel: mat4x4<f32>,
    // x: texel snapping on, y: mips on, z: parallax on, w: light count.
    settings: vec4<u32>,
    faces: array<mat4x4<f32>, 6>,
    lights: array<Light, 8>,
    // xyz: toward the key light (sun or moon); w: 1 outdoors.
    sun_dir: vec4<f32>,
    // rgb: the key light at the ground; w: 1 when it casts shadows here.
    sun_color: vec4<f32>,
    // The cascades' light frame: across, up and along the light.
    sun_right: vec4<f32>,
    sun_up: vec4<f32>,
    sun_along: vec4<f32>,
    // xyz: camera-relative centre; w: half-width (m).
    cascades: array<vec4<f32>, 4>,
    // x: tangent of the sun's angular radius; y: focal length in canvas
    // pixels; z: sun elevation (y component); w: shared shadow depth reach.
    sun_params: vec4<f32>,
    sun_debug: vec4<u32>,
    foliage_columns: array<vec4<u32>, 16>,
}

// Matches `GpuShade` in look.rs.
struct Shade {
    sky: vec4<f32>,
    ground: vec4<f32>,
    // x: bounce, y: emissive radiance, z: light size (m), w: sky light on.
    params: vec4<f32>,
    // The sky's irradiance as order-2 spherical harmonics (sky.rs).
    sh: array<vec4<f32>, 9>,
}

// Matches `GpuInstance` in renderer.rs.
struct InstanceData {
    rel_from_model: mat4x4<f32>,
    // x: flags, y: fade, z: first joint, w: extra debug_mask bits.
    params: vec4<u32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> instances: array<InstanceData>;
@group(0) @binding(2) var textures: texture_2d_array<f32>;
@group(0) @binding(3) var point_repeat: sampler;
@group(0) @binding(4) var shadow_maps: texture_2d_array<f32>;
@group(0) @binding(6) var base_maps: texture_2d_array<f32>;
@group(0) @binding(7) var surface_maps: texture_2d_array<f32>;
@group(0) @binding(8) var<uniform> shade: Shade;
@group(0) @binding(9) var sky_view: texture_2d<f32>;
@group(0) @binding(10) var sun_maps: texture_2d_array<f32>;
// Per map-set layer: its height map, and its depth in metres (0: none).
@group(0) @binding(11) var height_maps: texture_2d_array<f32>;
@group(0) @binding(12) var<storage, read> depths: array<f32>;

// The height (1 at the surface) of the texel at mip `lod` holding `uv`
// (mip-0 texels), for pom.wgsl.
fn pom_height(uv: vec2<f32>, layer: u32, lod: u32) -> f32 {
    return textureSampleLevel(height_maps, point_repeat, uv / MATERIAL_SIZE, layer, f32(lod)).r;
}

// Parallax fades out where the depth spans less than about a pixel, from
// POM_FADE_START canvas pixels to POM_FADE_START + POM_FADE_RANGE, so far
// walls don't alias.
const POM_FADE_START: f32 = 0.25;
const POM_FADE_RANGE: f32 = 0.75;
// The steepest view the march takes, as a cosine to the surface: below it
// the offset stops growing.
const POM_MIN_COS: f32 = 0.2;

// Match VIEW_W and VIEW_H in sky.rs, and SUN_SIZE and CASCADES in sun.rs.
const SKY_W: i32 = 64;
const SKY_H: i32 = 32;
const SUN_SIZE: f32 = 512.0;
const CASCADES: u32 = 4u;

struct VertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) tangent: vec3<f32>,
    @location(5) bitangent: vec3<f32>,
    @location(6) layer: u32,
    @location(7) surface: u32,
}

struct VertexOut {
    @builtin(position) @invariant clip: vec4<f32>,
    @location(0) rel_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) tangent: vec3<f32>,
    @location(5) bitangent: vec3<f32>,
    @location(6) @interpolate(flat) layer: u32,
    @location(7) @interpolate(flat) flags: u32,
    @location(8) @interpolate(flat) surface: u32,
    @location(9) @interpolate(flat) fade: u32,
    @location(10) @interpolate(flat) mask: u32,
}

@vertex
fn vs_main(v: VertexIn, @builtin(instance_index) index: u32) -> VertexOut {
    let inst = instances[index];
    let m = inst.rel_from_model;
    var out: VertexOut;
    let rel = (m * vec4<f32>(v.pos, 1.0)).xyz;
    out.clip = frame.clip_from_rel * vec4<f32>(rel, 1.0);
    out.rel_pos = rel;
    out.normal = normalize((m * vec4<f32>(v.normal, 0.0)).xyz);
    out.color = v.color;
    out.uv = v.uv;
    out.tangent = (m * vec4<f32>(v.tangent, 0.0)).xyz;
    out.bitangent = (m * vec4<f32>(v.bitangent, 0.0)).xyz;
    out.layer = v.layer;
    out.flags = inst.params.x;
    out.surface = v.surface;
    out.fade = inst.params.y;
    out.mask = inst.params.w;
    return out;
}

// 4x4 ordered thresholds, for cutout coverage and fades only (not shading).
fn bayer(cell: vec2<i32>) -> f32 {
    var m = array<u32, 16>(0u, 8u, 2u, 10u, 12u, 4u, 14u, 6u, 3u, 11u, 1u, 9u, 15u, 7u, 13u, 5u);
    let i = u32(cell.x & 3) + 4u * u32(cell.y & 3);
    return (f32(m[i]) + 0.5) / 16.0;
}

// Match foliage.rs: independent angular and distance coverage tests. Use
// surface texels in both passes, never screen coordinates.
fn angular_coverage(flags: u32, cell: vec2<i32>) -> bool {
    if (flags & (1u << 27u)) == 0u { return true; }
    let weight = f32((flags >> 21u) & 31u) / 16.0;
    let threshold = bayer(cell.yx + vec2<i32>(1, 2));
    return select(threshold >= weight, threshold < weight, (flags & (1u << 26u)) != 0u);
}

// The distance stored in shadow slot `slot` along direction `d` from the light.
fn stored_distance(slot: u32, d: vec3<f32>) -> f32 {
    let a = abs(d);
    var face = 0u;
    if a.x >= a.y && a.x >= a.z {
        face = select(1u, 0u, d.x > 0.0);
    } else if a.y >= a.z {
        face = select(3u, 2u, d.y > 0.0);
    } else {
        face = select(5u, 4u, d.z > 0.0);
    }
    let v = (frame.faces[face] * vec4<f32>(d, 0.0)).xyz;
    let ndc = v.xy / -v.z;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let texel = clamp(vec2<i32>(floor(uv * SHADOW_SIZE)), vec2<i32>(0), vec2<i32>(i32(SHADOW_SIZE) - 1));
    return textureLoad(shadow_maps, texel, i32(slot * 6u + face), 0).r;
}

// Tap `i` of `n` on a Vogel disk of radius 1: the same pattern everywhere,
// so a texel's shadow depends on nothing but where it is.
fn vogel(i: u32, n: u32) -> vec2<f32> {
    let r = sqrt((f32(i) + 0.5) / f32(n));
    let a = f32(i) * 2.39996323;
    return vec2<f32>(cos(a), sin(a)) * r;
}

// How far the receiver plane (through `p`, normal `n`) is from the light at
// `light` along direction `dir`, or `fallback` where the plane is edge-on.
fn plane_distance(light: vec3<f32>, p: vec3<f32>, n: vec3<f32>, dir: vec3<f32>, fallback: f32) -> f32 {
    let along = dot(dir, n);
    if along > -0.05 {
        return fallback;
    }
    return dot(p - light, n) / along;
}

// The fraction of the light at `light` (shadow slot `slot`) that reaches
// `p`: a blocker search sizes the penumbra (PCSS) from the emitter's size,
// then a filter of fixed taps in direction space, each tap on its own cube
// face, so face seams don't show.
fn soft_shadow(slot: u32, light: vec3<f32>, p: vec3<f32>, n: vec3<f32>) -> f32 {
    let d = p - light;
    let dist = length(d);
    let dir = select(n, d / max(dist, 1e-6), dist >= 1e-6);
    let facing = max(dot(-dir, n), 0.15);
    let bias = 0.02 + dist * 3.0 / SHADOW_SIZE / facing;
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(dir.y) > 0.9);
    let t = normalize(cross(up, dir));
    let b = cross(dir, t);
    // A shadow texel spans about 2 / SHADOW_SIZE radians at a face's centre.
    let texel_angle = 2.0 / SHADOW_SIZE;
    let size = shade.params.z;
    let search = clamp(size * 4.0 / max(dist, 0.05), texel_angle * 1.5, 0.3);
    // The search takes the filter pattern's even taps, so where the filter
    // spans the whole search disk their results stand and only the odd taps
    // are left to take.
    var blockers = 0.0;
    var blocker_sum = 0.0;
    for (var i = 0u; i < BLOCKER_TAPS; i++) {
        let o = vogel(2u * i, SHADOW_TAPS) * search;
        let dd = normalize(dir + t * o.x + b * o.y);
        let r = plane_distance(light, p, n, dd, dist);
        let s = stored_distance(slot, dd);
        if s + bias < r {
            blockers += 1.0;
            blocker_sum += s;
        }
    }
    if blockers == 0.0 {
        return 1.0;
    }
    let blocker = blocker_sum / blockers;
    // The penumbra's width at the receiver, as an angle seen from the light.
    let penumbra = size * (dist - blocker) / max(blocker, 0.05) / max(dist, 0.05);
    let radius = clamp(penumbra, texel_angle, search);
    var lit = 0.0;
    var first = 0u;
    var step = 1u;
    if radius == search {
        // The same taps with the same test: those not blocked are lit.
        lit = f32(BLOCKER_TAPS) - blockers;
        first = 1u;
        step = 2u;
    }
    for (var i = first; i < SHADOW_TAPS; i += step) {
        let o = vogel(i, SHADOW_TAPS) * radius;
        let dd = normalize(dir + t * o.x + b * o.y);
        let r = plane_distance(light, p, n, dd, dist);
        if r <= stored_distance(slot, dd) + bias {
            lit += 1.0;
        }
    }
    return lit / f32(SHADOW_TAPS);
}

// The stored light-space depth, corrected from the sampled texel centre
// to the requested tap position on the receiver plane.
struct SunTap {
    depth: f32,
    category: u32,
}

fn sun_stored(c: u32, xy: vec2<f32>, r: f32, slope: vec2<f32>, categories: bool) -> SunTap {
    let uv = vec2<f32>(xy.x / (2.0 * r) + 0.5, 0.5 - xy.y / (2.0 * r));
    let texel = clamp(vec2<i32>(floor(uv * SUN_SIZE)), vec2<i32>(0), vec2<i32>(i32(SUN_SIZE) - 1));
    let center = (vec2<f32>(texel) + 0.5 - 0.5 * SUN_SIZE)
        * vec2<f32>(1.0, -1.0) * (2.0 * r / SUN_SIZE);
    let value = textureLoad(sun_maps, texel, i32(c), 0).r;
    let bits = bitcast<u32>(value);
    let depth = select(value, bitcast<f32>(bits & ~7u) - SUN_CATEGORY_DEPTH_OFFSET, categories);
    return SunTap(depth - dot(slope, center - xy), select(0u, bits & 7u, categories));
}

const SUN_LAND: u32 = 0u;
const SUN_WATER: u32 = 1u;
const SUN_BED: u32 = 2u;

// xyz: position in the cascade. w: weight of the next cascade.
fn sun_cascade_sample(p: vec3<f32>, i: u32, receiver_kind: u32) -> vec4<f32> {
    let k = frame.cascades[i];
    let d = p - k.xyz;
    let q = vec3<f32>(dot(d, frame.sun_right.xyz), dot(d, frame.sun_up.xyz), dot(d, frame.sun_along.xyz));
    if receiver_kind == SUN_LAND {
        let limit = 0.92 * k.w;
        return vec4<f32>(q, select(1.0, 0.0, max(abs(q.x), abs(q.y)) < limit && q.z < limit));
    }
    let edge = max(abs(q.x), abs(q.y)) / k.w;
    if abs(q.z) >= frame.sun_params.w { return vec4<f32>(q, 1.0); }
    var blend = smoothstep(0.84, 0.92, edge);
    if receiver_kind == SUN_WATER && i + 1u < CASCADES {
        blend = max(blend, smoothstep(0.92, 1.16, q.z / k.w));
    }
    return vec4<f32>(q, blend);
}

// Dry shading retains the original down-light selection and depth bias.
// Submerged terrain uses the full projection depth across the lateral blend.
// RGB is the weighted blocker tint in caster view, or the cascade palette
// in coverage view. Alpha is filtered visibility for ordinary shading.
fn sun_sample(p: vec3<f32>, n: vec3<f32>, receiver_kind: u32, mode: u32) -> vec4<f32> {
    let reach = frame.sun_params.w;
    let uncovered = vec4<f32>(vec3<f32>(select(0.65, 0.0, mode == FOLIAGE_COLUMNS)), 1.0);
    let coverage = array<vec3<f32>, 4>(
        vec3<f32>(0.04, 0.65, 0.80), vec3<f32>(0.10, 0.65, 0.14),
        vec3<f32>(0.43, 0.15, 0.86), vec3<f32>(0.90, 0.40, 0.04),
    );
    var fine = uncovered;
    var blend = 0.0;
    var have_fine = false;
    for (var i = 0u; i < CASCADES; i++) {
        let receiver = sun_cascade_sample(p, i, receiver_kind);
        let weight = receiver.w;
        if weight >= 1.0 { continue; }
        let depth_fade = select(0.0, smoothstep(reach - 16.0, reach, abs(receiver.z)), receiver_kind != SUN_LAND);
        var sample = vec4<f32>(coverage[i], 1.0);
        if mode != SUN_COVERAGE {
            sample = sun_filter(i, receiver.xyz, frame.cascades[i].w, n, receiver_kind == SUN_BED, mode);
        }
        sample = mix(sample, uncovered, depth_fade);
        if have_fine {
            return mix(fine, sample, blend);
        }
        if weight <= 0.0 { return sample; }
        fine = sample;
        blend = weight;
        have_fine = true;
    }
    return mix(fine, uncovered, blend);
}

fn sun_visibility(p: vec3<f32>, n: vec3<f32>, receiver_kind: u32) -> f32 {
    return sun_sample(p, n, receiver_kind, 0u).w;
}

fn sun_debug_colour(p: vec3<f32>, n: vec3<f32>, receiver_kind: u32) -> vec3<f32> {
    let mode = frame.sun_debug.x;
    if mode == FOLIAGE_COLUMNS {
        let offset = bitcast<vec2<f32>>(frame.sun_debug.yz);
        let cell_pos = (p.xz + offset) / 64.0;
        let cell = vec2<i32>(floor(cell_pos)) + 16;
        var state = 0u;
        if all(cell >= vec2<i32>(0)) && all(cell < vec2<i32>(32)) {
            let index = u32(cell.x + 32 * cell.y);
            let word = frame.foliage_columns[index / 64u][(index / 16u) % 4u];
            state = (word >> (2u * (index % 16u))) & 3u;
        }
        let palette = array<vec3<f32>, 4>(
            vec3<f32>(0.08), vec3<f32>(0.06, 0.10, 0.38),
            vec3<f32>(0.35, 0.08, 0.28), vec3<f32>(0.36, 0.17, 0.04),
        );
        let edge = min(fract(cell_pos), 1.0 - fract(cell_pos));
        let grid = select(0.0, 0.10, min(edge.x, edge.y) < 0.015);
        let base = palette[state] + vec3<f32>(grid);
        if frame.sun_color.w == 0.0 { return base; }
        return base + sun_sample(p, n, receiver_kind, mode).rgb;
    }
    if frame.sun_color.w == 0.0 { return vec3<f32>(0.035); }
    let sample = sun_sample(p, n, receiver_kind, mode);
    if mode == SUN_CASTERS { return sample.rgb; }
    let fine = sun_cascade_sample(p, 0u, receiver_kind);
    let outside = max(abs(fine.x), abs(fine.y)) >= frame.cascades[0].w;
    return sample.rgb * select(0.35, 1.0, outside);
}

fn sun_shadow(p: vec3<f32>, n: vec3<f32>) -> f32 {
    return sun_visibility(p, n, SUN_LAND);
}

// RGB: cascade tint. Alpha: proximity to the nearest shadow texel edge.
fn sun_cascade_tint(p: vec3<f32>, receiver_kind: u32) -> vec4<f32> {
    if frame.sun_color.w == 0.0 { return vec4<f32>(0.0); }
    let palette = array<vec3<f32>, 4>(
        vec3<f32>(1.0, 0.18, 0.14), vec3<f32>(0.12, 1.0, 0.24),
        vec3<f32>(0.14, 0.35, 1.0), vec3<f32>(1.0, 0.64, 0.08),
    );
    var fine = vec4<f32>(0.0);
    var blend = 0.0;
    var have_fine = false;
    for (var i = 0u; i < CASCADES; i++) {
        let receiver = sun_cascade_sample(p, i, receiver_kind);
        if receiver.w >= 1.0 { continue; }
        let cell = abs(fract(receiver.xy * (SUN_SIZE / (2.0 * frame.cascades[i].w))) - 0.5);
        let tint = vec4<f32>(palette[i], smoothstep(0.35, 0.5, max(cell.x, cell.y)));
        if have_fine { return mix(fine, tint, blend); }
        if receiver.w <= 0.0 { return tint; }
        fine = tint;
        blend = receiver.w;
        have_fine = true;
    }
    return mix(fine, vec4<f32>(0.0), blend);
}

// Match the producers in shadow.wgsl, shadow_skin.wgsl and shadow_terrain.wgsl.
fn sun_caster_palette(category: u32, mode: u32) -> vec3<f32> {
    if mode == FOLIAGE_COLUMNS {
        return select(vec3<f32>(0.0), vec3<f32>(0.0, 0.72, 0.0), category == 5u);
    }
    let colors = array<vec3<f32>, 7>(
        vec3<f32>(0.65),                    // clear texel / full light
        vec3<f32>(0.95, 0.35, 0.04),       // terrain
        vec3<f32>(0.85, 0.02, 0.65),       // terrain skirt
        vec3<f32>(0.02, 0.55, 0.90),       // water
        vec3<f32>(0.92, 0.06, 0.04),       // models
        vec3<f32>(0.06, 0.78, 0.08),       // foliage
        vec3<f32>(0.36, 0.16, 0.90),       // other
    );
    return colors[min(category, 6u)];
}

fn sun_filter(c: u32, q: vec3<f32>, r: f32, n: vec3<f32>, wet: bool, mode: u32) -> vec4<f32> {
    let categories = mode == SUN_CASTERS || mode == FOLIAGE_COLUMNS;
    let clear = select(0.65, 0.0, mode == FOLIAGE_COLUMNS);
    let texel = 2.0 * r / SUN_SIZE;
    let nl = vec3<f32>(
        dot(n, frame.sun_right.xyz), dot(n, frame.sun_up.xyz), dot(n, frame.sun_along.xyz)
    );
    let facing = max(-nl.z, 0.15);
    let bias = select(texel * 1.5, 0.02, wet) / facing + 0.02;
    // How the receiver's plane recedes along the light per metre across it.
    var slope = vec2<f32>(0.0);
    if -nl.z > 0.05 {
        slope = clamp(-nl.xy / nl.z, vec2<f32>(-8.0), vec2<f32>(8.0));
    }
    // The depth comparison uses the plane at the actual tap's texel centre.
    // The remaining bias on wet receivers is measured in metres and stays
    // the same when the texels grow at the next cascade.
    let correction = select(vec2<f32>(0.0), slope, wet);
    let tan_r = frame.sun_params.x;
    // Blockers up to about 30 m above the receiver widen the search.
    let search = clamp(tan_r * 30.0, texel * 1.5, texel * 12.0);
    var blockers = 0.0;
    var blocker_sum = 0.0;
    var blocker_tint = vec3<f32>(0.0);
    for (var i = 0u; i < BLOCKER_TAPS; i++) {
        let o = vogel(2u * i, SHADOW_TAPS) * search;
        let s = sun_stored(c, q.xy + o, r, correction, categories);
        if s.depth + bias < q.z + dot(slope, o) {
            blockers += 1.0;
            blocker_sum += s.depth;
            if categories { blocker_tint += sun_caster_palette(s.category, mode); }
        }
    }
    if blockers == 0.0 {
        return vec4<f32>(vec3<f32>(clear), 1.0);
    }
    let blocker = blocker_sum / blockers;
    let radius = clamp(tan_r * (q.z - blocker), texel, search);
    var lit = 0.0;
    var tint = vec3<f32>(0.0);
    var first = 0u;
    var step = 1u;
    if radius == search {
        lit = f32(BLOCKER_TAPS) - blockers;
        tint = blocker_tint;
        first = 1u;
        step = 2u;
    }
    for (var i = first; i < SHADOW_TAPS; i += step) {
        let o = vogel(i, SHADOW_TAPS) * radius;
        let s = sun_stored(c, q.xy + o, r, correction, categories);
        if q.z + dot(slope, o) <= s.depth + bias {
            lit += 1.0;
        } else if categories {
            tint += sun_caster_palette(s.category, mode);
        }
    }
    return vec4<f32>((tint + vec3<f32>(clear) * lit) / f32(SHADOW_TAPS), lit / f32(SHADOW_TAPS));
}

fn sky_texel(x: i32, y: i32) -> vec3<f32> {
    let col = ((x % SKY_W) + SKY_W) % SKY_W;
    let row = clamp(y, 0, SKY_H - 1);
    return textureLoad(sky_view, vec2<i32>(col, row), 0).rgb;
}

// The sky's radiance toward `d`, bilinear in the sky-view table, wrapping in
// azimuth. Matches `view_uv` and `sample_view` in sky.rs.
fn sky_radiance(d: vec3<f32>) -> vec3<f32> {
    let az = atan2(d.x, -d.z);
    let el = asin(clamp(d.y, -1.0, 1.0));
    let u = az / (2.0 * PI) + 0.5;
    let s = sqrt(abs(el) / (PI / 2.0));
    let v = 0.5 + 0.5 * select(s, -s, el < 0.0);
    let fx = u * f32(SKY_W) - 0.5;
    let fy = clamp(v * f32(SKY_H) - 0.5, 0.0, f32(SKY_H - 1));
    let x0 = floor(fx);
    let y0 = floor(fy);
    let t = vec2<f32>(fx - x0, fy - y0);
    let xi = i32(x0);
    let yi = i32(y0);
    let a = mix(sky_texel(xi, yi), sky_texel(xi + 1, yi), t.x);
    let b = mix(sky_texel(xi, yi + 1), sky_texel(xi + 1, yi + 1), t.x);
    return mix(a, b, t.y);
}

// The sky's irradiance on a surface facing `n`. Matches `sh_basis` in sky.rs.
fn sky_irradiance(n: vec3<f32>) -> vec3<f32> {
    var e = shade.sh[0].rgb * 0.282095;
    e += shade.sh[1].rgb * (0.488603 * n.y);
    e += shade.sh[2].rgb * (0.488603 * n.z);
    e += shade.sh[3].rgb * (0.488603 * n.x);
    e += shade.sh[4].rgb * (1.092548 * n.x * n.y);
    e += shade.sh[5].rgb * (1.092548 * n.y * n.z);
    e += shade.sh[6].rgb * (0.315392 * (3.0 * n.z * n.z - 1.0));
    e += shade.sh[7].rgb * (1.092548 * n.x * n.z);
    e += shade.sh[8].rgb * (0.546274 * (n.x * n.x - n.y * n.y));
    return max(e, vec3<f32>(0.0));
}

fn ggx(nh: f32, a2: f32) -> f32 {
    let cosine = clamp(nh, 0.0, 1.0);
    let k = max(cosine * cosine * (a2 - 1.0) + 1.0, 1e-6);
    return a2 / (PI * k * k);
}

// Height-correlated Smith visibility (G / (4 nl nv)).
fn smith(nv: f32, nl: f32, a2: f32) -> f32 {
    let v = nl * sqrt(nv * nv * (1.0 - a2) + a2);
    let l = nv * sqrt(nl * nl * (1.0 - a2) + a2);
    return 0.5 / max(v + l, 1e-5);
}

fn fresnel(f0: vec3<f32>, vh: f32) -> vec3<f32> {
    let k = pow(1.0 - clamp(vh, 0.0, 1.0), 5.0);
    return f0 + (vec3<f32>(1.0) - f0) * k;
}

// A light's falloff: inverse square, windowed to zero at `radius`.
fn falloff(dist: f32, radius: f32) -> f32 {
    let x = clamp(dist / max(radius, 1e-6), 0.0, 1.0);
    let w = clamp(1.0 - x * x * x * x, 0.0, 1.0);
    // Softened within about 20 cm: an emitter, not a point.
    return w * w / (dist * dist + 0.04);
}

fn point_irradiance(color: vec3<f32>, dist: f32, radius: f32) -> vec3<f32> {
    let bounded = clamp(color, vec3<f32>(0.0), vec3<f32>(65504.0));
    return bounded * falloff(dist, radius);
}

fn half_vector(light: vec3<f32>, view: vec3<f32>) -> vec3<f32> {
    let h = light + view;
    return h / max(length(h), 1e-6);
}

// How many texels one pixel spans, at most, where the surface through `p`
// (camera-relative, normal `n`, metres per texel `t` along u and `b` along v)
// meets the ray from the eye: a cone one pixel across (`focal` pixels per
// radian) cuts an ellipse, longest along the view's slant. A function of the
// eye and the surface alone, not of the canvas's orientation.
// The mip is log2(rho) plus MIP_BIAS, rounded to nearest. Texels a little
// under a pixel resample past each other on a re-anchor (shimmer); a larger
// bias softens the look. Measured on lavapipe (docs/stability.md, WP-0022),
// both turns' shimmer, hall / gallery / yard, and the look's wide-view colours:
// 0: 0.100 / 0.200 / 0.247, 17,106; 0.25: 0.071 / 0.105 / 0.174, 14,519;
// 0.5: 0.058 / 0.071 / 0.137, 13,016. 0.25 is the smallest that holds the
// rotation targets (SPEC 8.6).
const MIP_BIAS: f32 = 0.25;

fn view_footprint(p: vec3<f32>, n: vec3<f32>, t: vec3<f32>, b: vec3<f32>, focal: f32) -> f32 {
    let d = length(p);
    let v = -p / max(d, 1e-6);
    let nv = max(abs(dot(n, v)), 0.1);
    let across = d / focal;
    // The slant direction within the surface, and the one square to it.
    var m = v - n * dot(n, v);
    if dot(m, m) < 1e-8 {
        m = t;
    }
    m = normalize(m);
    let w = cross(n, m);
    // Texel coordinates of a world vector in the surface (dual basis of t, b).
    let tt = dot(t, t);
    let tb = dot(t, b);
    let bb = dot(b, b);
    let scale = max(tt * bb, 1e-30);
    let det = max(tt * bb - tb * tb, scale * 1e-4);
    let mt = dot(m, t);
    let mb = dot(m, b);
    let wt = dot(w, t);
    let wb = dot(w, b);
    let duv_m = vec2<f32>(bb * mt - tb * mb, tt * mb - tb * mt) / det;
    let duv_w = vec2<f32>(bb * wt - tb * wb, tt * wb - tb * wt) / det;
    return max(length(duv_m) * across / nv, length(duv_w) * across);
}

// The self-shadow of a parallax surface toward a light in direction `ld`
// whose angular radius has tangent `tan_size`: pom_shadow from the texel
// (centre `uv`, depth fraction `s`) the view march found, `depth` metres deep.
fn pom_light(ld: vec3<f32>, n: vec3<f32>, t: vec3<f32>, b: vec3<f32>, uv: vec2<f32>, s: f32, depth: f32, tan_size: f32, layer: u32, lod: u32) -> f32 {
    let nl = max(dot(ld, n), 0.05);
    let offs = pom_texels(ld - n * dot(ld, n), t, b) * depth / nl;
    return pom_shadow(uv, s, offs, nl / max(tan_size, 1e-4), layer, lod);
}

struct FragmentOut {
    // rgb: direct light and emission. For opaque geometry, alpha is the
    // world footprint of the shaded texel for the underwater composite.
    @location(0) lit: vec4<f32>,
    @location(1) dist: f32,
    @location(2) mask: u32,
    // rgb: indirect light, before ambient occlusion from the screen.
    @location(3) ambient: vec4<f32>,
    // xy: geometric normal, octahedral; zw: the shaded point (the texel's
    // centre) less this pixel's point, along surface_axes of that normal.
    @location(4) normal: vec4<f32>,
}

@fragment
fn fs_main(in: VertexOut) -> FragmentOut {
    return shade_world(in);
}

@fragment
@early_depth_test(force)
fn fs_foliage_shade(in: VertexOut) -> FragmentOut {
    // Coverage has already filled depth, and this pass never writes it.
    // Reject hidden leaves before lighting without sealing cutout holes.
    return shade_world(in);
}

// Match the shaded pass's eye-based mip, cutout and complementary fade.
@fragment
fn fs_foliage_depth(in: VertexOut) -> FragmentOut {
    if in.layer != NO_TEXTURE {
        let pbr = (in.surface & SURFACE_PBR) != 0u;
        var lod = 0u;
        if frame.settings.y != 0u {
            let rho = view_footprint(in.rel_pos, normalize(in.normal), in.tangent, in.bitangent, frame.sun_params.y);
            lod = min(u32(max(floor(log2(max(rho, 1e-6)) + MIP_BIAS + 0.5), 0.0)), select(MAX_LOD, MATERIAL_MAX_LOD, pbr));
        }
        var uv_seen = in.uv;
        if pbr && frame.settings.z != 0u {
            let dist = length(in.rel_pos);
            let px = depths[in.layer] * frame.sun_params.y / max(dist, 1e-3);
            let depth = depths[in.layer] * clamp((px - POM_FADE_START) / POM_FADE_RANGE, 0.0, 1.0);
            let d = in.rel_pos / max(dist, 1e-6);
            let cos_v = -dot(d, normalize(in.normal));
            if depth > 0.0 && cos_v > 0.0 {
                let geo_n = normalize(in.normal);
                let offs = pom_texels(d - geo_n * dot(d, geo_n), in.tangent, in.bitangent)
                    * depth / max(cos_v, POM_MIN_COS);
                uv_seen = pom_march(in.uv, offs, in.layer, lod).xy;
            }
        }
        let cell = floor(uv_seen / f32(1u << lod));
        let center = (cell + 0.5) * f32(1u << lod);
        var alpha = 1.0;
        if pbr {
            alpha = textureSampleLevel(base_maps, point_repeat, center / MATERIAL_SIZE, in.layer, f32(lod)).a;
        } else {
            alpha = textureSampleLevel(textures, point_repeat, center / LAYER_SIZE, in.layer, f32(lod)).a;
        }
        if (in.surface & SURFACE_CUTOUT) != 0u && alpha < 0.5 { discard; }
        let threshold = bayer(vec2<i32>(cell));
        if (in.surface & SURFACE_DITHER) != 0u && threshold >= f32((in.surface >> DITHER_SHIFT) & 15u) / 16.0 { discard; }
        let coverage = f32(16u - min(in.fade, 16u)) / 16.0;
        if select(threshold >= coverage, threshold < 1.0 - coverage, (in.flags & FLAG_INCOMING) != 0u) { discard; }
        if !angular_coverage(in.flags, vec2<i32>(cell)) { discard; }
    }
    var out: FragmentOut;
    return out;
}

fn shade_world(in: VertexOut) -> FragmentOut {
    let geo_n = normalize(in.normal);
    var albedo = in.color;
    var n = geo_n;
    let rough_byte = (in.surface >> ROUGHNESS_SHIFT) & 255u;
    var roughness = select(PLAIN_ROUGHNESS, f32(rough_byte) / 255.0, rough_byte != 0u);
    var metallic = f32(in.surface >> METALLIC_SHIFT) / 255.0;
    var map_ao = 1.0;
    var p = in.rel_pos;
    var footprint = 0.0;
    // Parallax: the material's depth (faded; 0 for none), and the centre
    // and depth fraction of the texel the march found, for the self-shadow
    // march toward each light.
    var pom_depth = 0.0;
    var pom_s = 0.0;
    var pom_lod = 0u;
    var pom_uv = vec2<f32>(0.0);
    if in.layer != NO_TEXTURE {
        let pbr = (in.surface & SURFACE_PBR) != 0u;
        var lod = 0u;
        if frame.settings.y != 0u {
            // From the eye and the surface, not from screen derivatives, which
            // change with the canvas's anchor: a re-anchor would move every
            // mip boundary (docs/stability.md).
            let rho = view_footprint(in.rel_pos, geo_n, in.tangent, in.bitangent, frame.sun_params.y);
            let max_lod = select(MAX_LOD, MATERIAL_MAX_LOD, pbr);
            lod = min(u32(max(floor(log2(max(rho, 1e-6)) + MIP_BIAS + 0.5), 0.0)), max_lod);
        }
        // The texel this pixel shows: where the view ray meets the height
        // field, marched at the same mip as the shading, or the surface's
        // own texel without one.
        var uv_seen = in.uv;
        if pbr && frame.settings.z != 0u {
            let dist = length(in.rel_pos);
            let px = depths[in.layer] * frame.sun_params.y / max(dist, 1e-3);
            let depth = depths[in.layer] * clamp((px - POM_FADE_START) / POM_FADE_RANGE, 0.0, 1.0);
            let d = in.rel_pos / max(dist, 1e-6);
            let cos_v = -dot(d, geo_n);
            if depth > 0.0 && cos_v > 0.0 {
                let offs = pom_texels(d - geo_n * dot(d, geo_n), in.tangent, in.bitangent)
                    * depth / max(cos_v, POM_MIN_COS);
                let hit = pom_march(in.uv, offs, in.layer, lod);
                uv_seen = hit.xy;
                pom_depth = depth;
                pom_s = hit.z;
                pom_lod = lod;
            }
        }
        // The centre of the texel (at that mip) this pixel shows.
        let cell = f32(1u << lod);
        let texel_cell = floor(uv_seen / cell);
        let center = (texel_cell + 0.5) * cell;
        pom_uv = center;
        let threshold = bayer(vec2<i32>(texel_cell));
        if pbr {
            let uv = center / MATERIAL_SIZE;
            let base = textureSampleLevel(base_maps, point_repeat, uv, in.layer, f32(lod));
            let surf = textureSampleLevel(surface_maps, point_repeat, uv, in.layer, f32(lod));
            albedo *= base.rgb;
            if (in.surface & SURFACE_CUTOUT) != 0u {
                // The base alpha is coverage (hair, lashes), not occlusion.
                if base.a < 0.5 {
                    discard;
                }
            } else {
                map_ao = base.a;
            }
            roughness = surf.b;
            metallic = surf.a;
            // OpenGL tangent space: +x along u, +y up the image (against v).
            let xy = surf.rg * 2.0 - 1.0;
            let z = sqrt(max(1.0 - dot(xy, xy), 0.0));
            let t = normalize(in.tangent);
            let b = normalize(in.bitangent);
            n = normalize(t * xy.x - b * xy.y + geo_n * z);
        } else {
            let texel = textureSampleLevel(textures, point_repeat, center / LAYER_SIZE, in.layer, f32(lod));
            if (in.surface & SURFACE_CUTOUT) != 0u && texel.a < 0.5 {
                discard;
            }
            albedo *= texel.rgb;
        }
        if (in.surface & SURFACE_DITHER) != 0u {
            let coverage = f32((in.surface >> DITHER_SHIFT) & 15u) / 16.0;
            if threshold >= coverage {
                discard;
            }
        }
        let incoming = (in.flags & FLAG_INCOMING) != 0u;
        let coverage = f32(16u - min(in.fade, 16u)) / 16.0;
        if select(threshold >= coverage, threshold < 1.0 - coverage, incoming) {
            discard;
        }
        if !angular_coverage(in.flags, vec2<i32>(texel_cell)) { discard; }
        if frame.settings.x != 0u {
            // Light the texel's centre, so lighting is constant across each texel.
            let d = center - in.uv;
            p = in.rel_pos + in.tangent * d.x + in.bitangent * d.y;
            // A grazing UV island can have a long, almost collapsed texel.
            // Its narrow axis still sets the scale of a local fog correction.
            let u2 = dot(in.tangent, in.tangent);
            let v2 = dot(in.bitangent, in.bitangent);
            let area = cross(in.tangent, in.bitangent);
            let width2 = dot(area, area) / max(max(u2, v2), 1e-12);
            let diagonal2 = u2 + v2 + 2.0 * abs(dot(in.tangent, in.bitangent));
            footprint = cell * sqrt(min(diagonal2, 16.0 * width2));
        }
    }

    // The same texel-space material response for maps and plain surfaces.
    albedo *= 1.0 - 0.35 * shade.sky.w;
    albedo = mix(albedo, vec3<f32>(0.65, 0.72, 0.82), shade.ground.w * max(geo_n.y, 0.0) * 0.5);
    roughness = mix(roughness, 0.12, shade.sky.w * 0.8);
    let v = normalize(-p);
    let nv = max(dot(n, v), 1e-4);
    let r = clamp(roughness, 0.03, 1.0);
    let a2 = r * r * r * r;
    let diffuse_color = albedo * (1.0 - metallic);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);

    // Skin: light scattered under the surface reaches past the terminator,
    // red furthest, so diffuse light wraps by channel; its oily layer is
    // softer than plain GGX at f0 0.04.
    let skin = (in.surface & SURFACE_SKIN) != 0u;
    let foliage = (in.surface & SURFACE_FOLIAGE) != 0u;
    let foliage_only = foliage && !skin;
    let wrap = select(select(vec3<f32>(0.0), vec3<f32>(0.6), foliage), SKIN_WRAP, skin);
    let spec_scale = select(select(1.0, 0.15, foliage), SKIN_SPECULAR, skin);

    var direct = vec3<f32>(0.0);
    var bounce = vec3<f32>(0.0);
    for (var i = 0u; i < min(frame.settings.w, MAX_LIGHTS); i++) {
        let l = frame.lights[i];
        let to_light = l.pos_radius.xyz - p;
        let dist = length(to_light);
        if dist >= l.pos_radius.w {
            continue;
        }
        let ld = to_light / max(dist, 1e-6);
        let e = point_irradiance(l.color.rgb, dist, l.pos_radius.w);
        // Unshadowed, wrapped light from the surroundings the light reaches.
        bounce += e * (0.5 + 0.5 * dot(geo_n, ld)) * shade.params.x;
        let nl = dot(n, ld);
        // Back-facing to the face itself: no direct light, whatever the map
        // says, short of the skin's wrap.
        if nl <= -wrap.r || dot(geo_n, ld) <= -0.05 - wrap.r {
            continue;
        }
        var vis = 1.0;
        if l.color.w >= 0.0 {
            vis = soft_shadow(u32(l.color.w), l.pos_radius.xyz, p, geo_n);
            if pom_depth > 0.0 && vis > 0.0 {
                let tan_size = shade.params.z / max(dist, 0.05);
                vis *= pom_light(ld, geo_n, in.tangent, in.bitangent, pom_uv, pom_s, pom_depth, tan_size, in.layer, pom_lod);
            }
        }
        if vis <= 0.0 {
            continue;
        }
        let h = half_vector(ld, v);
        let f = fresnel(f0, dot(v, h));
        let lit_nl = max(nl, 0.0);
        let spec = f * ggx(max(dot(n, h), 0.0), a2) * smith(nv, lit_nl, a2) * spec_scale;
        let kd = (vec3<f32>(1.0) - f) * diffuse_color / PI;
        // Without wrap this is nl; with it, nl eased past zero by channel.
        let diffuse_nl = max((vec3<f32>(nl) + wrap) / (vec3<f32>(1.0) + wrap), vec3<f32>(0.0));
        direct += (kd * diffuse_nl + spec * lit_nl) * e * vis;
    }
    // The sun (or the moon): a directional light, shadowed by its cascades.
    if frame.sun_dir.w > 0.0 {
        let ld = frame.sun_dir.xyz;
        let nl = dot(n, ld);
        let front_lit = nl > -wrap.r && dot(geo_n, ld) > -0.05 - wrap.r;
        if front_lit || foliage_only {
            var vis = 1.0;
            if frame.sun_color.w > 0.0 {
                vis = sun_shadow(p, geo_n);
                if front_lit && pom_depth > 0.0 && vis > 0.0 {
                    vis *= pom_light(ld, geo_n, in.tangent, in.bitangent, pom_uv, pom_s, pom_depth, frame.sun_params.x, in.layer, pom_lod);
                }
            }
            if vis > 0.0 {
                if front_lit {
                    let h = half_vector(ld, v);
                    let f = fresnel(f0, dot(v, h));
                    let lit_nl = max(nl, 0.0);
                    let spec = f * ggx(max(dot(n, h), 0.0), a2) * smith(nv, lit_nl, a2) * spec_scale;
                    let kd = (vec3<f32>(1.0) - f) * diffuse_color / PI;
                    let diffuse_nl = max((vec3<f32>(nl) + wrap) / (vec3<f32>(1.0) + wrap), vec3<f32>(0.0));
                    direct += (kd * diffuse_nl + spec * lit_nl) * frame.sun_color.rgb * vis;
                }
                if foliage_only {
                    // Thin leaves, pine needles, petals, and mushroom gills transmit warm
                    // colour-saturated sunlight through backlit surfaces toward the eye.
                    let back_view = pow(max(dot(-ld, v), 0.0), 4.0);
                    let back_face = max(-nl, 0.0);
                    let trans = (0.08 + 0.28 * back_view) * back_face;
                    let leaf_tint = sqrt(max(diffuse_color, vec3<f32>(0.0))) * diffuse_color;
                    direct += (leaf_tint / PI) * vec3<f32>(1.15, 1.04, 0.72) * trans * frame.sun_color.rgb * vis;
                }
            }
        }
    }
    let hemi = mix(shade.ground.rgb, shade.sky.rgb, n.y * 0.5 + 0.5);
    // Indirect specular from a dull environment: metals don't go black.
    let env_spec = f0 * (1.0 - r * 0.7) * select(1.0, 0.15, foliage_only);
    var indirect = (hemi + bounce) * (diffuse_color + env_spec) * map_ao;
    if shade.params.w > 0.0 {
        // Light from the open sky: diffuse from its irradiance, specular
        // from its radiance in the mirror direction, dulled by roughness.
        let e_sky = sky_irradiance(n) / PI;
        let mirror = sky_radiance(reflect(-v, n));
        indirect += (e_sky * diffuse_color + mix(mirror, e_sky, r) * env_spec) * map_ao;
    }
    if (in.surface & SURFACE_EMISSIVE) != 0u {
        direct = albedo * shade.params.y;
        indirect = vec3<f32>(0.0);
    }

    var out: FragmentOut;
    out.lit = vec4<f32>(clamp(direct, vec3<f32>(0.0), vec3<f32>(65504.0)), min(footprint, 65504.0));
    out.dist = length(in.rel_pos);
    out.mask = (in.flags & FLAG_STATIC) | in.mask;
    // Alpha is the submerged terrain weight for the water cascade overlay.
    out.ambient = vec4<f32>(clamp(indirect, vec3<f32>(0.0), vec3<f32>(65504.0)), 0.0);
    // The geometric normal, octahedral and rounded to the target's halves,
    // and where the texel's centre is from this pixel's point, across that
    // normal's frame: the composite rebuilds the centre from them.
    let oct = unpack2x16float(pack2x16float(oct_encode(geo_n)));
    let axes = surface_axes(oct_decode(oct));
    let off = p - in.rel_pos;
    out.normal = vec4<f32>(oct, dot(off, axes[0]), dot(off, axes[1]));
    if show_sun_debug(frame.sun_debug.x) {
        out.lit = vec4<f32>(sun_debug_colour(p, geo_n, SUN_LAND), out.lit.a);
        out.ambient = vec4<f32>(0.0);
    }
    return out;
}

// Matches oct_decode and surface_axes in composite.wgsl.
fn sign_not_zero(v: vec2<f32>) -> vec2<f32> {
    return select(vec2<f32>(-1.0), vec2<f32>(1.0), v >= vec2<f32>(0.0));
}

fn oct_encode(n: vec3<f32>) -> vec2<f32> {
    let a = n / (abs(n.x) + abs(n.y) + abs(n.z));
    if a.z < 0.0 {
        return (vec2<f32>(1.0) - abs(a.yx)) * sign_not_zero(a.xy);
    }
    return a.xy;
}

fn oct_decode(e: vec2<f32>) -> vec3<f32> {
    var v = vec3<f32>(e, 1.0 - abs(e.x) - abs(e.y));
    if v.z < 0.0 {
        v = vec3<f32>((vec2<f32>(1.0) - abs(v.yx)) * sign_not_zero(v.xy), v.z);
    }
    return normalize(v);
}

// Two axes across a surface facing `n`, fixed by `n` alone.
fn surface_axes(n: vec3<f32>) -> array<vec3<f32>, 2> {
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.9);
    let t = normalize(cross(up, n));
    return array<vec3<f32>, 2>(t, cross(n, t));
}
