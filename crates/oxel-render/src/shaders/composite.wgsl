// The composite (docs/rendering.md): screen-space ambient occlusion on
// the indirect light, exponential height fog with light in-scattering, then
// a tone map and a gentle grade. Nothing from earlier frames. Also writes
// the image before fog, which the crawl metric reads.

const MAX_LIGHTS: u32 = 8u;
const SSAO_TAPS: u32 = 16u;
// Occluded taps to darkening, before `Look.ssao`.
const SSAO_SCALE: f32 = 0.6;
// Where nothing was drawn, the fog runs this far.
const SKY_DISTANCE: f32 = 200.0;
// The viewmodel's debug_mask bit: drawn with its own projection.
const MASK_VIEWMODEL: u32 = 2u;
const MASK_WATER_SURFACE: u32 = 4u; // Matches terrain.wgsl.
const MASK_WATER_UNDERSIDE: u32 = 8u;

// Matches `GpuFogLight` in look.rs.
struct Light {
    pos_radius: vec4<f32>,
    color: vec4<f32>,
}

// Matches `WaterFrame` in water.rs.
struct WaterFrame {
    eye_time: vec4<f32>,
    depth_foam_origin: vec4<f32>,
    absorption: vec4<f32>,
    scatter: vec4<f32>,
    wave_origin: vec2<f32>,
    wave_tick: u32,
    wave_subtick: f32,
    ocean_offset: vec4<f32>,
    domain_eye: vec4<f32>,
    domain_chunk_mode: vec4<u32>,
    ocean_domain: vec4<f32>,
}

// Matches `GpuComp` in look.rs.
struct Comp {
    // The anchor's rotation: canvas directions to camera-relative world.
    anchor: mat4x4<f32>,
    // x, y: the canvas's origin on the anchor's plane; z: focal length (px); w: SSAO radius (m).
    proj: vec4<f32>,
    // x: exposure, y: tone map (0 AgX, 1 ACES), z: saturation, w: contrast.
    tone: vec4<f32>,
    // rgb: fog's ambient colour; w: density at the base height.
    fog: vec4<f32>,
    // x: height falloff, y: base height relative to the eye, z: scatter, w: SSAO strength.
    fog2: vec4<f32>,
    // x: distance from the eye where the fog starts.
    fog3: vec4<f32>,
    // x: lights, y: fog on.
    counts: vec4<u32>,
    // x: sky on, y: night (stars), z: aerial perspective scale.
    sky: vec4<f32>,
    // xyz: toward the sun; w: cosine of the disc's radius.
    sun: vec4<f32>,
    // rgb: the sun disc's radiance.
    sun_color: vec4<f32>,
    // xyz: toward the moon; w: cosine of the disc's radius.
    moon: vec4<f32>,
    // rgb: the moon disc's radiance.
    moon_color: vec4<f32>,
    // xyz: the celestial pole; w: the stars' turn in radians.
    pole: vec4<f32>,
    // rgb: the air's extinction per metre.
    extinction: vec4<f32>,
    weather: vec4<f32>,
    wind: vec4<f32>,
    water: WaterFrame,
    lights: array<Light, 8>,
}

@group(0) @binding(0) var<uniform> comp: Comp;
@group(0) @binding(1) var lit_tex: texture_2d<f32>;
@group(0) @binding(2) var ambient_tex: texture_2d<f32>;
@group(0) @binding(3) var normal_tex: texture_2d<f32>;
@group(0) @binding(4) var dist_tex: texture_2d<f32>;
@group(0) @binding(5) var mask_tex: texture_2d<u32>;
@group(0) @binding(6) var sky_view: texture_2d<f32>;
@group(0) @binding(7) var near_water: texture_2d<f32>;
@group(0) @binding(8) var opaque_lit: texture_2d<f32>;
@group(0) @binding(9) var opaque_ambient: texture_2d<f32>;
@group(0) @binding(10) var opaque_dist: texture_2d<f32>;
@group(0) @binding(11) var opaque_normal: texture_2d<f32>;

