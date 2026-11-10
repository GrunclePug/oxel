// Parallax occlusion (SPEC 7.6): a march through a material's height field
// in texel space, and a soft self-shadow march from the texel it finds
// toward a light. Appended to world.wgsl, which defines
// `pom_height(uv, layer, lod)`: the height (1 at the surface, 0 at the
// material's depth) of the texel at mip `lod` holding `uv`, in mip-0 texels.
// A unit test appends it to its own `pom_height` instead.
//
// Depth along the march is a fraction `k` of the material's depth, 0 at the
// surface; a texel's own depth is `s = 1 - height`. The ray enters the
// surface at `uv0` and reaches `uv0 + offs` at `k = 1`.

const POM_MAX_STEPS: u32 = 32u;
const POM_SHADOW_STEPS: u32 = 16u;

// Texel coordinates of a world vector `w` in the surface whose axes are `t`
// (metres per texel along u) and `b` (along v): the dual basis, as in
// view_footprint.
fn pom_texels(w: vec3<f32>, t: vec3<f32>, b: vec3<f32>) -> vec2<f32> {
    let tt = dot(t, t);
    let tb = dot(t, b);
    let bb = dot(b, b);
    let det = max(tt * bb - tb * tb, 1e-12);
    let wt = dot(w, t);
    let wb = dot(w, b);
    return vec2<f32>(bb * wt - tb * wb, tt * wb - tb * wt) / det;
}

// The point (mip-0 texels) where the ray first meets the height field, and
// that texel's depth `s` in z. Steps of at most one texel at `lod` (so no
// texel is stepped over, up to POM_MAX_STEPS), then a linear refinement
// between the last step above the field and the first below it: the refined
// point stands if it is below its own texel's top, else the first step below.
fn pom_march(uv0: vec2<f32>, offs: vec2<f32>, layer: u32, lod: u32) -> vec3<f32> {
    let cell = f32(1u << lod);
    let n = clamp(u32(ceil(length(offs) / cell)) + 1u, 2u, POM_MAX_STEPS);
    let dk = 1.0 / f32(n);
    var k_prev = 0.0;
    var s_prev = 1.0 - pom_height(uv0, layer, lod);
    if s_prev <= 0.0 {
        return vec3<f32>(uv0, s_prev);
    }
    for (var i = 1u; i <= n; i++) {
        let k = f32(i) * dk;
        let uv = uv0 + offs * k;
        let s = 1.0 - pom_height(uv, layer, lod);
        if s <= k {
            let above = s_prev - k_prev;
            let below = s - k;
            let kr = k_prev + dk * above / max(above - below, 1e-6);
            let ur = uv0 + offs * kr;
            let sr = 1.0 - pom_height(ur, layer, lod);
            if sr <= kr {
                return vec3<f32>(ur, sr);
            }
            return vec3<f32>(uv, s);
        }
        k_prev = k;
        s_prev = s;
    }
    // The ray reaches the full depth at k = 1, where every texel is hit.
    let end = uv0 + offs;
    return vec3<f32>(end, 1.0 - pom_height(end, layer, lod));
}

// How much of a light reaches the point at `uv` (mip-0 texels, depth `s`)
// past the height field: march from it toward the light, which climbs out
// of the surface as it crosses `offs` texels per unit of depth fraction.
// Each step measures the field above the ray against the light's penumbra
// there: `scale` is the light's cosine to the surface over the tangent of
// its angular radius, so `(k - s) * scale / climbed` is the occluder's
// angle over the light's. Half the light is blocked where the ray grazes.
fn pom_shadow(uv: vec2<f32>, s: f32, offs: vec2<f32>, scale: f32, layer: u32, lod: u32) -> f32 {
    if s <= 0.0 {
        return 1.0;
    }
    let cell = f32(1u << lod);
    let n = clamp(u32(ceil(length(offs) * s / cell)) + 1u, 2u, POM_SHADOW_STEPS);
    var blocked = -1.0;
    for (var j = 1u; j <= n; j++) {
        let climbed = s * f32(j) / f32(n);
        let k = s - climbed;
        let field = 1.0 - pom_height(uv + offs * climbed, layer, lod);
        blocked = max(blocked, (k - field) * scale / climbed);
    }
    return clamp(0.5 - 0.5 * blocked, 0.0, 1.0);
}
