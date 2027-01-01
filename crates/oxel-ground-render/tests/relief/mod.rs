//! What fits between the vertices of the ground.
mod bands;
mod scans;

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

/// Recover the height in metres above the plane that the simulator supports.
fn elevations(stage: &mut Stage, pitch: f64) -> Vec<f64> {
    let bed = stage.world.sample(Location::ZERO).height;
    let camera = Orbit {
        target: Location::new(0., bed, 0.),
        pitch,
        ..close()
    };
    let (_, lens) = draw_settings(
        stage,
        &camera,
        SIZE,
        Settings {
            targets: true,
            ..Settings::default()
        },
        &mut (),
    );
    let depth = read_depth(
        &stage.gpu,
        stage
            .renderer
            .targets()
            .expect("targets enabled for relief depth")
            .depth,
    );
    let mut heights: Vec<_> = depth
        .iter()
        .enumerate()
        .map(|(i, &z)| {
            let (x, y) = (i as u32 % SIZE[0], i as u32 / SIZE[0]);
            unproject_px(lens.inverse, x, y, z, SIZE).y + lens.anchor.local[1] - bed
        })
        .collect();
    heights.sort_by(f64::total_cmp);
    heights
}

/// The undisturbed bed is level. Changing only texture coordinates gives no depth span.
#[test]
fn grains_write_both_sides_of_the_contact_plane() {
    let mut stage = gravel();
    for (k, name) in ["gravel", "sand", "dirt", "mud"].into_iter().enumerate() {
        let mut soil = [0.; 4];
        soil[k] = 0.4;
        stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
            soil,
            ..Column::default()
        });
        let heights = elevations(&mut stage, 1.5);
        let n = heights.len();
        let rms = (heights.iter().map(|h| h * h).sum::<f64>() / n as f64).sqrt();
        let [low, high] = [heights[n / 20], heights[n * 19 / 20]];
        eprintln!(
            "{name} vs bed in m, p05 {low:.5}, p95 {high:.5}, rms {rms:.5}, extrema {:.5}..{:.5}",
            heights[0],
            heights[n - 1]
        );
        assert!(
            low < -0.0005 && high > 0.0005,
            "{name} in metres: {low} to {high}"
        );
        assert!(
            heights[0] > -0.021 && heights[n - 1] < 0.021,
            "{name} exceeds the scan"
        );
    }
}

/// Laser profiles of smooth snow average 1.8 mm RMS. Rolling it should reduce the
/// small departures from the support plane, without moving that plane.
#[test]
fn settled_snow_has_millimetre_relief_and_packs_flat() {
    let mut stage = Stage::new();
    let [loose, packed] = [200., 450.].map(|snow_density| {
        stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
            soil: [0., 0.4, 0., 0.],
            snow_depth: 0.3,
            snow_density,
            ..Column::default()
        });
        let heights = elevations(&mut stage, 1.5);
        let n = heights.len() as f64;
        let mean = heights.iter().sum::<f64>() / n;
        let rms = (heights.iter().map(|h| h * h).sum::<f64>() / n).sqrt();
        eprintln!("snow {snow_density} kg/m3, rms {rms:.6} m, mean {mean:.6} m");
        assert!(mean.abs() < 0.0005, "snow surface moved by {mean} m");
        rms
    });
    assert!(
        (0.0008..0.0028).contains(&loose),
        "settled snow RMS {loose} m"
    );
    assert!(
        packed < loose * 0.5,
        "{packed} m packed vs {loose} m settled"
    );
}