// Match VIEW_W and VIEW_H in sky.rs.
const SKY_W: i32 = 64;
const SKY_H: i32 = 32;
const PI: f32 = 3.14159265;
// Star cells across each face of a cube about the eye.
const STAR_CELLS: f32 = 16.0;

fn sky_texel(x: i32, y: i32) -> vec3<f32> {
    let col = ((x % SKY_W) + SKY_W) % SKY_W;
    let row = clamp(y, 0, SKY_H - 1);
    return textureLoad(sky_view, vec2<i32>(col, row), 0).rgb;
}

// The sky's radiance toward `d`, bilinear in the sky-view table, wrapping in
// azimuth. Matches `view_uv` and `sample_view` in sky.rs.
fn sky_radiance(d: vec3<f32>) -> vec3<f32> {
    let az = atan2(d.x, -d.z);
    let el = asin(clamp(d.y, -1.0, 1.0));
    let u = az / (2.0 * PI) + 0.5;
    let s = sqrt(abs(el) / (PI / 2.0));
    let v = 0.5 + 0.5 * select(s, -s, el < 0.0);
    let fx = u * f32(SKY_W) - 0.5;
    let fy = clamp(v * f32(SKY_H) - 0.5, 0.0, f32(SKY_H - 1));
    let x0 = floor(fx);
    let y0 = floor(fy);
    let t = vec2<f32>(fx - x0, fy - y0);
    let xi = i32(x0);
    let yi = i32(y0);
    let a = mix(sky_texel(xi, yi), sky_texel(xi + 1, yi), t.x);
    let b = mix(sky_texel(xi, yi + 1), sky_texel(xi + 1, yi + 1), t.x);
    return mix(a, b, t.y);
}

fn hash(p: vec3<u32>) -> u32 {
    var h = p.x * 0x8da6b343u ^ p.y * 0xd8163841u ^ p.z * 0xcb1ab31fu;
    h ^= h >> 16u;
    h *= 0x7feb352du;
    h ^= h >> 15u;
    h *= 0x846ca68bu;
    h ^= h >> 16u;
    return h;
}

fn unit(h: u32) -> f32 {
    return f32(h & 0xffffu) / 65535.0;
}

// The stars toward `d`, fixed to the sky turning about the pole: at most one
// in each cell of a cube about the eye, a disc of about a canvas pixel.
fn stars(d: vec3<f32>) -> vec3<f32> {
    // Turn back by the sky's turn about the pole (Rodrigues).
    let k = comp.pole.xyz;
    let a = -comp.pole.w;
    let s = d * cos(a) + cross(k, d) * sin(a) + k * dot(k, d) * (1.0 - cos(a));
    let m = abs(s);
    var face = 0u;
    var uv = vec2<f32>(0.0);
    if m.x >= m.y && m.x >= m.z {
        face = select(1u, 0u, s.x > 0.0);
        uv = s.yz / m.x;
    } else if m.y >= m.z {
        face = select(3u, 2u, s.y > 0.0);
        uv = s.xz / m.y;
    } else {
        face = select(5u, 4u, s.z > 0.0);
        uv = s.xy / m.z;
    }
    let cell = floor((uv * 0.5 + 0.5) * STAR_CELLS);
    let id = vec3<u32>(vec2<u32>(cell), face);
    let h = hash(id);
    if unit(h) > 0.35 {
        return vec3<f32>(0.0);
    }
    // The star's place in its cell, back on the cube's face.
    let at = (cell + vec2<f32>(unit(h >> 8u), unit(hash(id + 7u))) * 0.8 + 0.1) / STAR_CELLS * 2.0 - 1.0;
    var star = vec3<f32>(0.0);
    let side = select(-1.0, 1.0, face % 2u == 0u);
    if face < 2u {
        star = vec3<f32>(side, at.x, at.y);
    } else if face < 4u {
        star = vec3<f32>(at.x, side, at.y);
    } else {
        star = vec3<f32>(at.x, at.y, side);
    }
    // A disc of 0.75 canvas pixels always covers a pixel's centre.
    let radius = 0.75 / comp.proj.z;
    if dot(normalize(star), s) < cos(radius) {
        return vec3<f32>(0.0);
    }
    let b = unit(hash(id + 13u));
    let tint = mix(vec3<f32>(0.75, 0.85, 1.0), vec3<f32>(1.0, 0.9, 0.75), unit(h >> 20u));
    return tint * (0.004 + 0.04 * b * b * b) * comp.sky.y;
}

