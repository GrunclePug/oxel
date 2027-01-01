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

/// Variance of what is one to three pixels wide, as a share of its brightness, and how much of
/// that the rounding of a picture to eight bits makes by itself.
#[derive(Clone, Copy, Default)]
struct Fine {
    seen: f64,
    rounding: f64,
}
impl Fine {
    fn add(&mut self, other: Self, share: f64) {
        self.seen += share * other.seen;
        self.rounding += share * other.rounding;
    }
    fn contrast(self) -> f64 {
        self.seen.sqrt()
    }
    /// Whether this is the grain of some ground. A black or an even picture has none, and two
    /// of those are as good as each other.
    fn is_grain(self) -> bool {
        self.seen.is_finite() && self.rounding.is_finite() && self.seen > 4. * self.rounding
    }
}
/// Variance of the rounding around a pixel, after the two blurs, whose difference keeps 0.16 of
/// that of independent pixels.
fn rounding(shade: u8, mean: f64) -> f64 {
    let step = linear(shade.max(1)) - linear(shade.max(1) - 1);
    0.16 / 12. * (step / mean).powi(2)
}

fn rings(image: &image::RgbaImage, camera: &Orbit, high: f64) -> [Option<Fine>; RINGS] {
    let [w, h] = [image.width() as usize, image.height() as usize];
    let light: Vec<f32> = image.pixels().map(|p| linear(p[1]) as f32).collect();
    let mean = blurred(&light, w, 12.);
    let fine = blurred(&light, w, 0.6);
    let wide = blurred(&light, w, 1.8);
    let mut sums = [(Fine::default(), 0f64); RINGS];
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
            let (sum, count) = &mut sums[ring as usize];
            sum.add(fine_at(image, [&mean, &fine, &wide], i), 1.);
            *count += 1.;
        }
    }
    // From high up the nearest rings lie below the picture.
    sums.map(|(sum, count)| {
        (count > 0.).then(|| {
            let mut mean = Fine::default();
            mean.add(sum, 1. / count);
            mean
        })
    })
}
fn fine_at(image: &image::RgbaImage, [mean, fine, wide]: [&[f32]; 3], i: usize) -> Fine {
    let mean = f64::from(mean[i].max(1e-4));
    Fine {
        seen: (f64::from(fine[i] - wide[i]) / mean).powi(2),
        rounding: rounding(image.as_raw()[4 * i + 1], mean),
    }
}

/// How far each ring lies below the lower one of the best nearer and the best farther ring.
/// The error is the first ring in the picture with nothing to compare it to.
fn deepest(rings: &[Option<Fine>; RINGS]) -> Result<(f64, usize), usize> {
    let first = rings.iter().position(Option::is_some).ok_or(0usize)?;
    let rings: Vec<_> = rings.iter().copied().flatten().collect();
    let best = |r: &[Fine]| {
        r.iter()
            .copied()
            .filter(|f| f.is_grain())
            .map(Fine::contrast)
            .reduce(f64::max)
    };
    (1..rings.len() - 1).try_fold((0., first), |deep: (f64, usize), i| {
        let at = first + i;
        let rim = best(&rings[..i]).zip(best(&rings[i + 1..])).ok_or(at)?;
        let gap = 1. - rings[i].contrast() / rim.0.min(rim.1);
        // A ring without a number is as deep as they get.
        Ok(if gap <= deep.0 { deep } else { (gap, at) })
    })
}
/// How much of the grain of `plain` is left in `pressed`, if `plain` has any.
fn left(plain: Fine, pressed: Fine) -> Option<f64> {
    let left = pressed.contrast() / plain.contrast();
    (plain.is_grain() && left.is_finite()).then_some(left)
}

