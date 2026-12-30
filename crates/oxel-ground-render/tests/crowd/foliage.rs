//! Real needle cut-outs against a bright background. The outline style
//! returns linear light, so the reference is a box integral in linear light.
use super::*;
use image::RgbaImage;
use oxel_ground_render::Upscale;
const VIEW: [u32; 2] = [192, 144];

fn pine(drive: bool) -> Stage {
    pine_layers(drive, 7)
}

fn pine_layers(drive: bool, sheets: u32) -> Stage {
    let mut stage = Stage::against("1.", true);
    let read = |kind: &str| {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../oxel-plants/assets/pine-twigs-{kind}.jpg"));
        image::open(file).expect("the pine page").into_rgb8()
    };
    let page = Picture {
        colour: read("colour"),
        relief: read("relief"),
    };
    let pages = Pictures::new(&stage.gpu.device, &stage.gpu.queue, &[], &[page]).expect("square");
    stage.crowd.wear(pages);
    let cut = stage.crowd.coat(&Coat {
        // On the drive red measures the sky through the gaps, green includes reflected light.
        colours: [if drive { [0., 0.45, 0.45] } else { [0.45; 3] }; 2],
        skin: Some(Skin::Page(0)),
        ..GREEN
    });
    let mut level = leafy(cut, sheets, 2.1, f32::INFINITY);
    level.whole = f32::INFINITY;
    for c in &mut level.corners {
        if sheets == 1 {
            c.position = [c.arm[0], 3.7 + c.arm[1], 0.];
        } else {
            c.position[1] += 2.;
        }
        c.hangs = c.position[1];
        c.flutter = 0.8;
    }
    let shape = stage.crowd.shape(&stage.gpu, &[level]);
    stage.crowd.plots = if drive {
        let row = (-18..=18)
            .map(|i| Copy {
                at: [i as f32 * 5., 0., 0.],
                shape,
                breeze: [12., 0.],
                ..Copy::default()
            })
            .collect();
        vec![Arc::new(Plot::new(Location::ZERO, row, vec![]))]
    } else {
        one(shape, None)
    };
    stage
}

fn lens(range: f64) -> Orbit {
    Orbit {
        target: Location::new(0., 3.7, 0.),
        yaw: 0.,
        pitch: 0.,
        range,
        fov: 0.33,
        ..Orbit::default()
    }
}
fn settings(upscale: Upscale) -> Settings {
    let mut s = Settings::default();
    s.picture.upscale = upscale;
    s
}
fn reference(stage: &mut Stage, camera: Orbit, side: u32, time: f64) -> RgbaImage {
    // Four subpixel samples in each of side × side finer pixels.
    let image = stage
        .frame(
            camera,
            VIEW.map(|x| x * side),
            Settings {
                time,
                ..settings(Upscale::Off)
            },
        )
        .0;
    RgbaImage::from_fn(VIEW[0], VIEW[1], |x, y| {
        let mut sum = [0u32; 4];
        for j in 0..side {
            for i in 0..side {
                for (total, value) in sum
                    .iter_mut()
                    .zip(image.get_pixel(x * side + i, y * side + j).0)
                {
                    *total += u32::from(value);
                }
            }
        }
        image::Rgba(sum.map(|v| ((v + side * side / 2) / (side * side)) as u8))
    })
}
// Look at high contrast pinholes and at the weaker ones left by an
// upsampled image. A bright ridge has a bright neighbour and is not a dot.
fn isolated(image: &RgbaImage) -> [usize; 3] {
    let mut count = [0; 3];
    for y in 1..image.height() - 1 {
        for x in 1..image.width() - 1 {
            let here = image.get_pixel(x, y)[1];
            let mut high = 0;
            for j in y - 1..=y + 1 {
                for i in x - 1..=x + 1 {
                    if (x, y) != (i, j) {
                        high = high.max(image.get_pixel(i, j)[1]);
                    }
                }
            }
            for (n, threshold) in count.iter_mut().zip([16, 32, 48]) {
                *n += usize::from(here.saturating_sub(high) > threshold);
            }
        }
    }
    count
}

