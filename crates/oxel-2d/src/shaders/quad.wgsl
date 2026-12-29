// Draws every quad of a 2D frame: tiles, sprites and plain rectangles.

struct View {
    // The target's size in pixels.
    size: vec2<f32>,
    // The pixel at the light map's top left corner.
    light_from: vec2<f32>,
    // The light map's size in pixels.
    light_size: vec2<f32>,
    // Light that reaches everywhere.
    ambient: f32,
    pad: f32,
};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var atlas_sampler: sampler;
// Square roots of the light per tile, which keeps dark steps small in 8 bits.
@group(0) @binding(3) var light: texture_2d<f32>;
@group(0) @binding(4) var light_sampler: sampler;

struct Quad {
    @location(0) mid: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) uv: vec4<f32>,
    @location(3) top: vec4<f32>,
    @location(4) bottom: vec4<f32>,
    @location(5) turn: vec2<f32>,
    @location(6) lit: f32,
};

struct Pixel {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) lit: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32, quad: Quad) -> Pixel {
    // A strip: top left, top right, bottom left, bottom right.
    let corner = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    let arm = (corner - 0.5) * quad.size;
    let turned = vec2<f32>(
        arm.x * quad.turn.x - arm.y * quad.turn.y,
        arm.x * quad.turn.y + arm.y * quad.turn.x,
    );
    let at = (quad.mid + turned) / view.size;
    var out: Pixel;
    out.pos = vec4<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0);
    out.uv = mix(quad.uv.xy, quad.uv.zw, corner);
    out.color = mix(quad.top, quad.bottom, corner.y);
    out.lit = quad.lit;
    return out;
}

@fragment
fn fs_main(in: Pixel) -> @location(0) vec4<f32> {
    let color = textureSampleLevel(atlas, atlas_sampler, in.uv, 0.0) * in.color;
    if (color.a < 0.004) {
        discard;
    }
    let at = (in.pos.xy - view.light_from) / view.light_size;
    let root = textureSampleLevel(light, light_sampler, at, 0.0).rgb;
    let shade = max(root * root, vec3<f32>(view.ambient));
    return vec4<f32>(color.rgb * mix(vec3<f32>(1.0), shade, in.lit), color.a);
}
