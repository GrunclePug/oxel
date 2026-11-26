// Shadow faces (SPEC 7.5): the distance from the light to the nearest caster.
// Transparent and dithered texels, and faded instances, are cut out as in the
// world pass, so grates and foliage cast holed shadows.

const NO_TEXTURE: u32 = 0xffffffffu;
const LAYER_SIZE: f32 = 32.0;
const MATERIAL_SIZE: f32 = 512.0;
// Surface flags; match FLAG_* and DITHER_SHIFT in oxel-asset's mesh.rs.
const SURFACE_CUTOUT: u32 = 1u;
const SURFACE_DITHER: u32 = 4u;
const SURFACE_PBR: u32 = 8u;
const DITHER_SHIFT: u32 = 8u;

// Matches `GpuFace` in shadow.rs.
struct Face {
    clip_from_light: mat4x4<f32>,
    // xyz: the way a sun's light travels; w: 1 for a sun cascade.
    dir: vec4<f32>,
    categories: u32,
}

// What a layer stores: distance from a point light, or depth along a sun's light.
fn stored(from_light: vec3<f32>) -> f32 {
    if face.dir.w > 0.0 {
        return dot(from_light, face.dir.xyz);
    }
    return length(from_light);
}

// Matches `InstanceData` in world.wgsl.
struct InstanceData {
    rel_from_model: mat4x4<f32>,
    params: vec4<u32>,
}

@group(0) @binding(0) var<uniform> face: Face;
@group(0) @binding(1) var<storage, read> instances: array<InstanceData>;
@group(0) @binding(2) var textures: texture_2d_array<f32>;
@group(0) @binding(3) var point_repeat: sampler;
@group(0) @binding(4) var base_maps: texture_2d_array<f32>;

struct VertexIn {
    @location(0) pos: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(6) layer: u32,
    @location(7) surface: u32,
}

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    // Position relative to the light.
    @location(0) from_light: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) layer: u32,
    @location(3) @interpolate(flat) surface: u32,
    @location(4) @interpolate(flat) fade: u32,
    @location(5) @interpolate(flat) category: u32,
}

@vertex
fn vs_main(v: VertexIn, @builtin(instance_index) index: u32) -> VertexOut {
    let inst = instances[index];
    var out: VertexOut;
    // Shadow instances are placed relative to the light or the cascade's
    // centre, not the eye, so a cached face doesn't depend on where the eye
    // was when it was drawn (renderer.rs, `shadow_instance`).
    out.from_light = (inst.rel_from_model * vec4<f32>(v.pos, 1.0)).xyz;
    out.clip = face.clip_from_light * vec4<f32>(out.from_light, 1.0);
    out.uv = v.uv;
    out.layer = v.layer;
    out.surface = v.surface;
    out.fade = inst.params.y;
    // Match foliage::SHADOW and sun_caster_palette in world.wgsl.
    out.category = select(4u, 5u, (inst.params.x & (1u << 28u)) != 0u);
    return out;
}

// Matches `bayer` in world.wgsl.
fn bayer(cell: vec2<i32>) -> f32 {
    var m = array<u32, 16>(0u, 8u, 2u, 10u, 12u, 4u, 14u, 6u, 3u, 11u, 1u, 9u, 15u, 7u, 13u, 5u);
    let i = u32(cell.x & 3) + 4u * u32(cell.y & 3);
    return (f32(m[i]) + 0.5) / 16.0;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    // Most static casters are opaque: no alpha lookup or texel-space mask.
    // Keep the texture-aware path for cutout/dither and instance fades.
    if in.layer != NO_TEXTURE && ((in.surface & (SURFACE_CUTOUT | SURFACE_DITHER)) != 0u || in.fade > 0u) {
        // Full-detail texels: the faces see casters at every distance.
        let cell = floor(in.uv);
        let threshold = bayer(vec2<i32>(cell));
        if (in.surface & SURFACE_CUTOUT) != 0u {
            var alpha = 1.0;
            if (in.surface & SURFACE_PBR) != 0u {
                alpha = textureSampleLevel(base_maps, point_repeat, (cell + 0.5) / MATERIAL_SIZE, in.layer, 0.0).a;
            } else {
                alpha = textureSampleLevel(textures, point_repeat, (cell + 0.5) / LAYER_SIZE, in.layer, 0.0).a;
            }
            if alpha < 0.5 { discard; }
        }
        if (in.surface & SURFACE_DITHER) != 0u
            && threshold >= f32((in.surface >> DITHER_SHIFT) & 15u) / 16.0 {
            discard;
        }
        if in.fade > 0u && threshold >= f32(16u - min(in.fade, 16u)) / 16.0 {
            discard;
        }
    }
    return shadow_depth(in);
}

// Casters with no texture (bodies): never cut out, so the stage has no
// discard and a rasterizer may test depth before running it.
@fragment
@early_depth_test(force)
fn fs_solid(in: VertexOut) -> @location(0) vec4<f32> {
    return shadow_depth(in);
}

fn shadow_depth(in: VertexOut) -> vec4<f32> {
    var depth = stored(in.from_light);
    if face.categories != 0u {
        // Only the diagnostic map uses the three lowest mantissa bits.
        // The encoded depths are normal f32 values, within 0.5 mm of the
        // original after decoding. The depth test still uses full precision.
        let bits = bitcast<u32>(depth + SUN_CATEGORY_DEPTH_OFFSET);
        depth = bitcast<f32>((bits & ~7u) | in.category);
    }
    return vec4<f32>(depth, 0.0, 0.0, 0.0);
}
