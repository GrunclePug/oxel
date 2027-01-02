//! On the last step a few broad, flat sprays replace scores of folded
//! ones. Keep both their spread and the amount of sky they hide. This is
//! done once per shared shape on a worker, never while drawing a frame.
use super::{Coat, Corner, LEAVES, Level, Skin};
use oxel_plants::math::{DMat3, DVec3, dvec3, outer};
use std::sync::OnceLock;

pub(super) mod snow;
mod spread;
use spread::Spread;

const SIDE: usize = 40;
const PAGE: usize = 256;
static MASKS: [OnceLock<Mask>; LEAVES.len() + 1] = [const { OnceLock::new() }; LEAVES.len() + 1];

/// Fraction covered, reduced from the same cutouts as on the card.
struct Mask(Vec<f32>);
impl Mask {
    fn from_image(relief: &image::RgbImage) -> Self {
        let mut data = vec![0.; PAGE * PAGE];
        let width = relief.width() as usize;
        let dx = width / PAGE;
        let dy = relief.height() as usize / PAGE;
        let weight = 1. / (dx * dy) as f32;
        for (y, row) in relief.as_raw().chunks_exact(3 * width).enumerate() {
            let start = y / dy * PAGE;
            for (x, pixel) in row.as_chunks::<3>().0.iter().enumerate() {
                if pixel[2] >= 128 {
                    data[start + x / dx] += weight;
                }
            }
        }
        Self(data)
    }
    fn at(&self, u: f32, v: f32) -> f32 {
        let texel = |a: f32| ((a * PAGE as f32) as usize).min(PAGE - 1);
        self.0[texel(v) * PAGE + texel(u)]
    }
}

pub(super) fn remember(index: usize, relief: &image::RgbImage) {
    MASKS[index].get_or_init(|| Mask::from_image(relief));
}

fn mask(index: usize) -> &'static Mask {
    MASKS[index].get_or_init(|| {
        // A stand can also be built before any pictures have been sent
        // to the card, e.g. by the tests which run without a display.
        let relief = match LEAVES.get(index) {
            Some((page, _)) => image::load_from_memory(page.relief)
                .expect("leaf page")
                .into_rgb8(),
            None => crate::plants::shoots::bake::page().relief,
        };
        Mask::from_image(&relief)
    })
}

fn pos(v: &Corner) -> DVec3 {
    DVec3::from(v.position.map(f64::from))
}

struct View {
    right: DVec3,
    up: DVec3,
    low: DVec3,
    scale: DVec3,
}

impl View {
    fn new(level: &Level, eye: DVec3) -> Self {
        let right = DVec3::Y.cross(eye).normalize_or(DVec3::X);
        let up = eye.cross(right);
        let mut low = DVec3::INFINITY;
        let mut high = DVec3::NEG_INFINITY;
        for c in level.corners.iter().filter(|c| c.cut) {
            let p = pos(c);
            let q = dvec3(p.dot(right), p.dot(up), 0.);
            low = low.min(q);
            high = high.max(q);
        }
        // A margin for leaves sticking out past the larger shape.
        let span = (high - low).max(DVec3::splat(0.001));
        let low = low - 0.2 * span;
        let scale = (SIDE as f64 / 1.4) / span;
        Self {
            right,
            up,
            low,
            scale,
        }
    }
}

#[derive(Clone, Copy)]
struct Cover {
    area: f64,
    white: f64,
}

