// Terrain and water (docs/terrain.md): appended to
// world.wgsl, sharing its bindings, light and sky.
//
// Terrain vertices morph toward the next coarser level by their 2D distance
// from the eye. Materials are scanned map sets blended per texel by the
// generator's weights, the top three by weight, with height blending (each
// surface map's alpha is its height); textures are projected along the
// axis the surface faces most (triplanar), so cliffs don't stretch. Like the
// world pass, everything is evaluated at the centre of the texel a pixel
// shows (the dominant projection's texel, at a whole mip level): position,
// normal, weights and macro variation are carried there along the
// triangle's plane by the screen derivatives, so each texel is one colour.

// Texels per metre of terrain maps: a 512-texel map spans 4 m, which divides
// every patch's 32 m origin, so maps continue across patches.
const TERRAIN_RHO: f32 = 128.0;
// Over how many levels the texels of two levels mix, at most one.
const LOD_SPREAD: f32 = 0.8;
// How far below the highest blended height a surface still shows.
const HEIGHT_DEPTH: f32 = 0.2;
// How much of the second projection is needed before it is sampled.
const TRIPLANAR_MIN: f32 = 0.03;
// The wide maps' scale (a 4 m map spread over 64 m, a power of two so their
// texels line up with the near maps'), and the distances (m) over which
// they take over.
const FAR_SCALE: f32 = 0.0625;
const FAR_START: f32 = 30.0;
const FAR_END: f32 = 150.0;
// Water: reflectance at normal incidence, sun glint roughness, and colours
// of shallow and deep water.
const WATER_F0: f32 = 0.02;
const WATER_ROUGHNESS: f32 = 0.08;
const FOAM_ALBEDO: f32 = 0.75;
const WATER_SHALLOW: vec3<f32> = vec3<f32>(0.06, 0.13, 0.11);

// Matches `TerrainVertex` in terrain.rs.
struct TerrainVertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) morph_h: f32,
    @location(2) normal: vec4<f32>,
    @location(3) normal_target: vec4<f32>,
    @location(4) w0: vec4<f32>,
    @location(5) w1: vec4<f32>,
    @location(6) w2: vec4<f32>,
    @location(7) w3: vec4<f32>,
    @location(8) t0: vec4<f32>,
    @location(9) t1: vec4<f32>,
    @location(10) t2: vec4<f32>,
    @location(11) t3: vec4<f32>,
}

struct TerrainOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel_pos: vec3<f32>,
    // x and z from the patch's origin, y the world height: map space.
    @location(1) local: vec3<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) w0: vec4<f32>,
    @location(4) w1: vec4<f32>,
    @location(5) w2: vec4<f32>,
    // xy: weights 12 and 13; z: macro variation; w: submerged weight.
    @location(6) w3: vec4<f32>,
    @location(7) @interpolate(flat) consts: u32,
}

// How far a vertex at `rel_xz` (from the eye) has morphed: params y and z
// are the morph start and end distances.
fn terrain_morph(rel_xz: vec2<f32>, params: vec4<u32>) -> f32 {
    let start = bitcast<f32>(params.y);
    let end = bitcast<f32>(params.z);
    return clamp((length(rel_xz) - start) / (end - start), 0.0, 1.0);
}

@vertex
fn vs_terrain(v: TerrainVertexIn, @builtin(instance_index) index: u32) -> TerrainOut {
    let inst = instances[index];
    let t = inst.rel_from_model[3].xyz;
    let k = terrain_morph(v.pos.xz + t.xz, inst.params);
    let local = vec3<f32>(v.pos.x, mix(v.pos.y, v.morph_h, k), v.pos.z);
    let rel = local + t;
    var out: TerrainOut;
    out.clip = frame.clip_from_rel * vec4<f32>(rel, 1.0);
    out.rel_pos = rel;
    out.local = local;
    out.normal = mix(v.normal.xyz, v.normal_target.xyz, k);
    out.w0 = mix(v.w0, v.t0, k);
    out.w1 = mix(v.w1, v.t1, k);
    out.w2 = mix(v.w2, v.t2, k);
    let values = mix(v.w3.xyz, v.t3.xyz, k);
    out.w3 = vec4<f32>(values.xy, mix(v.normal.w, v.normal_target.w, k), values.z);
    out.consts = inst.params.w;
    return out;
}

// Map coordinates (m) of `p` projected along `axis` (0: x, 1: y, 2: z);
// `s` is the sign of the normal along the axis, so side maps read the right
// way round from either side.
fn tri_uv(p: vec3<f32>, axis: u32, s: f32) -> vec2<f32> {
    if axis == 1u {
        return p.xz;
    }
    if axis == 0u {
        return vec2<f32>(-p.z * s, -p.y);
    }
    return vec2<f32>(p.x * s, -p.y);
}

// The world directions of increasing u and v in projection `axis`.
fn tri_tangent(axis: u32, s: f32) -> vec3<f32> {
    if axis == 1u {
        return vec3<f32>(1.0, 0.0, 0.0);
    }
    if axis == 0u {
        return vec3<f32>(0.0, 0.0, -s);
    }
    return vec3<f32>(s, 0.0, 0.0);
}

