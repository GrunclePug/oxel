struct RayGround { base:Surface, patterns:vec3u }
fn ray_triangle(hit: RayIntersection) -> RayGround {
    let key = hit.instance_custom_data;
    // Same winding as rays::squares, 512 triangles per 17 by 17 patch.
    let face = hit.primitive_index;
    let square = (face >> 1u) & 255u;
    let at = ((key & 0x3fffffu) + (face >> 9u))*289u + (square >> 4u)*17u + (square & 15u);
    let a = ray_posts[at];
    let b = ray_posts[at+select(17u,18u,(face & 1u) != 0u)];
    let c = ray_posts[at+select(18u,1u,(face & 1u) != 0u)];
    let slope = cross(b.p-a.p,c.p-a.p);
    let n = slope * inverseSqrt(max(dot(slope,slope),1e-20));
    let uv = hit.barycentrics;
    let root = unpack4x8unorm(a.colour).rgb*(1.-uv.x-uv.y)
        + unpack4x8unorm(b.colour).rgb*uv.x + unpack4x8unorm(c.colour).rgb*uv.y;
    let patterns=vec3u(a.colour,b.colour,c.colour)>>vec3u(24u);
    return RayGround(Surface(n,root*root),patterns);
}
fn ray_ground(hit: RayIntersection) -> Surface {return ray_triangle(hit).base;}