/// A flat, thin sole beside loose grains. Some of it shows at contact, it disappears
/// below all grains and comes wholly into view above them. Check both depth pipelines.
#[test]
fn loose_grains_cover_part_of_a_sole_at_contact() {
    let mut stage = gravel();
    let mut soles = Solids::default();
    let corners = [[-0.35, -0.35], [0.35, -0.35], [0.35, 0.35], [-0.35, 0.35]];
    let vertices = corners.map(|[x, z]| SolidVertex {
        position: [x, 0., z],
        normal: [0., 1., 0.],
        colour: [0., 1., 0.],
        rough: 1.,
        glow: 4.,
        ..Default::default()
    });
    let shape = soles.shape(&stage.gpu, &vertices, &[0, 1, 2, 0, 2, 3]);
    soles.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    let camera = close();
    for targets in [false, true] {
        stage.targets = targets;
        let mut shown = |height| {
            soles.show([Part {
                key: 1,
                shape,
                at: Location::new(0., height, 0.),
                turn: [0., 0., 0., 1.],
            }]);
            greens(&stage.among(&camera, SIZE, &[], &mut soles).unwrap())
        };
        let buried = shown(-0.035);
        let clear = shown(0.035);
        let contact = shown(0.00075); // Just clear of a perfectly flat bed, within a grain.
        eprintln!("targets {targets}, buried {buried}, level {contact}, clear {clear}");
        assert!(clear > 1000 && buried * 20 < clear);
        assert!(
            (0.1..0.9).contains(&(contact as f64 / clear as f64)),
            "{contact} of {clear}"
        );
    }
}

/// A deep gravel hollow drops more than `view.bias` (6 mm) below the coarse ray-scene triangles.
/// Traced rays starting in that hollow must step out of the ground underside instead of turning black.
#[test]
fn hollow_below_coarse_mesh_does_not_self_shadow_with_rays() {
    let mut stage = gravel();
    if skip_rays(&stage) {
        return;
    }
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 90.,
            elevation: 20.,
        },
    );
    stage.picture.finish.adapts = 0.;
    let cam = Orbit {
        pitch: 0.4,
        range: 1.4,
        ..close()
    };
    let stats = |image: &image::RgbaImage| {
        let area = image::imageops::crop_imm(image, 40, 60, SIZE[0] - 80, SIZE[1] - 100).to_image();
        let mut lumas: Vec<f64> = area
            .pixels()
            .map(|p| 0.2126 * linear(p[0]) + 0.7152 * linear(p[1]) + 0.0722 * linear(p[2]))
            .collect();
        lumas.sort_by(f64::total_cmp);
        (lumas[0], lumas[lumas.len() / 100], lumas[lumas.len() / 2])
    };
    stage.rays = false;
    let bare = stage.seen(&cam, SIZE, &[]).expect("bare gravel draw");
    let (bare_min, bare_p01, bare_med) = stats(&bare);
    eprintln!("bare gravel hollows: min {bare_min:.5}, p01 {bare_p01:.5}, med {bare_med:.5}");
    stage.rays = true;
    stage.picture.bounce = 1;
    for _ in 0..4 {
        stage.seen(&cam, SIZE, &[]).expect("ray warmup draw");
    }
    let mut open_med = 0.;
    for samples in [1, 8] {
        stage.picture.bounce = samples;
        let image = stage.seen(&cam, SIZE, &[]).expect("traced gravel draw");
        let (min_l, p01, med) = stats(&image);
        open_med = med;
        eprintln!("{samples} samples gravel hollows: min {min_l:.5}, p01 {p01:.5}, med {med:.5}");
        assert!(
            min_l > bare_min * 0.25 && p01 > bare_p01 * 0.5,
            "{samples} samples self-shadowed hollow: min {min_l:.5} (bare {bare_min:.5}), p01 {p01:.5} (bare {bare_p01:.5}), med {med:.5}"
        );
    }
    // Stepping past the ground underside must still honour actors that shadow the hollow.
    let mut walls = Solids::default();
    let quad = [
        [0., -0.03, -2.0],
        [0., -0.03, 2.0],
        [0., 1.0, 2.0],
        [0., 1.0, -2.0],
    ]
    .map(|position| SolidVertex {
        position,
        normal: [1., 0., 0.],
        colour: [0.03, 0.03, 0.03],
        rough: 1.,
        ..Default::default()
    });
    let wall = walls.shape(&stage.gpu, &quad, &[0, 1, 2, 0, 2, 3, 0, 2, 1, 0, 3, 2]);
    walls.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    walls.show([-0.8, 0.8].into_iter().enumerate().map(|(i, x)| Part {
        key: i as u64 + 1,
        shape: wall,
        at: Location::new(x, 0., 0.),
        turn: [0., 0., 0., 1.],
    }));
    stage.picture.bounce = 8;
    for _ in 0..4 {
        stage.among(&cam, SIZE, &[], &mut walls).unwrap();
    }
    let shaded = stage.among(&cam, SIZE, &[], &mut walls).unwrap();
    let strip =
        image::imageops::crop_imm(&shaded, SIZE[0] * 3 / 8, 140, SIZE[0] / 4, SIZE[1] - 160)
            .to_image();
    let mut shaded_l: Vec<f64> = strip
        .pixels()
        .map(|p| 0.2126 * linear(p[0]) + 0.7152 * linear(p[1]) + 0.0722 * linear(p[2]))
        .collect();
    shaded_l.sort_by(f64::total_cmp);
    let shaded_med = shaded_l[shaded_l.len() / 2];
    eprintln!("walled gravel hollows: med {shaded_med:.5} vs open {open_med:.5}");
    assert!(
        shaded_med < open_med * 0.5,
        "walls failed to shadow gravel hollows: shaded {shaded_med:.5} vs open {open_med:.5}"
    );
}

