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

/// `visibility_at` for a solid surface, where rays may find the shadows.
fn sun_on(m: Material, p: vec3f) -> f32 {
    // The planet has its own light.
    if m.kind == SURFACE_GLOBE { return 1.; }
    // Trees bend in the wind, and for rays they do so only as a whole. They would lie in
    // their own shade.
    let maps = select(1., smoothstep(0.8, 1., distance(p, frame.eye.xyz) / frame.lens.w), frame.lens.w > 0.);
    if !RAYS || maps >= 1. || m.kind == SURFACE_CROWN || m.kind == SURFACE_TREE { return visibility_at(p, m.outer); }
    let over = water_down(p);
    var open = 1. - cloud_shade(p);
    // The ground has no other side for rays, so it hides the sun from itself here: as much of
    // the disc as is below its own slope.
    var seen = 1.;
    if m.kind == SURFACE_GROUND { seen = smoothstep(-SUN_WIDE, SUN_WIDE, dot(m.outer, select(frame.sun.xyz, water_sun(), over > 0.))); }
    if open <= 0. { return 0.; }
    // Tyres give way under load, and rays do not know of that.
    let lift = select(select(0.008, 0.03, m.owner > 0u && m.owner < 5u), 0., m.kind == SURFACE_GROUND);
    if seen > 0. { seen *= sun_seen(p, m.outer, lift, over); }
    if maps > 0. { seen = mix(seen, unblocked_at(p, m.outer, over), maps); }
    return open * seen * sun_dimmed(p, m.outer, over);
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
    let env = sky_irradiance(p, n, outer, m.owner) * m.open;
    let at = select(p, frame.eye.xyz - n, m.kind == SURFACE_CROWN);
    var light = style_light(m, at, n, vis * m.sun, env);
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
        light = mix(light, style_sky(reflect(-view, outer)), clearcoat * m.coat);
    }
    return light;
}

/// Radiance leaving an opaque surface at `p`, through the air between `p` and the eye.
fn shade_material(m: Material, p: vec3f) -> vec3f {
    if !RAYS || frame.lens.w == 0. { return style_air(p, light_material(m, p)); }
    // Derivatives need all four pixels here, so this comes before any choice by the material.
    let vis = sun_on(m, p);
    let mean = ray_mean(vis, p);
    let own = m.kind == SURFACE_CROWN || m.kind == SURFACE_TREE;
    return style_air(p, light_with(m, p, select(mean, vis, own)));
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