fn tri_bitangent(axis: u32) -> vec3<f32> {
    if axis == 1u {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    return vec3<f32>(0.0, -1.0, 0.0);
}

// The whole mip level at map coordinates `uv` (texels) of projection `axis`
// (sign `s`) where the surface
// through `p` (camera-relative, normal `n`) meets the ray from the eye: from
// the eye and the surface, as world.wgsl's `view_footprint` and MIP_BIAS
// pick it, not from screen derivatives, which change with the canvas's
// anchor. The texels one pixel spans, at most: along the view's slant in the
// surface the footprint stretches by 1 / (n . v); square to it, it doesn't.
// The map coordinates of a surface vector are its projection along `axis`.
fn terrain_lod(p: vec3<f32>, n: vec3<f32>, axis: u32, s: f32, uv: vec2<f32>) -> u32 {
    if frame.settings.y == 0u {
        return 0u;
    }
    let d = length(p);
    let v = -p / max(d, 1e-6);
    let nv = max(abs(dot(n, v)), 0.1);
    let across = d / frame.sun_params.y;
    var m = v - n * dot(n, v);
    if dot(m, m) < 1e-8 {
        m = tri_tangent(axis, s) - n * dot(n, tri_tangent(axis, s));
    }
    m = normalize(m);
    let w = cross(n, m);
    let rho_m = length(tri_uv(m, axis, s)) * TERRAIN_RHO * across / nv;
    let rho_w = length(tri_uv(w, axis, s)) * TERRAIN_RHO * across;
    let rho = max(rho_m, rho_w);
    // One level would start along a line that runs around the eye. Instead
    // each coarse texel takes over from the four below it at a distance of
    // its own, fixed in the world: more and more of them, until all have.
    let x = log2(max(rho, 1e-6)) + MIP_BIAS + 0.5;
    let coarse = floor(x + 0.5 * LOD_SPREAD);
    let own = lod_scatter(vec2<i32>(floor(uv / exp2(max(coarse, 0.0)))), u32(max(coarse, 0.0)));
    return min(u32(max(floor(x + (own - 0.5) * LOD_SPREAD), 0.0)), MATERIAL_MAX_LOD);
}

// Between 0 and 1 for a texel of a level. Patches start 32 m apart, so only
// the texel's place within 32 m counts and neighbouring patches agree.
fn lod_scatter(texel: vec2<i32>, level: u32) -> f32 {
    let t = vec2<u32>(texel & vec2<i32>((4096 >> level) - 1));
    var h = t.x * 1597334673u ^ t.y * 3812015801u ^ (level + 1u) * 2798796415u;
    h = (h ^ (h >> 15u)) * 2246822519u;
    h = (h ^ (h >> 13u)) * 3266489917u;
    return f32((h ^ (h >> 16u)) >> 8u) / 16777216.0;
}

struct MapTexel {
    base: vec4<f32>,
    surf: vec4<f32>,
}

// Map set `layer`'s texel holding map coordinates `uv` (texels) at `lod`.
fn map_texel(layer: u32, uv: vec2<f32>, lod: u32) -> MapTexel {
    let cell = f32(1u << lod);
    let center = (floor(uv / cell) + 0.5) * cell / MATERIAL_SIZE;
    var t: MapTexel;
    t.base = textureSampleLevel(base_maps, point_repeat, center, layer, f32(lod));
    t.surf = textureSampleLevel(surface_maps, point_repeat, center, layer, f32(lod));
    return t;
}

// Map set `layer` at map coordinates `uv` (texels), mixed by `far` toward
// the same maps spread FAR_SCALE times wider, so tiling doesn't show as a
// grid at a distance. With whole levels, the wide maps' texels at
// `lod - 4` cover the same ground as the near maps' at `lod`, so the mix is
// one colour per texel.
fn terrain_texel(layer: u32, uv: vec2<f32>, lod: u32, far: f32) -> MapTexel {
    var t = map_texel(layer, uv, lod);
    if far > 0.0 {
        let w = map_texel(layer, uv * FAR_SCALE, max(lod, 4u) - 4u);
        t.base = mix(t.base, w.base, far);
        t.surf = mix(t.surf, w.surf, far);
    }
    return t;
}

struct Light2 {
    direct: vec3<f32>,
    indirect: vec3<f32>,
}

// Shader weights for the three terrain receiver types, in order of depth.
fn terrain_shadow_weights(receiver: f32) -> vec3<f32> {
    let water = smoothstep(0.3, 0.475, receiver);
    let bed = smoothstep(0.65, 0.95, receiver);
    return vec3<f32>(1.0 - water, water - bed, bed);
}

// Direct and indirect light on a dielectric at `p` (shading normal `n`,
// geometric `geo_n`), as world.wgsl's fs_main lights its surfaces.
fn terrain_light(p: vec3<f32>, n: vec3<f32>, geo_n: vec3<f32>, plane: vec3<f32>, wet: f32, albedo: vec3<f32>, roughness: f32, ao: f32) -> Light2 {
    let v = normalize(-p);
    let nv = max(dot(n, v), 1e-4);
    let r = clamp(roughness, 0.03, 1.0);
    let a2 = r * r * r * r;
    let f0 = vec3<f32>(0.04);
    var direct = vec3<f32>(0.0);
    var bounce = vec3<f32>(0.0);
    for (var i = 0u; i < min(frame.settings.w, MAX_LIGHTS); i++) {
        let l = frame.lights[i];
        let to_light = l.pos_radius.xyz - p;
        let dist = length(to_light);
        if dist >= l.pos_radius.w {
            continue;
        }
        let ld = to_light / max(dist, 1e-6);
        let e = point_irradiance(l.color.rgb, dist, l.pos_radius.w);
        bounce += e * (0.5 + 0.5 * dot(geo_n, ld)) * shade.params.x;
        let nl = dot(n, ld);
        if nl <= 0.0 || dot(geo_n, ld) <= -0.05 {
            continue;
        }
        var vis = 1.0;
        if l.color.w >= 0.0 {
            vis = soft_shadow(u32(l.color.w), l.pos_radius.xyz, p, geo_n);
        }
        let h = half_vector(ld, v);
        let f = fresnel(f0, dot(v, h));
        let spec = f * ggx(max(dot(n, h), 0.0), a2) * smith(nv, nl, a2);
        let kd = (vec3<f32>(1.0) - f) * albedo / PI;
        direct += (kd + spec) * nl * e * vis;
    }
    if frame.sun_dir.w > 0.0 {
        let ld = frame.sun_dir.xyz;
        let nl = dot(n, ld);
        if nl > 0.0 && dot(geo_n, ld) > -0.05 {
            var vis = 1.0;
            if frame.sun_color.w > 0.0 {
                let weights = terrain_shadow_weights(wet);
                vis = 0.0;
                if weights.x > 0.0 { vis += weights.x * sun_shadow(p, geo_n); }
                if weights.y > 0.0 { vis += weights.y * sun_visibility(p, geo_n, SUN_WATER); }
                if weights.z > 0.0 { vis += weights.z * sun_visibility(p, plane, SUN_BED); }
            }
            let h = half_vector(ld, v);
            let f = fresnel(f0, dot(v, h));
            let spec = f * ggx(max(dot(n, h), 0.0), a2) * smith(nv, nl, a2);
            let kd = (vec3<f32>(1.0) - f) * albedo / PI;
            direct += (kd + spec) * nl * frame.sun_color.rgb * vis;
        }
    }
    let hemi = mix(shade.ground.rgb, shade.sky.rgb, n.y * 0.5 + 0.5);
    let env_spec = f0 * (1.0 - r * 0.7);
    var indirect = (hemi + bounce) * (albedo + env_spec) * ao;
    if shade.params.w > 0.0 {
        let e_sky = sky_irradiance(n) / PI;
        let mirror = sky_radiance(reflect(-v, n));
        indirect += (e_sky * albedo + mix(mirror, e_sky, r) * env_spec) * ao;
    }
    var out: Light2;
    out.direct = direct;
    out.indirect = indirect;
    return out;
}

@fragment
@early_depth_test(force)
fn fs_terrain(in: TerrainOut) -> FragmentOut {
    // Derivatives first, in uniform control flow.
    let dp_dx = dpdxFine(in.local);
    let dp_dy = dpdyFine(in.local);
    let dn_dx = dpdxFine(in.normal);
    let dn_dy = dpdyFine(in.normal);
    let dw0_dx = dpdxFine(in.w0);
    let dw0_dy = dpdyFine(in.w0);
    let dw1_dx = dpdxFine(in.w1);
    let dw1_dy = dpdyFine(in.w1);
    let dw2_dx = dpdxFine(in.w2);
    let dw2_dy = dpdyFine(in.w2);
    let dw3_dx = dpdxFine(in.w3);
    let dw3_dy = dpdyFine(in.w3);

    // The projection the surface faces most picks the texel grid.
    let n0 = normalize(in.normal);
    let a0 = abs(n0);
    var axis = 1u;
    if a0.x > a0.y && a0.x >= a0.z {
        axis = 0u;
    } else if a0.z > a0.y && a0.z > a0.x {
        axis = 2u;
    }
    let sign0 = select(-1.0, 1.0, n0[axis] >= 0.0);
    let uv = tri_uv(in.local, axis, sign0) * TERRAIN_RHO;
    let duv_dx = tri_uv(dp_dx, axis, sign0) * TERRAIN_RHO;
    let duv_dy = tri_uv(dp_dy, axis, sign0) * TERRAIN_RHO;
    let lod = terrain_lod(in.rel_pos, n0, axis, sign0, uv);
    let cell = f32(1u << lod);

    // The screen offset to the texel's centre, along the triangle's plane.
    var s = vec2<f32>(0.0);
    if frame.settings.x != 0u {
        let d = (floor(uv / cell) + 0.5) * cell - uv;
        let det = duv_dx.x * duv_dy.y - duv_dy.x * duv_dx.y;
        if abs(det) > 1e-12 {
            s = vec2<f32>(d.x * duv_dy.y - duv_dy.x * d.y, duv_dx.x * d.y - d.x * duv_dx.y) / det;
        }
    }
    let local = in.local + dp_dx * s.x + dp_dy * s.y;
    let p = in.rel_pos + dp_dx * s.x + dp_dy * s.y;
    let geo_n = normalize(in.normal + dn_dx * s.x + dn_dy * s.y);
    let w0 = max(in.w0 + dw0_dx * s.x + dw0_dy * s.y, vec4<f32>(0.0));
    let w1 = max(in.w1 + dw1_dx * s.x + dw1_dy * s.y, vec4<f32>(0.0));
    let w2 = max(in.w2 + dw2_dx * s.x + dw2_dy * s.y, vec4<f32>(0.0));
    let w3 = in.w3 + dw3_dx * s.x + dw3_dy * s.y;

    // The three heaviest materials.
    var w = array<f32, 14>(
        w0.x, w0.y, w0.z, w0.w,
        w1.x, w1.y, w1.z, w1.w,
        w2.x, w2.y, w2.z, w2.w,
        max(w3.x, 0.0), max(w3.y, 0.0),
    );
    var top = array<f32, 3>(-1.0, -1.0, -1.0);
    var ids = array<u32, 3>(0u, 0u, 0u);
    for (var i = 0u; i < 14u; i++) {
        let x = w[i];
        if x > top[0] {
            top[2] = top[1];
            ids[2] = ids[1];
            top[1] = top[0];
            ids[1] = ids[0];
            top[0] = x;
            ids[0] = i;
        } else if x > top[1] {
            top[2] = top[1];
            ids[2] = ids[1];
            top[1] = x;
            ids[1] = i;
        } else if x > top[2] {
            top[2] = x;
            ids[2] = i;
        }
    }
    var consts = instances[in.consts].rel_from_model;

    // Triplanar weights at the centre, sharpened, and the second projection.
    let a = abs(geo_n);
    let a2 = a * a;
    let a4 = a2 * a2;
    var b = a4 * a4;
    b = b / max(b.x + b.y + b.z, 1e-6);
    var axis2 = 1u;
    var best = -1.0;
    for (var k = 0u; k < 3u; k++) {
        if k != axis && b[k] > best {
            best = b[k];
            axis2 = k;
        }
    }
    let use2 = best > TRIPLANAR_MIN;
    let b1 = select(1.0, b[axis] / (b[axis] + best), use2);
    let b2 = 1.0 - b1;
    let sign2 = select(-1.0, 1.0, geo_n[axis2] >= 0.0);
    let uv1 = tri_uv(local, axis, sign0) * TERRAIN_RHO;
    let uv2 = tri_uv(local, axis2, sign2) * TERRAIN_RHO;
    let lod2 = terrain_lod(in.rel_pos, n0, axis2, sign2, uv2);
    let t1 = normalize(tri_tangent(axis, sign0) - geo_n * dot(tri_tangent(axis, sign0), geo_n));
    let bt1 = normalize(tri_bitangent(axis) - geo_n * dot(tri_bitangent(axis), geo_n));
    let t2 = normalize(tri_tangent(axis2, sign2) - geo_n * dot(tri_tangent(axis2, sign2), geo_n));
    let bt2 = normalize(tri_bitangent(axis2) - geo_n * dot(tri_bitangent(axis2), geo_n));

    // At the texel's centre, so constant across the texel.
    let far = clamp((length(p) - FAR_START) / (FAR_END - FAR_START), 0.0, 1.0);

    var base = array<vec4<f32>, 3>();
    var rough = array<f32, 3>();
    var height = array<f32, 3>();
    var normal = array<vec3<f32>, 3>();
    for (var k = 0u; k < 3u; k++) {
        if top[k] <= 0.0 {
            continue;
        }
        let m = ids[k];
        let layer = u32(consts[m / 4u][m % 4u]);
        let x1 = terrain_texel(layer, uv1, lod, far);
        let xy1 = x1.surf.rg * 2.0 - 1.0;
        let z1 = sqrt(max(1.0 - dot(xy1, xy1), 0.0));
        var nb = (t1 * xy1.x - bt1 * xy1.y + geo_n * z1) * b1;
        var bs = x1.base * b1;
        var sf = x1.surf * b1;
        if use2 {
            let x2 = terrain_texel(layer, uv2, lod2, far);
            let xy2 = x2.surf.rg * 2.0 - 1.0;
            let z2 = sqrt(max(1.0 - dot(xy2, xy2), 0.0));
            nb += (t2 * xy2.x - bt2 * xy2.y + geo_n * z2) * b2;
            bs += x2.base * b2;
            sf += x2.surf * b2;
        }
        base[k] = bs;
        rough[k] = sf.b;
        height[k] = sf.a;
        normal[k] = nb;
    }

    // Height blending: a surface shows where its height plus its weight
    // comes within HEIGHT_DEPTH of the highest, so stones poke through grass.
    var hb = array<f32, 3>();
    var hmax = -1.0;
    for (var k = 0u; k < 3u; k++) {
        hb[k] = select(-10.0, top[k] + height[k], top[k] > 0.0);
        hmax = max(hmax, hb[k]);
    }
    var albedo = vec3<f32>(0.0);
    var ao = 0.0;
    var roughness = 0.0;
    var nsum = vec3<f32>(0.0);
    var total = 0.0;
    for (var k = 0u; k < 3u; k++) {
        let f = max(hb[k] - (hmax - HEIGHT_DEPTH), 0.0);
        albedo += base[k].rgb * f;
        ao += base[k].a * f;
        roughness += rough[k] * f;
        nsum += normal[k] * f;
        total += f;
    }
    let inv = 1.0 / max(total, 1e-6);
    albedo *= inv;
    ao *= inv;
    roughness *= inv;
    var n = normalize(nsum);
    if total <= 0.0 {
        n = geo_n;
    }
    // Macro variation breaks the maps' tiling at a distance.
    let mv = clamp(w3.z, -1.0, 1.0);
    albedo *= vec3<f32>(1.0 + 0.2 * mv, 1.0 + 0.14 * mv, 1.0 + 0.06 * mv);

    albedo *= 1.0 - 0.35 * shade.sky.w;
    albedo = mix(albedo, vec3<f32>(0.65, 0.72, 0.82), shade.ground.w * max(geo_n.y, 0.0) * 0.5);
    roughness = mix(roughness, 0.12, shade.sky.w * 0.8);
    let cross_dp = cross(dp_dx, dp_dy);
    let plane = normalize(cross_dp) * select(-1.0, 1.0, dot(cross_dp, geo_n) > 0.0);
    let wet = clamp(w3.w, 0.0, 1.0);
    let light = terrain_light(p, n, geo_n, plane, wet, albedo, roughness, ao);
    var out: FragmentOut;
    let footprint = cell * sqrt(2.0) / TERRAIN_RHO;
    out.lit = vec4<f32>(clamp(light.direct, vec3<f32>(0.0), vec3<f32>(65504.0)), footprint);
    out.dist = length(in.rel_pos);
    out.mask = FLAG_STATIC;
    out.ambient = vec4<f32>(clamp(light.indirect, vec3<f32>(0.0), vec3<f32>(65504.0)), wet);
    // Match the world/composite attachment contract, including the half
    // precision normal used by the consumer to choose the surface axes.
    let oct = unpack2x16float(pack2x16float(oct_encode(geo_n)));
    let axes = surface_axes(oct_decode(oct));
    let off = p - in.rel_pos;
    out.normal = vec4<f32>(oct, dot(off, axes[0]), dot(off, axes[1]));
    if show_sun_debug(frame.sun_debug.x) {
        let weights = terrain_shadow_weights(wet);
        var color = vec3<f32>(0.0);
        if weights.x > 0.0 { color += weights.x * sun_debug_colour(p, geo_n, SUN_LAND); }
        if weights.y > 0.0 { color += weights.y * sun_debug_colour(p, geo_n, SUN_WATER); }
        if weights.z > 0.0 { color += weights.z * sun_debug_colour(p, plane, SUN_BED); }
        out.lit = vec4<f32>(color, out.lit.a);
        out.ambient = vec4<f32>(0.0, 0.0, 0.0, wet);
    }
    return out;
}

const MASK_WATER_SURFACE: u32 = 4u; // Matches composite.wgsl.
const MASK_WATER_UNDERSIDE: u32 = 8u;

// Matches `WaterVertex` in terrain.rs.
struct WaterVertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) depth: f32,
    @location(2) course_flow: vec3<f32>,
    @location(3) course_uv: vec2<f32>,
    @location(4) scatter: vec3<f32>,
    @location(5) absorption: vec3<f32>,
    @location(6) foam: vec2<f32>,
    @location(7) course_normal: vec3<f32>,
    @location(8) wave_kind_flow: vec2<u32>,
    @location(9) wave_amplitude: f32,
    @location(10) body_id: u32,
}