impl View {
    /// Composite coverage through the cutouts. A white cap hidden behind
    /// an opaque branch contributes area but no snow to the result.
    fn measure<const SNOW: bool>(&self, mesh: &Level, alpha: &Mask, n: usize) -> Cover {
        let eye = if SNOW {
            self.right.cross(self.up)
        } else {
            DVec3::ZERO
        };
        let mut coverage = vec![0_f32; n * n];
        let mut front = if SNOW {
            vec![[f32::NEG_INFINITY, 0.]; n * n]
        } else {
            vec![]
        };
        let projected: Vec<_> = mesh
            .corners
            .iter()
            .map(|v| {
                let p = pos(v);
                let q = dvec3(p.dot(self.right), p.dot(self.up), 0.);
                let xy = (q - self.low) * self.scale * (n as f64 / SIDE as f64);
                xy.with_z(p.dot(eye)).as_vec3()
            })
            .collect();
        // Snow is the last material. See how much of its nearest
        // surface remains visible through the wood and the leaves.
        let faces = mesh.indices.as_chunks::<3>().0;
        for i in 0..faces.len() {
            let face = faces[if SNOW { faces.len() - i - 1 } else { i }];
            let [a, b, c] = face.map(|i| projected[i as usize]);
            let [x, y, z] = face.map(|i| &mesh.corners[i as usize]);
            if SNOW && (x.firm || x.position[1].max(y.position[1]).max(z.position[1]) < 0.) {
                continue;
            }
            let (e, f) = (b - a, c - a);
            let det = e.truncate().perp_dot(f.truncate());
            if det.abs() < 1e-5 {
                continue;
            }
            let low = a.min(b).min(c).ceil();
            let high = a.max(b).max(c).floor();
            if high.x < 0. || high.y < 0. {
                continue;
            }
            for j in low.y as usize..=(high.y as usize).min(n - 1) {
                for i in low.x as usize..=(high.x as usize).min(n - 1) {
                    let (u, v) = (i as f32 - a.x, j as f32 - a.y);
                    let s = (u * f.y - v * f.x) / det;
                    let t = (v * e.x - u * e.y) / det;
                    if s < 0. || t < 0. || s + t > 1. {
                        continue;
                    }
                    let at = j * n + i;
                    let cover = &mut coverage[at];
                    let d = a.z + s * e.z + t * f.z;
                    if SNOW && x.lies {
                        let [depth, white] = &mut front[at];
                        *depth = depth.max(d);
                        *cover = 1.;
                        *white = 1.;
                    } else {
                        let shade = if x.cut {
                            let [u, v] = [0, 1].map(|k| {
                                x.uv[k] + (y.uv[k] - x.uv[k]) * s + (z.uv[k] - x.uv[k]) * t
                            });
                            alpha.at(u, v)
                        } else {
                            1.
                        };
                        *cover += shade * (1. - *cover);
                        if SNOW && d > front[at][0] {
                            front[at][1] *= 1. - shade;
                        }
                    }
                }
            }
        }
        Cover {
            area: f64::from(coverage.iter().sum::<f32>()),
            white: f64::from(front.iter().map(|v| v[1]).sum::<f32>()),
        }
    }
}

/// Directions through the faces, edges and corners of a cube, counting
/// opposite views only once since they see the same gaps.
fn directions() -> [DVec3; 13] {
    let [x, y, z] = [DVec3::X, DVec3::Y, DVec3::Z];
    [
        x,
        y,
        z,
        x + z,
        x - z,
        x + y,
        x - y,
        z + y,
        z - y,
        x + y + z,
        x + y - z,
        x - y + z,
        x - y - z,
    ]
    .map(DVec3::normalize)
}

fn correction(dirs: [DVec3; 13], gain: [f64; 13]) -> DMat3 {
    // A stretch along the line of sight does not change projected
    // area. Fit the variation about the mean with a traceless symmetric
    // matrix. The sums of d_i d_j d_k d_l on these 13 axes give 3/2 on
    // the diagonal and 17/9 off it, hence the two divisors.
    let avg = gain.iter().sum::<f64>() / 13.;
    let mut change = DMat3::ZERO;
    for (&g, d) in gain.iter().zip(dirs) {
        change += outer(d) * (g - avg);
    }
    let diag = DMat3::from_diagonal(dvec3(change.x_axis.x, change.y_axis.y, change.z_axis.z));
    let change = diag * (2. / 3.) + (change - diag) * (9. / 17.);
    // A tree on a ridge is usually seen from near the horizontal.
    let mean = 0.6 * avg + 0.4 * (gain[0] + gain[2] + gain[3] + gain[4]) / 4.;
    DMat3::IDENTITY * (1. + 0.65 * mean) - change * 0.65
}

pub(super) fn fit(far: &Level, out: &mut Level, coats: &[Coat]) {
    let Some(start) = out.corners.iter().position(|v| v.cut) else {
        return;
    };
    let Some(Skin::Page(index)) = coats[usize::from(out.corners[start].coat)].skin else {
        return;
    };
    let page = mask(usize::from(index));
    let Some(spread) = Spread::of(far, out, start, page) else {
        return;
    };
    spread.align(out);
    let dirs = directions();
    let views = dirs.map(|axis| View::new(far, axis));
    let target = views
        .each_ref()
        .map(|v| v.measure::<false>(far, page, SIDE).area);
    if target.into_iter().any(|a| a < 1.) {
        return;
    }
    for _ in 0..2 {
        let gain = std::array::from_fn(|i| {
            let current = views[i].measure::<false>(out, page, SIDE).area;
            (target[i] / current.max(1.)).ln().clamp(-0.65, 0.65)
        });
        let scale = correction(dirs, gain);
        for card in out.corners[start..].as_chunks_mut::<4>().0 {
            let centre = card.iter().map(pos).sum::<DVec3>() * 0.25;
            for v in card {
                v.position = (centre + scale * (pos(v) - centre)).as_vec3().to_array();
                v.arm = (scale * DVec3::from(v.arm.map(f64::from)))
                    .as_vec3()
                    .to_array();
            }
        }
        spread.align(out);
    }
}
