// Expand existing raster triangles only when a shape first casts shadows.
// Crowd packs the part in bits 14 and 15 of the last word of each corner.
struct Selection {
    first: u32,
    count: u32,
    corner: u32,
    part: u32,
    taken: atomic<u32>,
}
@group(0) @binding(0) var<storage,read> indices: array<u32>;
@group(0) @binding(1) var<storage,read> packed: array<u32>;
@group(0) @binding(2) var<storage,read_write> pick: Selection;
@group(0) @binding(3) var<storage,read_write> faces: array<u32>;

@compute @workgroup_size(64)
fn expand(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x * 3u;
    if i >= pick.count { return; }
    let first = pick.first + i;
    let a = indices[first];
    var out = i * 2u;
    if pick.part != 0u {
        let kind = packed[(pick.corner + a) * 11u + 10u];
        if ((kind >> 14u) & 3u) != pick.part { return; }
        // Only the set of opaque triangles matters to the acceleration structure.
        out = atomicAdd(&pick.taken, 6u);
    }
    let b = indices[first + 1u];
    let c = indices[first + 2u];
    faces[out] = a;
    faces[out + 1u] = b;
    faces[out + 2u] = c;
    faces[out + 3u] = a;
    faces[out + 4u] = c;
    faces[out + 5u] = b;
}
