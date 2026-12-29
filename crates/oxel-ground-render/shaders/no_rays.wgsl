// How solid surfaces are lit by shadow maps alone: on a card that follows no rays, and before
// somebody wants them. `by_rays.wgsl` has the same with rays. None of that may be in here, not
// even behind a condition, since the driver works through it for every pipeline.

fn sun_on(m: Material, p: vec3f) -> f32 {
    // The planet has its own light.
    if m.kind == SURFACE_GLOBE { return 1.; }
    return visibility_at(p, m.outer);
}
fn sun_across(m: Material, p: vec3f) -> f32 { return sun_on(m, p); }
fn from_sky(p: vec3f, n: vec3f, outer: vec3f, owner: u32) -> vec3f { return sky_irradiance(p, n, outer, owner); }
fn keep_sky(m: Material, at: vec3f, n: vec3f, env: vec3f) {}
fn keep_mirror(mirrored: vec3f, share: vec3f) {}
/// The light of a solid thing or the ground, and `brush` in alpha.
fn shade_solid(m: Material, p: vec3f, brush: f32) -> vec4f { return vec4f(shade_material(m, p), brush); }
fn surface_guide(m:Material,n:vec3f,z:f32,share:f32)->vec4f { return vec4f(n,z); }
fn mirror_light(p:vec3f,n:vec3f,way:vec3f,sky:vec3f)->vec3f {return sky;}
fn glazing(p:vec3f,outer:vec3f,way:vec3f,sky:vec3f)->vec3f {return sky;}
fn mirror_trace(p:vec3f,n:vec3f,way:vec3f,sky:vec3f,crowns:bool)->vec3f {return sky;}
