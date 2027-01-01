//! Orthographic multi-view bakes through the same coloured triangles that
//! make up the near Scots pine shoot, so baked distant sheets match the near
//! geometry in colour, silhouette, coverage and direction.
use super::{FORMS, PINE_SHADE, srgb_to_linear, tuft};
use image::{Rgb, RgbImage};
use oxel_ground_render::crowd::{Coat, Corner, Level, Picture};
use oxel_plants::math::{DQuat, DVec3};

pub(super) const WIDTH: usize = 512;
pub(super) const HEIGHT: usize = 512;
const SAMPLES: usize = 3;
pub(super) const VIEWS: usize = 4;
pub(super) const EXTENT: [f64; 2] = [0.60, 0.72];
pub(super) const BOTTOM: f64 = -0.02;

#[derive(Clone, Copy)]
struct Texel {
    colour: [u8; 3],
    relief: [u8; 3],
}

pub(crate) fn page() -> Picture {
    let cells: Vec<(usize, Vec<Texel>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..FORMS)
            .map(|form| {
                scope.spawn(move || {
                    let (mesh, coats) = tuft(form as u32);
                    let mut samples = vec![Sample::EMPTY; WIDTH * HEIGHT * SAMPLES * SAMPLES];
                    let mut out = vec![
                        Texel {
                            colour: [0; 3],
                            relief: [128, 128, 0],
                        };
                        WIDTH * HEIGHT * VIEWS
                    ];
                    for view in 0..VIEWS {
                        samples.fill(Sample::EMPTY);
                        let rotation = DQuat::from_rotation_y(
                            -std::f64::consts::PI * view as f64 / VIEWS as f64,
                        );
                        project(&mesh, &coats, rotation, &mut samples);
                        resolve(
                            &samples,
                            &mut out[view * WIDTH * HEIGHT..(view + 1) * WIDTH * HEIGHT],
                        );
                    }
                    (form, out)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("baking pine shoot views does not panic"))
            .collect()
    });

    let mut page = Picture {
        colour: RgbImage::new(2048, 2048),
        relief: RgbImage::from_pixel(2048, 2048, Rgb([128, 128, 0])),
    };
    for (form, out) in cells {
        for view in 0..VIEWS {
            let slice = &out[view * WIDTH * HEIGHT..(view + 1) * WIDTH * HEIGHT];
            let x0 = (form * WIDTH) as u32;
            let y0 = (view * HEIGHT) as u32;
            for y in 0..HEIGHT {
                for x in 0..WIDTH {
                    let texel = slice[y * WIDTH + x];
                    if texel.relief[2] == 0 {
                        continue;
                    }
                    page.colour
                        .put_pixel(x0 + x as u32, y0 + y as u32, Rgb(texel.colour));
                    page.relief
                        .put_pixel(x0 + x as u32, y0 + y as u32, Rgb(texel.relief));
                }
            }
        }
    }
    page
}

#[derive(Clone, Copy)]
struct Sample {
    depth: f32,
    hits: u8,
    colour: [f32; 3],
    slope: [f32; 2],
}
impl Sample {
    const EMPTY: Self = Self {
        depth: f32::NEG_INFINITY,
        hits: 0,
        colour: [0.; 3],
        slope: [0.; 2],
    };
}

pub(super) fn expand_corner(c: &Corner, turn: DQuat) -> (DVec3, DVec3) {
    let pos = turn * DVec3::from(c.position.map(f64::from));
    let n = (turn * DVec3::from(c.normal.map(f64::from))).normalize_or(DVec3::Z);
    if !c.cut {
        return (pos, n);
    }
    let tan = turn * (DVec3::from(c.arm.map(f64::from)) * 0.01);
    let half_w = tan.length();
    if half_w <= 1e-7 {
        return (pos, n);
    }
    let axis = tan / half_w;
    let mut across = axis.cross(DVec3::Z);
    if across.length_squared() < 1e-4 {
        across = axis.cross(n);
        if across.length_squared() < 1e-4 {
            across = axis.any_orthonormal_vector();
        }
    }
    let across = across.normalize();
    let side = f64::from(c.rank);
    // Compensate for finite-texel rasterization loss on 1.65 mm needles so
    // distant baked crowns match the optical fill of the near 3D tufts.
    let p = pos + across * (side * half_w * 1.28);
    let normal = (n + across * (side * 0.42)).normalize_or(n);
    (p, normal)
}

fn project(mesh: &Level, coats: &[Coat; 2], turn: DQuat, samples: &mut [Sample]) {
    let width = WIDTH * SAMPLES;
    let height = HEIGHT * SAMPLES;
    let to_grid = |p: DVec3| {
        DVec3::new(
            (0.5 + p.x / EXTENT[0]) * width as f64,
            (1. - (p.y - BOTTOM) / EXTENT[1]) * height as f64,
            p.z,
        )
    };
    for face in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = face.map(|i| mesh.corners[i as usize]);
        let [(pa, na), (pb, nb), (pc, nc)] = [a, b, c].map(|v| expand_corner(&v, turn));
        let [p, q, r] = [pa, pb, pc].map(to_grid);
        let lo = p.min(q).min(r).floor().max(DVec3::ZERO);
        let hi = p.max(q).max(r).ceil();
        let u = q - p;
        let v = r - p;
        let area = u.x * v.y - u.y * v.x;
        if area.abs() < 1e-10 {
            continue;
        }
        let inv_area = 1. / area;
        let base_colour = if a.coat == 1 {
            [a.uv[0], a.uv[1], srgb_to_linear(a.tone)]
        } else {
            let [low, high] = coats[0].colours;
            std::array::from_fn(|i| low[i] + (high[i] - low[i]) * a.tone)
        };
        let opens = [a.open, b.open, c.open];
        let y_end = (hi.y as usize).min(height);
        let x_end = (hi.x as usize).min(width);
        for y in lo.y as usize..y_end {
            let dy = y as f64 + 0.5 - p.y;
            for x in lo.x as usize..x_end {
                let dx = x as f64 + 0.5 - p.x;
                let s = (dx * v.y - dy * v.x) * inv_area;
                let t = (dy * u.x - dx * u.y) * inv_area;
                if s < 0. || t < 0. || s + t > 1. {
                    continue;
                }
                let depth = (p.z + u.z * s + v.z * t) as f32;
                let at = &mut samples[y * width + x];
                at.hits = at.hits.saturating_add(1);
                if depth <= at.depth {
                    continue;
                }
                let w0 = 1. - s - t;
                let n = (na * w0 + nb * s + nc * t).normalize_or(DVec3::Z);
                let towards = if n.z < 0. { -1. } else { 1. };
                let local_open = if a.coat == 1 {
                    (opens[0] * w0 as f32 + opens[1] * s as f32 + opens[2] * t as f32).clamp(0., 1.)
                } else {
                    1.
                };
                // Bake local needle-sheath self-shading to match the near 3D shoots.
                let shade = 1. - (1. - PINE_SHADE) * (1. - local_open) * 0.7;
                let colour = base_colour.map(|ch| ch * shade);
                at.depth = depth;
                at.colour = colour;
                at.slope = [(n.x * towards) as f32, (n.y * towards) as f32];
            }
        }
    }
}

