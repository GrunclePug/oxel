// Present pass (SPEC 7.10): each display pixel goes through the display
// transform to a canvas point, which is point-sampled (or, with `sharp`,
// blended over a one-display-pixel band at canvas pixel borders).

// Matches `GpuPresent` in renderer.rs.
struct Present {
    // Screen (internal pixels) to canvas pixels, columns of a 3x3 matrix.
    h0: vec4<f32>,
    h1: vec4<f32>,
    h2: vec4<f32>,
    // xy: letterbox offset in display pixels; z: integer scale; w: 1 for sharp.
    place: vec4<f32>,
    // xy: screen size; zw: canvas size.
    sizes: vec4<f32>,
}

@group(0) @binding(0) var<uniform> present: Present;
@group(0) @binding(1) var canvas: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    // One triangle covering the target.
    let x = f32(i32(i & 1u) * 4 - 1);
    let y = f32(i32(i >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn load(c: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(present.sizes.zw);
    return textureLoad(canvas, clamp(c, vec2<i32>(0), size - 1), 0);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let k = present.place.z;
    let s = (frag.xy - present.place.xy) / k;
    if any(s < vec2<f32>(0.0)) || any(s >= present.sizes.xy) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let h = mat3x3<f32>(present.h0.xyz, present.h1.xyz, present.h2.xyz);
    let ch = h * vec3<f32>(s, 1.0);
    let c = ch.xy / ch.z;
    if present.place.w == 0.0 {
        return load(vec2<i32>(floor(c)));
    }
    // Sharp: weights are 0 or 1 except within half a display pixel of a border.
    let base = floor(c - 0.5);
    let f = c - 0.5 - base;
    let w = clamp((f - 0.5) * k + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    let b = vec2<i32>(base);
    let top = mix(load(b), load(b + vec2<i32>(1, 0)), w.x);
    let bottom = mix(load(b + vec2<i32>(0, 1)), load(b + vec2<i32>(1, 1)), w.x);
    return mix(top, bottom, w.y);
}
