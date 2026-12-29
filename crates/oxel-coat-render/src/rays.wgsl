fn rotate_frame(v:vec3f, q:vec4f)->vec3f {
    let t=2.*cross(q.xyz,v);
    return v + q.w*t + cross(q.xyz,t);
}
// Corner has no padding. Arrays keep the stride of the raster vertex buffer.
struct CoatCorner {
    position: array<f32, 3>,
    normal: array<f32, 3>,
    lift: array<f32, 3>,
    uv: array<f32, 2>,
    home: array<f32, 2>,
    contact: array<f32, 3>,
}
@group(0) @binding(0) var<storage, read> corners: array<CoatCorner>;
@group(0) @binding(1) var<storage, read_write> lifted: array<vec4f>;

@group(0) @binding(2) var<storage, read> indices: array<u32>;

@compute @workgroup_size(64)
fn coat_rays(@builtin(global_invocation_id) id: vec3u) {
    let first = 3u * id.x;
    if first >= arrayLength(&lifted) { return; }
    // An opaque triangle cannot cut holes. Retain an overlay only where
    // all three corners carry it, including snow on a pane of glass.
    var triangle: array<vec3f,3>;
    var covered = true;
    for (var i = 0u; i < 3u; i++) {
        let a = corners[indices[first+i]];
        let p = vec3f(a.position[0], a.position[1], a.position[2]);
        let lift = vec3f(a.lift[0], a.lift[1], a.lift[2]);
        let home = vec2f(a.home[0], a.home[1]);
        if thing.size.z < 0. {
            let uv = home * thing.size.xy;
            let snow = textureSampleLevel(coat_maps, coat_sampler, uv, 0, 0.).w;
            let dirt = textureSampleLevel(coat_maps, coat_sampler, uv, 2, 0.).y;
            covered = covered && max(snow, dirt) >= 0.5;
        }
        if thing.skinned > 0. {
            let at = coat_bend(indices[first+i], false);
            triangle[i] = coat_place(at.p, rotate_frame(lift, at.turn), home, 0);
        } else {
            triangle[i] = coat_place(p, lift, home, 0);
        }
    }
    for (var i = 0u; i < 3u; i++) {
        lifted[first+i] = vec4f(select(triangle[0], triangle[i], covered), 1.);
    }
}
