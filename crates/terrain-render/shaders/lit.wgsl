// The one place that turns an opaque Material into light, with sun, shadows,
// sky light, corner shade, wetness, raindrop crowns, clearcoat, translucency
// and haze.

fn globe_light(m: Material, p: vec3f) -> vec3f {
    let share = frame.globe.w;
    let up = m.outer;
    let n = m.n;
    let wet = m.ink;
    let sun = frame.sun.xyz;
    let c = dot(up, sun);
    var beam = GLOBE_SUN * globe_sunlight(max(m.height, 0.), c);
    var sky = globe_daylight(c) * (0.6 + 0.4 * dot(n, up));
    if share < 1. {
        beam = mix(frame.insolation.rgb, beam, share);
        sky = mix(sky_irradiance(p, n, n, 9u), sky, share);
    }
    beam *= 1. - cloud_shade(p);
    let v = normalize(frame.eye.xyz - p);
    let nl = max(dot(n, sun), 0.);
    var light = m.albedo * 0.31830989 * (beam * nl + sky);
    if wet > 0. {
        // Waves that nobody can tell apart: a rough mirror.
        let h = normalize(v + sun);
        let nv = max(dot(n, v), 0.02);
        let nh = max(dot(n, h), 0.);
        let a2 = 0.0225;
        let d = a2 / (3.14159265 * pow(nh * nh * (a2 - 1.) + 1., 2.));
        let smith = 0.5 / max(nl * sqrt(nv * nv * (1. - a2) + a2) + nv * sqrt(nl * nl * (1. - a2) + a2), 1e-3);
        let glint = d * smith * fresnel_schlick(max(dot(h, v), 0.), vec3f(0.02)).x * nl;
        let mirrored = 0.02 + 0.98 * pow(1. - nv, 5.) * 0.45;
        var sea = light * (1. - mirrored) + sky * 0.31830989 * mirrored * 1.6;
        if share < 1. {
            // From near the ground it goes on where the mesh ends, and so it has the
            // depth and the mirror of deep water there, see `style_water`.
            let clear = fresnel_schlick(nv, vec3f(0.02));
            let ray = reflect(-v, n);
            let deep = water_medium(0., 0., 0.).shine * 0.31830989 * (beam * nl + sky);
            sea = mix(mix(deep, style_sky(normalize(vec3f(ray.x, max(ray.y, 0.), ray.z))), clear), sea, share);
        }
        light = mix(light, sea + beam * glint, wet);
    }
    return light;
}

/// What rays towards the sun need to know of a solid surface.
struct Sunny {
    share: f32, // of the sun that gets there if no solid stands in the way
    maps: f32,  // how much the shadow maps say instead of rays
    over: f32,  // metres of water above
    lift: f32,  // rays start so far above the surface
    apart: f32, // metres between two vertices of the ground, or 0 for a thing
}
fn sunny(m: Material, p: vec3f) -> Sunny {
    // Trees bend in the wind, and for rays they do so only as a whole. They would lie in
    // their own shade.
    var maps = 1.;
    if RAYS && frame.lens.w > 0. && m.kind != SURFACE_CROWN && m.kind != SURFACE_TREE {
        maps = smoothstep(0.8, 1., distance(p, frame.eye.xyz) / frame.lens.w);
    }
    if maps >= 1. { return Sunny(1., 1., 0., 0., 0.); }
    let over = water_down(p);
    var share = 1. - cloud_shade(p);
    // What rays from the ground meet at once is no shade, so it hides the sun from itself
    // here: as much of the disc as is below its own slope.
    if m.kind == SURFACE_GROUND { share *= smoothstep(-SUN_WIDE, SUN_WIDE, dot(m.outer, select(frame.sun.xyz, water_sun(), over > 0.))); }
    if share > 0. { share *= sun_dimmed(p, m.outer, over); }
    // Tyres give way under load, and rays do not know of that.
    if m.kind == SURFACE_GROUND { return Sunny(share, maps, over, 0., spacing_at(p)); }
    return Sunny(share, maps, over, select(0.008, 0.03, m.owner > 0u && m.owner < 5u), 0.);
}

/// `visibility_at` for a solid surface, where rays may find the shadows. It knows nothing of
/// the pixels beside this one.
fn sun_on(m: Material, p: vec3f) -> f32 {
    // The planet has its own light.
    if m.kind == SURFACE_GLOBE { return 1.; }
    let s = sunny(m, p);
    if s.maps >= 1. { return visibility_at(p, m.outer); }
    if s.share <= 0. { return 0.; }
    let seen_first = sun_rays(p, m.outer, s.lift, s.over, s.apart, 0, false);
    var seen = (seen_first + sun_rays(p, m.outer, s.lift, s.over, s.apart, 0, true)) / f32(SUN_RAYS);
    if s.maps > 0. { seen = mix(seen, unblocked_at(p, m.outer, s.over), s.maps); }
    return s.share * seen;
}