#[test]
fn pine_needles_do_not_sparkle_against_the_sky() {
    let mut stage = pine(false);
    let camera = lens(10.);
    let truth = reference(&mut stage, camera.clone(), 4, 0.);
    let reference = isolated(&truth);
    let shadow = truth.pixels().filter(|c| c[1] < 160).count();
    assert!(shadow > 1000 && shadow < 26000, "no silhouette: {shadow}");
    let mut excess = [[0; 3]; 2];
    for (i, mode) in [Upscale::Calm, Upscale::Quality].into_iter().enumerate() {
        let mut image = RgbaImage::new(0, 0);
        for _ in 0..16 {
            image = stage.frame(camera.clone(), VIEW, settings(mode)).0;
        }
        // A blank frame would have no isolated pixels either.
        let shade = |frame: &RgbaImage| frame.pixels().map(|p| f64::from(255 - p[1])).sum::<f64>();
        let ratio = shade(&image) / shade(&truth);
        assert!((0.8..1.2).contains(&ratio), "{mode:?} shade {ratio}");
        let dots = isolated(&image);
        eprintln!(
            "{mode:?} isolated bright pixels {dots:?}, 64 samples {reference:?}, canopy {shadow}, shade {ratio:.4}"
        );
        excess[i] = std::array::from_fn(|j| dots[j].saturating_sub(reference[j]));
    }
    assert_eq!(excess, [[0; 3]; 2]);
}

/// Isolate the error that changes over time from the movement itself.
/// A row of the same seven sheets passes a side window at 4 m/s. The
/// narrow field is a crop of the view, keeping distant sheets measurable.
#[test]
#[ignore = "60 reference frames at 256 shading positions each, per range"]
fn pine_drive() {
    let mut stage = pine(true);
    let out = std::env::var_os("OXEL_PINE_FILM").map(std::path::PathBuf::from);
    for metres in [10, 50, 200, 1000] {
        let range = f64::from(metres);
        let frame = |tick: i32| {
            let time = f64::from(tick) / 60.;
            let mut camera = lens(range);
            camera.fly(4. * (time - 0.5), 0., 0.);
            camera.fov = if metres == 10 { 0.4 } else { 0.12 };
            (camera, time)
        };
        let truth: Vec<_> = (0..60)
            .map(|tick| {
                let (camera, time) = frame(tick);
                reference(&mut stage, camera, 16, time + 1.)
            })
            .collect();
        let save = |name: &str, tick: usize, image: &RgbaImage| {
            if let Some(out) = &out {
                image
                    .save(out.join(format!("{metres}-{name}-{tick:02}.png")))
                    .expect("save frame");
            }
        };
        for (tick, image) in truth.iter().enumerate() {
            save("reference", tick, image);
        }
        for mode in [Upscale::Off, Upscale::Calm] {
            let mut error = 0.;
            let mut flicker = 0.;
            let mut light = [0.; 2];
            let mut area = [0.; 2];
            let mut count = 0;
            let mut pairs = 0;
            let mut last = vec![0.; (VIEW[0] * VIEW[1]) as usize];
            for tick in -16..60 {
                let (camera, time) = frame(tick);
                let image = stage
                    .frame(
                        camera,
                        VIEW,
                        Settings {
                            time: time + 1.,
                            cut: tick == -16,
                            ..settings(mode)
                        },
                    )
                    .0;
                if tick < 0 {
                    continue;
                }
                let tick = tick as usize;
                save(&format!("{mode:?}"), tick, &image);
                let target = &truth[tick];
                let sky = 255.;
                for (i, (got, want)) in image.pixels().zip(target.pixels()).enumerate() {
                    let diff = f64::from(got[1]) - f64::from(want[1]);
                    for (j, p) in [want, got].iter().enumerate() {
                        area[j] += sky - f64::from(p[0]);
                        light[j] += sky - f64::from(p[1]);
                    }
                    let y = (i as u32 / VIEW[0]).abs_diff(VIEW[1] / 2);
                    if f64::from(y)
                        <= 2.
                            + 3. * f64::from(VIEW[1])
                                / (range * if metres == 10 { 0.4 } else { 0.12 })
                    {
                        count += 1;
                        error += diff.abs();
                        if tick > 0 {
                            flicker += (diff - last[i]).abs();
                            pairs += 1;
                        }
                    }
                    last[i] = diff;
                }
            }
            assert!(area[0] > 0. && light[0] > 0. && pairs > 0);
            for ratio in [area[1] / area[0], light[1] / light[0]] {
                assert!(
                    (0.9..=1.1).contains(&ratio),
                    "{metres} m {mode:?} ratio {ratio}"
                );
            }
            // Full per-sheet rounding noise gave 14.58 levels of change
            // in the error at 10 m, despite the four coverage samples.
            if metres == 10 && mode == Upscale::Off {
                assert!(flicker / f64::from(pairs) < 14.4, "10 m flicker rose");
            }
            eprintln!(
                "{metres} m {mode:?} error {:.3} flicker {:.3} coverage {:.4} light deficit {:.4}",
                error / f64::from(count),
                flicker / f64::from(pairs),
                area[1] / area[0],
                light[1] / light[0]
            );
        }
    }
}

