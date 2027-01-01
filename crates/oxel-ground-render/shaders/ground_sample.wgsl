/// What a style knows about one visible point of land.
struct Ground {
    p: vec3f,           // position relative to the mesh anchor
    n: vec3f,           // unit normal of the simulated surface
    view: vec3f,        // unit vector towards the eye
    range: f32,         // distance to the eye
    pixel: f32,         // width of one pixel projected on the surface
    print_bed: bool,    // the eye can follow deep prints across mesh triangles
    spacing: f32,       // distance between simulated samples drawn here
    dx: vec3f,          // change of p to the next pixel right
    dy: vec3f,          // and to the next pixel down
    // Texture coordinates relative to the anchor, like `p`, which is fixed to
    // the bedrock. `coarse` and `fine` turn any of them into seamless world
    // coordinates.
    label: vec3f,       // fixed to the loose soil, which slides and piles up
    label_fit: f32,     // 1 while that soil keeps its shape, 0 when sheared
    snow_label: vec3f,  // fixed to the snow
    snow_fit: f32,
    mineral: vec4f,     // gravel, sand, dirt and mud, adding up to one
    soil: f32,          // share of the snow-free ground under loose soil
    loose: f32,         // depth of that soil
    paved: f32,         // share of asphalt in the solid bed
    hardness: f32,      // strength of the exposed rock
    joints: f32,        // fractured share of the exposed rock
    snow: f32,          // share of the point under snow
    snow_depth: f32,    // its mean thickness
    snow_density: f32,  // kg per cubic metre, 100 fresh to 917 ice
    wet: f32,           // water in the pores
    rained: f32,        // share that rain has just wetted
    fills: f32,         // water in the pores on top of that share
    water: f32,         // depth of standing water, negative beside it
    packed: f32,        // compaction by traffic
    rut: f32,           // height moved by traffic, below zero in a rut
    ahead: vec4f,       // change of cover towards the eye per metre
    turf: vec4f,        // shares under grass, dry grass, moss and litter, torn where soil has moved
    crowns: f32,        // share under trees that nobody draws at this distance
}

/// Width of a simulation cell.
const CELL=0.140625;
/// Slope and value of unit-variance noise with features CELL*2^k metres wide.
/// The slope is for a height of one feature width. Seamless for k from -6 to
/// 9, and `shift` picks an independent pattern.
fn noise_at(q:vec3f, k:i32, shift:vec3f)->vec4f {
    let l=CELL*exp2(f32(k));
    let at=select(coarse(q),fine(q),k<=1);
    return textureSampleLevel(noise_volume,pack_sampler,(at/l+shift)*(1./32.),0.);
}
