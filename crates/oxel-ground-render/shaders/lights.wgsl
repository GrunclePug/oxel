// Local light sources shared by ground, solids, trees, water and haze.
// Every consumer goes through `local_light_at` here. When `frame.lights_info.x`
// is zero the uniform branch returns at once with no loop or memory traffic.

/// Converts physical W/m² into scene irradiance units (`frame.insolation.rgb`).
const LOCAL_LIGHT_UNIT = vec3f(0.0259, 0.0266, 0.0234);

struct LocalHit {
    dir: vec3f,
    irr: vec3f,
    ok: bool,
}

/// Direction to one local light and its irradiance at `p` in scene units.
fn local_light_at(l: LocalLight, p: vec3f) -> LocalHit {
    let delta = l.place.xyz - p;
    let reach = l.place.w;
    let d2 = dot(delta, delta);
    if d2 >= reach * reach {
        return LocalHit(vec3f(0.), vec3f(0.), false);
    }
    let inv_d = inverseSqrt(max(d2, 1e-8));
    let dir = delta * inv_d;
    var beam = 1.;
    if l.aim.w > -1.5 {
        let c = dot(-dir, l.aim.xyz);
        if c <= l.aim.w {
            return LocalHit(vec3f(0.), vec3f(0.), false);
        }
        beam = smoothstep(l.aim.w, mix(l.aim.w, 1., 0.35), c);
    }
    let r2 = d2 / max(reach * reach, 1e-6);
    let win = max(1. - r2 * r2, 0.);
    let falloff = (win * win) / (d2 + l.light.w * l.light.w);
    return LocalHit(dir, l.light.rgb * LOCAL_LIGHT_UNIT * (falloff * beam), true);
}

/// Radiance reflected by an opaque surface (ground, solids, vehicles, trees) from all local lights.
/// Clamps against both shading normal `n` and geometric normal `m.outer` so no light leaks through
/// the ground or back of a wall.
fn local_lights_surface(m: Material, p: vec3f, n: vec3f, matte:f32) -> vec3f {
    let count = min(frame.lights_info.x, MAX_LIGHTS);
    if count == 0u {
        return vec3f(0.);
    }
    let crown = m.kind == SURFACE_CROWN;
    let v = select(normalize(frame.eye.xyz - p), n, crown);
    let nv = max(0.001, dot(n, v));
    let r = clamp(m.roughness, 0.06, 1.);
    let a2 = r * r * r * r;
    let f0 = mix(vec3f(0.04), m.albedo, m.metal);
    let has_through = any(m.through != vec3f(0.));
    var sum = vec3f(0.);
    for (var i = 0u; i < count; i++) {
        let hit = local_light_at(frame.lights[i], p);
        if hit.ok {
            let nl_geo = dot(m.outer, hit.dir);
            let nl = dot(n, hit.dir);
            if nl > 0. && nl_geo > 0. {
                let h = (v + hit.dir) * inverseSqrt(max(1e-10, dot(v + hit.dir, v + hit.dir)));
                let nh = clamp(dot(n, h), 0., 1.);
                let lv = max(dot(h, v), 0.);
                let b = nh * nh * (a2 - 1.) + 1.;
                let d = a2 / (3.14159265 * b * b);
                let smith = 0.5 / max(
                    0.0001,
                    nl * sqrt(nv * nv * (1. - a2) + a2) + nv * sqrt(nl * nl * (1. - a2) + a2),
                );
                let f = fresnel_schlick(lv, f0);
                let diffuse = m.albedo * (1. - m.metal) * (1. - f) * 0.318309886;
                sum += (matte * diffuse + d * smith * f) * nl * hit.irr;
            } else if crown && has_through && nl < 0. {
                sum += m.through * (0.318309886 * 0.6 * (-nl)) * hit.irr;
            }
        }
    }
    return sum;
}

/// Diffuse irradiance, specular glint and foam irradiance from local lights on water.
struct LocalWater {
    diffuse: vec3f,
    glint: vec3f,
    foam: vec3f,
}

fn local_lights_water(p: vec3f, n: vec3f, top: vec3f, v: vec3f, variance: f32) -> LocalWater {
    let count = min(frame.lights_info.x, MAX_LIGHTS);
    var out = LocalWater(vec3f(0.), vec3f(0.), vec3f(0.));
    if count == 0u {
        return out;
    }
    let nv = max(dot(n, v), 0.05);
    let s = variance + 0.00004;
    for (var i = 0u; i < count; i++) {
        let hit = local_light_at(frame.lights[i], p);
        if hit.ok && hit.dir.y > 0. {
            out.diffuse += hit.irr * hit.dir.y;
            out.foam += hit.irr * max(dot(top, hit.dir), 0.);
            let nl = max(dot(n, hit.dir), 0.);
            if nl > 0. {
                let h = normalize(v + hit.dir);
                let nh = max(dot(n, h), 1e-3);
                let tan2 = (1. - nh * nh) / (nh * nh);
                let d = exp(-tan2 / s) / (3.14159265 * s * nh * nh * nh * nh);
                let shade = min(1., min(2. * nh * nv, 2. * nh * nl) / max(dot(v, h), 1e-3));
                let f = fresnel_schlick(max(dot(v, h), 0.), vec3f(0.02)).x;
                out.glint += min(d * shade * f / (4. * nv), 900.) * hit.irr;
            }
        }
    }
    return out;
}

/// Henyey-Greenstein phase function matching `haze_light.wgsl`.
fn local_hg(g: f32, mu: f32) -> f32 {
    return (1. - g * g) / (12.5663706 * pow(1. + g * g - 2. * g * mu, 1.5));
}

/// Radiance scattered toward the eye along `way` by dust, mist or snow at `p`.
fn local_lights_scatter(p: vec3f, way: vec3f, kinds: vec3f, again: f32) -> vec3f {
    let count = min(frame.lights_info.x, MAX_LIGHTS);
    if count == 0u {
        return vec3f(0.);
    }
    let multi = 0.5 * 0.0795775 * again / max(1. - again, 0.2);
    var sum = vec3f(0.);
    for (var i = 0u; i < count; i++) {
        let hit = local_light_at(frame.lights[i], p);
        if hit.ok {
            let mu = dot(way, hit.dir);
            let phase = kinds.x * (0.4 * 0.0795775 + 0.6 * local_hg(0.62, mu))
                + kinds.y * local_hg(0.72, mu)
                + kinds.z * local_hg(0.55, mu);
            sum += hit.irr * (phase + multi);
        }
    }
    return sum;
}
