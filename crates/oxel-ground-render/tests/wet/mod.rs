//! Look through the same passes as the player. Return a single optical
//! quantity in colour where a photograph cannot distinguish the causes.
use super::*;

fn view(pitch: f64, range: f64) -> Orbit {
    Orbit {
        target: Location::ZERO,
        yaw: 0.,
        pitch,
        range,
        following: false,
        align: false,
        ..Orbit::default()
    }
}

#[test]
fn dry_triangles_do_not_make_a_second_wet_edge() {
    let mut stage = Stage::new();
    let bed = |x: f64, z: f64| 0.36 * (z + 0.32 * x);
    stage.world = Domain::new_empty(move |[x, z]: [f64; 2]| Column {
        height: bed(x, z),
        water_level: Some(0.),
        soil: [0., 0.8, 0., 0.],
        moisture: 0.24,
        ..Default::default()
    });
    let film = Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            return vec3f(m.film,0.,0.);
        }"
        .into(),
        water: "fn style_water(w:Water)->vec3f { return vec3f(0.,0.,1.); }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage.renderer.set_style(&stage.gpu, film, &mut ()).unwrap();
    let (image, lens) = draw_settings(
        &mut stage,
        &view(1.2, 2.),
        SIZE,
        Settings::default(),
        &mut (),
    );
    let mut dry = 0;
    let mut wet = 0;
    for i in -80..=80 {
        let x = f64::from(i) * 0.01;
        for j in -12..45 {
            let z = f64::from(j) * 0.006 - 0.32 * x;
            let at = Location::new(x, bed(x, z), z).relative_to(stage.mesh.anchor);
            let pos = project_px(lens.view_proj_f64, at.into(), SIZE).unwrap();
            let pixel = image.get_pixel(pos.x as u32, pos.y as u32);
            if bed(x, z) > 0.028 && pixel[0] > 25 {
                dry += 1;
            }
            if bed(x, z) < -0.01 && pixel[2] > 160 {
                wet += 1;
            }
        }
    }
    assert!(
        wet > 500 && dry < 10,
        "{wet} water samples, {dry} glossy dry samples"
    );
}

#[test]
fn still_water_has_no_unresolved_waves_even_in_a_puddle() {
    let mut stage = Stage::new();
    let chart = Style {
        light:"fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {return vec3f(0.);}".into(),
        water:"fn style_water(w:Water)->vec3f {
            let r=water_ripples(w);
            return vec3f(100.*(length(w.n.xz)+length(r.slope)),100.*(r.hidden+w.geo_var),1.);
        }".into(),
        air:"fn style_air(p:vec3f,c:vec3f)->vec3f {return c;}".into(),
        finish:"fn style_finish(uv:vec2f)->vec3f {return behind_at(uv);}".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    for depth in [1.4, 0.006] {
        stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
            height: -depth,
            water_level: Some(0.),
            ..Default::default()
        });
        for range in [3., 100.] {
            let image = stage.seen(&view(0.98, range), SIZE, &[]).unwrap();
            let mut seen = 0;
            let mut bad = 0;
            for p in image.pixels().filter(|p| p[2] > 220) {
                seen += 1;
                bad += usize::from(p[0] > 2 || p[1] > 2);
            }
            assert!(
                seen > 50000 && bad < 10,
                "{depth} m of still water at {range} m, {bad} of {seen} pixels ripple"
            );
        }
    }
}
