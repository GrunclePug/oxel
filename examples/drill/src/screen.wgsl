struct View {
    eye: vec3f, pitch: f32,
    forward: vec3f, level: u32,
    right: vec3f, marks: u32,
    down: vec3f, depth: f32,
    low: vec3f, cone: f32,
    base: vec3i, first: u32,
    size: vec2u, pad: vec2u,
}
@group(0) @binding(4) var<uniform> view: View;
@group(0) @binding(5) var<storage, read> image: array<vec4f>;

@vertex
fn cover(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4. - 1., f32(i >> 1u) * 4. - 1., 0., 1.);
}

@fragment
fn finish(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let p = vec2u(at.xy);
    // Two means that no box is ready yet.
    var seen = vec4f(0.);
    if view.first != 2u { seen = image[p.x + p.y * view.size.x]; }
    let uv = (vec2f(p) + 0.5) / vec2f(view.size) * 2. - 1.;
    let dir = normalize(view.forward + uv.x * view.right + uv.y * view.down);
    var sky = mix(vec3f(0.62, 0.74, 0.86), vec3f(0.13, 0.30, 0.62), sqrt(max(dir.z, 0.)));
    sky += vec3f(1., 0.8, 0.5) * pow(max(dot(dir, normalize(vec3f(0.42, 0.28, 0.86))), 0.), 700.) * 4.;
    var light = sky;
    if seen.w < 0. {
        let far = -seen.w;
        light = mix(sky, seen.rgb, exp(-far / 45000.));
    } else if view.depth > 0. {
        light = vec3f(0.004, 0.005, 0.008);
    }
    let mapped = light * (2.51 * light + 0.03) / (light * (2.43 * light + 0.59) + 0.14);
    return vec4f(pow(clamp(mapped, vec3f(0.), vec3f(1.)), vec3f(1. / 2.2)), 1.);
}