// What the open sky shows toward `d`: the atmosphere, the sun's and moon's
// discs above the horizon, and the stars at night.
fn open_sky(d: vec3<f32>) -> vec3<f32> {
    var c = sky_radiance(d);
    if d.y > 0.0 {
        if dot(d, comp.sun.xyz) > comp.sun.w {
            c += comp.sun_color.rgb;
        }
        if dot(d, comp.moon.xyz) > comp.moon.w {
            c += comp.moon_color.rgb;
        }
        if comp.sky.y > 0.0 {
            c += stars(d);
        }
    }
    return c;
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(i & 1u) * 4 - 1);
    let y = f32(i32(i >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

// The camera-relative direction (unit) through canvas point `c`, as
// Projection::canvas_dir.
fn ray(c: vec2<f32>) -> vec3<f32> {
    let u = c.x + comp.proj.x;
    let v = c.y + comp.proj.y;
    return normalize((comp.anchor * vec4<f32>(u, -v, -comp.proj.z, 0.0)).xyz);
}

// Where camera-relative point `p` falls on the canvas, or (-1, -1) behind the eye.
fn to_canvas(p: vec3<f32>) -> vec2<f32> {
    let a = mat3x3<f32>(comp.anchor[0].xyz, comp.anchor[1].xyz, comp.anchor[2].xyz);
    let l = transpose(a) * p;
    if l.z > -1e-4 {
        return vec2<f32>(-1.0);
    }
    let k = comp.proj.z / -l.z;
    return vec2<f32>(l.x * k - comp.proj.x, -l.y * k - comp.proj.y);
}

// Matches oct_decode and surface_axes in world.wgsl.
fn sign_not_zero(v: vec2<f32>) -> vec2<f32> {
    return select(vec2<f32>(-1.0), vec2<f32>(1.0), v >= vec2<f32>(0.0));
}

fn oct_decode(e: vec2<f32>) -> vec3<f32> {
    var v = vec3<f32>(e, 1.0 - abs(e.x) - abs(e.y));
    if v.z < 0.0 {
        v = vec3<f32>((vec2<f32>(1.0) - abs(v.yx)) * sign_not_zero(v.xy), v.z);
    }
    return normalize(v);
}

fn surface_axes(n: vec3<f32>) -> array<vec3<f32>, 2> {
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.9);
    let t = normalize(cross(up, n));
    return array<vec3<f32>, 2>(t, cross(n, t));
}

// Ambient occlusion at the texel centre `c` (camera-relative, normal `n`):
// a fixed set of points in the hemisphere above it, `SSAO radius` metres
// across, laid out in the surface's own frame; a point counts as occluded
// where the canvas shows a surface in front of it that rises above the
// texel's plane within reach. The points are fixed in the world, and each
// test has a margin, so turning the canvas to a new anchor leaves a texel's
// occlusion as it was.
fn ssao(c: vec3<f32>, n: vec3<f32>) -> f32 {
    let size = vec2<f32>(textureDimensions(dist_tex));
    let radius = comp.proj.w;
    let axes = surface_axes(n);
    var occluded = 0.0;
    for (var i = 0u; i < SSAO_TAPS; i++) {
        let r = sqrt((f32(i) + 0.5) / f32(SSAO_TAPS));
        let a = f32(i) * 2.39996323;
        let o = vec2<f32>(cos(a), sin(a)) * r;
        // Cosine-weighted directions, kept off the plane itself.
        let up = sqrt(max(1.0 - r * r, 0.0)) + 0.3;
        let d = normalize(axes[0] * o.x + axes[1] * o.y + n * up);
        let reach = radius * (0.2 + 0.8 * fract(f32(i) * 0.618034 + 0.31));
        let tap = c + d * reach;
        let q = to_canvas(tap);
        if q.x < 0.0 || q.y < 0.0 || q.x >= size.x || q.y >= size.y {
            continue;
        }
        let pix = vec2<i32>(floor(q));
        let dq = textureLoad(dist_tex, pix, 0).r;
        if dq <= 0.0 || (textureLoad(mask_tex, pix, 0).r & MASK_VIEWMODEL) != 0u {
            continue;
        }
        // The surface that pixel shows, as a plane, met along the tap's own
        // ray: the same wherever on that plane the pixel's centre fell.
        let along = length(tap);
        let tap_dir = tap / along;
        let nq = oct_decode(textureLoad(normal_tex, pix, 0).xy);
        let facing = dot(tap_dir, nq);
        var hit = ray(vec2<f32>(pix) + 0.5) * dq;
        if abs(facing) > 0.05 {
            hit = tap_dir * (dot(hit, nq) / facing);
        }
        if dot(hit, tap_dir) >= along {
            continue;
        }
        // What hides the point: it must rise above the texel's plane (not
        // the plane itself) and lie within reach (not something far in front).
        let w = hit - c;
        if dot(w, n) > 0.1 * radius && dot(w, w) < 4.0 * radius * radius {
            occluded += 1.0;
        }
    }
    return clamp(1.0 - comp.fog2.w * occluded * SSAO_SCALE / f32(SSAO_TAPS), 0.0, 1.0);
}

// The fog's optical depth along the ray `dir` from the eye, from the fog's
// start out to `t` metres.
fn optical_depth(dir: vec3<f32>, t: f32) -> f32 {
    let falloff = comp.fog2.x;
    let start = comp.fog3.x;
    let len = t - start;
    // Short of the fog: none (and no overflow from a far start below).
    if len <= 0.0 {
        return 0.0;
    }
    // Logarithms of the relative density where the ray enters the fog and
    // where it ends. From far above, the density at the eye is zero in f32
    // and its growth down the ray infinite, so only the ends' own densities
    // are taken. The bound keeps a ray that runs below the world finite.
    let enter = min(falloff * (comp.fog2.y - dir.y * start), 60.0);
    let end = min(falloff * (comp.fog2.y - dir.y * t), 60.0);
    let k = enter - end;
    var mean = exp(enter);
    if abs(k) > 1e-4 {
        mean = (exp(enter) - exp(end)) / k;
    }
    return comp.fog.w * len * mean;
}

// Light scattered towards the eye along ray `dir` from the fog's start out
// to `t` metres: per light,
// the integral of inverse-square light along the ray (closed form, an
// arctangent), times the fog's density at the light's height. Unshadowed.
fn in_scatter(dir: vec3<f32>, t: f32) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < min(comp.counts.x, MAX_LIGHTS); i++) {
        let l = comp.lights[i];
        let pos = l.pos_radius.xyz;
        let tc = dot(pos, dir);
        // At least half a metre from the ray: a lamp carried by the eye
        // glows in the fog around it rather than filling the view.
        let h2 = max(dot(pos, pos) - tc * tc, 0.25);
        let h = sqrt(h2);
        let s = min(comp.fog3.x, t);
        let integral = (atan((t - tc) / h) - atan((s - tc) / h)) / h;
        let x = h / l.pos_radius.w;
        let window = clamp(1.0 - x * x, 0.0, 1.0);
        let density = comp.fog.w * exp(-comp.fog2.x * (pos.y - comp.fog2.y));
        sum += l.color.rgb * integral * density * window * window;
    }
    return sum * comp.fog2.z / (4.0 * 3.14159265);
}

