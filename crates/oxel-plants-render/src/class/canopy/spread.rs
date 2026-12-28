//! The boundary of a spray runs through the printed leaves, often
//! well inside the rectangle that carries them.
use super::{Level, Mask, pos};
use oxel_plants::math::{DVec3, dvec3};
use std::{collections::HashMap, sync::LazyLock};

struct Spot {
    face: [u32; 3],
    inside: [f32; 3],
}

impl Spot {
    fn at(&self, level: &Level) -> DVec3 {
        let [a, b, c] = self.face.map(|i| pos(&level.corners[i as usize]));
        let [x, y, z] = self.inside.map(f64::from);
        a * x + b * y + c * z
    }
}

/// Sample in barycentric coordinates and keep just the extreme points.
/// A folded card uses the same texture triangles wherever it appears.
fn points(level: &Level, page: &Mask) -> Vec<Spot> {
    const STEPS: usize = 14;
    let mut points = vec![];
    let mut cards = HashMap::new();
    for &face in level.indices.as_chunks::<3>().0 {
        let [a, b, c] = face.map(|i| &level.corners[i as usize]);
        if !a.cut {
            continue;
        }
        let key = face.map(|i| level.corners[i as usize].uv.map(f32::to_bits));
        let hull = cards.entry(key).or_insert_with(|| {
            let mut out = [(f32::NEG_INFINITY, [0.; 3]); 12];
            for i in 0..=STEPS {
                for j in 0..=(STEPS - i) {
                    let y = i as f32 / STEPS as f32;
                    let z = j as f32 / STEPS as f32;
                    let x = 1. - y - z;
                    let u = x * a.uv[0] + y * b.uv[0] + z * c.uv[0];
                    let v = x * a.uv[1] + y * b.uv[1] + z * c.uv[1];
                    if page.at(u, v) < 0.15 {
                        continue;
                    }
                    let scores = [
                        x,
                        y,
                        z,
                        -x,
                        -y,
                        -z,
                        x - y,
                        y - x,
                        x - z,
                        z - x,
                        y - z,
                        z - y,
                    ];
                    for ((score, mark), s) in out.iter_mut().zip(scores) {
                        if s > *score {
                            *score = s;
                            *mark = [x, y, z]
                        }
                    }
                }
            }
            let mut used = vec![];
            for (d, w) in out {
                if d.is_finite() && !used.contains(&w) {
                    used.push(w)
                }
            }
            used
        });
        for &inside in hull.iter() {
            points.push(Spot { face, inside });
        }
    }
    points
}

static AXES: LazyLock<Vec<DVec3>> = LazyLock::new(|| {
    let mut axes = vec![DVec3::Y, -DVec3::Y];
    for rise in [0., 0.38, -0.38, 1.1, -1.1, 3., -3.] {
        for i in 0..8 {
            let (x, z) = (std::f64::consts::TAU * f64::from(i) / 8.).sin_cos();
            axes.push(dvec3(x, rise, z).normalize());
        }
    }
    axes
});

pub(super) struct Spread {
    edges: Vec<f64>,
    tips: Vec<Spot>,
    first: usize,
}
impl Spread {
    pub fn of(far: &Level, out: &Level, first: usize, page: &Mask) -> Option<Self> {
        // Only the last, flat level has exactly four vertices per spray.
        let leaves = &out.corners[first..];
        if !leaves.len().is_multiple_of(4) || leaves.iter().any(|v| !v.cut) {
            return None;
        }
        let samples: Vec<_> = points(far, page).iter().map(|s| s.at(far)).collect();
        let tips = points(out, page);
        if samples.is_empty() || tips.is_empty() {
            return None;
        }
        let edges = AXES
            .iter()
            .map(|&axis| {
                samples
                    .iter()
                    .map(|&p| p.dot(axis))
                    .fold(f64::NEG_INFINITY, f64::max)
            })
            .collect();
        Some(Self { edges, tips, first })
    }
    pub fn align(&self, out: &mut Level) {
        const TOLERANCE: f64 = 0.005;
        let leaves = &out.corners[self.first..];
        let mut shift = vec![DVec3::ZERO; leaves.len() / 4];
        let mut extent = vec![f64::NEG_INFINITY; AXES.len() * shift.len()];
        for s in &self.tips {
            let p = s.at(out);
            let card = (s.face[0] as usize - self.first) / 4;
            for (k, &axis) in AXES.iter().enumerate() {
                let d = &mut extent[k * shift.len() + card];
                *d = d.max(p.dot(axis));
            }
        }
        // Move an outer spray part way into each gap. Then project
        // against the same planes once more to trim any overshoot.
        for fill in [true, false] {
            for ((&axis, &reach), distances) in AXES
                .iter()
                .zip(&self.edges)
                .zip(extent.chunks_exact(shift.len()))
            {
                let mut best = (f64::NEG_INFINITY, 0);
                for (i, (&d, z)) in distances.iter().zip(&mut shift).enumerate() {
                    let over = d + z.dot(axis) - reach;
                    if over > TOLERANCE {
                        *z -= axis * (over - TOLERANCE)
                    }
                    if over > best.0 {
                        best = (over, i)
                    }
                }
                if fill && best.0 < -TOLERANCE {
                    shift[best.1] -= 0.62 * axis * (best.0 + TOLERANCE)
                }
            }
        }
        for (card, delta) in out.corners[self.first..]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(shift)
        {
            for v in card {
                v.position = (pos(v) + delta).as_vec3().to_array()
            }
        }
    }
}
