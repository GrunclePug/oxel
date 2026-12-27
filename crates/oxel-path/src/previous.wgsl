struct Previous {
    clip: mat4x4f,
    sampling: vec4f, // change in jitter, then render pixels per output pixel
    frame: u32, valid: u32, jitter: vec2f,
}
@group(0) @binding(10) var motion: texture_2d<f32>;
@group(0) @binding(11) var<uniform> prev: Previous;
@group(0) @binding(12) var<storage,read> was: array<vec4u>;
@group(0) @binding(13) var<storage,read_write> next_samples: array<vec4u>;