struct WaterOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel_pos: vec3<f32>,
    @location(1) @interpolate(flat) river: u32,
    @location(2) uv: vec2<f32>,
    @location(3) course_flow: vec3<f32>,
    @location(4) @interpolate(flat) scatter: vec3<f32>,
    @location(5) @interpolate(flat) absorption: vec3<f32>,
    @location(6) @interpolate(flat) foam: vec2<f32>,
    @location(7) course_normal: vec3<f32>,
    @location(8) @interpolate(flat) wave_kind_flow: vec2<u32>,
    @location(9) @interpolate(flat) wave_amplitude: f32,
    @location(10) base_y: f32,
    @location(11) @interpolate(flat) sampled: u32,
    @location(12) @interpolate(flat) domain_body: vec2<u32>,
}

struct WaterFrame {
    eye_time: vec4<f32>,
    depth_foam_origin: vec4<f32>,
    absorption: vec4<f32>,
    scatter: vec4<f32>,
    wave_origin: vec2<f32>,
    wave_tick: u32,
    wave_subtick: f32,
    // xz: fixed grid centre relative to the eye. w: shore heights available.
    ocean_offset: vec4<f32>,
    domain_eye: vec4<f32>,
    domain_chunk_mode: vec4<u32>,
    ocean_domain: vec4<f32>,
}
@group(1) @binding(0) var<uniform> water_frame: WaterFrame;
@group(1) @binding(1) var opaque_lit: texture_2d_array<f32>;
@group(1) @binding(2) var opaque_ambient: texture_2d_array<f32>;
@group(1) @binding(3) var opaque_dist: texture_2d_array<f32>;
@group(1) @binding(4) var opaque_normal: texture_2d_array<f32>;
@group(1) @binding(5) var shore_height: texture_2d<f32>;
@group(1) @binding(6) var near_water: texture_2d<f32>;
@group(1) @binding(7) var ocean_coverage: texture_2d<f32>;

fn outside_ocean_domain(in: WaterOut) -> bool {
    let domain = water_frame.ocean_domain;
    if in.domain_body.x != 4u || domain.z == 0.0 { return false; }
    let p = in.rel_pos.xz * domain.z + domain.xy;
    let size = vec2<f32>(textureDimensions(ocean_coverage));
    if any(p < vec2<f32>(0.0)) || any(p >= size) { return false; }
    let cell = vec2<i32>(max(p - domain.w, vec2<f32>(0.0)));
    return textureLoad(ocean_coverage, cell, 0).r == 0.0;
}