/// Both comparisons below took a black picture for a good one.
#[test]
fn a_picture_without_grain_passes_no_comparison() {
    let camera = Orbit {
        pitch: DOWN,
        ..close()
    };
    let picture = |of: &dyn Fn(u32, u32) -> u8| {
        let image = image::RgbaImage::from_fn(TALL[0], TALL[1], |x, y| {
            let shade = of(x, y);
            image::Rgba([shade, shade, shade, 255])
        });
        let rings = rings(&image, &camera, 1.7);
        (deepest(&rings), middling(&image))
    };
    // A checkerboard of pairs is as fine in every ring.
    let (gap, grain) = picture(&|x, y| if (x / 2 + y / 2) % 2 == 0 { 90 } else { 110 });
    assert!(gap.is_ok_and(|(gap, _)| gap < 0.1), "{gap:?}");
    assert!(left(grain, grain).is_some_and(|left| left == 1.));
    for (name, shade) in [("black", 0), ("grey", 100), ("white", 255)] {
        let (gap, none) = picture(&|_, _| shade);
        assert!(gap.is_err(), "{name}: {gap:?}");
        assert_eq!(left(none, none), None, "{name}");
        assert!(left(grain, none).is_some_and(|left| left < 0.001), "{name}");
    }
    // Nor does one that only the rounding of a slow change of shade makes uneven.
    let (gap, none) = picture(&|x, _| 100 + u8::from((x * 7919) % 97 < x * 97 / TALL[0]));
    assert!(gap.is_err(), "{gap:?}");
    assert_eq!(left(none, none), None);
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
                let mut sum = [None::<Fine>; RINGS];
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
                        if let Some(r) = r {
                            s.get_or_insert_default().add(r, 1. / PLACES as f64);
                        }
                    }
                    if let Some(to) = &shown
                        && k == 0
                    {
                        image
                            .save(to.join(format!("{name}-{sun}-{high}-{scale}.png")))
                            .unwrap();
                    }
                }
                let metres = |i: usize| FIRST * STEP.powf(i as f64 + 0.5);
                let place = format!("{name}, sun at {sun}, from {high} m, {scale}");
                let (gap, at) = match deepest(&sum) {
                    Ok(deepest) => deepest,
                    Err(at) => {
                        faults.push(format!("{place}: no grain around {:.1} m", metres(at)));
                        continue;
                    }
                };
                println!(
                    "{name:8} sun {sun} {high} m {scale}: gap {:4.1} % at {:4.1} m |{}",
                    100. * gap,
                    metres(at),
                    sum.map(|v| v.map_or("           ".into(), |v| format!(
                        " {:5.2}/{:4.2}",
                        100. * v.contrast(),
                        100. * v.rounding.sqrt()
                    )))
                    .concat()
                );
                if gap > 0.1 {
                    faults.push(format!("{place}: {gap:.2} at {:.1} m", metres(at)));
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
fn middling(image: &image::RgbaImage) -> Fine {
    let [w, h] = [image.width() as usize, image.height() as usize];
    let light: Vec<f32> = image.pixels().map(|p| linear(p[1]) as f32).collect();
    let mean = blurred(&light, w, 12.);
    let fine = blurred(&light, w, 0.6);
    let wide = blurred(&light, w, 1.8);
    const SIDE: usize = 12;
    let mut squares = vec![];
    for y in (h / 2 - 120..h / 2 + 120).step_by(SIDE) {
        for x in (w / 2 - 120..w / 2 + 120).step_by(SIDE) {
            let mut square = Fine::default();
            for k in 0..SIDE * SIDE {
                let i = (y + k / SIDE) * w + x + k % SIDE;
                let pixel = fine_at(image, [&mean, &fine, &wide], i);
                square.add(pixel, 1. / (SIDE * SIDE) as f64);
            }
            squares.push(square);
        }
    }
    squares.sort_by(|a, b| a.seen.total_cmp(&b.seen));
    squares[squares.len() / 2]
}

/// A low sun on the soil alone, without air.
fn low_sun(stage: &mut Stage, style: Style) {
    let style = Style {
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: QUARTER.into(),
        ..style
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .expect("the natural style compiles");
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 120.,
            elevation: 24.,
        },
    );
}

