// World pass (SPEC 7.6): point-sampled palette textures with texel-snapped
// shading, toon point lights with shadows, texel-space dither, the fog factor,
// and the debug outputs the crawl metric reads.

const NO_TEXTURE: u32 = 0xffffffffu;
const MAX_LIGHTS: u32 = 8u;
const LAYER_SIZE: f32 = 32.0;
const MAX_LOD: u32 = 5u;
const FLAG_STATIC: u32 = 1u;
// Surface flags; match FLAG_* and DITHER_SHIFT in oxel-asset's mesh.rs.
const SURFACE_CUTOUT: u32 = 1u;
const SURFACE_EMISSIVE: u32 = 2u;
const SURFACE_DITHER: u32 = 4u;
const DITHER_SHIFT: u32 = 8u;
// Matches SHADOW_SIZE in shadow.rs.
const SHADOW_SIZE: f32 = 256.0;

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
    ambient: vec4<f32>,
    // x: texel snapping on, y: mips on, z: toon bands (0 = smooth), w: light count.
    settings: vec4<u32>,
    // x: dither between bands, y: fog on.
    settings2: vec4<u32>,
    // x: fog start, y: fog end, z: fog steps.
    fog: vec4<f32>,
    // The shadow faces' view rotations, from shadow.rs's face_views.
    faces: array<mat4x4<f32>, 6>,
    lights: array<Light, 8>,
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
    // Extra `debug_mask` bits: 2 for the viewmodel (SPEC 7.1).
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

// 4x4 ordered dither thresholds, (i + 0.5) / 16 in Bayer order.
fn bayer(cell: vec2<i32>) -> f32 {
    var m = array<u32, 16>(0u, 8u, 2u, 10u, 12u, 4u, 14u, 6u, 3u, 11u, 1u, 9u, 15u, 7u, 13u, 5u);
    let i = u32(cell.x & 3) + 4u * u32(cell.y & 3);
    return (f32(m[i]) + 0.5) / 16.0;
}

// Quantizes `x` in [0, 1] to `steps` levels, dithering between the two nearest by `t`.
fn dithered_step(x: f32, steps: f32, t: f32) -> f32 {
    let scaled = x * steps;
    let low = floor(scaled);
    return (low + select(0.0, 1.0, scaled - low > t)) / steps;
}

// 1 where `p` (camera-relative, normal `n`) is lit by the light at `light`, 0 in shadow.
fn shadow(slot: u32, light: vec3<f32>, p: vec3<f32>, n: vec3<f32>) -> f32 {
    let d = p - light;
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
    let stored = textureLoad(shadow_maps, texel, i32(slot * 6u + face), 0).r;
    let dist = length(d);
    // A texel spans about 2 dist / SHADOW_SIZE; allow one and a half, more
    // where the light grazes the surface and a texel stretches along it.
    let facing = max(dot(-d / max(dist, 1e-6), n), 0.15);
    let bias = 0.02 + dist * 3.0 / SHADOW_SIZE / facing;
    return select(0.0, 1.0, dist <= stored + bias);
}

struct FragmentOut {
    // rgb: lit colour; a: fog amount.
    @location(0) lit: vec4<f32>,
    @location(1) dist: f32,
    @location(2) mask: u32,
}

@fragment
fn fs_main(in: VertexOut) -> FragmentOut {
    // Derivatives first, in uniform control flow. Fine derivatives, so every
    // driver computes them the same way.
    let duv_dx = dpdxFine(in.uv);
    let duv_dy = dpdyFine(in.uv);

    var albedo = in.color;
    var p = in.rel_pos;
    // The texel this pixel shows, for texel-space dither; untextured surfaces dither at 0.5.
    var threshold = 0.5;
    if in.layer != NO_TEXTURE {
        var lod = 0u;
        if frame.settings.y != 0u {
            let rho = max(length(duv_dx), length(duv_dy));
            lod = min(u32(max(floor(log2(max(rho, 1e-6)) + 0.5), 0.0)), MAX_LOD);
        }
        // The centre of the texel (at that mip) this pixel shows. Layers hold
        // their texture tiled, so layer texels are texture texels at every mip.
        let cell = f32(1u << lod);
        let texel_cell = floor(in.uv / cell);
        let center = (texel_cell + 0.5) * cell;
        let texel = textureSampleLevel(textures, point_repeat, center / LAYER_SIZE, in.layer, f32(lod));
        threshold = bayer(vec2<i32>(texel_cell));
        if (in.surface & SURFACE_CUTOUT) != 0u && texel.a < 0.5 {
            discard;
        }
        if (in.surface & SURFACE_DITHER) != 0u {
            let coverage = f32((in.surface >> DITHER_SHIFT) & 15u) / 16.0;
            if threshold >= coverage {
                discard;
            }
        }
        // Instance fade: drawn on (16 - fade) of 16 texels.
        if in.fade > 0u && threshold >= f32(16u - min(in.fade, 16u)) / 16.0 {
            discard;
        }
        albedo *= texel.rgb;
        if frame.settings.x != 0u {
            // Light the texel's centre, so lighting is constant across each texel.
            let d = center - in.uv;
            p = in.rel_pos + in.tangent * d.x + in.bitangent * d.y;
        }
    }

    let n = normalize(in.normal);
    var light = frame.ambient.rgb;
    let bands = f32(frame.settings.z);
    for (var i = 0u; i < min(frame.settings.w, MAX_LIGHTS); i++) {
        let l = frame.lights[i];
        let to_light = l.pos_radius.xyz - p;
        let dist = length(to_light);
        let r = l.pos_radius.w;
        let fall = clamp(1.0 - (dist / r) * (dist / r), 0.0, 1.0);
        var amount = fall * fall * max(dot(n, to_light / max(dist, 1e-6)), 0.0);
        if l.color.w >= 0.0 && amount > 0.0 {
            amount *= shadow(u32(l.color.w), l.pos_radius.xyz, p, n);
        }
        // Round to the nearest of `bands` lit levels (k / bands, k = 1..bands) or
        // unlit, optionally dithering between the two nearest per texel.
        if bands > 0.0 {
            if frame.settings2.x != 0u {
                amount = dithered_step(amount, bands, threshold);
            } else {
                amount = round(amount * bands) / bands;
            }
        }
        light += l.color.rgb * amount;
    }
    if (in.surface & SURFACE_EMISSIVE) != 0u {
        light = vec3<f32>(1.0);
    }

    var fog = 0.0;
    if frame.settings2.y != 0u {
        let span = max(frame.fog.y - frame.fog.x, 1e-6);
        let amount = clamp((length(p) - frame.fog.x) / span, 0.0, 1.0);
        fog = dithered_step(amount, max(frame.fog.z, 1.0), threshold);
    }

    var out: FragmentOut;
    out.lit = vec4<f32>(albedo * light, fog);
    out.dist = length(in.rel_pos);
    out.mask = (in.flags & FLAG_STATIC) | in.mask;
    return out;
}
