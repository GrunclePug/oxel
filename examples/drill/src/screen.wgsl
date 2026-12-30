// After the boxes: sky and haze, then the pictures before this one, then the screen.
struct View {
    eye: vec3f, pitch: f32,
    forward: vec3f, level: u32,
    right: vec3f, marks: u32,
    down: vec3f, depth: f32,
    low: vec3f, cone: f32,
    base: vec3i, first: u32,
    size: vec2u, jitter: vec2f,
    reach: f32, spare: vec3f,
}
// The view of the picture before, and how far the eye came since.
struct Past { forward: vec3f, known: f32, right: vec3f, a: f32, down: vec3f, b: f32, moved: vec3f, c: f32 }
@group(0) @binding(4) var<uniform> view: View;
@group(0) @binding(5) var<storage, read_write> image: array<vec4f>;
@group(0) @binding(6) var<uniform> past: Past;
@group(0) @binding(7) var before: texture_2d<f32>;
@group(0) @binding(8) var smooth_: sampler;
@group(0) @binding(9) var settled: texture_storage_2d<rgba16float, write>;

fn toward(at: vec2f) -> vec3f {
    let uv = at / vec2f(view.size) * 2. - 1.;
    return normalize(view.forward + uv.x * view.right + uv.y * view.down);
}

@compute @workgroup_size(8, 8)
fn haze(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= view.size) { return; }
    let i = id.x + id.y * view.size.x;
    // Two means that no box is ready yet.
    let seen = select(image[i], vec4f(0.), view.first == 2u);
    let dir = toward(vec2f(id.xy) + 0.5 + view.jitter);
    var sky = mix(vec3f(0.62, 0.74, 0.86), vec3f(0.13, 0.30, 0.62), sqrt(max(dir.z, 0.)));
    sky += vec3f(1., 0.8, 0.5) * pow(max(dot(dir, normalize(vec3f(0.42, 0.28, 0.86))), 0.), 700.) * 4.;
    var light = sky;
    var far = 1e7;
    if seen.w < 0. {
        far = -seen.w;
        light = mix(sky, seen.rgb, exp(-far / 25000.));
    } else if view.depth > 0. {
        light = vec3f(0.004, 0.005, 0.008);
    }
    // Bright spots count less, or one of them would flash.
    image[i] = vec4f(light / (1. + max(light.r, max(light.g, light.b))), far);
}

// Catmull-Rom with five reads. Stays sharp where plain blending blurs.
fn history(at: vec2f) -> vec3f {
    let size = vec2f(view.size);
    let c = floor(at - 0.5) + 0.5;
    let f = at - c;
    let w0 = f * (-0.5 + f * (1. - 0.5 * f));
    let w1 = 1. + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2. - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w = w1 + w2;
    let m = (c + w2 / w) / size;
    let lo = (c - 1.) / size;
    let hi = (c + 2.) / size;
    let sum = vec4f(textureSampleLevel(before, smooth_, vec2f(m.x, lo.y), 0.).rgb, 1.) * (w.x * w0.y)
        + vec4f(textureSampleLevel(before, smooth_, vec2f(lo.x, m.y), 0.).rgb, 1.) * (w0.x * w.y)
        + vec4f(textureSampleLevel(before, smooth_, m, 0.).rgb, 1.) * (w.x * w.y)
        + vec4f(textureSampleLevel(before, smooth_, vec2f(hi.x, m.y), 0.).rgb, 1.) * (w3.x * w.y)
        + vec4f(textureSampleLevel(before, smooth_, vec2f(m.x, hi.y), 0.).rgb, 1.) * (w.x * w3.y);
    return max(sum.rgb / sum.w, vec3f(0.));
}

@compute @workgroup_size(8, 8)
fn settle(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= view.size) { return; }
    let p = vec2i(id.xy);
    let last = vec2i(view.size) - 1;
    let now = image[id.x + id.y * view.size.x].rgb;
    var mean = vec3f(0.);
    var square = vec3f(0.);
    var far = 1e9;
    for (var y = -1; y < 2; y++) {
        for (var x = -1; x < 2; x++) {
            let q = vec2u(clamp(p + vec2i(x, y), vec2i(0), last));
            let c = image[q.x + q.y * view.size.x];
            mean += c.rgb / 9.;
            square += c.rgb * c.rgb / 9.;
            far = min(far, c.w);
        }
    }
    var light = now;
    let point = toward(vec2f(id.xy) + 0.5) * far + past.moved;
    let deep = dot(point, past.forward);
    if past.known > 0. && deep > 0. {
        let uv = vec2f(dot(point, past.right) / dot(past.right, past.right),
            dot(point, past.down) / dot(past.down, past.down)) / deep;
        if all(abs(uv) < vec2f(1.)) {
            let spread = 1.25 * sqrt(max(square - mean * mean, vec3f(0.)));
            let old = clamp(history((uv * 0.5 + 0.5) * vec2f(view.size)), mean - spread, mean + spread);
            light = mix(old, now, 0.05);
        }
    }
    textureStore(settled, p, vec4f(light, 1.));
}

@group(0) @binding(10) var done: texture_2d<f32>;

@vertex
fn cover(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4. - 1., f32(i >> 1u) * 4. - 1., 0., 1.);
}

@fragment
fn finish(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let kept = textureLoad(done, vec2i(at.xy), 0).rgb;
    let light = kept / max(1. - max(kept.r, max(kept.g, kept.b)), 0.01);
    let mapped = light * (2.51 * light + 0.03) / (light * (2.43 * light + 0.59) + 0.14);
    return vec4f(pow(clamp(mapped, vec3f(0.), vec3f(1.)), vec3f(1. / 2.2)), 1.);
}
