struct Thing {
    paint: vec4f,  // colour, linear, and roughness
    // 1/width, 1/height of the picture in texels, metal, width of a texel in m. Metal below
    // zero means that somebody else draws the thing. -1 covers both sides, -2 the outside.
    size: vec4f,
    number: f32,
    skinned: f32,
}
@group(1) @binding(0) var coat_maps: texture_2d_array<f32>;
@group(1) @binding(1) var coat_sampler: sampler;
@group(1) @binding(2) var<uniform> thing: Thing;

struct Anchor {
    position: vec3f,
    linear: f32,
    joints: vec2u,
    weights: vec2u,
}
@group(1) @binding(4) var<storage, read> pins: array<Anchor>;
@group(1) @binding(5) var<storage, read> bones: array<Screw>;
fn skin_joint(who:u32, index:u32, previous:bool)->Screw {
    return bones[index + select(0u, arrayLength(&bones)/2u, previous)];
}
struct CoatBend { p: vec3f, turn: vec4f }
fn coat_bend(index:u32, previous:bool)->CoatBend {
    let pin=pins[index];
    let a=SkinPoint(pin.position,pin.linear,unpack4xU8(pin.joints.x),unpack4xU8(pin.joints.y),
                    unpack4x8unorm(pin.weights.x),unpack4x8unorm(pin.weights.y));
    let s=skin_bend(a,0u,previous);
    return CoatBend(skin_place(a,0u,s,previous),s.turn);
}

fn coat_place(position: vec3f, lift: vec3f, home: vec2f, layer: i32) -> vec3f {
    let b = textureSampleLevel(coat_maps, coat_sampler, home * thing.size.xy, layer, 0.);
    // Keep mud/soil overlays tight to curved and lugged meshes (tyres, arches, hinges) so partial
    // cutouts never detach as floating plates, while snow blankets and solid bodies swell in full.
    let swell = select(b.x, select(min(b.x, 0.0005), b.x, b.w > 0.01), thing.size.z < 0.);
    return position + lift * (swell + select(0., 2e-4, thing.size.z < 0.));
}
