//! Fine contrast of level ground against its distance from the eye.
use super::*;

/// Upright, so that one picture has the ground from two metres to sixty.
const TALL: [u32; 2] = [720, 1080];
const DOWN: f64 = 0.42;
/// The rings of distance, in metres.
const FIRST: f64 = 2.2;
const STEP: f64 = 1.25;
const RINGS: usize = 13;

fn strips() -> Vec<(&'static str, Column)> {
    let soil = |soil: [f64; 4], moisture: f64, compaction: f64| Column {
        soil: soil.map(|s| 0.8 * s),
        moisture,
        compaction,
        ..Column::default()
    };
    vec![
        ("mud", soil([0.04, 0.06, 0.25, 0.65], 0.85, 0.)),
        ("gravel", soil([0.88, 0.1, 0.02, 0.], 0.05, 0.4)),
        ("sand", soil([0.003, 0.969, 0.028, 0.], 0.02, 0.18)),
        ("dirt", soil([0.06, 0.1, 0.84, 0.], 0.03, 0.4)),
        (
            "grass",
            Column {
                turf: [0.5, 0.2, 0.05, 0.05],
                ..soil([0.05, 0.1, 0.85, 0.], 0.2, 0.2)
            },
        ),
        ("rock", Column::default()),
        (
            "asphalt",
            Column {
                asphalt: 1.,
                ..soil([0.5, 0.2, 0.3, 0.], 0.05, 1.)
            },
        ),
        (
            "snow",
            Column {
                snow_depth: 0.3,
                snow_density: 250.,
                snow_bond: 0.6,
                ..soil([0.06, 0.1, 0.84, 0.], 0.1, 0.4)
            },
        ),
    ]
}

/// One value for each pixel, blurred by a Gaussian with that deviation along both sides.
fn blurred(v: &[f32], wide: usize, sigma: f32) -> Vec<f32> {
    let reach = (3. * sigma).ceil() as i32;
    let mut weights: Vec<f32> = (-reach..=reach)
        .map(|i| (-0.5 * (i as f32 / sigma).powi(2)).exp())
        .collect();
    let sum: f32 = weights.iter().sum();
    weights.iter_mut().for_each(|w| *w /= sum);
    let high = v.len() / wide;
    let pass = |v: &[f32], step: [i32; 2]| -> Vec<f32> {
        (0..v.len())
            .map(|i| {
                let (x, y) = ((i % wide) as i32, (i / wide) as i32);
                weights
                    .iter()
                    .zip(-reach..)
                    .map(|(w, k)| {
                        let x = (x + k * step[0]).clamp(0, wide as i32 - 1) as usize;
                        let y = (y + k * step[1]).clamp(0, high as i32 - 1) as usize;
                        w * v[y * wide + x]
                    })
                    .sum()
            })
            .collect()
    };
    pass(&pass(v, [1, 0]), [0, 1])
}

/// Variance of what is one to three pixels wide in each ring, as a share of its brightness.
fn rings(image: &image::RgbaImage, camera: &Orbit, high: f64) -> [f64; RINGS] {
    let [w, h] = [image.width() as usize, image.height() as usize];
    let light: Vec<f32> = image.pixels().map(|p| linear(p[1]) as f32).collect();
    let mean = blurred(&light, w, 12.);
    let fine = blurred(&light, w, 0.6);
    let wide = blurred(&light, w, 1.8);
    let mut sums = [[0f64; 2]; RINGS];
    let half = (0.5 * camera.fov).tan();
    let (s, c) = camera.pitch.sin_cos();
    for y in 0..h {
        for x in 0..w {
            let up = (1. - (2 * y + 1) as f64 / h as f64) * half;
            let side = ((2 * x + 1) as f64 / w as f64 - 1.) * half * w as f64 / h as f64;
            let falls = (s - up * c) / (1. + up * up + side * side).sqrt();
            if falls <= 0. {
                continue;
            }
            let ring = ((high / falls) / FIRST).ln() / STEP.ln();
            if !(0. ..RINGS as f64).contains(&ring) {
                continue;
            }
            let i = y * w + x;
            let v = f64::from((fine[i] - wide[i]) / mean[i].max(1e-4));
            let sum = &mut sums[ring as usize];
            sum[0] += v * v;
            sum[1] += 1.;
        }
    }
    sums.map(|[v, n]| v / n.max(1.))
}

/// How far each ring lies below the lower one of the best nearer and the best farther ring.
fn deepest(rings: &[f64; RINGS]) -> (f64, usize) {
    (1..RINGS - 1)
        .map(|i| {
            let best = |r: &[f64]| r.iter().copied().fold(0., f64::max);
            let rim = best(&rings[..i]).min(best(&rings[i + 1..]));
            (1. - rings[i] / rim, i)
        })
        .fold((0., 0), |a, b| if b.0 > a.0 { b } else { a })
}

