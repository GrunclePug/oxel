// The roughness of a surface with four more bits below it, in one channel. Binary16 keeps
// every k/2048 up to one. Written while the scene for rays is there, read by oxel_path and
// dlss.wgsl.
//
// On ground the bits are the sky between its grains, applied after the light is filtered.
// On other surfaces two say how much clear coat there is and two how much metal, in thirds.
fn pack_finish(rough: f32, coat: f32, metal: f32, open: f32, ground: bool) -> f32 {
    let solid = 4. * round(3. * saturate(coat)) + round(3. * saturate(metal));
    let fine = select(solid, round(15. * saturate(open)), ground);
    return (16. * min(127., floor(128. * saturate(rough))) + fine) / 2048.;
}
struct Finish { rough: f32, coat: f32, metal: f32 }
fn unpack_finish(packed: f32, ground: bool) -> Finish {
    let bits = select(u32(packed * 2048.) & 15u, 0u, ground);
    return Finish(packed, f32(bits >> 2u) / 3., f32(bits & 3u) / 3.);
}
