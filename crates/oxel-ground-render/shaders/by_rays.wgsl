// How solid surfaces are lit where rays find what gets to them. `no_rays.wgsl` has the same for
// shadow maps alone, and `lit.wgsl` calls either.

/// What rays towards the sun need to know of a solid surface.
struct Sunny {
    share: f32, // of the sun that gets there if no solid stands in the way
    crowns: f32, // how much of that is left below the crowns of plants
    maps: f32,  // how much the shadow maps say instead of rays
    over: f32,  // metres of water above
    lift: f32,  // rays start so far above the surface
    apart: f32, // metres between two vertices of the ground, or 0 for a thing
}
fn sunny(m: Material, p: vec3f) -> Sunny {
    // Trees bend in the wind, and for rays they do so only as a whole. They would lie in
    // their own shade.
    var maps = 1.;
    if frame.lens.w > 0. && m.kind != SURFACE_CROWN && m.kind != SURFACE_TREE {
        maps = smoothstep(0.8, 1., distance(p, frame.eye.xyz) / frame.lens.w);
    }
    if maps >= 1. { return Sunny(1., 1., 1., 0., 0., 0.); }
    let over = water_down(p);
    var share = 1. - cloud_shade(p);
    // What rays from the ground meet at once is no shade, so it hides the sun from itself
    // here: as much of the disc as is below its own slope.
    if m.kind == SURFACE_GROUND { share *= smoothstep(-SUN_WIDE, SUN_WIDE, dot(m.outer, select(frame.sun.xyz, water_sun(), over > 0.))); }
    if share > 0. { share *= sun_dimmed(p, m.outer, over); }
    var crowns = 0.;
    if share > 0. {
        crowns = 1.;
        if frame.globe.z > 0. { crowns = unblocked_in(p, m.outer, over, CASCADES); }
    }
    // Tyres give way under load, and rays do not know of that.
    if m.kind == SURFACE_GROUND { return Sunny(share, crowns, maps, over, 0., spacing_at(p)); }
    return Sunny(share, crowns, maps, over, select(0.008, 0.03, m.owner > 0u && m.owner < 5u), 0.);
}

/// The sun that gets there if rays have `seen` so much of it past all but crowns.
fn sun_left(m: Material, p: vec3f, s: Sunny, seen: f32) -> f32 {
    var open = s.crowns * seen;
    if s.maps > 0. { open = mix(open, unblocked_at(p, m.outer, s.over), s.maps); }
    return s.share * open;
}
/// `visibility_at` for a solid surface, where rays may find the shadows. It knows nothing of
/// the pixels beside this one.
fn sun_on(m: Material, p: vec3f) -> f32 {
    // The planet has its own light.
    if m.kind == SURFACE_GLOBE { return 1.; }
    let s = sunny(m, p);
    if s.maps >= 1. { return visibility_at(p, m.outer); }
    var seen = 0.;
    if s.crowns > 0. {
        seen = sun_rays(p, m.outer, s.lift, s.over, s.apart, 0, false);
        seen = (seen + sun_rays(p, m.outer, s.lift, s.over, s.apart, 0, true)) / f32(SUN_RAYS);
    }
    return sun_left(m, p, s, seen);
}

/// Reciprocal of the rays that each pixel sends first.
const SUN_EACH = 4. / f32(SUN_FIRST);
/// The same for the triangle that is drawn here, over all of the pixel. Four pixels see
/// together with the first few rays whether all is in light or all in shade.
fn sun_across(m: Material, p: vec3f) -> f32 {
    if frame.lens.w <= 0. { return sun_on(m, p); }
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
    let asks = s.maps < 1. && s.crowns > 0.;
    let corner = ray_corner(p);
    let first = i32(corner.x + 2. * corner.y);
    var seen = 0.;
    if asks { seen = sun_rays(p, m.outer, s.lift, s.over, s.apart, first, false) * SUN_EACH; }
    let mean = ray_mean(seen, p);
    if s.maps >= 1. { return visibility_at(p, m.outer); }
    if asks && mean > 0.01 && mean < 0.99 {
        seen = (seen / SUN_EACH + sun_rays(p, m.outer, s.lift, s.over, s.apart, first, true)) / f32(SUN_RAYS);
    }
    return sun_left(m, p, s, seen);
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
/// Remember it, before the light goes through a clear coat and after.
fn keep_sky(m: Material, at: vec3f, n: vec3f, env: vec3f) {
    if sheltered <= 0. { return; }
    // What is left without the sun came from the sky, but in a look that knows no sky.
    light_open = style_light(m, at, n, 0., env);
    if all(light_open == style_light(m, at, n, 0., vec3f(0.))) { light_open = vec3f(0.); }
}
fn keep_mirror(mirrored: vec3f, share: vec3f) {
    if sheltered > 0. { light_open = mix(light_open, mirrored, share); }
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
    path_gloss=frame.lens.w<0. && m.kind==SURFACE_PLAIN && water_down(p)<=0.;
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

// Negative tags reserve the four-sample coverage resolve for opaque actors.
const GROUND_SUN_PEAK: f32 = 3.;
fn surface_guide(m:Material,n:vec3f,z:f32,share:f32)->vec4f {
    if frame.lens.w>=0. {return vec4f(n,z);}
    let plain = m.kind==SURFACE_PLAIN;
    // 15 actor slots, 6 bits of transmission and 5 bits of solar
    // attenuation. Stay within the normal finite range of binary16.
    let owner = select(10u+m.kind,1u+min(m.owner,9u),plain);
    let sun_code = select(saturate(path_sun),sqrt(saturate(path_sun/GROUND_SUN_PEAK)),m.kind==SURFACE_GROUND);
    let bits=1024u+((owner-1u)<<11u)+(u32(round(31.*sun_code))<<6u)
        +u32(round(63.*saturate(share)));
    let tag=unpack2x16float(bits).x;
    let signed_tag=select(tag,-tag,plain);
    if frame.picture.bounce_samples==1u &&
        frame.picture.reuse_bounce!=0u && frame.picture.filter_bounce!=0u {
        // Temporary layout for oxel_path. The bounce expands the octahedral
        // normal back to XYZ and passes previous Z on to reconstruction.
        let v = n / max(dot(abs(n),vec3f(1.)),1e-6);
        let sign_xy = select(vec2f(-1.),vec2f(1.),v.xy>=vec2f(0.));
        let oct = select(v.xy,(1.-abs(v.yx))*sign_xy,v.z<0.);
        return vec4f(oct,z,signed_tag);
    }
    return vec4f(n,signed_tag);
}
