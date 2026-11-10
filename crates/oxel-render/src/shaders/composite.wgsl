// The composite (SPEC 7.8, docs/look.md): screen-space ambient occlusion on
// the indirect light, exponential height fog with light in-scattering, then
// a tone map and a gentle grade. Nothing from earlier frames. Also writes
// the image before fog, which the crawl metric reads.

const MAX_LIGHTS: u32 = 8u;
const SSAO_TAPS: u32 = 16u;
// Where nothing was drawn, the fog runs this far.
const SKY_DISTANCE: f32 = 200.0;
// The viewmodel's debug_mask bit (SPEC 7.1): drawn with its own projection.
const MASK_VIEWMODEL: u32 = 2u;

// Matches `GpuFogLight` in look.rs.
struct Light {
    pos_radius: vec4<f32>,
    color: vec4<f32>,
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
    lights: array<Light, 8>,
}

@group(0) @binding(0) var<uniform> comp: Comp;
@group(0) @binding(1) var lit_tex: texture_2d<f32>;
@group(0) @binding(2) var ambient_tex: texture_2d<f32>;
@group(0) @binding(3) var normal_tex: texture_2d<f32>;
@group(0) @binding(4) var dist_tex: texture_2d<f32>;
@group(0) @binding(5) var mask_tex: texture_2d<u32>;
@group(0) @binding(6) var sky_view: texture_2d<f32>;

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

// Ambient occlusion at pixel `pix` from its neighbours' positions: a fixed
// spiral, the same for every pixel, sized to `SSAO radius` metres.
fn ssao(pix: vec2<i32>, p: vec3<f32>, n: vec3<f32>, dist: f32) -> f32 {
    let size = vec2<i32>(textureDimensions(dist_tex));
    let radius = comp.proj.w;
    let px = clamp(radius * comp.proj.z / max(dist, 1e-3), 1.5, 48.0);
    var occlusion = 0.0;
    for (var i = 0u; i < SSAO_TAPS; i++) {
        let r = (f32(i) + 0.5) / f32(SSAO_TAPS);
        let a = f32(i) * 2.39996323;
        let o = vec2<f32>(cos(a), sin(a)) * r * px;
        let q = clamp(pix + vec2<i32>(round(o)), vec2<i32>(0), size - 1);
        let dq = textureLoad(dist_tex, q, 0).r;
        if dq <= 0.0 || (textureLoad(mask_tex, q, 0).r & MASK_VIEWMODEL) != 0u {
            continue;
        }
        let w = ray(vec2<f32>(q) + 0.5) * dq - p;
        let len2 = dot(w, w);
        let len = sqrt(len2);
        let along = dot(w, n) / max(len, 1e-4);
        // Closer occluders count more; ones beyond the radius fade out.
        let range = 1.0 / (1.0 + len2 / (radius * radius));
        occlusion += max(along - 0.15, 0.0) * range;
    }
    return clamp(1.0 - comp.fog2.w * occlusion * 2.0 / f32(SSAO_TAPS), 0.0, 1.0);
}

// The fog's optical depth along the ray `dir` from the eye, from the fog's
// start out to `t` metres.
fn optical_depth(dir: vec3<f32>, t: f32) -> f32 {
    let falloff = comp.fog2.x;
    let start = comp.fog3.x;
    let len = max(t - start, 0.0);
    // Density where the ray enters the fog.
    let at_start = comp.fog.w * exp(falloff * (comp.fog2.y - dir.y * start));
    let k = falloff * dir.y * len;
    var integral = 1.0;
    if abs(k) > 1e-4 {
        integral = (1.0 - exp(-k)) / k;
    }
    return at_start * len * integral;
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

struct Out {
    @location(0) color: vec4<f32>,
    @location(1) prefog: vec4<f32>,
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> Out {
    let pix = vec2<i32>(floor(frag.xy));
    let dir = ray(frag.xy);
    let dist = textureLoad(dist_tex, pix, 0).r;
    let lit = textureLoad(lit_tex, pix, 0).rgb;
    let ambient = textureLoad(ambient_tex, pix, 0).rgb;
    let nd = textureLoad(normal_tex, pix, 0);
    let viewmodel = (textureLoad(mask_tex, pix, 0).r & MASK_VIEWMODEL) != 0u;
    var ao = 1.0;
    if dist > 0.0 && comp.fog2.w > 0.0 && !viewmodel {
        ao = ssao(pix, dir * dist, nd.xyz, dist);
    }
    var hdr = lit + ambient * ao;
    let open = comp.sky.x > 0.0;
    if open && dist <= 0.0 {
        hdr = open_sky(dir);
    }
    var out: Out;
    out.prefog = vec4<f32>(display(hdr), 1.0);
    var fogged = hdr;
    if open && dist > 0.0 && !viewmodel {
        // Aerial perspective: the air between fades what's far into the
        // sky's colour near the horizon, by its optical depth.
        let e = comp.extinction.rgb * nd.w * comp.sky.z;
        let transmit = exp(-e);
        let horizon = normalize(vec3<f32>(dir.x, max(dir.y, 0.02), dir.z));
        fogged = fogged * transmit + sky_radiance(horizon) * (vec3<f32>(1.0) - transmit);
    }
    if comp.counts.y != 0u {
        // The shaded point's own distance, constant across its texel.
        let t = select(SKY_DISTANCE, nd.w, dist > 0.0);
        let transmit = exp(-optical_depth(dir, t));
        fogged = fogged * transmit + comp.fog.rgb * (1.0 - transmit) + in_scatter(dir, t);
    }
    out.color = vec4<f32>(display(fogged), 1.0);
    return out;
}
