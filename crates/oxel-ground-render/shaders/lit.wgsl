// The one place that turns an opaque Material into light, with sun, shadows,
// sky light, corner shade, wetness, raindrop crowns, clearcoat, translucency
// and haze.

/// Share of the sky tested for obstructions after drawing opaque surfaces.
var<private> sheltered: f32;

// Only the first material evaluation in a G-buffer fragment can offer
// diffuse light to the path pass. Styles without a diffuse term offer none.
var<private> path_share: f32;
// Coverage resolves use the same glints as the centres of actor pixels,
// but always shade diffuse light here.
var<private> path_gloss: bool;
var<private> path_weight: vec3f;
var<private> path_sun: f32;
var<private> path_back: f32;
var<private> path_refl: vec3f;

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
            // The ripples of a light wind, all of them finer than a pixel.
            let mirror = sky_on_water(p, normalize(vec3f(ray.x, max(ray.y, 0.), ray.z)), 0.004, 1.);
            sea = mix(mix(deep, mirror, clear), sea, share);
        }
        light = mix(light, sea + beam * glint, wet);
    }
    return light;
}

/// The sun in a smooth film, clear coat or glass, where `vis` of it arrives. `waves` is how far
/// its skin leans to and fro, as a slope: that makes the disc of the sun larger and less bright.
fn film_sun(n: vec3f, p: vec3f, vis: f32, waves: f32) -> vec3f {
    let nl = max(dot(n, frame.sun.xyz), 0.);
    if nl <= 0. || vis <= 0. { return vec3f(0.); }
    let v = normalize(frame.eye.xyz - p);
    let middle = v + frame.sun.xyz;
    let h = middle * inverseSqrt(max(1e-10, dot(middle, middle)));
    let nh = clamp(dot(n, h), 1e-3, 1.);
    // Slopes spread evenly about none (Cox and Munk 1954), without the wide halo of GGX, which
    // is made for rough things.
    let a2 = waves * waves;
    let leans = dot(n - h, n - h) / (nh * nh);
    let d = exp(-leans / a2) / (3.14159265 * a2 * nh * nh * nh * nh);
    let f = fresnel_schlick(max(dot(h, v), 0.), vec3f(0.04));
    return f * (d * vis * frame.sun.w / (4. * max(dot(n, v), 0.05))) * frame.insolation.rgb;
}
/// Of sprayed paint, and of float glass that was bent.
const PAINT_WAVES: f32 = 0.009;
const GLASS_WAVES: f32 = 0.004;

/// Radiance leaving an opaque surface at `p`, before air haze.
fn light_material(raw: Material, p: vec3f) -> vec3f {
    return light_with(raw, p, sun_on(raw, p));
}
fn light_gbuf(m: Material, p: vec3f, vis: f32) -> vec3f {
    if m.kind == SURFACE_GLOBE {
        return globe_light(m, p);
    }
    let n = m.n;
    let outer = m.outer;
    let env = sky_irradiance(p, n, outer, m.owner) * m.open;
    let at = select(p, frame.eye.xyz - n, m.kind == SURFACE_CROWN);
    path_weight=vec3f(0.);
    path_refl=vec3f(0.);
    path_gloss=path_gloss || path_share>0.;
    var light = style_light(m, at, n, vis * m.sun, env);
    path_gloss=false;
    let replaced=select(0.,path_share,any(path_weight>vec3f(0.)));
    path_share = 0.;
    if m.kind == SURFACE_SKIN {
        // Red light travels millimetres under skin. It comes out beyond the
        // edge of the light and softens the pores.
        let deep = normalize(mix(n, outer, 0.5) + 0.06 * frame.sun.xyz);
        light.r = min(mix(light.r, style_light(m, p, deep, vis * m.sun, env).r, 0.5), 1.5 * light.r);
    }
    light += local_lights_surface(m, p, n,1.-replaced);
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
        // Paint is never as even as glass.
        let way = reflect(-view, outer);
        let mirrored = sky_smeared(p, way, 0.02);
        light = mix(light, mirrored, clearcoat * m.coat);
        path_weight *= 1. - clearcoat * m.coat;
        light += m.coat * film_sun(outer, p, vis * m.sun, PAINT_WAVES);
    }
    return light;
}

/// Direct and sky light on a submerged bed behind an occlusion, without ray queries,
/// globe, skin, clearcoat, or raindrop splash branches.
fn light_bed(m: Material, p: vec3f, vis: f32) -> vec3f {
    let n = m.n;
    let env = sky_irradiance(p, n, m.outer, m.owner) * m.open;
    return style_light(m, p, n, vis * m.sun, env) + local_lights_surface(m, p, n, 1.);
}

