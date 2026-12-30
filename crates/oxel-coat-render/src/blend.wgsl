// One workgroup updates the real spots of an 8 x 8 tile and all the
// gutters that sample them. No other invocation owns those destinations.
struct Pixel { words: array<u32, 6> }
struct Pair { a: Pixel, b: Pixel }
struct Paint { colour: vec4f, size: vec4f, number: f32 }

@group(0) @binding(0) var<storage, read> packet: array<u32>;
@group(0) @binding(1) var<storage, read_write> history: array<Pair>;
@group(0) @binding(2) var<storage, read> aliases: array<u32>;
@group(0) @binding(3) var image: texture_storage_2d_array<rgba16float, write>;
@group(0) @binding(4) var<uniform> paint: Paint;

fn endpoint(id: u32, spot: u32, lane: u32) -> Pixel {
    if id == 0u { return Pixel(); }
    if id == 1u { return history[spot].a; }
    if id == 2u { return history[spot].b; }
    let start = packet[0] + (id & 0x7fffffffu) - 3u + lane;
    var p: Pixel;
    p.words[0] = packet[start];
    if (id & 0x80000000u) == 0u {
        for (var i = 1u; i < 6u; i++) {
            p.words[i] = packet[start + 64u * i];
        }
    }
    return p;
}

fn layer(p: Pixel, i: u32) -> vec4f {
    return vec4f(unpack2x16float(p.words[i]), unpack2x16float(p.words[i + 1u]));
}

@compute @workgroup_size(64)
fn blend(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let header = packet[1u + u32(paint.number)] + group.x * 4u;
    let spot = packet[header] * 64u + lane;
    if (aliases[spot] & 0x80000000u) != 0u { return; }
    let left = packet[header + 1u];
    let right = packet[header + 2u];
    let t = bitcast<f32>(packet[header + 3u]);
    let a = endpoint(left, spot, lane);
    var b = a;
    if right != left { b = endpoint(right, spot, lane); }
    // Read both endpoints before overwriting either, including when
    // skipping or reversing simulation snapshots.
    if left != 1u { history[spot].a = a; }
    if right != 2u { history[spot].b = b; }
    let water = mix(layer(a, 0u), layer(b, 0u), t);
    let soil = mix(layer(a, 2u), layer(b, 2u), t);
    let dust = mix(layer(a, 4u), layer(b, 4u), t);
    let columns = textureDimensions(image).x / 8u;
    // Each destination appears once in the atlas, including the owner.
    // An owner can have copies in several other tiles.
    let entries = arrayLength(&aliases);
    var dest = spot;
    for (var written = 0u; written < entries; written++) {
        let tile = dest / 64u;
        let xy = vec2u(tile % columns, tile / columns) * 8u + vec2u(dest % 8u, (dest / 8u) % 8u);
        textureStore(image, xy, 0, water);
        textureStore(image, xy, 1, soil);
        textureStore(image, xy, 2, dust);
        dest = aliases[dest] & 0x7fffffffu;
        if dest >= entries { break; }
    }
}