fn agx(c: vec3<f32>) -> vec3<f32> {
    let inset = mat3x3<f32>(
        0.856627153315983, 0.137318972929847, 0.11189821299995,
        0.0951212405381588, 0.761241990602591, 0.0767994186031903,
        0.0482516061458583, 0.101439036467562, 0.811302368396859);
    let outset = mat3x3<f32>(
        1.1271005818144368, -0.1413297634984383, -0.14132976349843826,
        -0.11060664309660323, 1.157823702216272, -0.11060664309660294,
        -0.016493938717834573, -0.016493938717834257, 1.2519364065950405);
    let min_ev = -12.47393;
    let max_ev = 4.026069;
    var x = inset * c;
    x = clamp((log2(max(x, vec3<f32>(1e-10))) - min_ev) / (max_ev - min_ev), vec3<f32>(0.0), vec3<f32>(1.0));
    let x2 = x * x;
    let x4 = x2 * x2;
    x = 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x - 0.00232;
    x = outset * x;
    return clamp(pow(max(x, vec3<f32>(0.0)), vec3<f32>(2.2)), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn aces(c: vec3<f32>) -> vec3<f32> {
    let x = max(c, vec3<f32>(0.0));
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

// HDR light to display-linear colour: exposure, tone map, grade.
fn display(hdr: vec3<f32>) -> vec3<f32> {
    let e = hdr * comp.tone.x;
    var c = select(agx(e), aces(e), comp.tone.y > 0.5);
    let luma = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    c = max(mix(vec3<f32>(luma), c, comp.tone.z), vec3<f32>(0.0));
    // Contrast about middle grey, in display-linear light.
    c = 0.18 * pow(c / 0.18, vec3<f32>(comp.tone.w));
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Integer hashes on angular world-ray cells: the canvas anchor, rather
// than the moving display camera, determines every sample. No frame history.
fn weather_hash(cell: vec2<i32>) -> f32 {
    let c = bitcast<vec2<u32>>(cell);
    var h = c.x * 1597334677u ^ c.y * 3812015801u;
    h = (h ^ (h >> 16u)) * 2246822519u;
    return f32(h >> 8u) / 16777216.0;
}

fn precipitation(color: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    let t = comp.weather.w;
    let horizontal = max(length(dir.xz), 0.2);
    let tangent = vec2<f32>(-dir.z, dir.x) / horizontal;
    let wind = dot(comp.wind.xz, tangent);
    let uv = vec2<f32>(atan2(dir.x, -dir.z), dir.y / horizontal) * 90.0;
    // Along each ray the precipitation falls down with the horizontal wind.
    let rain_uv = vec2<f32>(uv.x + uv.y * wind / 16.0, uv.y + t * 85.0);
    let rain_cell = vec2<i32>(floor(rain_uv / vec2<f32>(4.0, 14.0)));
    let rain_local = fract(rain_uv / vec2<f32>(4.0, 14.0));
    let rain_offset = 0.2 + weather_hash(rain_cell + vec2<i32>(31, 7)) * 0.6;
    let rain = select(0.0, 0.3, weather_hash(rain_cell) < comp.weather.x * 0.65
        && abs(rain_local.x - rain_offset) < 0.09 && rain_local.y < 0.48);
    let fall = uv + vec2<f32>(-wind * t * 0.6, t * 12.0);
    let cell = vec2<i32>(floor(fall / 6.0));
    let offset = vec2<f32>(weather_hash(cell + vec2<i32>(13, 5)), weather_hash(cell + vec2<i32>(7, 23)));
    let local = fract(fall / 6.0) - (0.2 + offset * 0.6);
    let flake = select(0.0, 0.75, weather_hash(cell) < comp.weather.y * 0.7 && length(local) < 0.14);
    let ash_uv = uv + vec2<f32>(-wind * t * 0.3, t * 5.0);
    let ash_cell = vec2<i32>(floor(ash_uv / 7.0));
    let ash = select(0.0, 0.6, weather_hash(ash_cell) < comp.weather.z * 0.7
        && length(fract(ash_uv / 7.0) - vec2<f32>(0.5)) < 0.11);
    var c = mix(color, vec3<f32>(0.66, 0.75, 0.82), rain);
    c = mix(c, vec3<f32>(0.85, 0.92, 1.0), flake);
    return mix(c, mix(vec3<f32>(0.22), vec3<f32>(1.0, 0.25, 0.03),
        select(0.0, 1.0, weather_hash(ash_cell + vec2<i32>(1)) > 0.92)), ash);
}

struct Out {
    @location(0) color: vec4<f32>,
    @location(1) prefog: vec4<f32>,
}

fn direct_water_depth(dir: vec3<f32>) -> f32 {
    let depth = comp.water.depth_foam_origin.x;
    let near = comp.water.depth_foam_origin.w;
    if near <= 0.0 { return depth; }
    let p = dir * (near / max(dot(dir, -comp.anchor[2].xyz), 0.001));
    return near_water_depth(near_water, p, depth);
}

fn texel_center(dir: vec3<f32>, dist: f32, nd: vec4<f32>) -> vec3<f32> {
    let axes = surface_axes(oct_decode(nd.xy));
    return dir * dist + axes[0] * nd.z + axes[1] * nd.w;
}

fn apply_air(hdr: vec3<f32>, dir: vec3<f32>, dist: f32, center_dist: f32, viewmodel: bool) -> vec3<f32> {
    var fogged = hdr;
    if comp.sky.x > 0.0 && dist > 0.0 && !viewmodel {
        // Aerial perspective fades distant objects toward the horizon.
        let e = comp.extinction.rgb * center_dist * comp.sky.z;
        let transmit = exp(-e);
        let horizon = normalize(vec3<f32>(dir.x, max(dir.y, 0.02), dir.z));
        fogged = fogged * transmit + sky_radiance(horizon) * (vec3<f32>(1.0) - transmit);
    }
    if comp.counts.y != 0u {
        let t = select(SKY_DISTANCE, center_dist, dist > 0.0);
        let transmit = exp(-optical_depth(dir, t));
        fogged = fogged * transmit + comp.fog.rgb * (1.0 - transmit) + in_scatter(dir, t);
    }
    return fogged;
}

fn apply_water(incoming: vec3<f32>, dist: f32, center: vec3<f32>, footprint: f32, mask: u32) -> vec3<f32> {
    var hdr = incoming;
    // Visibility closes from 30 to 15 m with depth. The underside already
    // accounts for attenuation on the reflected leg.
    let depth = max(comp.water.depth_foam_origin.x, 0.0);
    let extinction = comp.water.absorption.rgb;
    let debug = comp.water.domain_chunk_mode.w;
    let water_color = select(underwater_scatter(comp.water.scatter.rgb, extinction, depth),
        comp.water.scatter.rgb, debug == NO_DEPTH_ABSORPTION);
    if dist <= 0.0 {
        return water_color;
    }
    let light = exp(-extinction * depth);
    // Light and fog share the texel centre. A poorly conditioned UV
    // projection can extrapolate metres past the hit. Limit that offset
    // to one texel. The underside keeps its own water lattice.
    let surface = (mask & MASK_WATER_SURFACE) != 0u;
    let snapped = length(center);
    let path = select(clamp(snapped, dist - footprint, dist + footprint), snapped, surface);
    let transmission = water_transmittance(extinction, depth, path);
    if debug != NO_CAUSTICS && (mask & (MASK_VIEWMODEL | MASK_WATER_SURFACE)) == 0u {
        hdr *= underwater_caustic(center, depth, comp.sun.xyz, comp.fog3.zw, comp.extinction.w);
    }
    if debug == NO_DEPTH_ABSORPTION { return hdr; }
    return mix(water_color, hdr * select(light, vec3<f32>(1.0), surface), transmission);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> Out {
    let pix = vec2<i32>(floor(frag.xy));
    let dir = ray(frag.xy);
    let dist = textureLoad(dist_tex, pix, 0).r;
    let lit = textureLoad(lit_tex, pix, 0);
    let mask = textureLoad(mask_tex, pix, 0).r;
    let viewmodel = (mask & MASK_VIEWMODEL) != 0u;
    var out: Out;
    if dist > 0.0 && !viewmodel && show_sun_debug(comp.water.domain_chunk_mode.w) {
        out.color = vec4<f32>(lit.rgb, 1.0);
        out.prefog = out.color;
        return out;
    }
    let ambient = textureLoad(ambient_tex, pix, 0).rgb;
    let nd = textureLoad(normal_tex, pix, 0);
    let surface = (mask & MASK_WATER_SURFACE) != 0u;
    var submerged = (mask & MASK_WATER_UNDERSIDE) != 0u;
    if !surface { submerged = direct_water_depth(dir) > 0.0; }
    // The shaded texel's centre: this pixel's point moved across the surface.
    // It assumes the canvas projection; viewmodel pixels are drawn through a
    // narrower one, so theirs is off by a little, which only nudges their fog
    // at arm's length (they take no SSAO).
    let n = oct_decode(nd.xy);
    let center = texel_center(dir, dist, nd);
    var ao = 1.0;
    if dist > 0.0 && comp.fog2.w > 0.0 && !viewmodel && !surface {
        ao = ssao(center, n);
    }
    var hdr = lit.rgb + ambient * ao;
    let open = comp.sky.x > 0.0;
    if open && dist <= 0.0 {
        hdr = open_sky(dir);
    }
    out.prefog = vec4<f32>(display(hdr), 1.0);
    if surface && comp.water.domain_chunk_mode.w == WATER_DOMAIN {
        out.color = out.prefog;
        return out;
    }
    var fogged: vec3<f32>;
    if submerged {
        fogged = apply_water(hdr, dist, center, lit.a, mask);
    } else {
        fogged = apply_air(hdr, dir, dist, length(center), viewmodel);
    }
    let near = comp.water.depth_foam_origin.w;
    if surface && near > 0.0 {
        // Fade into the medium beyond the interface as it is clipped by the
        // near plane. At the edge of the cut, both sides use the same opaque
        // ray and extinction instead of leaving a second surface contour.
        let view_z = dist * dot(dir, -comp.anchor[2].xyz);
        let weight = smoothstep(near, near + 0.08, view_z);
        if weight < 1.0 {
            let beyond = textureLoad(opaque_dist, pix, 0).r;
            let nd_beyond = textureLoad(opaque_normal, pix, 0);
            let point = texel_center(dir, beyond, nd_beyond);
            let opaque = textureLoad(opaque_lit, pix, 0);
            var transmitted = opaque.rgb + textureLoad(opaque_ambient, pix, 0).rgb;
            if open && beyond <= 0.0 { transmitted = open_sky(dir); }
            if submerged {
                transmitted = apply_air(transmitted, dir, beyond, length(point), false);
            } else {
                transmitted = apply_water(transmitted, beyond, point, opaque.a, 0u);
            }
            fogged = mix(transmitted, fogged, weight);
        }
    }
    var color = display(fogged);
    if !viewmodel && !submerged {
        color = precipitation(color, dir);
    }
    out.color = vec4<f32>(color, 1.0);
    return out;
}