/// A crown beyond the pine must not paint over it just because its shape
/// was registered later. A half-red sheet in front transmits half the green.
#[test]
fn near_needles_take_light_before_the_next_tree() {
    let mut stage = Stage::against("0.", true);
    let page = Picture {
        colour: image::RgbImage::from_pixel(1, 1, image::Rgb([255; 3])),
        relief: image::RgbImage::from_pixel(1, 1, image::Rgb([128; 3])),
    };
    let sheets = Pictures::new(&stage.gpu.device, &stage.gpu.queue, &[], &[page]).expect("square");
    stage.crowd.wear(sheets);
    let mut copies = vec![];
    for (z, colour) in [(-3., [1., 0., 0.]), (4., [0., 1., 0.])] {
        let coat = stage.crowd.coat(&Coat {
            colours: [colour; 2],
            skin: Some(Skin::Page(0)),
            ..GREEN
        });
        let mut sheet = leafy(coat, 1, 4., f32::INFINITY);
        for corner in &mut sheet.corners {
            corner.position = [corner.arm[0], 3.7 + corner.arm[1], 0.];
        }
        let shape = stage.crowd.shape(&stage.gpu, &[sheet]);
        copies.push(Copy {
            shape,
            at: [0., 0., z],
            ..Copy::default()
        });
    }
    for yaw in [0., std::f64::consts::PI] {
        stage.crowd.plots = vec![Arc::new(Plot::new(Location::ZERO, copies.clone(), vec![]))];
        let mut camera = lens(10.);
        camera.yaw = yaw;
        let (picture, _) = stage.frame(
            camera,
            VIEW,
            Settings {
                cut: true,
                ..settings(Upscale::Calm)
            },
        );
        let pixel = picture.get_pixel(VIEW[0] / 2, VIEW[1] / 2);
        let near = usize::from(yaw != 0.);
        assert!(
            pixel[near].abs_diff(128) < 4 && pixel[1 - near].abs_diff(64) < 4,
            "yaw {yaw} shows {pixel:?}"
        );
    }
}

/// No quarter-covered sheet can own the pixel alone. Three together
/// hide 58% of the sky and should follow the tree as the car moves.
#[test]
fn thin_needles_move_together() {
    let mut stage = Stage::against("0.", true);
    let page = Picture {
        colour: image::RgbImage::from_pixel(1, 1, image::Rgb([255; 3])),
        relief: image::RgbImage::from_pixel(1, 1, image::Rgb([128, 128, 64])),
    };
    let pages = Pictures::new(&stage.gpu.device, &stage.gpu.queue, &[], &[page]).expect("a square");
    stage.crowd.wear(pages);
    let coat = stage.crowd.coat(&Coat {
        skin: Some(Skin::Page(0)),
        ..GREEN
    });
    for layers in [1, 3] {
        let mut sheet = leafy(coat, layers, 4., f32::INFINITY);
        for c in &mut sheet.corners {
            c.position = [c.arm[0], 3.7 + c.arm[1], 0.];
        }
        let shape = stage.crowd.shape(&stage.gpu, &[sheet]);
        stage.crowd.plots = one(shape, None);
        let mut eye = lens(10.);
        stage.frame(
            eye.clone(),
            VIEW,
            Settings {
                cut: true,
                ..settings(Upscale::Calm)
            },
        );
        eye.target = eye.target.translated([0.1, 0., 0.]);
        let (picture, _) = stage.frame(eye, VIEW, settings(Upscale::Calm));
        let green = picture.get_pixel(VIEW[0] / 2, VIEW[1] / 2)[1];
        let motion = stage.renderer.targets().expect("Calm motion").motion;
        let bytes = stage.gpu.read_pixels(motion).expect("read motion");
        let centre = (motion.height() / 2 * motion.width() + motion.width() / 2) as usize;
        let v = bytemuck::cast_slice::<_, [f32; 2]>(&bytes)[centre];
        assert!(oxel_ground_render::motion_known(v));
        assert!(
            green.abs_diff(if layers == 1 { 64 } else { 148 }) < 5,
            "{layers} sheets, green {green}"
        );
        let expected = if layers == 1 { 0. } else { 4.32 };
        assert!(
            (v[0].abs() - expected).abs() < 0.3,
            "{layers} sheets, motion {v:?}"
        );
    }
}

