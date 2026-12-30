//! What fits between the vertices of the ground.
use super::*;

fn gravel() -> Stage {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0.4, 0., 0., 0.],
        ..Column::default()
    });
    stage
}

fn close() -> Orbit {
    Orbit {
        target: Location::ZERO,
        yaw: 0.,
        pitch: 0.62,
        range: 1.25,
        following: false,
        align: false,
        ..Orbit::default()
    }
}

fn skip_rays(stage: &Stage) -> bool {
    // The same ray-query limitation as the card reflection test on Mesa 25.
    let info = stage.gpu.adapter.get_info();
    !stage.gpu.rays || (info.driver == "llvmpipe" && info.driver_info.starts_with("Mesa 25."))
}

/// The triangles are level and the two halves have identical colour and normal. Only the
/// fraction of the sky visible between grains differs. Direct sunlight has its own visibility.
#[test]
fn traced_skylight_reaches_only_the_open_part_of_a_hollow() {
    let mut stage = gravel();
    if skip_rays(&stage) {
        return;
    }
    // Keep the sun in the YZ plane so Oren-Nayar backscatter is symmetric across x = 0.
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 180.,
            elevation: 45.,
        },
    );
    let style = Style {
        ground: "fn style_ground(g:Ground)->Material {
            var m=material(vec3f(0.45),1.,0.,g.n);
            m.porous=1.;
            m.open=select(0.4,1.,g.p.x>=0.);
            m.sun=step(0.,g.p.z);
            return m;
        }"
        .into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: QUARTER.into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    stage.rays = true;
    stage.picture.finish.adapts = 0.;
    stage.picture.bounce = 1;
    // The first frames may still be building the ray scene.
    for _ in 0..4 {
        stage.seen(&close(), SIZE, &[]).unwrap();
    }
    for samples in [1, 8] {
        stage.picture.bounce = samples;
        let image = stage.seen(&close(), SIZE, &[]).unwrap();
        let light = |from, top| {
            let area = image::imageops::crop_imm(&image, from, top, 140, 72);
            area.to_image().pixels().map(|p| linear(p[1])).sum::<f64>() / (140. * 72.)
        };
        let (a, b) = (light(50, 165), light(290, 165));
        let fraction = b / a;
        let direct = [light(50, 30) - a, light(290, 30) - b];
        eprintln!("{samples} samples, sky {a} and {b}, sun {direct:?}");
        assert!(
            direct[0] > 0. && (0.9..1.1).contains(&(direct[1] / direct[0])),
            "sun {direct:?}"
        );
        assert!(
            (0.32..0.5).contains(&fraction),
            "{samples} samples, open {a} and hollow {b}, fraction {fraction}"
        );
    }
}

/// Under a low sun, a slope facing away from the sun must receive dimmer, bluer traced
/// skylight than one facing the sun, and sunlit porous ground must keep Oren-Nayar
/// backscatter at grazing views instead of falling back to Lambertian.
#[test]
fn traced_low_sun_keeps_shaded_slopes_cooler_and_porous_ground_backlit() {
    let mut stage = gravel();
    if skip_rays(&stage) {
        return;
    }
    // Part 1: sun at +X (azimuth 90, elevation 17). Left half (+X) faces +X (toward), right (-X) faces -X (away).
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 90.,
            elevation: 17.,
        },
    );
    let sky_style = Style {
        ground: "fn style_ground(g:Ground)->Material {
            let tilt = select(vec3f(-0.7071, 0.7071, 0.), vec3f(0.7071, 0.7071, 0.), g.p.x >= 0.);
            var m = material(vec3f(0.45), 0.9, 0., tilt);
            m.outer = g.n;
            m.sun = 0.;
            return m;
        }"
        .into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: QUARTER.into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, sky_style, &mut ())
        .unwrap();
    stage.rays = true;
    stage.picture.finish.adapts = 0.;
    stage.picture.bounce = 1;
    for _ in 0..4 {
        stage.seen(&close(), SIZE, &[]).unwrap();
    }
    for samples in [1, 8] {
        stage.picture.bounce = samples;
        let image = stage.seen(&close(), SIZE, &[]).unwrap();
        let rgb = |from| {
            let area = image::imageops::crop_imm(&image, from, 80, 140, 140).to_image();
            let n = (140 * 140) as f64;
            let mut sum = [0.; 3];
            for p in area.pixels() {
                for c in 0..3 {
                    sum[c] += linear(p[c]);
                }
            }
            sum.map(|v| v / n)
        };
        let toward = rgb(40);
        let away = rgb(300);
        eprintln!("{samples} samples, away {away:?}, toward {toward:?}");
        assert!(
            away[0] < toward[0] * 0.65,
            "away-facing red {away:?} should be much dimmer than sunward {toward:?}"
        );
        let away_blue = away[2] / away[0].max(1e-6);
        let toward_blue = toward[2] / toward[0].max(1e-6);
        assert!(
            away_blue > toward_blue * 1.15,
            "away-facing sky {away_blue:.3} should be bluer than sunward {toward_blue:.3}"
        );
    }

    // Part 2: sun behind the eye (azimuth 180 = -Z; camera yaw 0 sits at -Z looking towards +Z).
    // At grazing pitch, porous ground (+X = left) must show Oren-Nayar backscatter over Lambertian (-X = right).
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 180.,
            elevation: 17.,
        },
    );
    let back_style = Style {
        ground: "fn style_ground(g:Ground)->Material {
            var m = material(vec3f(0.45), 0.9, 0., g.n);
            m.porous = select(0., 1., g.p.x >= 0.);
            m.open = 0.;
            return m;
        }"
        .into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: QUARTER.into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, back_style, &mut ())
        .unwrap();
    let grazing = Orbit {
        pitch: 0.14,
        range: 2.5,
        ..close()
    };
    stage.picture.bounce = 1;
    for _ in 0..4 {
        stage.seen(&grazing, SIZE, &[]).unwrap();
    }
    for samples in [1, 8] {
        stage.picture.bounce = samples;
        let image = stage.seen(&grazing, SIZE, &[]).unwrap();
        let mean_r = |from| {
            let area = image::imageops::crop_imm(&image, from, 140, 120, 80).to_image();
            area.pixels().map(|p| linear(p[0])).sum::<f64>() / (120. * 80.)
        };
        let porous = mean_r(50);
        let lambert = mean_r(310);
        eprintln!(
            "{samples} samples backscatter grazing: porous {porous:.5}, lambert {lambert:.5}"
        );
        assert!(
            porous > lambert * 1.25,
            "{samples} samples porous backscatter lost with rays: {porous:.5} vs {lambert:.5}"
        );
    }
}