/// Reciprocal of the rays that each pixel sends first.
const SUN_EACH = 4. / f32(SUN_FIRST);
/// The same for the triangle that is drawn here, over all of the pixel. Four pixels see
/// together with the first few rays whether all is in light or all in shade.
fn sun_across(m: Material, p: vec3f) -> f32 {
    // Derivatives need all four pixels, so they come before any choice.
    let far = distance(p, frame.eye.xyz);
    var wide = array<vec3f, 2>(dpdxFine(p), dpdyFine(p));
    let flat = 1e6 * cross(wide[0], wide[1]);
    for (var k = 0; k < 2; k++) {
        // A surface seen from its edge goes on for ever.
        wide[k] *= min(1., 0.06 * far * inverseSqrt(max(dot(wide[k], wide[k]), 1e-12)));
    }

    if m.kind == SURFACE_GLOBE { return 1.; }
    let s = sunny(m, p);
    // On the ground rays start from two centimetres around, in the plane of the triangle, or
    // the sharp shadow of a thing would show each corner of a rut.
    ray_wide = wide;
    if s.apart > 0. {
        let level = ray_sides(select(m.outer, normalize(flat), dot(flat, flat) > 0.));
        ray_wide = array<vec3f, 2>(wide[0] + 0.02 * level[0], wide[1] + 0.02 * level[1]);
    }
    let asks = s.maps < 1. && s.share > 0.;
    let corner = ray_corner(p);
    let first = i32(corner.x + 2. * corner.y);
    var seen = 0.;
    if asks { seen = sun_rays(p, m.outer, s.lift, s.over, s.apart, first, false) * SUN_EACH; }
    let mean = ray_mean(seen, p);
    let leaves = ray_mean(select(0., 1., ray_leaves), p) > 0.;
    if s.maps >= 1. { return visibility_at(p, m.outer); }
    if !asks { return 0.; }
    if (mean > 0.01 || leaves) && mean < 0.99 {
        seen = (seen / SUN_EACH + sun_rays(p, m.outer, s.lift, s.over, s.apart, first, true)) / f32(SUN_RAYS);
    }
    if s.maps > 0. { seen = mix(seen, unblocked_at(p, m.outer, s.over), s.maps); }
    return s.share * seen;
}

/// What of the light of the last `light_with` came from the sky, where rays find how much
/// of it gets there. `shelter.wgsl` dims it after the picture is drawn.
var<private> light_open: vec3f;
/// How much of it somebody will.
var<private> sheltered: f32;
fn from_sky(p: vec3f, n: vec3f, outer: vec3f, owner: u32) -> vec3f {
    if sheltered <= 0. { return sky_irradiance(p, n, outer, owner); }
    var whole = irradiance_term(incident_uv(n), 0).rgb;
    if frame.globe.w > 0. { whole = globe_irradiance(whole, n); }
    if sheltered >= 1. { return whole; }
    return mix(sky_irradiance(p, n, outer, owner), whole, sheltered);
}

/// Radiance leaving an opaque surface at `p`, before air haze.
fn light_material(raw: Material, p: vec3f) -> vec3f {
    return light_with(raw, p, sun_on(raw, p));
}
/// The same where `vis` of the sun arrives.
fn light_with(raw: Material, p: vec3f, vis: f32) -> vec3f {
    if raw.kind == SURFACE_GLOBE {
        return globe_light(raw, p);
    }
    let m = surface_material(raw);
    let n = m.n;
    let outer = m.outer;
    let env = from_sky(p, n, outer, m.owner) * m.open;
    let at = select(p, frame.eye.xyz - n, m.kind == SURFACE_CROWN);
    var light = style_light(m, at, n, vis * m.sun, env);
    if sheltered > 0. {
        // What is left without the sun came from the sky, but in a look that knows no sky.
        light_open = style_light(m, at, n, 0., env);
        if all(light_open == style_light(m, at, n, 0., vec3f(0.))) { light_open = vec3f(0.); }
    }
    if m.kind == SURFACE_SKIN {
        // Red light travels millimetres under skin. It comes out beyond the
        // edge of the light and softens the pores.
        let deep = normalize(mix(n, outer, 0.5) + 0.06 * frame.sun.xyz);
        light.r = min(mix(light.r, style_light(m, p, deep, vis * m.sun, env).r, 0.5), 1.5 * light.r);
    }
    if any(m.through != vec3f(0.)) {
        let pass_m = material(m.through, 1., 0., frame.sun.xyz);
        light += style_light(pass_m, frame.eye.xyz - frame.sun.xyz, frame.sun.xyz, vis * m.through_sun, vec3f(0.));
    }
    light += m.emissive;
    if m.burst > 0. {
        let away = frame.eye.xyz - p;
        let range = length(away);
        light = mix(light, drops_light(), m.burst * drops_burst(p, away / max(range, 1e-6), range));
    }
    if m.coat > 0. {
        let view = normalize(frame.eye.xyz - p);
        let clearcoat = fresnel_schlick(max(0., dot(outer, view)), vec3f(0.04));
        let mirrored = style_sky(reflect(-view, outer));
        light = mix(light, mirrored, clearcoat * m.coat);
        if sheltered > 0. { light_open = mix(light_open, mirrored, clearcoat * m.coat); }
    }
    return light;
}