/// Power at and above 1/4 cycle per pixel, up to the sampling limit.
/// Remove the mean and taper both axes so the crop boundary is not detail.
/// By Parseval we only need the central disk of the Fourier transform.
fn fine_energy(frame: &RgbaImage) -> f64 {
    use glam::DVec2;
    use std::f64::consts::TAU;
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let mean = frame.pixels().map(|p| f64::from(p[1])).sum::<f64>() / (w * h) as f64;
    let window = |i, n| 0.5 - 0.5 * (TAU * i as f64 / (n - 1) as f64).cos();
    let signal: Vec<_> = frame
        .pixels()
        .enumerate()
        .map(|(i, p)| (f64::from(p[1]) - mean) * window(i % w, w) * window(i / w, h))
        .collect();
    let mut energy = signal.iter().map(|v| v * v).sum::<f64>();
    for k in 0..w / 4 {
        let fx = k as f64 / w as f64;
        let phase: Vec<_> = (0..w)
            .map(|i| DVec2::from_angle(TAU * fx * i as f64))
            .collect();
        let rows: Vec<DVec2> = signal
            .chunks_exact(w)
            .map(|row| row.iter().zip(&phase).map(|(&v, &p)| p * v).sum())
            .collect();
        for j in -(h as i32 / 4)..=h as i32 / 4 {
            let fy = f64::from(j) / h as f64;
            if fx * fx + fy * fy >= 0.25 * 0.25 {
                continue;
            }
            let amplitude: DVec2 = rows
                .iter()
                .enumerate()
                .map(|(y, &v)| DVec2::from_angle(TAU * fy * y as f64).rotate(v))
                .sum();
            // Negative horizontal frequencies are complex conjugates.
            energy -= amplitude.length_squared() * if k == 0 { 1. } else { 2. } / (w * h) as f64;
        }
    }
    energy
}

#[test]
fn pine_contrast_in_the_first_fifteen_metres() {
    let mut missed = Vec::new();
    let out = std::env::var_os("OXEL_NEEDLES").map(std::path::PathBuf::from);
    for layers in [1, 7] {
        if layers == 1 && out.is_none() {
            continue;
        }
        let mut stage = pine_layers(false, layers);
        for metres in [3, 5, 10] {
            let camera = lens(f64::from(metres));
            let truth = reference(&mut stage, camera.clone(), 16, 0.);
            let energy = fine_energy(&truth);
            let pinholes = isolated(&truth);
            assert!(energy > 1., "empty reference at {metres} m");
            let read = |name: &str, frame: &RgbaImage| {
                let ratio = fine_energy(frame) / energy;
                let dots = isolated(frame);
                eprintln!("{layers} sheets {metres} m {name} energy {ratio:.4} dots {dots:?}");
                if let Some(out) = &out {
                    frame
                        .save(out.join(format!("{layers}-{metres}-{name}.png")))
                        .expect("write measured frame");
                }
                ratio
            };
            read("reference", &truth);
            for mode in [Upscale::Off, Upscale::Calm, Upscale::Quality] {
                if mode == Upscale::Off && out.is_none() {
                    continue;
                }
                let first = stage
                    .frame(
                        camera.clone(),
                        VIEW,
                        Settings {
                            cut: true,
                            ..settings(mode)
                        },
                    )
                    .0;
                read(&format!("{mode:?}-first"), &first);
                if mode == Upscale::Off {
                    continue;
                }
                let mut last = first;
                for _ in 1..16 {
                    last = stage.frame(camera.clone(), VIEW, settings(mode)).0;
                }
                let ratio = read(&format!("{mode:?}"), &last);
                // A single sheet diagnoses map filtering. Check the complete
                // crown for both contrast and unsupported bright peaks.
                if layers == 7 {
                    let spots = isolated(&last);
                    assert!(
                        spots
                            .into_iter()
                            .zip(pinholes)
                            .all(|(seen, limit)| seen <= limit),
                        "{mode:?} pinholes at {metres} m: {spots:?} vs {pinholes:?}"
                    );
                    // Drivers differ in how fine a map they take on a slanted sheet. The
                    // card keeps 0.91 of the reference at 3 m, Mesa's lavapipe 0.83.
                    let software =
                        stage.gpu.adapter.get_info().device_type == wgpu::DeviceType::Cpu;
                    let least = if software { 0.8 } else { 0.85 };
                    if !(least..=1.15).contains(&ratio) {
                        missed.push((metres, mode, ratio));
                    }
                }
            }
        }
    }
    assert!(missed.is_empty(), "missing needle contrast: {missed:?}");
}