/// The player saw the detail of the ground go a few metres away and come back beyond.
#[test]
fn fine_contrast_of_the_ground_has_no_gap_at_a_middle_distance() {
    let mut stage = Stage::new();
    let shown = std::env::var_os("BANDS").map(std::path::PathBuf::from);
    let mut faults = vec![];
    let style = Style {
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: QUARTER.into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    // Under a low sun the ground shows by the shade of its lumps, and under a high one by
    // its colours.
    let only = std::env::var("ONLY").unwrap_or_default();
    for (sun, name, column) in [58., 24.]
        .into_iter()
        .flat_map(|sun| strips().into_iter().map(move |(n, c)| (sun, n, c)))
        .filter(|(_, name, _)| only.is_empty() || only.split(',').any(|o| o == *name))
    {
        stage.renderer.set_sun(
            &stage.gpu,
            Sun {
                azimuth: 120.,
                elevation: sun,
            },
        );
        stage.world = Domain::new_empty(move |_: [f64; 2]| column);
        for high in [1.7, 4.] {
            // Pixels as they are, and as DLSS draws them for a larger picture.
            for scale in [1., 1.7] {
                let mut sum = [0f64; RINGS];
                const PLACES: usize = 6;
                for k in 0..PLACES {
                    let camera = Orbit {
                        target: Location::ZERO.translated([31. * k as f64, 0., 17. * k as f64]),
                        yaw: 1.05 * k as f64,
                        pitch: DOWN,
                        range: high / DOWN.sin(),
                        ..close()
                    };
                    let (image, _) = draw_settings(
                        &mut stage,
                        &camera,
                        TALL,
                        Settings {
                            output_size: Some(TALL.map(|v| (scale * f64::from(v)) as u32)),
                            ..Default::default()
                        },
                        &mut (),
                    );
                    for (s, r) in sum.iter_mut().zip(rings(&image, &camera, high)) {
                        *s += r / PLACES as f64;
                    }
                    if let Some(to) = &shown
                        && k == 0
                    {
                        image
                            .save(to.join(format!("{name}-{sun}-{high}-{scale}.png")))
                            .unwrap();
                    }
                }
                let sum = sum.map(f64::sqrt);
                let (gap, at) = deepest(&sum);
                let metres = |i: usize| FIRST * STEP.powf(i as f64 + 0.5);
                println!(
                    "{name:8} sun {sun} {high} m {scale}: gap {:4.1} % at {:4.1} m |{}",
                    100. * gap,
                    metres(at),
                    sum.map(|v| format!(" {:5.2}", 100. * v)).concat()
                );
                if gap > 0.1 {
                    faults.push(format!(
                        "{name}, sun at {sun}, from {high} m, {scale}: {gap:.2} at {:.1} m",
                        metres(at)
                    ));
                }
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// Level mud for the ratio below: as it was laid, packed, and under a flat sole as wide as
/// the picture.
fn trodden(stage: &mut Stage, how: &str) {
    use oxel_ground::{Contact, Ground, Underside};
    let mud = Column {
        soil: [0.04, 0.06, 0.25, 0.65].map(|s| 0.8 * s),
        moisture: 0.85,
        compaction: if how == "packed" { 1. } else { 0. },
        ..Column::default()
    };
    stage.world = Domain::new_empty(move |_: [f64; 2]| mud);
    if how != "under soles" {
        return;
    }
    let [length, width] = [0.9, 0.9];
    let sole = Underside::block(length, width);
    for at in
        (-3..=3).flat_map(|x| (-3..=3).map(move |z| [0.88 * f64::from(x), 0.88 * f64::from(z)]))
    {
        let middle = Location::new(at[0], 0., at[1]);
        stage
            .world
            .step_with(1. / 60., middle, |ground: &mut dyn Ground, origin, dt| {
                let [x, _, z] = middle.relative_to(origin);
                ground.apply_shape(
                    Contact {
                        wheel: Some(1),
                        point: [x, ground.height(x, z) - 0.02, z],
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
                    &sole,
                );
            });
    }
    stage.world.step_empty(1. / 60., Location::ZERO);
}

/// The median over small squares of what is one to three pixels wide, around the middle of
/// the picture. The rims between two soles do not count that way.
fn middling(image: &image::RgbaImage) -> f64 {
    let [w, h] = [image.width() as usize, image.height() as usize];
    let light: Vec<f32> = image.pixels().map(|p| linear(p[1]) as f32).collect();
    let mean = blurred(&light, w, 12.);
    let fine = blurred(&light, w, 0.6);
    let wide = blurred(&light, w, 1.8);
    const SIDE: usize = 12;
    let mut squares = vec![];
    for y in (h / 2 - 120..h / 2 + 120).step_by(SIDE) {
        for x in (w / 2 - 120..w / 2 + 120).step_by(SIDE) {
            let sum: f32 = (0..SIDE * SIDE)
                .map(|k| {
                    let i = (y + k / SIDE) * w + x + k % SIDE;
                    ((fine[i] - wide[i]) / mean[i].max(1e-4)).powi(2)
                })
                .sum();
            squares.push(f64::from(sum / (SIDE * SIDE) as f32).sqrt());
        }
    }
    squares.sort_by(f64::total_cmp);
    squares[squares.len() / 2]
}

/// Mud under a sole had 0.73 of the grain of the mud beside it at 4 m, and packed mud 0.79.
#[test]
fn pressed_ground_keeps_its_grain() {
    let mut stage = Stage::new();
    let style = Style {
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: QUARTER.into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 120.,
            elevation: 24.,
        },
    );
    let ranges = [2., 4., 6., 8., 12.];
    let mut seen = |how: &str| {
        trodden(&mut stage, how);
        ranges.map(|range| {
            let camera = Orbit {
                pitch: 0.61,
                range,
                ..close()
            };
            let settings = Settings::default();
            middling(&draw_settings(&mut stage, &camera, [960, 1080], settings, &mut ()).0)
        })
    };
    let plain = seen("untouched");
    let mut faults = vec![];
    for how in ["packed", "under soles"] {
        let pressed = seen(how);
        for ((range, a), b) in ranges.into_iter().zip(plain).zip(pressed) {
            println!(
                "{how:12} at {range:4} m: {b:.4} of {a:.4}, ratio {:.3}",
                b / a
            );
            // A card keeps 0.91 to 0.98, the software driver 0.88 to 0.96. It was 0.71 to 0.83.
            if b < 0.86 * a {
                faults.push(format!("{how} at {range} m: {:.2}", b / a));
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}