/// The same where `vis` of the sun arrives. Used by non-G-buffer raster passes
/// (including 4x MSAA actor coverage), which keep a single opaque mirror ray.
fn light_with(raw: Material, p: vec3f, vis: f32) -> vec3f {
    if raw.kind == SURFACE_GLOBE {
        return globe_light(raw, p);
    }
    let m = surface_material(raw);
    let n = m.n;
    let outer = m.outer;
    let env = from_sky(p, n, outer, m.owner) * m.open;
    let at = select(p, frame.eye.xyz - n, m.kind == SURFACE_CROWN);
    path_weight=vec3f(0.);
    path_refl=vec3f(0.);
    path_gloss=path_gloss || path_share>0.;
    let primary=path_gloss;
    var light = style_light(m, at, n, vis * m.sun, env);
    path_gloss=false;
    if primary && m.coat <= 0. && any(path_refl > vec3f(0.)) {
        let r = clamp(m.roughness, 0.06, 1.);
        let gloss = max(1. - smoothstep(0.22, 0.5, r), smoothstep(0.4, 0.9, m.film));
        if gloss > 0. && r < 1. {
            let view = normalize(frame.eye.xyz - p);
            let way = reflect(-view, n);
            var seen = style_sky(way);
            if r < 0.5 { seen = mix(sky_smeared(p, way, r * r), seen, smoothstep(0.3, 0.5, r)); }
            light += (mirror_once(p, outer, way, seen, false) - seen) * (1. - r) * path_refl * gloss;
        }
    }
    let replaced=select(0.,path_share,any(path_weight>vec3f(0.)));
    path_share = 0.;
    keep_sky(m, at, n, env);
    if m.kind == SURFACE_SKIN {
        let deep = normalize(mix(n, outer, 0.5) + 0.06 * frame.sun.xyz);
        light.r = min(mix(light.r, style_light(m, p, deep, vis * m.sun, env).r, 0.5), 1.5 * light.r);
    }
    light += local_lights_surface(m, p, n,1.-replaced);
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
        // Paint is never as even as glass.
        let way = reflect(-view, outer);
        var mirrored = sky_smeared(p, way, 0.02);
        if primary { mirrored = mirror_once(p, outer, way, mirrored, false); }
        light = mix(light, mirrored, clearcoat * m.coat);
        path_weight *= 1. - clearcoat * m.coat;
        keep_mirror(mirrored, clearcoat * m.coat);
        light += m.coat * film_sun(outer, p, vis * m.sun, PAINT_WAVES);
    }
    return light;
}

/// Radiance leaving an opaque G-buffer surface at `p`, through the air between `p` and the eye.
fn shade_gbuf(m: Material, p: vec3f, vis: f32) -> vec3f {
    let light = light_gbuf(m, p, vis);
    if m.kind == SURFACE_GLOBE {
        let down = dot(normalize(frame.eye.xyz - p), m.outer);
        globe_below = vec4f(m.albedo + 0.04 * m.ink, smoothstep(0., 0.3, down));
    }
    return style_air(p, light);
}

/// Radiance leaving an opaque surface at `p`, through the air between `p` and the eye.
fn shade_material(m: Material, p: vec3f) -> vec3f {
    let light = light_with(m, p, sun_across(m, p));
    if m.kind == SURFACE_GLOBE {
        // The sea mirrors some of the light as well.
        let down = dot(normalize(frame.eye.xyz - p), m.outer);
        globe_below = vec4f(m.albedo + 0.04 * m.ink, smoothstep(0., 0.3, down));
    }
    return style_air(p, light);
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
    @location(4) mirror: vec4f,
}

/// Screen motion in pixels per frame (`current_px - prev_px`), or `MOTION_UNKNOWN`.
fn vertex_motion(clip_xy: vec2f, prev_p: vec3f, known: bool) -> vec3f {
    let unknown=vec3f(MOTION_UNKNOWN,MOTION_UNKNOWN,0.);
    if !known || frame.prev_info.x < 0.5 { return unknown; }
    let prev_clip = frame.prev_view_proj * vec4f(prev_p, 1.);
    if prev_clip.w <= 1e-5 { return unknown; }
    let prev_px = (prev_clip.xy / prev_clip.w * vec2f(0.5, -0.5) + 0.5) * frame.viewport.xy;
    return vec3f((clip_xy - frame.sampling.xy - prev_px) * frame.sampling.zw,prev_clip.z/prev_clip.w);
}
fn motion_px(clip_xy: vec2f, prev_p: vec3f, known: bool) -> vec2f {
    return vertex_motion(clip_xy,prev_p,known).xy;
}