fn green_sheet(stage: &mut Stage) -> Level {
    let white = Picture {
        colour: image::RgbImage::from_pixel(1, 1, image::Rgb([255; 3])),
        relief: image::RgbImage::from_pixel(1, 1, image::Rgb([128, 128, 255])),
    };
    stage.crowd.wear(
        Pictures::new(&stage.gpu.device, &stage.gpu.queue, &[], &[white]).expect("one white sheet"),
    );
    let green = stage.crowd.coat(&Coat {
        skin: Some(Skin::Page(0)),
        ..GREEN
    });
    let mut sheet = leafy(green, 1, 0.5, f32::INFINITY);
    for v in &mut sheet.corners {
        v.position = [v.arm[0], 3.7 + v.arm[1], 0.];
    }
    sheet
}

#[test]
fn a_detached_frond_does_not_move_with_the_trunk() {
    let mut stage = Stage::against("0.", true);
    let mut sheet = green_sheet(&mut stage);
    for v in &mut sheet.corners {
        v.hangs = 3.7;
        v.limb = 0.;
        v.rank = 0.;
    }
    let shape = stage.crowd.shape(&stage.gpu, &[sheet]);
    let mut centre = |at: f32, broken: bool| {
        let stem = Joint {
            span: [0., 4.],
            reach: -1.,
            at: [at, 0., 0.],
            ..Joint::default()
        };
        let mut rib = Joint::default();
        if broken {
            // Released upright at x=0, then fallen ten centimetres.
            rib.press[1] = [0., -0.1, 0.];
            rib.press[3] = [1., 0., 1.];
        }
        let copy = Copy {
            shape,
            joints: 0..1,
            ..Copy::default()
        };
        stage.crowd.plots = vec![Arc::new(Plot::new(
            Location::ZERO,
            vec![copy],
            vec![stem, rib],
        ))];
        let (image, _) = stage.frame(lens(10.), VIEW, settings(Upscale::Off));
        let mut count = 0.;
        let mut sum = 0.;
        for (x, _, p) in image.enumerate_pixels() {
            if p[1] > 150 {
                sum += f64::from(x);
                count += 1.;
            }
        }
        assert!(count > 120., "the frond covered {count} pixels");
        sum / count
    };
    let attached = (centre(0., false) - centre(1., false)).abs();
    let detached = (centre(0., true) - centre(1., true)).abs();
    assert!(
        attached > 35. && detached < 0.5,
        "attached {attached} px, detached {detached} px"
    );
}

