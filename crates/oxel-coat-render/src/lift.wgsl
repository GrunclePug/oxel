struct Thing {
    paint: vec4f,  // colour, linear, and roughness
    // 1/width, 1/height of the picture in texels, metal, width of a texel in m. Metal below
    // zero means that somebody else draws the thing, and here comes only what lies on it.
    size: vec4f,
}
@group(1) @binding(0) var coat_maps: texture_2d_array<f32>;
@group(1) @binding(1) var coat_sampler: sampler;
@group(1) @binding(2) var<uniform> thing: Thing;

fn coat_place(position: vec3f, lift: vec3f, home: vec2f, layer: i32) -> vec3f {
    let deep = textureSampleLevel(coat_maps, coat_sampler, home * thing.size.xy, layer, 0.).x;
    return position + lift * (deep + select(0., 2e-4, thing.size.z < 0.));
}
