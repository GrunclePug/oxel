// Shared by surface rays and the underwater composite.
fn water_visibility(depth: f32) -> f32 {
    return clamp(30.0 - depth, 15.0, 30.0);
}

fn water_transmittance(absorption: vec3<f32>, depth: f32, distance: f32) -> vec3<f32> {
    return exp(-max(absorption, vec3<f32>(3.0 / water_visibility(depth))) * max(distance, 0.0));
}

fn underwater_scatter(scatter: vec3<f32>, absorption: vec3<f32>, depth: f32) -> vec3<f32> {
    return scatter * exp(-absorption * max(depth, 0.0));
}

fn underwater_caustic(center: vec3<f32>, depth: f32, sun: vec3<f32>, phase: vec2<f32>, time: f32) -> f32 {
    let ground_depth = depth - center.y;
    if ground_depth <= 0.0 || ground_depth >= 5.0 || sun.y <= 0.0 {
        return 1.0;
    }
    let projected = center.xz + sun.xz * ground_depth / max(sun.y, 0.05) + phase;
    let uv = (floor(projected * 16.0) + 0.5) / 8.0 + time * 0.12;
    let pattern = sin(uv.x * PI + sin(uv.y * PI * 0.5)) * sin(uv.y * PI - sin(uv.x * PI * 0.5));
    let caustic = pow(max(pattern, 0.0), 8.0) * (1.0 - smoothstep(0.0, 5.0, ground_depth));
    return 1.0 + caustic * sun.y * 0.35;
}