/// The near geometry has its own pigment. Green in the gap would mean
/// that the sheet behind the blade was still being drawn.
#[test]
fn a_shoot_replaces_its_sheet_by_apparent_width() {
    use oxel_ground_render::crowd::{Needles, Shoot};
    let mut stage = Stage::against("0.", true);
    let sheet = green_sheet(&mut stage);
    let tree = stage.crowd.shape(&stage.gpu, &[sheet]);
    let mut blade = bush(stage.coat, 1, 0.5, f32::INFINITY);
    for v in &mut blade.corners {
        v.position = [0.08 * v.arm[0], v.arm[1], 0.];
        v.uv = [1., 0.];
    }
    let shape = stage.crowd.shape(&stage.gpu, &[blade]);
    stage.crowd.shoots(
        tree,
        vec![Shoot {
            shape,
            at: [0., 3.7, 0.],
            turn: [0., 0., 0., 1.],
            scale: 1.,
            rank: 0.5,
            limb: 0.,
            hangs: 3.7,
            open: 1.,
        }],
    );
    stage.crowd.plots = one(tree, None);
    for (needles, range, close) in [
        (Needles::Off, 1.5, false),
        (Needles::Normal, 1.5, true),
        (Needles::Normal, 3.5, false),
        (Needles::Far, 3.5, true),
        (Needles::Far, 8., false),
    ] {
        let mut options = settings(Upscale::Off);
        options.picture.woods.needles = needles;
        let (image, _) = stage.frame(lens(range), VIEW, options);
        let centre = image.get_pixel(96, 72);
        let beside = image.get_pixel(107, 72);
        if close {
            assert!(
                centre[0] > 235 && centre[1] < 10 && beside[1] < 10,
                "{needles:?} at {range} m: {centre:?}, {beside:?}"
            );
        } else {
            assert!(
                centre[1] > 235 && centre[0] < 10 && beside[1] > 235,
                "{needles:?} at {range} m: {centre:?}, {beside:?}"
            );
        }
    }
}

/// A cylindrical needle ribbon wider than one pixel is opaque; a subpixel
/// needle expands to roughly a pixel and fades its coverage proportionally
/// instead of vanishing or blooming solid.
#[test]
fn a_subpixel_needle_fades_into_coverage_without_vanishing() {
    use oxel_ground_render::crowd::{Needles, Shoot};
    let mut stage = Stage::against("0.", true);
    let sheet = green_sheet(&mut stage);
    let tree = stage.crowd.shape(&stage.gpu, &[sheet]);

    let make_needle = |stage: &mut Stage, width: f32| {
        let half = 0.5 * width;
        let arm = [0., half * 100., 0.];
        let mut corners = Vec::new();
        for (y, side) in [(-0.15, -1.), (-0.15, 1.), (0.0, -1.), (0.0, 1.), (0.15, 0.)] {
            corners.push(Corner {
                position: [0., y, 0.],
                arm,
                rank: side,
                normal: [0., 0., 1.],
                uv: [1., 0.],
                tone: 0.,
                open: 1.,
                cut: true,
                coat: stage.coat,
                grows: true,
                ..Corner::default()
            });
        }
        let level = Level {
            corners,
            indices: vec![0, 1, 2, 1, 3, 2, 2, 3, 4],
            until: f32::INFINITY,
            whole: f32::INFINITY,
            least: 1.,
        };
        stage.crowd.shape(&stage.gpu, &[level])
    };
    let thick = make_needle(&mut stage, 0.012);
    let thin = make_needle(&mut stage, 0.0014);
    let attach = |stage: &mut Stage, shape: usize| {
        stage.crowd.shoots(
            tree,
            vec![Shoot {
                shape,
                at: [0., 3.7, 0.],
                turn: [0., 0., 0., 1.],
                scale: 1.,
                rank: 0.5,
                limb: 0.,
                hangs: 3.7,
                open: 1.,
            }],
        );
    };
    stage.crowd.plots = one(tree, None);

    let peak_red = |img: &RgbaImage| -> u8 {
        (92..=100)
            .map(|x| img.get_pixel(x, 72)[0])
            .max()
            .unwrap_or(0)
    };

    // Thick needle (~3.5 px wide at 1.5 m) is fully opaque in both Off and Calm.
    attach(&mut stage, thick);
    for mode in [Upscale::Off, Upscale::Calm] {
        let mut options = settings(mode);
        options.picture.woods.needles = Needles::Normal;
        let (img, _) = stage.frame(lens(1.5), VIEW, options);
        let red = peak_red(&img);
        assert!(
            red > 220,
            "thick needle should be opaque in {mode:?}, got peak red {red}"
        );
    }

    // Thin needle (~0.40 px wide at 1.5 m) expands and attenuates into partial
    // coverage in both Calm (continuous alpha) and Off (4x MSAA sample mask)
    // without disappearing or saturating solid.
    attach(&mut stage, thin);
    for mode in [Upscale::Calm, Upscale::Off] {
        let mut options = settings(mode);
        options.picture.woods.needles = Needles::Normal;
        let (img, _) = stage.frame(lens(1.5), VIEW, options);
        let red = peak_red(&img);
        assert!(
            (25..=200).contains(&red),
            "subpixel needle should blend partial coverage in {mode:?}, got peak red {red}"
        );
    }
}