// The same displaced terrain patches, seen from above on the metre grid.
// Match the 128 m half-width and 512 texels in water.rs.
const SHORE_RADIUS: f32 = 128.0;

struct ShoreOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) height: f32,
}

@vertex
fn vs_shore(@location(0) pos: vec3<f32>, @location(1) morph_h: f32,
    @builtin(instance_index) index: u32) -> ShoreOut {
    let inst = instances[index];
    let t = inst.rel_from_model[3].xyz;
    let xz = pos.xz + t.xz;
    let k = terrain_morph(xz, inst.params);
    let p = (xz - water_frame.ocean_offset.xz) / SHORE_RADIUS;
    return ShoreOut(vec4<f32>(p.x, -p.y, 0.0, 1.0), mix(pos.y, morph_h, k) + t.y);
}

@fragment
fn fs_shore(in: ShoreOut) -> @location(0) f32 {
    return in.height;
}

fn ground_above_water(in: WaterOut) -> bool {
    let xz = in.rel_pos.xz - water_frame.ocean_offset.xz + SHORE_RADIUS;
    if any(xz < vec2<f32>(0.0)) || any(xz >= vec2<f32>(SHORE_RADIUS * 2.0)) {
        return false;
    }
    let cell = vec2<i32>(floor(xz)) * 2;
    let f = fract(xz);
    // The diagonal sample pair is shared by both triangles of the cell;
    // take the third sample on the same side as the water fragment.
    let a = textureLoad(shore_height, cell, 0).r;
    if a < -1e19 { return false; }
    let d = textureLoad(shore_height, cell + vec2<i32>(1, 1), 0).r;
    let b = textureLoad(shore_height, cell + select(vec2<i32>(0, 1), vec2<i32>(1, 0), f.x > f.y), 0).r;
    let y = a + 2.0 * (min(f.x, f.y) - 0.25) * (d - a) + 2.0 * abs(f.x - f.y) * (b - a);
    return y > in.base_y;
}

fn water_pattern(p: vec2<f32>) -> f32 {
    // Four metre period divides every terrain patch origin, including
    // coarse patches; eye phase is reduced in f64 before GPU conversion.
    return sin(p.x * PI + sin(p.y * PI * 0.5)) * sin(p.y * PI - sin(p.x * PI * 0.5));
}

fn foam_cell(cell: vec2<i32>) -> f32 {
    let c = vec2<u32>(cell & vec2<i32>(65535));
    var h = c.x * 1597334677u ^ c.y * 3812015801u;
    h = (h ^ (h >> 16u)) * 2246822519u;
    return f32(h >> 8u) / 16777216.0;
}

fn foam_pattern(uv: vec2<f32>, origin: vec2<i32>) -> f32 {
    // Blend the irregular half-metre cell values at the snapped water
    // texel. The cell origin keeps the noise continuous across wave periods.
    let cell = vec2<i32>(floor(uv)) + origin;
    let t = smoothstep(vec2<f32>(0.0), vec2<f32>(1.0), fract(uv));
    let a = mix(foam_cell(cell), foam_cell(cell + vec2<i32>(1, 0)), t.x);
    let b = mix(foam_cell(cell + vec2<i32>(0, 1)), foam_cell(cell + vec2<i32>(1, 1)), t.x);
    return mix(a, b, t.y);
}

fn ocean_height(amplitude: f32, uv: vec2<f32>, rel: vec2<f32>, kind: u32, spacing: f32) -> f32 {
    return water_wave(kind, amplitude, uv, rel, water_frame.wave_tick, water_frame.wave_subtick, 0u, spacing).shape.x;
}

fn ocean_grid_height(amplitude: f32, uv: vec2<f32>, rel: vec2<f32>, kind: u32, spacing: f32) -> f32 {
    let cell = floor(uv / spacing) * spacing;
    let f = (uv - cell) / spacing;
    let a = cell - uv;
    if all(a == vec2<f32>(0.0)) {
        return ocean_height(amplitude, uv, rel, kind, spacing);
    }
    let b = a + select(vec2<f32>(0.0, spacing), vec2<f32>(spacing, 0.0), f.x >= f.y);
    let c = a + spacing;
    let h_a = ocean_height(amplitude, uv + a, rel + a, kind, spacing);
    let h_b = ocean_height(amplitude, uv + b, rel + b, kind, spacing);
    let h_c = ocean_height(amplitude, uv + c, rel + c, kind, spacing);
    return h_a * (1.0 - max(f.x, f.y)) + h_b * abs(f.x - f.y) + h_c * min(f.x, f.y);
}

fn ocean_displacement(amplitude: f32, uv: vec2<f32>, rel: vec2<f32>, kind: u32) -> f32 {
    let ring = max(abs(rel.x), abs(rel.y));
    if ring >= 116.0 { return 0.0; }
    // Each fine ring lies on its parent triangles before the earliest place
    // a snapped tile can switch to that parent. Parent grids share the
    // world origin so a tile change leaves the tessellated surface in place.
    var spacing = 0.5;
    var fade = vec2<f32>(8.0, 12.0);
    if ring >= 12.0 {
        spacing = 1.0;
        fade = vec2<f32>(22.0, 28.0);
    }
    if ring >= 28.0 {
        spacing = 2.0;
        fade = vec2<f32>(48.0, 60.0);
    }
    if ring >= 60.0 {
        return ocean_grid_height(amplitude, uv, rel, kind, 4.0);
    }
    let h = ocean_grid_height(amplitude, uv, rel, kind, spacing);
    if ring <= fade.x { return h; }
    let parent = ocean_grid_height(amplitude, uv, rel, kind, spacing * 2.0);
    return mix(h, parent, smoothstep(fade.x, fade.y, ring));
}

fn water_vertex(v: WaterVertexIn, index: u32) -> WaterOut {
    let t = instances[index].rel_from_model[3].xyz;
    var out: WaterOut;
    out.rel_pos = select(v.pos + t, v.pos, v.depth == -1.0 || v.depth == -2.0);
    if v.depth == -4.0 {
        out.rel_pos = v.pos + vec3<f32>(water_frame.ocean_offset.x, t.y, water_frame.ocean_offset.z);
    }
    out.river = u32(v.depth == -2.0 || v.depth == -3.0);
    out.sampled = u32(v.depth >= 0.0);
    if water_frame.domain_chunk_mode.w == WATER_DOMAIN {
        // Authored, generated river, generated pool, sampled patch, ocean.
        var domain = 0u;
        if v.depth == -3.0 { domain = 1u; }
        if out.sampled != 0u { domain = select(3u, 2u, v.body_id != 0u); }
        out.domain_body = vec2<u32>(domain, v.body_id);
    }
    if v.depth == -4.0 { out.domain_body.x = 4u; }
    out.base_y = out.rel_pos.y;
    out.uv = select(out.rel_pos.xz + water_frame.eye_time.xz, v.course_uv, out.river != 0u);
    let uv = select(out.rel_pos.xz + water_frame.wave_origin, v.course_uv, out.river != 0u);
    if v.depth == -4.0 {
        out.rel_pos.y += ocean_displacement(v.wave_amplitude, uv, out.rel_pos.xz, v.wave_kind_flow.x);
    } else {
        out.rel_pos.y += water_wave(v.wave_kind_flow.x, v.wave_amplitude, uv, out.rel_pos.xz,
            water_frame.wave_tick, water_frame.wave_subtick, v.wave_kind_flow.y, 0.0).shape.x;
    }
    out.clip = frame.clip_from_rel * vec4<f32>(out.rel_pos, 1.0);
    out.course_flow = v.course_flow;
    out.scatter = v.scatter;
    out.absorption = v.absorption;
    out.foam = v.foam;
    out.course_normal = v.course_normal;
    out.wave_kind_flow = v.wave_kind_flow;
    out.wave_amplitude = v.wave_amplitude;
    return out;
}

@vertex
fn vs_water(v: WaterVertexIn, @builtin(instance_index) index: u32) -> WaterOut {
    return water_vertex(v, index);
}

// Half a metre about the eye, rasterized from above with the same
// displaced triangles as the surface pass. Match near_water_depth.
@vertex
fn vs_water_near(v: WaterVertexIn, @builtin(instance_index) index: u32) -> WaterOut {
    var out = water_vertex(v, index);
    let p = out.rel_pos;
    out.clip = vec4<f32>(p.x * 4.0, -p.z * 4.0, 0.5 + p.y / 4.0, 1.0);
    return out;
}

@fragment
fn fs_water_near(in: WaterOut) -> @location(0) vec4<f32> {
    // Store height and its triangle derivatives per map pixel so the
    // composite can reconstruct the plane at its near-plane ray point.
    let height = in.rel_pos.y;
    let slope = vec2<f32>(dpdxFine(height), dpdyFine(height));
    if outside_ocean_domain(in) { discard; }
    if water_frame.ocean_offset.w > 0.0 && ground_above_water(in) {
        discard;
    }
    return vec4<f32>(height, slope, 1.0);
}

