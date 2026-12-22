// Offscreen studio portrait shader: renders a skinned character (with current
// garments and bone-attached props) under neutral 3-point studio lighting into
// a cached sRGB portrait texture sampled by the UI pass.

const NO_TEXTURE: u32 = 0xffffffffu;
const LAYER_SIZE: f32 = 32.0;
const MATERIAL_SIZE: f32 = 512.0;
const SURFACE_CUTOUT: u32 = 1u;
const SURFACE_EMISSIVE: u32 = 2u;
const SURFACE_PBR: u32 = 8u;
const SURFACE_SKIN: u32 = 16u;
const ROUGHNESS_SHIFT: u32 = 16u;
const METALLIC_SHIFT: u32 = 24u;
const PLAIN_ROUGHNESS: f32 = 0.6;
const SKIN_WRAP: vec3<f32> = vec3<f32>(0.45, 0.20, 0.10);
const SKIN_SPECULAR: f32 = 0.7;
const PI: f32 = 3.14159265;

// Matches `GpuPortraitFrame` in renderer.rs.
struct PortraitFrame {
    clip_from_world: mat4x4<f32>,
    eye_pos: vec4<f32>,
}

// Matches `GpuInstance` in renderer.rs.
struct Instance {
    rel_from_model: mat4x4<f32>,
    params: vec4<u32>,
}

@group(0) @binding(0) var<uniform> frame: PortraitFrame;
@group(0) @binding(1) var<storage, read> instances: array<Instance>;
@group(0) @binding(2) var textures: texture_2d_array<f32>;
@group(0) @binding(3) var map_sampler: sampler;
@group(0) @binding(4) var base_maps: texture_2d_array<f32>;
@group(0) @binding(5) var surface_maps: texture_2d_array<f32>;
@group(0) @binding(6) var<storage, read> joints: array<mat4x4<f32>>;

// Matches `GpuVertex` in renderer.rs.
struct StaticVertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) tangent: vec3<f32>,
    @location(5) bitangent: vec3<f32>,
    @location(6) layer: u32,
    @location(7) surface: u32,
}

// Matches `GpuSkinVertex` in renderer.rs.
struct SkinVertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) joints: vec4<u32>,
    @location(4) weights: vec4<f32>,
    @location(5) surface: u32,
    @location(6) uv: vec2<f32>,
    @location(7) tangent: vec3<f32>,
    @location(8) bitangent: vec3<f32>,
    @location(9) layer: u32,
}

struct PortraitOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) tangent: vec3<f32>,
    @location(5) bitangent: vec3<f32>,
    @location(6) @interpolate(flat) layer: u32,
    @location(7) @interpolate(flat) surface: u32,
}

fn skin_matrix(base: u32, j: vec4<u32>, w: vec4<f32>) -> mat4x4<f32> {
    return joints[base + j.x] * w.x
        + joints[base + j.y] * w.y
        + joints[base + j.z] * w.z
        + joints[base + j.w] * w.w;
}

@vertex
fn vs_portrait_static(v: StaticVertexIn, @builtin(instance_index) index: u32) -> PortraitOut {
    let inst = instances[index];
    let m = inst.rel_from_model;
    var out: PortraitOut;
    let world = (m * vec4<f32>(v.pos, 1.0)).xyz;
    out.clip = frame.clip_from_world * vec4<f32>(world, 1.0);
    out.world_pos = world;
    out.normal = normalize((m * vec4<f32>(v.normal, 0.0)).xyz);
    out.color = v.color;
    out.uv = v.uv;
    out.tangent = (m * vec4<f32>(v.tangent, 0.0)).xyz;
    out.bitangent = (m * vec4<f32>(v.bitangent, 0.0)).xyz;
    out.layer = v.layer;
    out.surface = v.surface;
    return out;
}

@vertex
fn vs_portrait_skinned(v: SkinVertexIn, @builtin(instance_index) index: u32) -> PortraitOut {
    let inst = instances[index];
    let m = inst.rel_from_model * skin_matrix(inst.params.z, v.joints, v.weights);
    var out: PortraitOut;
    let world = (m * vec4<f32>(v.pos, 1.0)).xyz;
    out.clip = frame.clip_from_world * vec4<f32>(world, 1.0);
    out.world_pos = world;
    out.normal = normalize((m * vec4<f32>(v.normal, 0.0)).xyz);
    out.color = v.color;
    out.uv = v.uv;
    out.tangent = (m * vec4<f32>(v.tangent, 0.0)).xyz;
    out.bitangent = (m * vec4<f32>(v.bitangent, 0.0)).xyz;
    out.layer = v.layer;
    out.surface = v.surface;
    return out;
}

