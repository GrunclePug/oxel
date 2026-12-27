// Same six shares of a changing shape as sun_rays.wgsl.
// Cutout candidates test the actual page at the interpolated UV.
fn mask(dice: f32) -> u32 {
    return 129u | (2u << u32(dice*6.));
}

struct Post { p: vec3f, colour: u32 }
@group(0) @binding(5) var<storage,read> posts: array<Post>;

fn surface(hit: RayIntersection, p: vec3f, incoming: vec3f) -> Surface {
    let key = hit.instance_custom_data;
    if (key & 0x800000u) == 0u {
        return actor(hit,p,incoming);
    }
    // Same winding as rays::squares, 512 triangles per 17 by 17 patch.
    let face = hit.primitive_index;
    let square = (face >> 1u) & 255u;
    let at = ((key & 0x3fffffu) + (face >> 9u))*289u + (square >> 4u)*17u + (square & 15u);
    let a = posts[at];
    let b = posts[at+select(17u,18u,(face & 1u) != 0u)];
    let c = posts[at+select(18u,1u,(face & 1u) != 0u)];
    let slope = cross(b.p-a.p,c.p-a.p);
    let n = slope * inverseSqrt(max(dot(slope,slope),1e-20));
    let uv = hit.barycentrics;
    let root = unpack4x8unorm(a.colour).rgb*(1.-uv.x-uv.y)
        + unpack4x8unorm(b.colour).rgb*uv.x + unpack4x8unorm(c.colour).rgb*uv.y;
    return Surface(n,root*root);
}
