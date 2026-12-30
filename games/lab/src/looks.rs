//! Visual styles the lab can switch between while driving. Only `Natural`
//! ships with the renderer. The others live here, as a game's own would, and
//! change nothing in the terrain or the renderer.
use oxel_ground_render::Style;

pub const LOOKS: [&str; 3] = ["Natural", "Cel", "Survey"];

pub fn style(look: usize) -> Style {
    match LOOKS[look] {
        "Cel" => cel(),
        "Survey" => survey(),
        _ => Style::natural(),
    }
}

/// Flat colours, three tones of light and ink outlines.
fn cel() -> Style {
    Style {
        name: "Cel".into(),
        light: include_str!("../styles/cel/light.wgsl").into(),
        ground: include_str!("../styles/cel/ground.wgsl").into(),
        water: include_str!("../styles/cel/water.wgsl").into(),
        depths: include_str!("../styles/cel/depths.wgsl").into(),
        sky: include_str!("../styles/cel/sky.wgsl").into(),
        clouds: include_str!("../styles/cel/clouds.wgsl").into(),
        air: include_str!("../styles/cel/air.wgsl").into(),
        grain: include_str!("../styles/cel/grain.wgsl").into(),
        spray: include_str!("../styles/cel/spray.wgsl").into(),
        finish: include_str!("../styles/cel/finish.wgsl").into(),
        maps: oxel_ground_render::Maps::Layers(vec![]),
        tuning: [[0.; 4]; 8],
    }
}

/// A printed topographic sheet. One long hook and short ones.
fn survey() -> Style {
    Style {
        name: "Survey".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            if m.kind==SURFACE_GROUND {
                let shade=0.62+0.38*max(0.,dot(n,normalize(vec3f(-0.5,0.75,0.4))))+0.10*sun;
                return mix(m.albedo*shade,vec3f(0.17,0.075,0.035),m.ink);
            }
            return (0.15+0.85*m.albedo)*(0.7+0.3*dot(n,frame.sun.xyz)); }"
            .into(),
        ground: include_str!("../styles/survey/ground.wgsl").into(),
        water: "fn style_water(w:Water)->vec3f {
            return mix(behind_at(w.uv),vec3f(0.42,0.66,0.82),smoothstep(0.,0.01,w.depth)*0.85); }"
            .into(),
        depths: "fn style_depths(d:Depths)->vec3f {
            return mix(vec3f(0.42,0.66,0.82),d.seen,exp(-0.12*d.range)*(0.4+0.6*d.solid)); }
            fn style_roof(w:Water)->vec3f {
            return mix(vec3f(0.36,0.58,0.76),vec3f(0.95,0.94,0.90),smoothstep(0.65,0.68,w.view.y*-w.n.y)); }"
            .into(),
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(0.95,0.94,0.90); }".into(),
        clouds: "fn style_clouds(ray:vec3f,clear:vec3f,cloud:vec4f)->vec3f { return clear; }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f {
            return mix(vec3f(0.95,0.94,0.90),c,exp(-distance(p,frame.eye.xyz)*0.0009)); }"
            .into(),
        grain: "fn style_grain(albedo:vec3f,light:vec3f)->vec3f { return (0.15+0.85*albedo)*0.85; }"
            .into(),
        spray: "fn style_spray(tint:vec3f,light:vec3f)->vec3f { return vec3f(0.60,0.79,0.90); }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        maps: oxel_ground_render::Maps::Layers(vec![]),
        tuning: [[0.; 4]; 8],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_look_defines_every_hook() {
        for (look, &name) in LOOKS.iter().enumerate() {
            let s = style(look);
            assert_eq!(s.name, name);
            for (code, hook) in [
                (&s.light, "style_light"),
                (&s.ground, "style_ground"),
                (&s.water, "style_water"),
                (&s.depths, "style_depths"),
                (&s.depths, "style_roof"),
                (&s.sky, "style_sky"),
                (&s.clouds, "style_clouds"),
                (&s.air, "style_air"),
                (&s.grain, "style_grain"),
                (&s.spray, "style_spray"),
                (&s.finish, "style_finish"),
            ] {
                assert!(code.contains(&format!("fn {hook}(")), "{} {hook}", s.name);
            }
        }
    }
}