/// Screen motion of a sky direction at infinity, or `MOTION_UNKNOWN`.
fn motion_sky_px(clip_xy: vec2f, ray: vec3f) -> vec2f {
    if frame.prev_info.x < 0.5 { return vec2f(MOTION_UNKNOWN); }
    let prev_clip = frame.prev_view_proj * vec4f(ray, 0.);
    if prev_clip.w <= 1e-5 { return vec2f(MOTION_UNKNOWN); }
    let prev_px = (prev_clip.xy / prev_clip.w * vec2f(0.5, -0.5) + 0.5) * frame.viewport.xy;
    return (clip_xy - frame.sampling.xy - prev_px) * frame.sampling.zw;
}

fn gbuffer_finish(
    m: Material,
    resolved: Material,
    p: vec3f,
    prev_p: vec3f,
    clip_xy: vec2f,
    known: bool,
    alpha: f32,
    eye: f32,
    fraction: f32,
    vis: f32,
    sun_open: f32,
) -> GbufferOut {
    var share = 1.;
    var coverage = alpha;
    let light = shade_gbuf(resolved, p, vis);
    var mirror = vec4f(0.);
    if frame.lens.w < 0. {
        let tr = transmission(p - frame.eye.xyz);
        // One scalar channel for the material and air transmission.
        share = dot(path_weight * tr, vec3f(0.2126,0.7152,0.0722));
        if share>0. {
            path_sun=resolved.sun*sun_open
                *select(1.,path_back,m.kind==SURFACE_GROUND);
        }
        // No second screen-space occlusion. Keep the brush above one.
        if share > 0. && alpha == 1. { coverage = 1. - fraction; }
        if fraction > 0. && eye < 36. {
            if resolved.coat > 0. {
                let view = normalize(frame.eye.xyz - p);
                let cc = fresnel_schlick(max(0., dot(resolved.outer, view)), vec3f(0.04));
                mirror = vec4f(saturate(cc * resolved.coat * tr), 1.);
            } else if any(path_refl > vec3f(0.)) {
                let r = clamp(resolved.roughness, 0.06, 1.);
                let gloss = max(1. - smoothstep(0.22, 0.5, r), smoothstep(0.4, 0.9, resolved.film));
                if gloss > 0. && r < 1. {
                    let code = select(128. + 100. * r, 1. + 100. * r, m.coat < 0. && resolved.roughness < 0.1);
                    mirror = vec4f(saturate((1. - r) * path_refl * gloss * tr), code / 255.);
                }
            }
        }
    }
    let colour = vec4f(light, coverage);
    let motion = vertex_motion(clip_xy,prev_p,known);
    let guide_n = select(resolved.n, resolved.outer, resolved.coat > 0.);
    let guide = surface_guide(m,guide_n,motion.z,share);
    var rough = resolved.roughness;
    if frame.lens.w < 0. && m.kind == SURFACE_GROUND {
        // Positive slot 11 in the combined pass. Binary16 represents every k/2048
        // up to one. Keep roughness within 1/128 and the sky between grains in
        // the four low bits. Filter the light before applying this local shade.
        let bin = min(127.,floor(128.*saturate(rough)));
        rough = (16.*bin + round(15.*saturate(resolved.open))) / 2048.;
    }
    return GbufferOut(colour, motion.xy, guide, vec4f(resolved.albedo, rough), mirror);
}

/// Lit colour, motion, world normal, base colour + roughness, and deferred mirror
/// weight + mode for an opaque surface. Traces no mirror rays in the raster pass.
fn gbuffer_out(m: Material, p: vec3f, prev_p: vec3f, clip_xy: vec2f, known: bool, alpha: f32) -> GbufferOut {
    let resolved = surface_material(m);
    // Near opaque receivers leave diffuse light to the path pass.
    // Transmission, glints and the distant blend still use the material shader.
    path_share=0.;
    path_sun=0.;
    path_back=1.;
    let eye = distance(p, frame.eye.xyz);
    let over = water_down(p);
    if frame.lens.w < 0. && m.kind != SURFACE_CROWN && m.kind != SURFACE_TREE
        && m.kind != SURFACE_GLOBE && m.kind != SURFACE_SKIN && over <= 0. {
        path_share = 1. - smoothstep(0.65,1.,eye/(-frame.lens.w));
    }
    let fraction = path_share;
    var vis = 1.;
    var sun_open = 1.;
    if resolved.kind != SURFACE_GLOBE {
        if frame.lens.w <= 0. {
            let open_cloud = 1. - cloud_shade(p);
            let dimmed = sun_dimmed(p, resolved.outer, over);
            sun_open = open_cloud * dimmed;
            if open_cloud > 0. {
                vis = open_cloud * unblocked_at(p, resolved.outer, over) * dimmed;
            } else {
                vis = 0.;
            }
        } else {
            vis = sun_across(resolved, p);
        }
    }
    return gbuffer_finish(m, resolved, p, prev_p, clip_xy, known, alpha, eye, fraction, vis, sun_open);
}