fn eval_light(
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    radiance: vec3<f32>,
    albedo: vec3<f32>,
    roughness: f32,
    metallic: f32,
    is_skin: bool,
) -> vec3<f32> {
    let ndl_raw = dot(n, l);
    var diffuse_factor: vec3<f32>;
    if is_skin {
        diffuse_factor = clamp((vec3<f32>(ndl_raw) + SKIN_WRAP) / (vec3<f32>(1.0) + SKIN_WRAP), vec3<f32>(0.0), vec3<f32>(1.0));
    } else {
        diffuse_factor = vec3<f32>(max(ndl_raw, 0.0));
    }
    let ndl = max(ndl_raw, 0.0);
    let ndv = max(dot(n, v), 1e-4);
    let h = normalize(l + v);
    let ndh = max(dot(n, h), 0.0);
    let vdh = max(dot(v, h), 0.0);

    let a = max(roughness * roughness, 0.045);
    let a2 = a * a;
    let denom = ndh * ndh * (a2 - 1.0) + 1.0;
    let d = a2 / max(PI * denom * denom, 1e-5);

    let k = (roughness + 1.0);
    let k_dir = (k * k) * 0.125;
    let g_v = ndv / (ndv * (1.0 - k_dir) + k_dir);
    let g_l = ndl / (ndl * (1.0 - k_dir) + k_dir);
    let g = g_v * g_l;

    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let f = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vdh, 5.0);

    var spec = (d * g * f) / max(4.0 * ndv * ndl, 1e-4);
    if is_skin {
        spec *= SKIN_SPECULAR;
    }
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
    let diff = kd * albedo / PI;
    return (diff * diffuse_factor + spec * ndl) * radiance;
}

fn aces_tonemap(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_portrait(in: PortraitOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let geo_n = select(-normalize(in.normal), normalize(in.normal), front_facing);
    var n = geo_n;
    var albedo = in.color;
    let rough_byte = (in.surface >> ROUGHNESS_SHIFT) & 255u;
    var roughness = select(PLAIN_ROUGHNESS, f32(rough_byte) / 255.0, rough_byte != 0u);
    var metallic = f32(in.surface >> METALLIC_SHIFT) / 255.0;
    var map_ao = 1.0;

    if in.layer != NO_TEXTURE {
        let pbr = (in.surface & SURFACE_PBR) != 0u;
        if pbr {
            let uv = in.uv / MATERIAL_SIZE;
            let base = textureSampleLevel(base_maps, map_sampler, uv, in.layer, 0.0);
            let surf = textureSampleLevel(surface_maps, map_sampler, uv, in.layer, 0.0);
            if (in.surface & SURFACE_CUTOUT) != 0u {
                if base.a < 0.5 {
                    discard;
                }
            } else {
                map_ao = base.a;
            }
            albedo *= base.rgb;
            roughness = clamp(surf.b, 0.08, 1.0);
            metallic = surf.a;
            if length(in.tangent) > 1e-4 && length(in.bitangent) > 1e-4 {
                let xy = surf.rg * 2.0 - 1.0;
                let z = sqrt(max(1.0 - dot(xy, xy), 0.0));
                let t = normalize(in.tangent);
                let b = normalize(in.bitangent);
                n = normalize(t * xy.x - b * xy.y + geo_n * z);
            }
        } else {
            let uv = in.uv / LAYER_SIZE;
            let texel = textureSampleLevel(textures, map_sampler, uv, in.layer, 0.0);
            if (in.surface & SURFACE_CUTOUT) != 0u && texel.a < 0.5 {
                discard;
            }
            albedo *= texel.rgb;
        }
    }

    if (in.surface & SURFACE_EMISSIVE) != 0u {
        return vec4<f32>(aces_tonemap(albedo * 1.4), 1.0);
    }

    let is_skin = (in.surface & SURFACE_SKIN) != 0u;
    let v = normalize(frame.eye_pos.xyz - in.world_pos);

    // 3-point warm bronze studio lighting (body stands at origin facing -Z).
    let l_key = normalize(vec3<f32>(0.42, 0.48, -0.77));
    let l_fill = normalize(vec3<f32>(-0.68, 0.22, -0.60));
    let l_rim = normalize(vec3<f32>(-0.45, 0.62, 0.64));

    var color = vec3<f32>(0.0);
    color += eval_light(n, v, l_key, vec3<f32>(2.45, 2.30, 2.12), albedo, roughness, metallic, is_skin);
    color += eval_light(n, v, l_fill, vec3<f32>(0.78, 0.85, 0.98), albedo, roughness, metallic, is_skin);
    color += eval_light(n, v, l_rim, vec3<f32>(1.15, 0.88, 0.62), albedo, roughness, metallic, is_skin);

    // Soft studio hemisphere ambient so skin and dark fabrics keep clean shape.
    let hemi = mix(vec3<f32>(0.16, 0.14, 0.15), vec3<f32>(0.36, 0.34, 0.36), n.y * 0.5 + 0.5);
    color += albedo * hemi * map_ao * (1.0 - metallic * 0.6);

    return vec4<f32>(aces_tonemap(color), 1.0);
}
