// Packed by the renderer in primitive order. The upper bits distinguish
// the ground, cutouts and duplicate winding. Bits 1..20 address eight-word
// blocks. Bit 0 gives solid trunks texture coordinates.
@group(0) @binding(6) var<storage,read> records:array<u32>;
@group(0) @binding(7) var leaves:texture_2d_array<f32>;

fn leaf_ratio(hit:RayIntersection)->f32 {
    if (hit.instance_custom_data&0xc00000u)!=0x400000u { return 0.; }
    return saturate(-f32(tile_kind(record_at(hit)))/127.);
}

fn actor(hit:RayIntersection,p:vec3f, incoming:vec3f)->Surface {
    if hit.instance_custom_data==0u {
        return visible_surface(p,incoming,Surface(-incoming,vec3f(0.18)));
    }
    let at=record_at(hit);
    let face=face_material(hit,at);
    let tint=painted(hit,at);
    // The visible material also knows instance paint, grime and snow.
    return Surface(face.n,visible_surface(p,incoming,Surface(face.n,tint)).colour);
}