/// A row of real needle pages high against the sky, uploaded the same
/// way as the far forest. Move an eighth of a pixel per frame. Compare
/// changes in transmitted light with a 64-sample reference so motion
/// itself does not count as flicker.
#[test]
fn distant_mountain_pines_do_not_flash_on_a_slow_pan() {
    let mut stage = pine(true);
    let plot = Arc::into_inner(stage.crowd.plots.pop().unwrap()).unwrap();
    let shape = plot.into_copies()[0].shape;
    let row: Vec<_> = (0..22_u16)
        .map(|i| {
            FarTree::pack(
                [1500 + 2950 * i, 32768],
                68.,
                [2.4, 4.],
                shape,
                [0, 128, 255],
            )
            .unwrap()
        })
        .collect();
    stage.crowd.set_far_tile_side(256.);
    stage
        .crowd
        .set_far_tile(&stage.gpu, [0, 0], Location::new(-128., 0., -128.), &row);
    mountain_pan(stage);
}

// The same ridge may still be among the regular copies on high settings.
#[test]
fn resident_mountain_pines_do_not_flash_on_a_slow_pan() {
    let mut stage = pine(true);
    let plot = Arc::into_inner(stage.crowd.plots.pop().unwrap()).unwrap();
    let shape = plot.into_copies()[0].shape;
    let row = (0..22_u16)
        .map(|i| Copy {
            at: [f32::from(1500 + 2950 * i) * (256. / 65535.) - 128., 68., 0.],
            size: [2.4, 4.],
            shape,
            ..Copy::default()
        })
        .collect();
    stage
        .crowd
        .plots
        .push(Arc::new(Plot::new(Location::ZERO, row, vec![])));
    mountain_pan(stage);
}

fn mountain_pan(mut stage: Stage) {
    let camera = |i: i32| {
        let mut eye = lens(560.);
        let pixel = 2. * eye.range * (0.5 * eye.fov).tan() / f64::from(VIEW[1]);
        eye.target = Location::new(0.125 * f64::from(i) * pixel, 82.8, 0.);
        eye
    };
    let frames = 12;
    let truth: Vec<_> = (0..frames)
        .map(|i| reference(&mut stage, camera(i), 4, 0.))
        .collect();
    let mut worst = 0.0_f64;
    for mode in [Upscale::Off, Upscale::Calm] {
        let mut flux = [0.; 2];
        let mut changes = 0.;
        let mut count = 0;
        let mut last = vec![0.; (VIEW[0] * VIEW[1]) as usize];
        for i in -12..frames {
            let image = stage
                .frame(
                    camera(i),
                    VIEW,
                    Settings {
                        cut: i == -12,
                        ..settings(mode)
                    },
                )
                .0;
            if i < 0 {
                continue;
            }
            for (j, (a, b)) in image.pixels().zip(truth[i as usize].pixels()).enumerate() {
                let actual = f64::from(255 - a[0]);
                let expected = f64::from(255 - b[0]);
                flux[0] += actual;
                flux[1] += expected;
                let error = actual - expected;
                if i > 0 && (actual > 2. || expected > 2. || last[j] != 0.) {
                    changes += (error - last[j]).powi(2);
                    count += 1;
                }
                last[j] = error;
            }
        }
        let rms = (changes / f64::from(count)).sqrt();
        let shade = flux[0] / flux[1];
        eprintln!("{mode:?} mountain wood, shimmer {rms:.2}, shade {shade:.3}, {count} samples");
        assert!(count > 2000 && (0.8..1.2).contains(&shade));
        worst = worst.max(rms);
    }
    assert!(worst < 9., "rms error in movement of the crown {worst:.2}");
}