/// Mud under a sole had 0.73 of the grain of the mud beside it at 4 m, and packed mud 0.79.
#[test]
fn pressed_ground_keeps_its_grain() {
    let mut stage = Stage::new();
    low_sun(&mut stage, Style::natural());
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
            let ratio = left(a, b);
            println!(
                "{how:12} at {range:4} m: {:.4} of {:.4}, rounding {:.4}, ratio {ratio:.3?}",
                b.contrast(),
                a.contrast(),
                a.rounding.sqrt()
            );
            // A card keeps 0.91 to 0.98, the software driver 0.88 to 0.96. It was 0.71 to 0.83.
            if ratio.is_none_or(|ratio| ratio < 0.86) {
                faults.push(format!("{how} at {range} m: {ratio:.2?}"));
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// From one distance through a wider and wider lens, so that nothing changes but the width of a
/// pixel on the ground. In a picture that gets scaled up, packed mud lost the grain between 18
/// and 30 mm all at once, where a pixel before the scaling came to 30 mm.
#[test]
fn packed_mud_loses_no_grain_at_once_as_pixels_widen() {
    const SIZE: [u32; 2] = [480, 540];
    const RANGE: f64 = 40.;
    const WIDTHS: usize = 12;
    let mut stage = Stage::new();
    // Light by slope alone, as the scans keep their colour under a load.
    let light = "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
        return vec3f(2.*max(dot(n,frame.sun.xyz),0.));
    }";
    low_sun(
        &mut stage,
        Style {
            light: light.into(),
            ..Style::natural()
        },
    );
    let widths: [f64; WIDTHS] = std::array::from_fn(|i| 0.02 * 1.1f64.powi(i as i32));
    let scales = [1., 1.7];
    let mut seen = |compaction: f64| {
        let mud = Column {
            soil: [0., 0., 0., 0.8],
            moisture: 0.02,
            compaction,
            ..Column::default()
        };
        stage.world = Domain::new_empty(move |_: [f64; 2]| mud);
        scales.map(|scale| {
            widths.map(|width| {
                const PLACES: usize = 2;
                let mut sum = Fine::default();
                for k in 0..PLACES {
                    let camera = Orbit {
                        target: Location::ZERO.translated([31. * k as f64, 0., 17. * k as f64]),
                        pitch: 1.3,
                        range: RANGE,
                        fov: 2. * (0.5 * width * f64::from(SIZE[1]) / RANGE).atan(),
                        ..close()
                    };
                    let settings = Settings {
                        output_size: Some(SIZE.map(|v| (scale * f64::from(v)) as u32)),
                        ..Default::default()
                    };
                    let image = draw_settings(&mut stage, &camera, SIZE, settings, &mut ()).0;
                    sum.add(middling(&image), 1. / PLACES as f64);
                }
                sum
            })
        })
    };
    let (plain, packed) = (seen(0.), seen(1.));
    let mut faults = vec![];
    for ((scale, plain), packed) in scales.into_iter().zip(plain).zip(packed) {
        let mut before = None;
        for ((width, a), b) in widths.into_iter().zip(plain).zip(packed) {
            let place = format!("{scale} at {:.1} mm", 1000. * width);
            let Some(now) = left(a, b) else {
                faults.push(format!("{place}: no grain"));
                continue;
            };
            let lost = before.map_or(0., |before| 1. - now / before);
            println!(
                "{place}: {:.4} of {:.4}, rounding {:.4}, left {now:.3}, lost {lost:.3}",
                b.contrast(),
                a.contrast(),
                a.rounding.sqrt(),
            );
            // Pixels as wide as the grain lose 0.1 of it that way. All at once it was 0.21.
            if lost > 0.15 {
                faults.push(format!("{place}: {lost:.2} of it gone in one step"));
            }
            before = Some(now);
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}