/// Opaque rigid shapes can carry polished dark glazing (such as the wheelhouse).
/// Marks them for multi-tap reflections in the compute mirror pass.
fn gbuffer_glazed(raw: Material, p: vec3f, prev_p: vec3f, clip_xy: vec2f, known: bool, alpha: f32) -> GbufferOut {
    var m = raw;
    if frame.lens.w < 0. && m.roughness < 0.1 && m.metal < 0.5 && m.coat <= 0. {
        m.coat = -1.;
    }
    return gbuffer_out(m, p, prev_p, clip_xy, known, alpha);
}

fn pane_light(p:vec3f,outer:vec3f,way:vec3f)->vec3f {
    let sky=sky_mirrored(p,way);
    if frame.lens.w>=0. || water_down(p)>0. {return sky;}
    return mirror_once(p,outer,way,sky,true);
}

/// Specialized G-buffer path for ground (`SURFACE_GROUND`, wet/snow already applied,
/// metal/coat/through/emissive all zero). Falls back to `gbuffer_finish` for custom
/// ground styles that use any of those features after computing `vis` uniformly across
/// the 2x2 quad. Traces no mirror rays in the raster pass.
fn ground_gbuffer_out(m: Material, p: vec3f, prev_p: vec3f, clip_xy: vec2f, known: bool, alpha: f32) -> GbufferOut {
    path_share = 0.;
    path_sun = 0.;
    path_back = 1.;
    var share = 1.;
    var coverage = alpha;
    let eye = distance(p, frame.eye.xyz);
    let over = water_down(p);
    if frame.lens.w < 0. && over <= 0. {
        path_share = 1. - smoothstep(0.65, 1., eye / (-frame.lens.w));
    }
    let fraction = path_share;
    var vis = 1.;
    var sun_open = 1.;
    if frame.lens.w <= 0. {
        let open_cloud = 1. - cloud_shade(p);
        let dimmed = sun_dimmed(p, m.outer, over);
        sun_open = open_cloud * dimmed;
        if open_cloud > 0. {
            vis = open_cloud * unblocked_at(p, m.outer, over) * dimmed;
        } else {
            vis = 0.;
        }
    } else {
        vis = sun_across(m, p);
    }
    if m.wet > 0. || m.snow > 0. || m.coat != 0. || m.metal > 0.
        || any(m.emissive != vec3f(0.)) || any(m.through != vec3f(0.)) {
        return gbuffer_finish(m, surface_material(m), p, prev_p, clip_xy, known, alpha, eye, fraction, vis, sun_open);
    }
    let n = m.n;
    var env = vec3f(0.);
    if path_share >= 0.999 && m.roughness >= 0.5 && m.porous >= 0.5 {
        env = sky_ambient(n) * m.open;
    } else {
        env = sky_irradiance(p, n, m.outer, m.owner) * m.open;
    }
    path_weight = vec3f(0.);
    path_refl = vec3f(0.);
    path_gloss = fraction > 0.;
    var light = style_light(m, p, n, vis * m.sun, env);
    path_gloss = false;
    let replaced = select(0., path_share, any(path_weight > vec3f(0.)));
    path_share = 0.;
    light += local_lights_surface(m, p, n, 1. - replaced);
    if m.burst > 0. && drops_land() > 0. {
        let away = frame.eye.xyz - p;
        let range = length(away);
        light = mix(light, drops_light(), m.burst * drops_burst(p, away / max(range, 1e-6), range));
    }
    light = style_air(p, light);
    var mirror = vec4f(0.);
    if frame.lens.w < 0. {
        let tr = transmission(p - frame.eye.xyz);
        share = dot(path_weight * tr, vec3f(0.2126, 0.7152, 0.0722));
        if share > 0. {
            path_sun = m.sun * sun_open * path_back;
        }
        if share > 0. && alpha == 1. { coverage = 1. - fraction; }
        if fraction > 0. && eye < 36. && (m.roughness < 0.5 || m.film > 0.4) && any(path_refl > vec3f(0.)) {
            let r = clamp(m.roughness, 0.06, 1.);
            let gloss = max(1. - smoothstep(0.22, 0.5, r), smoothstep(0.4, 0.9, m.film));
            if gloss > 0. && r < 1. {
                mirror = vec4f(saturate((1. - r) * path_refl * gloss * tr), (128. + 100. * r) / 255.);
            }
        }
    }
    let motion = vertex_motion(clip_xy, prev_p, known);
    let guide = surface_guide(m, n, motion.z, share);
    var rough = m.roughness;
    if frame.lens.w < 0. {
        let bin = min(127., floor(128. * saturate(rough)));
        rough = (16. * bin + round(15. * saturate(m.open))) / 2048.;
    }
    return GbufferOut(vec4f(light, coverage), motion.xy, guide, vec4f(m.albedo, rough), mirror);
}
