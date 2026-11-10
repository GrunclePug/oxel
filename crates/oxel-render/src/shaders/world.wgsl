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
    // x: texel snapping on, y: mips on, z: unused, w: light count.
    settings: vec4<u32>,
    faces: array<mat4x4<f32>, 6>,
    lights: array<Light, 8>,
}

// Matches `GpuShade` in look.rs.
struct Shade {
    sky: vec4<f32>,
    ground: vec4<f32>,
    // x: bounce, y: emissive radiance, z: light size (m).
    params: vec4<f32>,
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
    @builtin(position) clip: vec4<f32>,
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
    let dir = d / max(dist, 1e-6);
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

fn ggx(nh: f32, a2: f32) -> f32 {
    let k = nh * nh * (a2 - 1.0) + 1.0;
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
    let x = dist / radius;
    let w = clamp(1.0 - x * x * x * x, 0.0, 1.0);
    // Softened within about 20 cm: an emitter, not a point.
    return w * w / (dist * dist + 0.04);
}

struct FragmentOut {
    // rgb: direct light and emission.
    @location(0) lit: vec4<f32>,
    @location(1) dist: f32,
    @location(2) mask: u32,
    // rgb: indirect light, before ambient occlusion from the screen.
    @location(3) ambient: vec4<f32>,
    // xyz: geometric normal; w: distance of the shaded point (the texel's centre).
    @location(4) normal: vec4<f32>,
}

@fragment
fn fs_main(in: VertexOut) -> FragmentOut {
    // Derivatives first, in uniform control flow.
    let duv_dx = dpdxFine(in.uv);
    let duv_dy = dpdyFine(in.uv);

    let geo_n = normalize(in.normal);
    var albedo = in.color;
    var n = geo_n;
    let rough_byte = (in.surface >> ROUGHNESS_SHIFT) & 255u;
    var roughness = select(PLAIN_ROUGHNESS, f32(rough_byte) / 255.0, rough_byte != 0u);
    var metallic = f32(in.surface >> METALLIC_SHIFT) / 255.0;
    var map_ao = 1.0;
    var p = in.rel_pos;
    if in.layer != NO_TEXTURE {
        let pbr = (in.surface & SURFACE_PBR) != 0u;
        var lod = 0u;
        if frame.settings.y != 0u {
            let rho = max(length(duv_dx), length(duv_dy));
            let max_lod = select(MAX_LOD, MATERIAL_MAX_LOD, pbr);
            lod = min(u32(max(floor(log2(max(rho, 1e-6)) + 0.5), 0.0)), max_lod);
        }
        // The centre of the texel (at that mip) this pixel shows.
        let cell = f32(1u << lod);
        let texel_cell = floor(in.uv / cell);
        let center = (texel_cell + 0.5) * cell;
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
        if in.fade > 0u && threshold >= f32(16u - min(in.fade, 16u)) / 16.0 {
            discard;
        }
        if frame.settings.x != 0u {
            // Light the texel's centre, so lighting is constant across each texel.
            let d = center - in.uv;
            p = in.rel_pos + in.tangent * d.x + in.bitangent * d.y;
        }
    }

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
    let wrap = select(vec3<f32>(0.0), SKIN_WRAP, skin);
    let spec_scale = select(1.0, SKIN_SPECULAR, skin);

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
        let e = l.color.rgb * falloff(dist, l.pos_radius.w);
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
        }
        if vis <= 0.0 {
            continue;
        }
        let h = normalize(ld + v);
        let f = fresnel(f0, dot(v, h));
        let lit_nl = max(nl, 0.0);
        let spec = f * ggx(max(dot(n, h), 0.0), a2) * smith(nv, lit_nl, a2) * spec_scale;
        let kd = (vec3<f32>(1.0) - f) * diffuse_color / PI;
        // Without wrap this is nl; with it, nl eased past zero by channel.
        let diffuse_nl = max((vec3<f32>(nl) + wrap) / (vec3<f32>(1.0) + wrap), vec3<f32>(0.0));
        direct += (kd * diffuse_nl + spec * lit_nl) * e * vis;
    }
    let hemi = mix(shade.ground.rgb, shade.sky.rgb, n.y * 0.5 + 0.5);
    // Indirect specular from a dull environment: metals don't go black.
    let env_spec = f0 * (1.0 - r * 0.7);
    var indirect = (hemi + bounce) * (diffuse_color + env_spec) * map_ao;
    if (in.surface & SURFACE_EMISSIVE) != 0u {
        direct = albedo * shade.params.y;
        indirect = vec3<f32>(0.0);
    }

    var out: FragmentOut;
    out.lit = vec4<f32>(direct, 1.0);
    out.dist = length(in.rel_pos);
    out.mask = (in.flags & FLAG_STATIC) | in.mask;
    out.ambient = vec4<f32>(indirect, 1.0);
    out.normal = vec4<f32>(geo_n, length(p));
    return out;
}
