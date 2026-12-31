struct Previous {
    clip: mat4x4f,
    sampling: vec4f, // change in jitter, then render pixels per output pixel
    frame: u32, valid: u32, jitter: vec2f,
}
@group(0) @binding(10) var motion: texture_2d<f32>;
@group(0) @binding(11) var<uniform> prev: Previous;

// The CPU detects cuts and changes to analytic lights. The GPU also
// compares the two rendered skies before reusing any indirect samples.
fn reuse_light()->bool {
    return prev.valid!=0u && view.sources.sky_across.w<1.5;
}
