// Match WaterDebug in water.rs. Zero is ordinary shading.
const NO_BED_COLOUR: u32 = 1u;
const NO_TRANSMISSION: u32 = 2u;
const NO_DEPTH_ABSORPTION: u32 = 3u;
const NO_REFLECTED_SKY: u32 = 4u;
const NO_FOAM: u32 = 5u;
const NO_LATTICE_SNAP: u32 = 6u;
const NO_COURSE_FRAME: u32 = 7u;
const NO_REFRACTION_OFFSET: u32 = 8u;
const NO_SHADOWS: u32 = 9u;
const NO_CAUSTICS: u32 = 10u;
const NO_REFLECTION_TRACE: u32 = 12u;
const WATER_DOMAIN: u32 = 13u;
const WATER_SHADOW_CASCADES: u32 = 14u;

// Shared by surface rays and the underwater composite.
fn near_water_depth(map: texture_2d<f32>, p: vec3<f32>, fallback: f32) -> f32 {
    // Match vs_water_near: an xz square 0.5 m across, centred on the eye.
    let size = vec2<f32>(textureDimensions(map));
    let q = (p.xz * 2.0 + 0.5) * size;
    if any(q < vec2<f32>(0.0)) || any(q >= size) { return fallback; }
    let cell = floor(q);
    let surface = textureLoad(map, vec2<i32>(cell), 0);
    // A cleared cell is outside the drawn water footprint.
    if surface.w == 0.0 { return -1e6; }
    return surface.x + dot(surface.yz, q - cell - 0.5) - p.y;
}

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
