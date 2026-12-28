//! On the last step a few broad, flat sprays replace scores of folded
//! ones. Keep both their spread and the amount of sky they hide. This is
//! done once per shared shape on a worker, never while drawing a frame.
use super::{Coat, Corner, LEAVES, Level, Skin};
use oxel_plants::math::{DMat3, DVec3, dvec3, outer};
use std::sync::OnceLock;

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
            None => crate::shoots::bake::page().relief,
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
    /// Project into a small square. Overlapping leaves hide only the
    /// light that comes through the leaves in front of them.
    fn measure(&self, level: &Level, page: &Mask) -> f64 {
        let mut cover = [0.0_f32; SIDE * SIDE];
        let projected: Vec<_> = level
            .corners
            .iter()
            .map(|v| {
                let p = pos(v);
                let q = dvec3(p.dot(self.right), p.dot(self.up), 0.);
                ((q - self.low) * self.scale).as_vec3().truncate()
            })
            .collect();
        for &face in level.indices.as_chunks::<3>().0 {
            let [a, b, c] = face.map(|i| projected[i as usize]);
            let (e, f) = (b - a, c - a);
            let area = e.perp_dot(f);
            if area.abs() < 0.00001 {
                continue;
            }
            let first = a.min(b).min(c).ceil();
            let end = a.max(b).max(c).floor();
            if end.x < 0. || end.y < 0. {
                continue;
            }
            let [x, y, z] = face.map(|i| &level.corners[i as usize]);
            let [u, v] = x.uv;
            let du = [y.uv[0] - u, z.uv[0] - u];
            let dv = [y.uv[1] - v, z.uv[1] - v];
            for j in first.y as usize..=(end.y as usize).min(SIDE - 1) {
                for i in first.x as usize..=(end.x as usize).min(SIDE - 1) {
                    let dx = i as f32 - a.x;
                    let dy = j as f32 - a.y;
                    let s = (dx * f.y - dy * f.x) / area;
                    let t = (dy * e.x - dx * e.y) / area;
                    if s < 0. || t < 0. || s + t > 1. {
                        continue;
                    }
                    let alpha = if x.cut {
                        page.at(u + du[0] * s + du[1] * t, v + dv[0] * s + dv[1] * t)
                    } else {
                        1.
                    };
                    let old = &mut cover[j * SIDE + i];
                    *old += (1. - *old) * alpha;
                }
            }
        }
        f64::from(cover.into_iter().sum::<f32>())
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
    let target = views.each_ref().map(|v| v.measure(far, page));
    if target.into_iter().any(|a| a < 1.) {
        return;
    }
    for _ in 0..2 {
        let gain = std::array::from_fn(|i| {
            let current = views[i].measure(out, page);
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
