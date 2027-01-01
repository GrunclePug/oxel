// Same five shares of a changing shape as sun_rays.wgsl.
// Cutout candidates test the actual page at the interpolated UV.
fn mask(dice: f32) -> u32 {
    return 129u | (2u << u32(dice*5.));
}

struct Post { p: vec3f, colour: u32 }
@group(0) @binding(5) var<storage,read> ray_posts: array<Post>;

fn ground_underside(hit: RayIntersection) -> bool {
    return !hit.front_face && (hit.instance_custom_data & 0x800000u) != 0u;
}
fn surface(hit: RayIntersection, p: vec3f, incoming: vec3f) -> Surface {
    let key = hit.instance_custom_data;
    if (key & 0x800000u) == 0u {
        return actor(hit,p,incoming);
    }
    return ray_ground(hit);
}
