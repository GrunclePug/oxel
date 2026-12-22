// UI present pass shader: renders 2D UI elements, text, quads and 9-patch frames
// directly at native display resolution over the upscaled 3D canvas.

struct UiUniforms {
    screen_size: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> uniforms: UiUniforms;
@group(0) @binding(1) var font_texture: texture_2d<f32>;
@group(0) @binding(2) var font_sampler: sampler;
@group(0) @binding(3) var icon_texture: texture_2d<f32>;
@group(0) @binding(4) var icon_sampler: sampler;
@group(0) @binding(5) var portrait_texture: texture_2d<f32>;
@group(0) @binding(6) var portrait_sampler: sampler;

struct VertexInput {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) tex: u32,
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) tex: u32,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    // Map screen pixel coordinates ([0, 0] at top-left to [screen_size.x, screen_size.y] at bottom-right)
    // to normalized device coordinates (NDC: [-1, 1] horizontally, [1, -1] vertically).
    let ndc_x = (in.pos.x / uniforms.screen_size.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (in.pos.y / uniforms.screen_size.y) * 2.0;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    out.tex = in.tex;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    var tex: vec4<f32>;
    if (in.tex == 0u) {
        tex = textureSampleLevel(font_texture, font_sampler, in.uv, 0.0);
    } else if (in.tex == 1u) {
        tex = textureSampleLevel(icon_texture, icon_sampler, in.uv, 0.0);
    } else {
        tex = textureSampleLevel(portrait_texture, portrait_sampler, in.uv, 0.0);
    }
    let out_color = in.color * tex;
    if (out_color.a < 0.001) {
        discard;
    }
    return out_color;
}
