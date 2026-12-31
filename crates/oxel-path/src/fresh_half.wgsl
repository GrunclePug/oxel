// A temporal denoiser downstream owns the history. Only this frame's
// indirect light is shared. Sun visibility and local lamps stay per pixel.
const FILTERED = false;
fn cached(p:vec3f,n:vec3f,light:vec3f)->vec3f { return light; }
fn unpack_normal(g:vec4f)->vec3f { return g.xyz; }
@group(0) @binding(10) var fresh: texture_2d<f32>;

// Cycle through all four positions, including thin stems and horizontal
// rails. The last cell can be one pixel wide or high.
fn offset_in_cell() -> vec2i {
    return vec2i(i32(view.seed & 1u), i32((view.seed >> 1u) & 1u));
}
fn representative(cell: vec2i) -> vec2i {
    return min(2 * cell + offset_in_cell(), vec2i(textureDimensions(depth)) - 1);
}
@fragment fn bounce_half(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let pixel = representative(vec2i(pos.xy));
    let z = textureLoad(depth, pixel, 0);
    let g = textureLoad(normals, pixel, 0);
    if z <= 0. || shares(g.w).y == 0. || dot(g.xyz, g.xyz) < 0.5 { return vec4f(0.); }
    let p = position(pixel, z);
    if distance(p, view.eye) > view.reach { return vec4f(0.); }
    let light = integrate(pixel, p, normalize(g.xyz), view.seed, 0u, 0., 1.);
    return vec4f(clamp(light, vec3f(0.), vec3f(65000.)), 1.);
}

// Interpolate irradiance only on the same object, facing the same way
// and near the same tangent plane. Never fetch albedo from a neighbour.
fn gather(pixel: vec2i, p: vec3f, n: vec3f, owner: f32, span: f32) -> vec4f {
    let at = 0.5 * vec2f(pixel - offset_in_cell());
    let lo = vec2i(floor(at));
    let hi = vec2i(textureDimensions(fresh)) - 1;
    var sum = vec4f(0.);
    for (var i = 0; i < 4; i++) {
        let tap = vec2i(i & 1, i >> 1);
        let cell = clamp(lo + tap, vec2i(0), hi);
        let q = representative(cell);
        let sample = textureLoad(fresh, cell, 0);
        let g = textureLoad(normals, q, 0);
        let align = dot(g.xyz, n);
        if sample.w > 0. && shares(g.w).x == owner && align > 0.75 {
            let other = position(q, textureLoad(depth, q, 0));
            let away = abs(dot(other - p, n));
            let weight = 1. - abs(fract(at) - vec2f(tap));
            let w = weight.x * weight.y * saturate(1. - away / span) * saturate(4. * align - 3.);
            sum += w * sample;
        }
    }
    return sum;
}

@fragment fn direct_light(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(pos.xy);
    let z = textureLoad(depth, pixel, 0);
    let g = textureLoad(normals, pixel, 0);
    let tag = shares(g.w);
    if z <= 0. || tag.y == 0. || dot(g.xyz, g.xyz) < 0.5 { discard; }
    let p = position(pixel, z);
    let d = distance(p, view.eye);
    if d > view.reach { discard; }
    let n = normalize(g.xyz);
    let origin = p + (view.bias + 2e-4 * d) * geometric(pixel, p, n);
    let key = u32(pixel.y) * textureDimensions(depth).x + u32(pixel.x) + view.seed;
    let what = mask(dice(key ^ 0xb5297a4du));
    let uv = vec2f(dice(key ^ 0x68e31da4u), dice(key ^ 0x1b56c4e9u));
    let direct = solar(origin, n, tag.z, uv, what) + local_sum(origin, n, what);
    let span = 0.002 + 2. * d / f32(textureDimensions(depth).y);
    let nearby = gather(pixel, p, n, tag.x, span);
    var indirect = nearby.rgb / max(nearby.w, 1e-6);
    if nearby.w <= 0. {
        // A thin or newly revealed face may have no matching sample. Test
        // its sky visibility here, so a dark post cannot borrow bright sky.
        let up = hemisphere(n, uv);
        if up.y > 0. && open_budget(origin, up, what, 10., 96u, false) {
            indirect = sky_light(up);
        }
    }
    let base = textureLoad(albedo, pixel, 0);
    return vec4f(tag.y * base.rgb * (direct + sky_share(g.w, base.w) * indirect), 0.);
}
