// Stage 7 (SPEC 7.8): map the lit canvas to the palette through the LUT, then
// blend fog in full colour. Also writes the pre-fog image for the crawl metric.

const LUT_SIZE: i32 = 32;

// Matches `GpuComposite` in composite.rs.
struct Composite {
    // rgb: linear fog colour; w: 1 when fog is on.
    fog_color: vec4<f32>,
    // x: 1 to use the LUT; y: which palette's slice.
    lut: vec4<u32>,
}

@group(0) @binding(0) var<uniform> comp: Composite;
@group(0) @binding(1) var lit: texture_2d<f32>;
@group(0) @binding(2) var lut: texture_3d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(i & 1u) * 4 - 1);
    let y = f32(i32(i >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn srgb_encode(c: vec3<f32>) -> vec3<f32> {
    let low = c * 12.92;
    let high = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3<f32>(0.0031308));
}

struct Out {
    @location(0) color: vec4<f32>,
    @location(1) prefog: vec4<f32>,
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> Out {
    let texel = textureLoad(lit, vec2<i32>(floor(frag.xy)), 0);
    var c = clamp(texel.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if comp.lut.x != 0u {
        // Index by the 8-bit sRGB value's top five bits, as the CPU builds the LUT.
        let byte = vec3<u32>(round(srgb_encode(c) * 255.0));
        let cell = vec3<i32>(byte >> vec3<u32>(3u));
        let slice = i32(comp.lut.y) * LUT_SIZE;
        c = textureLoad(lut, vec3<i32>(cell.x, cell.y, cell.z + slice), 0).rgb;
    }
    var out: Out;
    out.prefog = vec4<f32>(c, 1.0);
    out.color = vec4<f32>(mix(c, comp.fog_color.rgb, texel.a * comp.fog_color.w), 1.0);
    return out;
}