pub(crate) fn shown(v: f32) -> u8 {
    let v = v.clamp(0., 1.);
    let s = if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    };
    (255. * s).round() as u8
}

fn resolve(samples: &[Sample], out: &mut [Texel]) {
    let total = (SAMPLES * SAMPLES) as f32;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let mut rgb = [0.0_f32; 3];
            let mut slope = [0.0_f32; 2];
            let mut count = 0.0_f32;
            for j in 0..SAMPLES {
                let from = ((y * SAMPLES + j) * WIDTH + x) * SAMPLES;
                for s in &samples[from..from + SAMPLES] {
                    if s.depth.is_finite() {
                        count += 1.;
                        // Thick overlapping bundles cast subtle self-shadow inside the tuft.
                        let depth_ao = 1. - 0.06 * f32::from(s.hits.saturating_sub(1).min(4));
                        for (c, v) in rgb.iter_mut().zip(s.colour) {
                            *c += v * depth_ao;
                        }
                        for (c, v) in slope.iter_mut().zip(s.slope) {
                            *c += v;
                        }
                    }
                }
            }
            if count == 0. {
                continue;
            }
            let [nx, ny] = slope.map(|v| (128. + 127. * (v / count).clamp(-1., 1.)).round() as u8);
            let cover = (255. * count / total).round() as u8;
            out[y * WIDTH + x] = Texel {
                colour: rgb.map(|v| shown(v / count)),
                relief: [nx, ny, cover],
            };
        }
    }
}
