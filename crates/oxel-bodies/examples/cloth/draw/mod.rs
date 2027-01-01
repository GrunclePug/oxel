//! A picture without a graphics card: a sun, a sky and their shadows.
use glam::{DMat3, DVec2, DVec3};
use oxel_bodies::cloth::{Cloth, Form, Net, Solid};
use rayon::prelude::*;

#[derive(Clone, Copy)]
struct Spot {
    at: DVec3,
    n: DVec3,
    tint: DVec3,
}
#[derive(Default)]
struct Mesh {
    spots: Vec<Spot>,
    tris: Vec<[u32; 3]>,
}

fn cloth(c: &Cloth, m: &mut Mesh) {
    let net = Net::new(c, 4);
    let (mut at, mut normals, mut wet) = (vec![], vec![], vec![]);
    let mid = net.lay(c, 0., &mut at, &mut normals);
    net.lay_wet(c, &mut wet);
    for side in [1., -1.] {
        let start = m.spots.len() as u32;
        for (((p, n), q), &w) in at.iter().zip(&normals).zip(&net.flat).zip(&wet) {
            let n = n.as_dvec3() * side;
            // Stripes show how it turns, a lighter back which face it is, wet cloth darkens.
            let line = (q.x / 0.12).rem_euclid(1.) < 0.16 || (q.y / 0.12).rem_euclid(1.) < 0.16;
            let tint = if line {
                DVec3::new(0.16, 0.27, 0.45)
            } else {
                DVec3::new(0.83, 0.80, 0.72)
            };
            let damp = 1. - 0.45 * f64::from(w.clamp(0., 1.));
            let tint = tint * damp * if side > 0. { 1. } else { 0.92 };
            m.spots.push(Spot {
                at: mid + p.as_dvec3() + n * (0.45 * c.weave.fabric.thick),
                n,
                tint,
            });
        }
        m.tris
            .extend(net.sides.iter().map(|t| t.map(|k| k + start)));
    }
}
fn patch(
    m: &mut Mesh,
    n: [usize; 2],
    tint: impl Fn(DVec3) -> DVec3,
    f: impl Fn(f64, f64) -> (DVec3, DVec3),
) {
    let start = m.spots.len() as u32;
    for b in 0..=n[1] {
        for a in 0..=n[0] {
            let (at, nn) = f(a as f64 / n[0] as f64, b as f64 / n[1] as f64);
            m.spots.push(Spot {
                at,
                n: nn,
                tint: tint(at),
            });
        }
    }
    let row = n[0] as u32 + 1;
    for b in 0..n[1] as u32 {
        for a in 0..n[0] as u32 {
            let k = start + b * row + a;
            m.tris.push([k, k + 1, k + row + 1]);
            m.tris.push([k, k + row + 1, k + row]);
        }
    }
}
fn bodies(solids: &[Solid], m: &mut Mesh) {
    use std::f64::consts::PI;
    for b in solids {
        let put = |p: DVec3, n: DVec3| (b.at + b.turn * p, b.turn * n);
        let round = |u: f64| DVec3::new((u * 2. * PI).cos(), 0., (u * 2. * PI).sin());
        match &b.form {
            Form::None | Form::Relief(_) => {}
            Form::Floor => patch(
                m,
                [160, 160],
                |p| {
                    let plank = (p.x / 0.14).floor()
                        + 57. * ((p.z / 1.4 + (p.x / 0.14).floor() * 0.37).floor());
                    let seam = (p.x / 0.14).rem_euclid(1.) < 0.03;
                    DVec3::new(0.42, 0.33, 0.25)
                        * if seam {
                            0.55
                        } else {
                            0.92 + 0.12 * (plank * 12.9898).sin()
                        }
                },
                |u, v| put(DVec3::new(u - 0.5, 0., v - 0.5) * 9., DVec3::Y),
            ),
            Form::Ball(r) => patch(
                m,
                [48, 24],
                |_| DVec3::new(0.6, 0.25, 0.18),
                |u, v| {
                    let c = v * PI;
                    let n = round(u) * c.sin() + DVec3::Y * c.cos();
                    put(n * *r as f64, n)
                },
            ),
            Form::Cylinder(r, half) | Form::Capsule(r, half) => {
                let (r, half) = (*r as f64, *half as f64);
                patch(
                    m,
                    [32, 1],
                    |_| DVec3::new(0.5, 0.5, 0.52),
                    |u, v| put(round(u) * r + DVec3::Y * half * (2. * v - 1.), round(u)),
                );
                patch(
                    m,
                    [32, 1],
                    |_| DVec3::new(0.5, 0.5, 0.52),
                    |u, v| put(round(u) * r * v + DVec3::Y * half, DVec3::Y),
                );
            }
            Form::Box(half) => {
                let half = half.as_dvec3();
                for k in 0..3 {
                    for side in [1., -1.] {
                        let mut n = DVec3::ZERO;
                        n[k] = side;
                        patch(
                            m,
                            [1, 1],
                            |_| DVec3::new(0.5, 0.36, 0.2),
                            |u, v| {
                                let mut p = n * half;
                                p[(k + 1) % 3] = half[(k + 1) % 3] * (2. * u - 1.);
                                p[(k + 2) % 3] = half[(k + 2) % 3] * (2. * v - 1.);
                                put(p, n)
                            },
                        );
                    }
                }
            }
            Form::Hull(..) => {}
        }
    }
}
/// Nearest triangle at each place of an image. `view` gives x and y in pixels
/// and the depth.
struct Seen {
    size: [usize; 2],
    depth: Vec<f32>,
    tri: Vec<u32>,
}
fn raster(m: &Mesh, size: [usize; 2], view: impl Fn(DVec3) -> DVec3) -> Seen {
    let mut s = Seen {
        size,
        depth: vec![f32::MAX; size[0] * size[1]],
        tri: vec![u32::MAX; size[0] * size[1]],
    };
    let p: Vec<DVec3> = m.spots.iter().map(|s| view(s.at)).collect();
    for (k, t) in m.tris.iter().enumerate() {
        let [a, b, c] = t.map(|i| p[i as usize]);
        if a.z <= 0. || b.z <= 0. || c.z <= 0. {
            continue;
        }
        let area = (b - a).truncate().perp_dot((c - a).truncate());
        if area.abs() < 1e-12 {
            continue;
        }
        let (lo, hi) = (a.min(b).min(c), a.max(b).max(c));
        let range = |lo: f64, hi: f64, n: usize| {
            (
                lo.ceil().max(0.) as usize,
                (hi.floor() + 1.).clamp(0., n as f64) as usize,
            )
        };
        let ((x0, x1), (y0, y1)) = (range(lo.x, hi.x, size[0]), range(lo.y, hi.y, size[1]));
        for y in y0..y1 {
            for x in x0..x1 {
                let q = DVec2::new(x as f64, y as f64);
                let u = (c - b).truncate().perp_dot(q - b.truncate()) / area;
                let v = (a - c).truncate().perp_dot(q - c.truncate()) / area;
                let w = 1. - u - v;
                if u < 0. || v < 0. || w < 0. {
                    continue;
                }
                let z = (u * a.z + v * b.z + w * c.z) as f32;
                let at = y * size[0] + x;
                if z < s.depth[at] {
                    s.depth[at] = z;
                    s.tri[at] = k as u32;
                }
            }
        }
    }
    s
}
/// A place to look from, what to look at and how wide, in degrees.
pub struct Look {
    pub from: DVec3,
    pub to: DVec3,
    pub wide: f64,
}
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub fn picture(clothes: &[&Cloth], solids: &[Solid], look: &Look, size: [usize; 2], path: &str) {
    // The shadows fill much memory.
    let _one = ONE.lock().expect("no holder of the lock panicked");
    let mut m = Mesh::default();
    clothes.iter().for_each(|c| cloth(c, &mut m));
    bodies(solids, &mut m);
    let size = size.map(|s| 2 * s);
    let back = (look.from - look.to).normalize();
    let right = DVec3::Y.cross(back).normalize();
    let up = back.cross(right);
    let zoom = 0.5 * size[0] as f64 / (0.5 * look.wide).to_radians().tan();
    let half = [0.5 * size[0] as f64, 0.5 * size[1] as f64];
    let eye = raster(&m, size, |p| {
        let d = p - look.from;
        let z = -d.dot(back);
        DVec3::new(
            half[0] + zoom * d.dot(right) / z,
            half[1] - zoom * d.dot(up) / z,
            if z > 0.02 { z } else { -1. },
        )
    });
    // One sun and a sky of many weak ones, each with its own shadows.
    let mut lights = vec![(
        DVec3::new(0.5, 0.75, 0.42).normalize(),
        DVec3::new(1.0, 0.93, 0.82) * 1.5,
    )];
    let many = 14;
    for k in 0..many {
        let y = (k as f64 + 0.5) / many as f64;
        let a = k as f64 * 2.399963;
        let r = (1. - y * y).sqrt();
        lights.push((
            DVec3::new(r * a.cos(), y, r * a.sin()),
            DVec3::new(0.78, 0.88, 1.0) * (1.5 / many as f64),
        ));
    }
    let reach = 2.2;
    let shaded: Vec<(DMat3, Seen, DVec3, DVec3)> = lights
        .par_iter()
        .map(|&(d, c)| {
            let x = d
                .cross(if d.y > 0.9 { DVec3::X } else { DVec3::Y })
                .normalize();
            let axes = DMat3::from_cols(x, d.cross(x), d).transpose();
            let n = if d == lights[0].0 { 1536 } else { 384 };
            let seen = raster(&m, [n, n], |p| {
                let q = axes * (p - look.to);
                DVec3::new(
                    (q.x / reach + 1.) * 0.5 * n as f64,
                    (q.y / reach + 1.) * 0.5 * n as f64,
                    20. - q.z,
                )
            });
            (axes, seen, d, c)
        })
        .collect();
    let rows: Vec<Vec<DVec3>> = (0..size[1])
        .into_par_iter()
        .map(|y| {
            (0..size[0])
                .map(|x| {
                    let k = eye.tri[y * size[0] + x];
                    if k == u32::MAX {
                        return DVec3::new(0.75, 0.80, 0.85);
                    }
                    let [a, b, c] = m.tris[k as usize].map(|i| m.spots[i as usize]);
                    // Where the ray meets the triangle.
                    let ray = (right * ((x as f64 - half[0]) / zoom)
                        - up * ((y as f64 - half[1]) / zoom)
                        - back)
                        .normalize();
                    let (e, f) = (b.at - a.at, c.at - a.at);
                    let g = e.cross(f);
                    let t = (a.at - look.from).dot(g) / ray.dot(g);
                    let p = look.from + ray * t;
                    let q = p - a.at;
                    let v = q.cross(f).dot(g) / g.length_squared();
                    let u = e.cross(q).dot(g) / g.length_squared();
                    let n = (a.n * (1. - v - u) + b.n * v + c.n * u).normalize_or(DVec3::Y);
                    let n = if n.dot(ray) > 0. {
                        n - ray * (1.02 * n.dot(ray))
                    } else {
                        n
                    }
                    .normalize();
                    let tint = a.tint * (1. - v - u) + b.tint * v + c.tint * u;
                    let mut light = DVec3::splat(0.05);
                    for (axes, s, d, c) in &shaded {
                        let lit = n.dot(*d);
                        if lit <= 0. {
                            continue;
                        }
                        let q = *axes * (p + n * 1.5e-3 - look.to);
                        let wide = s.size[0] as f64;
                        let (px, py) = (
                            (q.x / reach + 1.) * 0.5 * wide,
                            (q.y / reach + 1.) * 0.5 * wide,
                        );
                        let mut open = 0.;
                        for (i, j) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)] {
                            let (sx, sy) = ((px + i - 0.5).round(), (py + j - 0.5).round());
                            let out = sx < 0. || sy < 0. || sx >= wide || sy >= wide;
                            if out
                                || s.depth[sy as usize * s.size[0] + sx as usize]
                                    > (20. - q.z - 2e-3) as f32
                            {
                                open += 0.25;
                            }
                        }
                        light += *c * (lit * open);
                    }
                    tint * light
                })
                .collect()
        })
        .collect();
    let mut data = Vec::with_capacity(size[0] * size[1] * 3 / 4);
    for y in 0..size[1] / 2 {
        for x in 0..size[0] / 2 {
            let sum = rows[2 * y][2 * x]
                + rows[2 * y][2 * x + 1]
                + rows[2 * y + 1][2 * x]
                + rows[2 * y + 1][2 * x + 1];
            let c = sum * 0.25 * 0.8;
            // Bright parts roll off.
            let c = c / (DVec3::ONE + c * 0.35) * 1.25;
            for k in 0..3 {
                data.push((c[k].clamp(0., 1.).powf(1. / 2.2) * 255.) as u8);
            }
        }
    }
    image::save_buffer(
        path,
        &data,
        size[0] as u32 / 2,
        size[1] as u32 / 2,
        image::ColorType::Rgb8,
    )
    .expect("write the picture");
}