/// Radiance leaving an opaque surface at `p`, through the air between `p` and the eye.
fn shade_material(m: Material, p: vec3f) -> vec3f {
    if !RAYS || frame.lens.w == 0. { return style_air(p, light_material(m, p)); }
    return style_air(p, light_with(m, p, sun_across(m, p)));
}

/// The same for a solid thing or the ground, and in alpha how much of it `shelter.wgsl` dims.
/// `brush` is what alpha has without that, 1 up to 2.
fn shade_solid(m: Material, p: vec3f, brush: f32) -> vec4f {
    // Leaves and all that is far have a way of their own.
    sheltered = 0.;
    if frame.prev_info.w > 0. && m.kind != SURFACE_CROWN && m.kind != SURFACE_TREE && m.kind != SURFACE_GLOBE {
        // As far as rays go, and there it fades like the shadows of the sun.
        sheltered = 1. - smoothstep(0.8, 1., distance(p, frame.eye.xyz) / frame.lens.w);
    }
    let light = shade_material(m, p);
    if sheltered <= 0. { return vec4f(light, brush); }
    let bright = vec3f(0.2126, 0.7152, 0.0722);
    let share = sheltered * saturate(dot(style_air(p, light_open) - style_air(p, vec3f(0.)), bright) / max(dot(light, bright), 1e-9));
    if frame.brush.w > 0. { return vec4f(light, min(brush, 1.96) + 2. * round(31. * share)); }
    return vec4f(light, 1. + share);
}
/// Both of them again.
fn solid_share(alpha: f32) -> vec2f {
    if frame.prev_info.w == 0. { return vec2f(alpha, 0.); }
    if frame.brush.w > 0. {
        let whole = floor(0.5 * (alpha - 1.));
        return vec2f(alpha - 2. * whole, whole / 31.);
    }
    return vec2f(1., alpha - 1.);
}

/// Share of light left on a matte ground patch when the sky is narrowed to `open`.
fn shade_keep(p: vec3f, n: vec3f, open: f32) -> f32 {
    let stone = material(vec3f(0.2), 0.9, 0., n);
    let env = sky_irradiance(p, n, n, 99u);
    let vis = visibility_at(p, n);
    let full = dot(style_light(stone, p, n, vis, env), vec3f(1.));
    let less = dot(style_light(stone, p, n, vis, env * open), vec3f(1.));
    return clamp(less / max(1.e-6, full), 0., 1.);
}

/// Written into the motion target when a point has no known place in the last frame.
const MOTION_UNKNOWN: f32 = 1e30;

struct GbufferOut {
    @location(0) colour: vec4f,
    @location(1) motion: vec2f,
    @location(2) normal: vec4f,
    @location(3) albedo: vec4f,
}

/// Screen motion in pixels per frame (`current_px - prev_px`), or `MOTION_UNKNOWN`.
fn motion_px(clip_xy: vec2f, prev_p: vec3f, known: bool) -> vec2f {
    if !known || frame.prev_info.x < 0.5 { return vec2f(MOTION_UNKNOWN); }
    let prev_clip = frame.prev_view_proj * vec4f(prev_p, 1.);
    if prev_clip.w <= 1e-5 { return vec2f(MOTION_UNKNOWN); }
    let prev_px = (prev_clip.xy / prev_clip.w * vec2f(0.5, -0.5) + 0.5) * frame.viewport.xy;
    return clip_xy - prev_px;
}

/// Screen motion of a sky direction at infinity, or `MOTION_UNKNOWN`.
fn motion_sky_px(clip_xy: vec2f, ray: vec3f) -> vec2f {
    if frame.prev_info.x < 0.5 { return vec2f(MOTION_UNKNOWN); }
    let prev_clip = frame.prev_view_proj * vec4f(ray, 0.);
    if prev_clip.w <= 1e-5 { return vec2f(MOTION_UNKNOWN); }
    let prev_px = (prev_clip.xy / prev_clip.w * vec2f(0.5, -0.5) + 0.5) * frame.viewport.xy;
    return clip_xy - prev_px;
}

/// Lit colour, motion, world normal and base colour + roughness for an opaque surface.
fn gbuffer_out(m: Material, p: vec3f, prev_p: vec3f, clip_xy: vec2f, known: bool, alpha: f32) -> GbufferOut {
    let resolved = surface_material(m);
    let colour = vec4f(shade_material(m, p), alpha);
    let motion = motion_px(clip_xy, prev_p, known);
    return GbufferOut(colour, motion, vec4f(resolved.n, 1.), vec4f(resolved.albedo, resolved.roughness));
}