struct WaterRayHit {
    light: vec3<f32>,
    distance: f32,
    coverage: f32,
    occluded: bool,
}

// Trace either branch of the interface ray against the preserved opaque
// canvas. A positive gap puts the ray behind the visible opaque surface.
fn water_ray_gap(clip: vec4<f32>, p: vec3<f32>, size: vec2<i32>, layer: i32) -> vec2<f32> {
    let ndc = clip.xy / max(clip.w, 1e-5);
    let edge = 1.0 - max(abs(ndc.x), abs(ndc.y));
    if edge <= 0.0 || clip.w <= 0.0 {
        return vec2<f32>(-1.0, -1.0);
    }
    let pixel = vec2<i32>((ndc * vec2<f32>(0.5, -0.5) + 0.5) * vec2<f32>(size));
    let depth = textureLoad(opaque_dist, clamp(pixel, vec2<i32>(0), size - 1), layer, 0).r;
    return vec2<f32>(select(-1.0, length(p) - depth, depth > 0.0), edge);
}

fn trace_water_ray(origin: vec3<f32>, dir: vec3<f32>, reach: f32, medium: vec3<f32>, reflected: bool, layer: i32) -> WaterRayHit {
    let size = vec2<i32>(textureDimensions(opaque_dist));
    let a = frame.clip_from_rel * vec4<f32>(origin, 1.0);
    let b = frame.clip_from_rel * vec4<f32>(dir, 0.0);
    let elevation = dot(dir, medium);
    let eye_distance = length(origin);
    let eye_elevation = abs(dot(origin, medium)) / max(eye_distance, 1e-5);
    // A resolved water texel can project a contact edge over more of the
    // canvas. Widen the validation band in that case, including the near
    // head, while keeping the distant grazing reflection continuous.
    let texel_height = frame.sun_params.y / (16.0 * max(eye_distance, 1e-5) * f32(size.y));
    let resolved = smoothstep(0.020, 0.035, texel_height)
        * select(1.0, 0.0, water_frame.depth_foam_origin.w > 0.0);
    let steep = select(smoothstep(0.24, 0.42, eye_elevation),
        smoothstep(mix(0.58, 0.24, resolved), mix(0.68, 0.42, resolved), eye_elevation)
            * smoothstep(0.06, 0.22, elevation),
        reflected);
    // A contact spans an angular footprint around the interface. Its
    // depth grows with distance, so the same check works at both scales.
    let contact_depth = max(eye_distance * 0.38, 1e-5);
    var before = 0.0;
    var t = 0.055;
    var occluded = false;
    for (var step = 0u; step < 17u; step++) {
        let gap = water_ray_gap(a + b * t, origin + dir * t, size, layer);
        if gap.y < 0.0 {
            occluded = false;
            break;
        }
        if gap.x >= 0.0 {
            var lo = before;
            var hi = t;
            for (var j = 0u; j < 9u; j++) {
                let mid = (lo + hi) * 0.5;
                if water_ray_gap(a + b * mid, origin + dir * mid, size, layer).x >= 0.0 {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            let clip = a + b * hi;
            let ndc = clip.xy / max(clip.w, 1e-5);
            let edge = 1.0 - max(abs(ndc.x), abs(ndc.y));
            let center = (ndc * vec2<f32>(0.5, -0.5) + 0.5) * vec2<f32>(size) - 0.5;
            let corner = vec2<i32>(floor(center));
            let f = fract(center);
            let p = origin + dir * hi;
            let depth = length(p);
            let thickness = clamp(depth * 0.008, 0.035, 0.40);
            // Offset the hit direction to each source texel's centre
            // before reconstructing its position from radial depth.
            let m = frame.clip_from_rel;
            let forward = vec3<f32>(m[0].w, m[1].w, m[2].w);
            let row_x = vec3<f32>(m[0].x, m[1].x, m[2].x);
            let row_y = vec3<f32>(m[0].y, m[1].y, m[2].y);
            let right = row_x - forward * dot(row_x, forward);
            let up = row_y - forward * dot(row_y, forward);
            let dx = right * (2.0 * clip.w / (f32(size.x) * dot(right, right)));
            let dy = up * (-2.0 * clip.w / (f32(size.y) * dot(up, up)));
            var light = vec3<f32>(0.0);
            var coverage = 0.0;
            var distance = 0.0;
            for (var i = 0u; i < 4u; i++) {
                let xy = vec2<i32>(i32(i & 1u), i32(i >> 1u));
                let pixel = clamp(corner + xy, vec2<i32>(0), size - 1);
                let opaque = textureLoad(opaque_dist, pixel, layer, 0).r;
                if opaque <= 0.0 { continue; }
                let offset = vec2<f32>(pixel) - center;
                let sample_pos = normalize(p + dx * offset.x + dy * offset.y) * opaque;
                let nd = textureLoad(opaque_normal, pixel, layer, 0);
                let normal = oct_decode(nd.xy);
                let weight = mix(1.0 - f, f, vec2<f32>(xy));
                let plane_gap = abs(dot(sample_pos - p, normal));
                let contact = 1.0 - smoothstep(thickness * 0.2, thickness, plane_gap);
                let submerged = dot(sample_pos - origin, medium);
                let valid = smoothstep(-0.04, 0.02, submerged);
                var support = contact * valid;
                var tap_distance = hi;
                // On steep rays, a depth discontinuity can appear close
                // to the march without the ray meeting its source texel.
                // Require a front-side intersection within that footprint.
                let incidence = dot(dir, normal);
                let t_plane = hi + dot(sample_pos - p, normal) / min(incidence, -0.001);
                let separation = submerged / contact_depth;
                var contact_angle = steep;
                if reflected && water_frame.ocean_offset.y > 0.0 {
                    let ground = textureLoad(opaque_dist, pixel, 1, 0).r;
                    if ground <= 0.0 || ground - opaque > thickness {
                        // A silhouette can occupy the same source texel as
                        // the projected reflection even at a moderate angle.
                        contact_angle = max(steep, smoothstep(0.32, 0.50, eye_elevation));
                    }
                }
                let interface_contact = contact_angle * (1.0 - smoothstep(1.0, 2.0, separation));
                if interface_contact > 0.0 {
                    var plane_support = 0.0;
                    if incidence < -0.001 && t_plane >= before && t_plane <= t {
                        let q = a + b * t_plane;
                        let tap = (q.xy / max(q.w, 1e-5) * vec2<f32>(0.5, -0.5) + 0.5)
                            * vec2<f32>(size) - 0.5 - vec2<f32>(pixel);
                        // Suppress a second silhouette where the surface
                        // and an opaque tap occupy the same contact band.
                        plane_support = (1.0 - smoothstep(0.35, 0.85, max(abs(tap.x), abs(tap.y))))
                            * smoothstep(0.35, 1.0, separation);
                        tap_distance = mix(hi, t_plane, interface_contact);
                    }
                    support = mix(support, plane_support, interface_contact);
                }
                // At the bank a tap can straddle the interface. Its plane
                // still supports a reflected hit if the ray meets it in
                // the submerged part of that same source footprint.
                if reflected && valid < 1.0 && submerged > -0.04 && elevation < 0.06 {
                    if incidence < -0.001 {
                        if t_plane >= 0.0 && t_plane < reach {
                            let q = a + b * t_plane;
                            let tap = (q.xy / max(q.w, 1e-5) * vec2<f32>(0.5, -0.5) + 0.5)
                                * vec2<f32>(size) - 0.5 - vec2<f32>(pixel);
                            let bank = 1.0 - smoothstep(0.5, 1.0, max(abs(tap.x), abs(tap.y)));
                            // Only the additional bank support pulls the
                            // reflected leg toward the extrapolated plane.
                            tap_distance = mix(hi, t_plane, max(bank - support, 0.0));
                            support = max(support, bank);
                        }
                    }
                }
                let k = weight.x * weight.y * support;
                if k <= 0.0 { continue; }
                var radiance = textureLoad(opaque_lit, pixel, layer, 0).rgb + textureLoad(opaque_ambient, pixel, layer, 0).rgb;
                // The world key light becomes the moon after sunset. The
                // direct underwater view only projects solar caustics.
                if reflected && frame.sun_params.z > 0.0 {
                    let axes = surface_axes(normal);
                    let texel = sample_pos + axes[0] * nd.z + axes[1] * nd.w;
                    radiance *= underwater_caustic(texel, max(water_frame.depth_foam_origin.x, 0.0),
                        frame.sun_dir.xyz, water_frame.eye_time.xz, water_frame.eye_time.w);
                }
                light += radiance * k;
                coverage += k;
                distance += tap_distance * k;
            }
            if coverage > 1e-5 {
                let end_fade = 1.0 - smoothstep(reach * 0.75, reach, hi);
                let start_fade = select(smoothstep(0.0, 0.11, hi), 1.0, reflected);
                // Isolated projected taps leave bright pinholes along a
                // steep silhouette. Require a supported footprint there.
                let contact = steep * (1.0 - smoothstep(1.0, 2.0, hi * elevation / contact_depth));
                let support_fade = mix(1.0, smoothstep(0.12, 0.42, coverage), contact);
                return WaterRayHit(light / coverage, distance / coverage,
                    coverage * support_fade * smoothstep(0.0, 0.12, edge) * start_fade * end_fade, occluded);
            }
            // A ray can pass behind a silhouette without touching the
            // foreground. Keep looking for visible geometry farther along it.
            occluded = true;
        }
        if t >= reach { break; }
        before = t;
        t = min(t * 1.5 + 0.055, reach);
    }
    return WaterRayHit(vec3<f32>(0.0), 0.0, 0.0, occluded);
}

fn reflected_contrast(hit: WaterRayHit, body: vec3<f32>, absorption: vec3<f32>, depth: f32) -> vec3<f32> {
    if water_frame.domain_chunk_mode.w == NO_DEPTH_ABSORPTION {
        return (hit.light - body) * hit.coverage;
    }
    let lit = hit.light * exp(-water_frame.absorption.rgb * depth);
    return (lit - body) * water_transmittance(absorption, depth, hit.distance) * hit.coverage;
}

fn underwater_reflection(origin: vec3<f32>, dir: vec3<f32>, up: vec3<f32>, body: vec3<f32>,
    absorption: vec3<f32>, depth: f32) -> vec3<f32> {
    let reach = water_visibility(depth);
    let hit = trace_water_ray(origin, dir, reach, -up, true, 0);
    var contrast = reflected_contrast(hit, body, absorption, depth);
    // A foreground silhouette can hide the entire central ray. Fill its
    // missing coverage with broad, lateral rays through visible background.
    // Rays aimed outside the canvas still fade to the scattering colour.
    if hit.occluded && hit.coverage < 1.0 {
        let side = cross(dir, up);
        let offset = side * 0.12;
        let left = trace_water_ray(origin, normalize(dir - offset), reach, -up, true, 0);
        let right = trace_water_ray(origin, normalize(dir + offset), reach, -up, true, 0);
        contrast += (reflected_contrast(left, body, absorption, depth)
            + reflected_contrast(right, body, absorption, depth)) * (0.5 * (1.0 - hit.coverage));
    }
    return body + contrast;
}

// cos_i and cos_t are measured from the two normals facing their media.
fn dielectric_fresnel(cos_i: f32, cos_t: f32, eta: f32) -> f32 {
    let s = (eta * cos_i - cos_t) / max(eta * cos_i + cos_t, 1e-5);
    let p = (cos_i - eta * cos_t) / max(cos_i + eta * cos_t, 1e-5);
    return 0.5 * (s * s + p * p);
}

fn underwater_transmission(origin: vec3<f32>, refracted: vec3<f32>, base_up: vec3<f32>) -> vec3<f32> {
    var sky = shade.sky.rgb;
    if shade.params.w > 0.0 {
        sky = sky_radiance(refracted);
    }
    let hit = trace_water_ray(origin, refracted, 80.0, base_up, false, 0);
    var transmitted = mix(sky, hit.light, hit.coverage);
    // A model can hide the bank from the eye while the bent ray
    // passes it. Replace sky only where the bank adds coverage.
    if hit.coverage < 1.0 && water_frame.ocean_offset.y > 0.0 {
        let bank = trace_water_ray(origin, refracted, 80.0, base_up, false, 1);
        let extra = max(bank.coverage - hit.coverage, 0.0);
        transmitted += (bank.light - sky) * extra;
    }
    let horizon = smoothstep(0.0, 0.04, dot(refracted, base_up));
    return mix(sky, transmitted, horizon);
}

// Vary luminance by body index and world cell within each source hue.
fn domain_shade(in: WaterOut, under: bool) -> FragmentOut {
    let colors = array(
        vec3<f32>(0.06, 0.34, 0.95), // authored: blue
        vec3<f32>(0.06, 0.55, 0.15), // generated river: green
        vec3<f32>(0.55, 0.12, 0.85), // generated pool: violet
        vec3<f32>(0.92, 0.31, 0.06), // sampled patch: orange
        vec3<f32>(0.04, 0.63, 0.68), // ocean: cyan
    );
    let chunk_size = water_frame.domain_eye.w;
    let cell = (in.rel_pos + water_frame.domain_eye.xyz) / chunk_size;
    let chunk = water_frame.domain_chunk_mode.xyz + bitcast<vec3<u32>>(vec3<i32>(floor(cell)));
    let column = chunk.x * 1664525u + chunk.z * 1013904223u;
    let hash = (column ^ (chunk.y * 2246822519u) ^ (in.domain_body.y * 3266489917u));
    let tint = f32((hash ^ (hash >> 16u)) & 255u) / 255.0;
    var rgb = colors[in.domain_body.x] * mix(0.5, 1.0, tint);
    let edge = min(fract(cell), 1.0 - fract(cell)) * chunk_size;
    // A constant world-space width makes the overlay comparable across canvas sizes.
    if edge.y < 0.12 && (in.river != 0u || in.domain_body.x == 3u) { rgb *= 0.35; }
    if min(edge.x, edge.z) < 0.12 { rgb = vec3<f32>(2.0); }
    var out: FragmentOut;
    out.lit = vec4<f32>(rgb, 1.0);
    out.dist = length(in.rel_pos);
    out.mask = FLAG_STATIC | MASK_WATER_SURFACE | select(0u, MASK_WATER_UNDERSIDE, under);
    out.normal = vec4<f32>(oct_encode(vec3<f32>(0.0, 1.0, 0.0)), 0.0, 0.0);
    return out;
}

// Beer-Lambert transmission of the preserved opaque scene.
@fragment
fn fs_water(in: WaterOut, @builtin(front_facing) front: bool) -> FragmentOut {
    let debug = water_frame.domain_chunk_mode.w;
    let course_frame = in.river != 0u && debug != NO_COURSE_FRAME;
    let base = vec3<f32>(in.rel_pos.x, in.base_y, in.rel_pos.z);
    let base_plane = cross(dpdxFine(base), dpdyFine(base));
    if outside_ocean_domain(in) { discard; }
    var up = vec3<f32>(0.0, 1.0, 0.0);
    if course_frame { up = normalize(in.course_normal); }
    // A custom field's sampled-water fallback can have sloped triangles.
    if in.sampled != 0u {
        up = normalize(base_plane) * select(-1.0, 1.0, base_plane.y > 0.0);
    }
    // The clipped ray starts at the near plane. Resolve its medium with
    // the same displaced triangle map as the opaque and sky rays.
    let near = water_frame.depth_foam_origin.w;
    var under = !front;
    if near > 0.0 {
        let p = in.rel_pos * (near * in.clip.w);
        under = near_water_depth(near_water, p, water_frame.depth_foam_origin.x) > 0.0;
    }
    // A crest over a dry footprint can overtake the opaque depth. Terrain
    // directly beneath the fragment defines the shoreline for every body.
    if water_frame.ocean_offset.w > 0.0 && in.rel_pos.y > in.base_y && ground_above_water(in) {
        discard;
    }
    if debug == WATER_DOMAIN { return domain_shade(in, under); }
    let size = vec2<i32>(textureDimensions(opaque_dist));
    let pix = clamp(vec2<i32>(in.clip.xy), vec2<i32>(0), size - 1);
    let sampled_distance = textureLoad(opaque_dist, pix, 0, 0).r;
    let ray = normalize(in.rel_pos);
    let sampled_bottom = ray * sampled_distance;
    let footprint = view_footprint(in.rel_pos, up, vec3<f32>(1.0,0.0,0.0), vec3<f32>(0.0,0.0,1.0), frame.sun_params.y);
    let level = clamp(log2(max(footprint * 16.0, 1.0)) + MIP_BIAS, 0.0, 9.0);
    let waves = in.wave_amplitude > 0.0;
    let mip = water_mip(level, under);
    let rho = mip.x;
    let blend = mip.y;
    let uv = select(water_texel(in.uv, rho, blend), in.uv, debug == NO_LATTICE_SNAP);
    let delta = uv - in.uv;
    // A tapered or folded strip has a different UV transform on each
    // triangle. Use the shared course frame for shading across their join.
    let tangent = in.course_flow.xy / max(length(in.course_flow.xy), 1e-5);
    let across = vec2<f32>(-tangent.y, tangent.x);
    let delta_xz = select(delta, tangent * delta.x + across * delta.y, course_frame);
    let snap_offset = vec3<f32>(delta_xz.x, -dot(up.xz, delta_xz) / max(up.y, 0.001), delta_xz.y);
    // At grazing incidence a single coarse water texel can cover a large
    // patch of swell. Fine ripples have already faded at this footprint.
    // Keep the broad wave and view direction continuous across those cells.
    // For underside rays the generic footprint's 0.1 slant floor would
    // leave short ripples resolved well past the grazing sampling limit.
    let slant = abs(dot(up, ray));
    let grazing_footprint = length(in.rel_pos) / (frame.sun_params.y * max(slant, 0.035));
    let detail = 1.0 - smoothstep(0.1, 0.5, select(footprint, max(footprint, grazing_footprint), under));
    let wave_snap_weight = select(1.0 - smoothstep(0.25, 0.8, footprint), detail, in.wave_kind_flow.x == 1u || under);
    // Calm pools retain the snapped position for stable lighting on a
    // turn. Rivers use the course-frame offsets, which fade at distance.
    let near_fade = smoothstep(0.06, 0.32, length(in.rel_pos));
    let snap_weight = select(1.0, wave_snap_weight, waves || under || in.river != 0u) * near_fade;
    let p = in.rel_pos + snap_offset * snap_weight;
    let time = water_frame.eye_time.w;
    let advected = uv - vec2<f32>(in.course_flow.z * time, 0.0);
    let ripple = water_pattern(advected + vec2<f32>(time * 0.03, -time * 0.02));
    let base_up = up;
    // The high-frequency ripples still scatter light once they are too
    // small to resolve. Their two slopes each have an amplitude of 0.025.
    var variance = 0.0;
    var lake_chop = 0.0;
    if waves {
        variance = 0.000625 * (1.0 - detail * detail);
        let course_uv = mix(in.uv, uv, select(snap_weight, 1.0, under));
        let surface_uv = select(p.xz + water_frame.wave_origin, course_uv, in.river != 0u);
        let wave_pos = select(in.rel_pos, p, under);
        let distance = length(wave_pos);
        let slant = max(abs(dot(up, wave_pos / max(distance, 1e-5))), 0.035);
        let wave_footprint = max(select(footprint, snap_weight / rho, under), distance / (frame.sun_params.y * slant));
        let wave = water_wave(in.wave_kind_flow.x, in.wave_amplitude, surface_uv, p.xz,
            water_frame.wave_tick, water_frame.wave_subtick, in.wave_kind_flow.y, wave_footprint);
        var slope = select(wave.shape.yz, tangent * wave.shape.y + across * wave.shape.z, course_frame);
        slope += wave.shape.w * p.xz / max(length(p.xz), 0.001);
        up = normalize(up - vec3<f32>(slope.x, 0.0, slope.y) * up.y);
        // The visible ripple pattern leaves shorter capillary waves
        // unresolved, particularly along the grazing pixel footprint.
        let capillary = 0.0014 * smoothstep(0.035, 0.2, wave_footprint);
        variance += wave.slope_variance + capillary;
        lake_chop = 0.35 * (1.0 - smoothstep(0.65, 1.5, wave_footprint));
    }
    // A specular ray turns by twice the micro-normal tilt. At grazing
    // incidence use the broad normal where this unresolved lobe straddles
    // the horizon, so one ripple tap cannot turn the reflection on and off.
    let ripple_weight = detail * select(1.0, smoothstep(0.02, 0.09, slant), under);
    let n = normalize(up + ripple_weight * vec3<f32>(0.025 * ripple, 0.0, 0.025 * water_pattern(advected.yx)));
    if under {
        let eye_depth = max(water_frame.depth_foam_origin.x, 0.0);
        let body = select(underwater_scatter(water_frame.scatter.rgb, water_frame.absorption.rgb, eye_depth),
            water_frame.scatter.rgb, debug == NO_DEPTH_ABSORPTION);
        let reflected = reflect(ray, -n);
        var light = body;
        if debug != NO_REFLECTION_TRACE && dot(reflected, base_up) < 0.0 {
            light = underwater_reflection(in.rel_pos, reflected, base_up, body, in.absorption, eye_depth);
        }
        let nv = clamp(dot(n, ray), 0.0, 1.0);
        let eta = 1.333;
        // Unresolved slopes soften the critical rim. Evaluate the Fresnel
        // term at the mean incidence of the part of the lobe that transmits.
        let spread = 0.012 + min(sqrt(variance), 0.035);
        let critical = sqrt(1.0 - 1.0 / (eta * eta));
        let window = smoothstep(critical - spread, critical + spread, nv);
        if debug != NO_TRANSMISSION && window > 0.0 {
            let cos_i = max(nv, 0.5 * (critical + nv + spread));
            let sin_t = eta * sqrt(max(1.0 - cos_i * cos_i, 0.0));
            let cos_t = sqrt(max(1.0 - sin_t * sin_t, 0.0));
            let central_weight = 1.0 - dielectric_fresnel(cos_i, cos_t, eta);
            let transmission = window * central_weight;
            let tangent_ray = ray - nv * n;
            let tangent_length = max(length(tangent_ray), 1e-5);
            let refracted = tangent_ray * (sin_t / tangent_length) + cos_t * n;
            var transmitted = underwater_transmission(in.rel_pos, refracted, base_up);
            let rim = 1.0 - smoothstep(critical + spread, critical + 2.0 * spread, nv);
            if rim > 0.0 {
                // Refraction stretches the transmitting slope band near the
                // critical angle. Its mean ray can clear a low bank that the
                // shallow part of the band sees. Sample that part separately.
                let shallow_i = mix(max(critical, nv - spread), cos_i, 0.25);
                let shallow_sin = eta * sqrt(max(1.0 - shallow_i * shallow_i, 0.0));
                let shallow_cos = sqrt(max(1.0 - shallow_sin * shallow_sin, 0.0));
                let shallow = tangent_ray * (shallow_sin / tangent_length) + n * shallow_cos;
                let shallow_light = underwater_transmission(in.rel_pos, shallow, base_up);
                let shallow_weight = 1.0 - dielectric_fresnel(shallow_i, shallow_cos, eta);
                transmitted = mix(transmitted, shallow_light,
                    rim * shallow_weight / max(shallow_weight + central_weight, 1e-5));
            }
            light = mix(light, transmitted, transmission);
        }
        if debug == WATER_SHADOW_CASCADES {
            let tint = sun_cascade_tint(p, SUN_WATER);
            light = tint.rgb * mix(0.3, 1.4, tint.w);
        } else if show_sun_debug(debug) {
            light = sun_debug_colour(p, n, SUN_WATER);
        }
        var out: FragmentOut;
        out.lit = vec4<f32>(clamp(light, vec3<f32>(0.0), vec3<f32>(65504.0)), 1.0);
        out.dist = length(in.rel_pos);
        out.mask = FLAG_STATIC | MASK_WATER_SURFACE | MASK_WATER_UNDERSIDE;
        out.ambient = vec4<f32>(0.0);
        let oct = unpack2x16float(pack2x16float(oct_encode(-base_up)));
        let axes = surface_axes(oct_decode(oct));
        let off = p - in.rel_pos;
        out.normal = vec4<f32>(oct, dot(off, axes[0]), dot(off, axes[1]));
        return out;
    }
    let v = normalize(-p);
    let r2 = WATER_ROUGHNESS * WATER_ROUGHNESS;
    let a2 = r2 * r2 + variance;
    // At grazing angles unresolved slopes span the sky's steep horizon
    // gradient. Average over that angular spread around the broad normal.
    let sky_blur = smoothstep(0.00003, 0.001, variance);
    // Lake chop still resolves when the much shorter capillary waves
    // already need the blurred sky. Preserve some resolved slope in the
    // lobe centre while limiting coherent glints across the horizon.
    let reflection_base = mix(base_up, up, select(0.0, lake_chop, in.wave_kind_flow.x == 2u));
    let reflected_normal = normalize(mix(n, reflection_base, sky_blur));
    let nv = clamp(dot(reflected_normal, v), 1e-3, 1.0);
    let f = WATER_F0 + (1.0 - WATER_F0) * pow(1.0 - nv, 5.0);
    let surface_distance = length(p);
    let bottom_normal = oct_decode(textureLoad(opaque_normal, pix, 0, 0).xy);
    // Intersect the snapped water texel ray with the opaque sample plane.
    // Optical depth and projected caustics then stay fixed over a texel,
    // rather than following the individual raster pixel across it.
    let denom = dot(bottom_normal, normalize(p));
    let safe_denom = select(denom, 1.0, abs(denom) <= 0.001);
    let bottom_distance = select(sampled_distance, dot(bottom_normal, sampled_bottom) / safe_denom, abs(denom) > 0.001);
    let depth = select(max(bottom_distance - surface_distance, 0.0), 200.0, bottom_distance <= 0.0);
    let vertical_depth = select(depth * abs(normalize(p).y), 200.0, sampled_distance <= 0.0 || bottom_distance <= 0.0);
    let shifted = clamp(pix + vec2<i32>(n.xz * min(depth, 4.0) * 12.0), vec2<i32>(0), size - 1);
    // Reject an offset that would refract an object in front of the surface.
    let q = select(pix, shifted, debug != NO_REFRACTION_OFFSET && textureLoad(opaque_dist, shifted, 0, 0).r > surface_distance);
    if show_sun_debug(debug) {
        // Reuse the diagnostic at the same opaque pixel chosen for transmission.
        var color = sun_debug_colour(p, n, SUN_WATER);
        if textureLoad(opaque_dist, q, 0, 0).r > 0.0 {
            color = textureLoad(opaque_lit, q, 0, 0).rgb;
        }
        var out: FragmentOut;
        out.lit = vec4<f32>(color, 1.0);
        out.dist = length(in.rel_pos);
        out.mask = FLAG_STATIC | MASK_WATER_SURFACE;
        let axes = surface_axes(up);
        let offset = p - in.rel_pos;
        out.normal = vec4<f32>(oct_encode(up), dot(offset, axes[0]), dot(offset, axes[1]));
        out.ambient = vec4<f32>(0.0);
        return out;
    }
    if debug == WATER_SHADOW_CASCADES {
        let surface = sun_cascade_tint(p, SUN_WATER);
        var bed = vec4<f32>(0.0);
        let dist = textureLoad(opaque_dist, q, 0, 0).r;
        if dist > 0.0 {
            let m = frame.clip_from_rel;
            let forward = vec3<f32>(m[0].w, m[1].w, m[2].w);
            let row_x = vec3<f32>(m[0].x, m[1].x, m[2].x);
            let row_y = vec3<f32>(m[0].y, m[1].y, m[2].y);
            let ndc = ((vec2<f32>(q) + 0.5) / vec2<f32>(size) * 2.0 - 1.0) * vec2<f32>(1.0, -1.0);
            // Intersect the two projection planes through the opaque pixel.
            // This includes the anchored canvas offset in the matrix rows.
            let ray = normalize(cross(row_y - ndc.y * forward, row_x - ndc.x * forward));
            let opaque = textureLoad(opaque_normal, q, 0, 0);
            let axes = surface_axes(oct_decode(opaque.xy));
            let hit = ray * dist + opaque.z * axes[0] + opaque.w * axes[1];
            let weights = terrain_shadow_weights(textureLoad(opaque_ambient, q, 0, 0).a);
            if weights.x > 0.0 { bed += weights.x * sun_cascade_tint(hit, SUN_LAND); }
            if weights.y > 0.0 { bed += weights.y * sun_cascade_tint(hit, SUN_WATER); }
            if weights.z > 0.0 { bed += weights.z * sun_cascade_tint(hit, SUN_BED); }
        }
        var out: FragmentOut;
        // The bed sets the fill and dark grid. The surface adds a tint
        // and draws its own texel boundaries as bright lines.
        let tint = mix(bed.rgb * (0.5 - 0.35 * bed.w), surface.rgb * 0.4, 0.25);
        out.lit = vec4<f32>(mix(tint, surface.rgb * 1.4, surface.w), 1.0);
        out.dist = length(in.rel_pos);
        out.mask = FLAG_STATIC | MASK_WATER_SURFACE;
        let axes = surface_axes(up);
        let offset = p - in.rel_pos;
        out.normal = vec4<f32>(oct_encode(up), dot(offset, axes[0]), dot(offset, axes[1]));
        return out;
    }
    var transmitted = textureLoad(opaque_lit, q, 0, 0).rgb + textureLoad(opaque_ambient, q, 0, 0).rgb;
    if debug == NO_BED_COLOUR { transmitted = vec3<f32>(0.18); }
    let extinction = in.absorption;
    let transmit = select(exp(-extinction * depth), vec3<f32>(1.0), debug == NO_DEPTH_ABSORPTION);
    let bottom = normalize(in.rel_pos) * bottom_distance;
    let sun_projected = bottom.xz + frame.sun_dir.xz * max(in.rel_pos.y - bottom.y, 0.0) / max(frame.sun_dir.y, 0.05) + water_frame.eye_time.xz;
    let bottom_uv = select(water_texel(sun_projected, rho, blend), sun_projected, debug == NO_LATTICE_SNAP);
    let caustic_detail = 1.0 - smoothstep(0.025, 0.1, footprint);
    let caustic = caustic_detail * pow(max(water_pattern(bottom_uv * 2.0 + time * 0.12), 0.0), 8.0);
    let shallow = (1.0 - smoothstep(0.0, 5.0, vertical_depth));
    // Caustics vanish over far or deep water: skip their shadow lookup there,
    // where it would only be multiplied by zero.
    if debug != NO_CAUSTICS && debug != NO_TRANSMISSION
        && frame.sun_dir.w > 0.0 && frame.sun_dir.y > 0.0 && bottom_distance > 0.0 && caustic * shallow > 0.0 {
        var visibility = 1.0;
        if debug != NO_SHADOWS && frame.sun_color.w > 0.0 { visibility = sun_visibility(bottom, up, SUN_WATER); }
        transmitted += frame.sun_color.rgb * caustic * shallow * frame.sun_dir.y * visibility * 0.1;
    }
    var sky = shade.sky.rgb;
    var e_sky = mix(shade.ground.rgb, shade.sky.rgb, 0.75);
    if shade.params.w > 0.0 {
        e_sky = sky_irradiance(n) / PI;
        let reflected = reflect(-v, reflected_normal);
        let spread = min(2.0 * sqrt(variance), 0.24);
        let upper = vec3<f32>(reflected.x, reflected.y + spread, reflected.z);
        let lower = vec3<f32>(reflected.x, abs(reflected.y - spread), reflected.z);
        sky = sky_radiance(reflected);
        if sky_blur > 0.0 {
            let filtered = 0.5 * (sky_radiance(normalize(upper)) + sky_radiance(normalize(lower)));
            sky = mix(sky, filtered, sky_blur);
        }
    }
    let body = in.scatter;
    if debug == NO_TRANSMISSION { transmitted = vec3<f32>(0.0); }
    var direct = select(sky * f, vec3<f32>(0.0), debug == NO_REFLECTED_SKY);
    direct += (transmitted * transmit + body * e_sky * (vec3<f32>(1.0) - transmit)) * (1.0 - f);
    // Measure the vertical gap to the opaque plane at the snapped surface
    // point. The refracted ray length is sensitive to grazing incidence.
    let contact_depth = max(dot(bottom_normal, p - sampled_bottom), 0.0) / max(abs(bottom_normal.y), 0.05);
    let contact = select(
        0.0,
        1.0 - smoothstep(0.03, max(in.foam.x, 0.03001), contact_depth),
        sampled_distance > 0.0
    );
    let sun_up = frame.sun_dir.w > 0.0 && frame.sun_dir.y > 0.0;
    var vis = 1.0;
    if debug != NO_SHADOWS && sun_up && frame.sun_color.w > 0.0 {
        vis = sun_visibility(p, n, SUN_WATER);
    }
    let origin = select(vec2<i32>(water_frame.depth_foam_origin.yz), vec2<i32>(0), in.river != 0u);
    let texture = foam_pattern(uv * 2.0 + time * 0.15, origin);
    // Preserve the contact band and fade its modulation with footprint.
    let foam = contact * mix(0.75, mix(0.55, 1.0, texture), detail);
    // Foam is a rough white diffuse layer: sky irradiance plus shadowed
    // direct sun on the horizontal surface, like the sand beside it.
    var foam_light = e_sky;
    if sun_up {
        foam_light += frame.sun_color.rgb * max(dot(up, frame.sun_dir.xyz), 0.0) * vis / PI;
    }
    if debug != NO_FOAM {
        direct = mix(direct, FOAM_ALBEDO * foam_light, foam * in.foam.y);
    }
    if sun_up {
        let ld = frame.sun_dir.xyz;
        let h = half_vector(ld, v);
        let spec = fresnel(vec3<f32>(WATER_F0), dot(v, h)) * ggx(max(dot(n, h), 0.0), a2)
            * smith(clamp(dot(n, v), 1e-3, 1.0), max(dot(n, ld), 0.001), a2);
        direct += spec * max(dot(n, ld), 0.0) * frame.sun_color.rgb * vis;
    }
    var out: FragmentOut;
    out.lit = vec4<f32>(direct, 1.0);
    out.dist = length(in.rel_pos);
    out.mask = FLAG_STATIC | MASK_WATER_SURFACE;
    out.ambient = vec4<f32>(0.0);
    let axes = surface_axes(up);
    let offset = p - in.rel_pos;
    out.normal = vec4<f32>(oct_encode(up), dot(offset, axes[0]), dot(offset, axes[1]));
    return out;
}