/// Recover the floor of the same pressed patch from cameras on all sides.
#[test]
fn a_sloped_print_has_the_same_depth_from_every_side() {
    use oxel_ground::{Contact, Ground, Underside};

    let mut stage = Stage::new();
    let rise = glam::DVec2::new(0.6, 0.23);
    stage.world = Domain::new_empty(move |[x, z]: [f64; 2]| Column {
        height: rise.dot(glam::DVec2::new(x, z)),
        soil: [0., 0., 0.4, 0.],
        moisture: 0.2,
        ..Default::default()
    });
    let middle = Location::ZERO;
    let [length, width] = [0.8, 0.6];
    let block = Underside::block(length, width);
    stage
        .world
        .step_with(1. / 60., middle, |ground: &mut dyn Ground, origin, dt| {
            let [x, _, z] = middle.relative_to(origin);
            let normal = glam::DVec3::new(-rise.x, 1., -rise.y).normalize();
            ground.apply_shape(
                Contact {
                    wheel: Some(4),
                    point: [x, ground.height(x, z) - 0.13, z],
                    normal: normal.to_array(),
                    forward: glam::DVec3::new(0., rise.y, 1.).normalize().to_array(),
                    impulse: (-100. * dt * normal).to_array(),
                    normal_load: 100.,
                    pressure: 100. / (length * width),
                    length,
                    width,
                    dt,
                    ..Default::default()
                },
                &block,
            );
        });
    stage.world.step_empty(1. / 60., middle);
    let expected = |world: &Domain, at| world.sample(at).height + world.imprints().relief(at);
    let floor = expected(&stage.world, middle);
    assert!(floor < -0.10, "a {floor} m print");

    let target = middle.translated([0., floor, 0.]);
    let settings = Settings {
        targets: true,
        picture: Picture {
            ground: oxel_ground_render::picture::Relief {
                rough: 0.,
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let warm = Orbit { target, ..close() };
    draw_settings(&mut stage, &warm, SIZE, settings, &mut ());
    draw_settings(&mut stage, &warm, SIZE, settings, &mut ());
    for range in [1.9, 4.5, 9.0] {
        for turn in 0..8 {
            let camera = Orbit {
                target,
                pitch: 1.03,
                yaw: f64::from(turn) * PI / 4.,
                range,
                ..close()
            };
            let (_, lens) = draw_settings(&mut stage, &camera, SIZE, settings, &mut ());
            let depth = read_depth(&stage.gpu, stage.renderer.targets().unwrap().depth);
            let [x, y] = SIZE.map(|v| v / 2);
            let point = unproject_px(lens.inverse, x, y, depth[(y * SIZE[0] + x) as usize], SIZE);
            let at = lens.anchor.translated(point.to_array());
            let expected = expected(&stage.world, at);
            let error = (at.local[1] - expected).abs();
            let px = error / f64::from(lens.pixel_at(range as f32)) * 1440. / f64::from(SIZE[1]);
            eprintln!("turn {turn}, {range} m: {error:.6} m, {px:.3} px at 1440p");
            assert!(px <= 1., "turn {turn}, {range} m: depth error {px:.3} px");
        }
    }
}

/// Look through a print that starts on the flat shoulder and ends in a slope.
#[test]
fn a_print_stays_on_its_floor_across_a_crease() {
    use oxel_ground::{CELL, Contact, Ground, Underside};

    let mut stage = Stage::new();
    if let Ok(meter) = oxel_ground_render::Meter::start(&stage.gpu) {
        stage.renderer.meter = meter;
    }
    let edge = CELL * 0.5;
    stage.world = Domain::new_empty(move |[x, _]: [f64; 2]| Column {
        height: -0.5 * (x - edge).max(0.),
        soil: [0., 0., 0.4, 0.],
        ..Default::default()
    });
    let middle = Location::new(edge, 0., 0.);
    let [length, width] = [0.9, 0.9];
    let block = Underside::block(length, width);
    stage
        .world
        .step_with(1. / 60., middle, |ground: &mut dyn Ground, origin, dt| {
            let [x, _, z] = middle.relative_to(origin);
            ground.apply_shape(
                Contact {
                    wheel: Some(1),
                    point: [x, ground.height(x, z) - 0.14, z],
                    normal: [0., 1., 0.],
                    forward: [0., 0., 1.],
                    impulse: [0., -100. * dt, 0.],
                    normal_load: 100.,
                    pressure: 100. / (length * width),
                    length,
                    width,
                    dt,
                    ..Default::default()
                },
                &block,
            );
        });
    stage.world.step_empty(1. / 60., middle);
    let settings = Settings {
        targets: true,
        picture: Picture {
            ground: oxel_ground_render::picture::Relief {
                rough: 0.,
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let camera = Orbit {
        target: middle.translated([0.058, -0.138, 0.]),
        yaw: PI / 2.,
        range: 2.4,
        pitch: 0.55,
        ..close()
    };
    draw_settings(&mut stage, &camera, SIZE, settings, &mut ());
    let mut worst = 0.0_f64;
    let mut crossed = false;
    let mut surface_ms = Vec::new();
    for target_x in [-0.058, 0.058] {
        for yaw in [PI / 2., -PI / 2., PI / 3., -PI / 3.] {
            let look = Orbit {
                yaw,
                target: middle.translated([target_x, -0.138, 0.]),
                ..camera
            };
            let (_, lens) = draw_settings(&mut stage, &look, SIZE, settings, &mut ());
            if let Ok(spans) = stage.renderer.meter.read(&stage.gpu)
                && let Some((_, ms)) = spans.iter().find(|(label, _)| *label == "Solid surfaces")
            {
                surface_ms.push(*ms);
            }
            let depth = read_depth(&stage.gpu, stage.renderer.targets().unwrap().depth);
            let [eye_x, eye_y, _] = look.eye().relative_to(middle);
            for offset in [-4, 0, 4] {
                let [x, y] = [(SIZE[0] / 2).wrapping_add_signed(offset), SIZE[1] / 2];
                let point =
                    unproject_px(lens.inverse, x, y, depth[(y * SIZE[0] + x) as usize], SIZE);
                let at = lens.anchor.translated(point.to_array());
                let [hit_x, hit_y, _] = at.relative_to(middle);
                if eye_y > 0. && hit_y < 0. && hit_x > 0. {
                    // This ray meets the original flat bed before the edge
                    // and the displaced floor after it.
                    let at_level = eye_x + (hit_x - eye_x) * eye_y / (eye_y - hit_y);
                    crossed |= at_level < -0.005;
                }
                let print = stage.world.imprints().relief(at);
                assert!(print < -0.02, "missed the print at {at:?} ({print:.4} m)");
                let expected = stage.world.sample(at).height + print;
                let error = (at.local[1] - expected).abs();
                let pixels = error / f64::from(lens.pixel_at(2.4)) * 1440. / f64::from(SIZE[1]);
                worst = worst.max(pixels);
                eprintln!(
                    "target {target_x}, yaw {yaw:.3}, pixel {offset}: vertical error {error:.4} m ({pixels:.2} px)"
                );
            }
        }
    }
    surface_ms.sort_by(f64::total_cmp);
    if let Some(ms) = surface_ms.get(surface_ms.len() / 2) {
        eprintln!(
            "solid surfaces GPU median {ms:.4} ms over {} views",
            surface_ms.len()
        );
    }
    assert!(crossed, "the rays must cross the crease below the base bed");
    assert!(worst <= 1., "crease depth error {worst:.2} px");
}
/// A new floor has no match in the preceding picture. On an unchanged frame
/// after it, reprojection has a bed again.
#[test]
fn changing_a_print_drops_only_its_motion_history() {
    use oxel_ground::{Contact, Ground, Underside};
    use oxel_ground_render::motion_known;

    let mut stage = gravel();
    let camera = Orbit {
        pitch: 1.25,
        range: 7.5,
        ..close()
    };
    let settings = Settings {
        targets: true,
        picture: Picture {
            ground: oxel_ground_render::picture::Relief {
                rough: 0.,
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let pixels = |stage: &mut Stage| {
        draw_settings(stage, &camera, SIZE, settings, &mut ());
        let motion = read_motion(&stage.gpu, stage.renderer.targets().unwrap().motion);
        [SIZE[0] / 2, 5].map(|x| motion[(SIZE[0] * (SIZE[1] / 2) + x) as usize])
    };
    pixels(&mut stage);
    assert!(pixels(&mut stage).into_iter().all(motion_known));

    let block = Underside::block(0.6, 0.6);
    let middle = Location::ZERO;
    stage
        .world
        .step_with(1. / 60., middle, |ground: &mut dyn Ground, origin, dt| {
            let [x, _, z] = middle.relative_to(origin);
            ground.apply_shape(
                Contact {
                    wheel: Some(1),
                    point: [x, ground.height(x, z) - 0.11, z],
                    normal: [0., 1., 0.],
                    forward: [0., 0., 1.],
                    impulse: [0., -100. * dt, 0.],
                    normal_load: 100.,
                    pressure: 100. / 0.36,
                    length: 0.6,
                    width: 0.6,
                    dt,
                    ..Default::default()
                },
                &block,
            );
        });
    assert!(stage.world.imprints().relief(middle) < -0.04);
    let [press, away] = pixels(&mut stage);
    assert!(
        !motion_known(press),
        "the former bed was guessed at a newly printed pixel: {press:?}"
    );
    assert!(
        motion_known(away),
        "a distant pixel lost its motion: {away:?}"
    );
    assert!(pixels(&mut stage).into_iter().all(motion_known));
}

fn old_floor_fixture() -> Stage {
    use oxel_ground::{Contact, Ground, Underside};
    let mut stage = gravel();
    let at = Location::ZERO;
    let side = 1.1;
    let block = Underside::block(side, side);
    stage
        .world
        .step_with(1. / 60., at, |ground: &mut dyn Ground, origin, dt| {
            let [x, _, z] = at.relative_to(origin);
            ground.apply_shape(
                Contact {
                    wheel: Some(2),
                    point: [x, ground.height(x, z) - 0.145, z],
                    normal: [0., 1., 0.],
                    forward: [0., 0., 1.],
                    impulse: [0., -100. * dt, 0.],
                    normal_load: 100.,
                    pressure: 100. / (side * side),
                    length: side,
                    width: side,
                    dt,
                    ..Default::default()
                },
                &block,
            );
        });
    stage.world.step_empty(1. / 60., at);
    assert!(stage.world.imprints().relief(at) < -0.12);
    if let Ok(meter) = oxel_ground_render::Meter::start(&stage.gpu) {
        stage.renderer.meter = meter;
    }
    stage
}

fn green_plate(width: f32) -> [SolidVertex; 4] {
    [[-1., -1.], [-1., 1.], [1., 1.], [1., -1.]].map(|[x, z]| SolidVertex {
        position: [x * width, 0., z * width],
        normal: [0., 1., 0.],
        colour: [0.03, 0.88, 0.04],
        rough: 1.,
        ..Default::default()
    })
}

#[test]
fn a_boot_in_a_print_receives_light_through_the_open_top() {
    let mut stage = old_floor_fixture();
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 165.,
            elevation: 52.,
        },
    );
    let camera = Orbit {
        pitch: 1.1,
        range: 1.55,
        ..close()
    };
    let mut solids = Solids::default();
    let shape = solids.shape(&stage.gpu, &green_plate(0.13), &[0, 1, 2, 0, 2, 3]);
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    let look = |stage: &mut Stage, solids: &mut Solids, y: f64| {
        let at = Location::new(0., y, 0.);
        solids.show([Part {
            key: 1,
            shape,
            at,
            turn: [0., 0., 0., 1.],
        }]);
        let (shot, lens) = draw_settings(stage, &camera, SIZE, Settings::default(), solids);
        let point = at.relative_to(lens.anchor);
        let px = project_px(lens.view_proj_f64, point.into(), SIZE).unwrap();
        let mut light = 0.;
        for dx in 0..5 {
            for dy in 0..5 {
                let rgb = shot.get_pixel(px.x as u32 + dx - 2, px.y as u32 + dy - 2);
                light += linear(rgb[1]) - linear(rgb[0]);
            }
        }
        if let Ok(spans) = stage.renderer.meter.read(&stage.gpu) {
            eprintln!(
                "solar GPU above or in the print ({y} m): {:?}",
                spans
                    .iter()
                    .filter(|(label, _)| label.starts_with("Solar depth"))
                    .collect::<Vec<_>>()
            );
        }
        light / 25.
    };
    look(&mut stage, &mut solids, 0.025);
    let open = look(&mut stage, &mut solids, 0.025);
    let in_print = look(&mut stage, &mut solids, -0.076);
    eprintln!("direct light from open to the print: {open:.5} to {in_print:.5}");
    assert!(
        open > 0.035 && in_print > 0.78 * open,
        "the original bed shadows the boot: {open:.5} vs {in_print:.5}"
    );
}

#[test]
fn a_mirror_sees_a_boot_below_the_original_terrain() {
    use glam::{DVec3, Vec3};
    let mut stage = old_floor_fixture();
    if skip_rays(&stage) {
        return;
    }
    let mirror = Location::new(0., 0.51, 0.62);
    let boot = Location::new(0., -0.077, 0.);
    let camera = Orbit {
        target: mirror,
        pitch: 0.38,
        range: 2.5,
        ..close()
    };
    let to_eye = DVec3::from_array(camera.eye().relative_to(mirror)).normalize();
    let to_boot = DVec3::from_array(boot.relative_to(mirror)).normalize();
    let normal = (to_eye + to_boot).normalize().as_vec3();
    let up = normal.cross(Vec3::X);
    let panel = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(|[x, y]| SolidVertex {
        position: (0.24 * x * Vec3::X + 0.24 * y * up).to_array(),
        normal: normal.to_array(),
        colour: [0.012; 3],
        coat: 1.,
        rough: 0.025,
        ..Default::default()
    });
    let two = &[0, 1, 2, 0, 2, 3];
    let mut solids = Solids::default();
    let mirror_shape = solids.shape(&stage.gpu, &panel, two);
    let boot_shape = solids.shape(&stage.gpu, &green_plate(0.15), two);
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    let part = |key, shape, at| Part {
        key,
        shape,
        at,
        turn: [0., 0., 0., 1.],
    };
    let frame = |stage: &mut Stage, solids: &mut Solids, with_boot| {
        let own = part(1, mirror_shape, mirror);
        let below = if with_boot {
            boot
        } else {
            boot.translated([3., 0., 0.])
        };
        solids.show([own, part(2, boot_shape, below)]);
        let settings = Settings {
            rays: true,
            targets: true,
            picture: Picture {
                bounce: 1,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut values = Vec::new();
        let mut gpu_ms = Vec::new();
        for _ in 0..6 {
            let (image, _) = draw_settings(stage, &camera, SIZE, settings, solids);
            let mut gain = 0.;
            for dx in 0..7 {
                for dy in 0..7 {
                    let p = image.get_pixel(SIZE[0] / 2 + dx - 3, SIZE[1] / 2 + dy - 3);
                    gain += linear(p[1]) - linear(p[0].max(p[2]));
                }
            }
            values.push(gain / 49.);
            if let Ok(spans) = stage.renderer.meter.read(&stage.gpu)
                && let Some((_, ms)) = spans.iter().find(|(label, _)| *label == "Glossy mirrors")
            {
                gpu_ms.push(*ms);
            }
        }
        gpu_ms.sort_by(f64::total_cmp);
        if let Some(ms) = gpu_ms.get(gpu_ms.len() / 2) {
            eprintln!("mirror GPU median {ms:.4} ms, boot in print {with_boot}");
        }
        values.pop().unwrap()
    };
    let empty = frame(&mut stage, &mut solids, false);
    let boot = frame(&mut stage, &mut solids, true);
    eprintln!("mirror green gain from empty to boot: {empty:.5} to {boot:.5}");
    assert!(
        boot > empty + 0.018,
        "the base terrain hid the boot in the mirror: {empty:.5} to {boot:.5}"
    );
}
