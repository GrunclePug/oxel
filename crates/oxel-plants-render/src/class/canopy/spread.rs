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
    let sparse = level.corners.iter().any(|v| v.lies);
    let steps = if sparse { 40 } else { 14 };
    let min = if sparse { 0.035 } else { 0.15 };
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
            for i in 0..=steps {
                for j in 0..=(steps - i) {
                    let y = i as f32 / steps as f32;
                    let z = j as f32 / steps as f32;
                    let x = 1. - y - z;
                    let u = x * a.uv[0] + y * b.uv[0] + z * c.uv[0];
                    let v = x * a.uv[1] + y * b.uv[1] + z * c.uv[1];
                    if page.at(u, v) < min {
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
    points.extend(
        level
            .corners
            .iter()
            .enumerate()
            .filter(|(_, v)| v.lies)
            .map(|(i, _)| Spot {
                face: [i as u32; 3],
                inside: [1., 0., 0.],
            }),
    );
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
    sizes: Vec<std::ops::Range<usize>>,
    member: Vec<usize>,
}

pub(super) fn outline(level: &Level, page: &Mask) -> Vec<f64> {
    let mut edges = vec![f64::NEG_INFINITY; AXES.len()];
    for s in points(level, page) {
        let p = s.at(level);
        for (reach, &axis) in edges.iter_mut().zip(AXES.iter()) {
            *reach = reach.max(p.dot(axis));
        }
    }
    edges
}

impl Spread {
    pub fn of(far: &Level, out: &Level, first: usize, page: &Mask) -> Option<Self> {
        // Only the last, flat level has exactly four vertices per spray.
        let leaves = &out.corners[first..];
        if !leaves.len().is_multiple_of(4) || leaves.iter().any(|v| !v.cut) {
            return None;
        }
        let sizes = (first..out.corners.len())
            .step_by(4)
            .map(|i| i..i + 4)
            .collect();
        Self::between(out, page, &outline(far, page), sizes)
    }
    pub(super) fn between(
        out: &Level,
        page: &Mask,
        edges: &[f64],
        sizes: Vec<std::ops::Range<usize>>,
    ) -> Option<Self> {
        let tips = points(out, page);
        if sizes.is_empty() || tips.is_empty() || !edges[0].is_finite() {
            return None;
        }
        let mut member = vec![0; out.corners.len()];
        for (card, r) in sizes.iter().enumerate() {
            member[r.clone()].fill(card);
        }
        Some(Self {
            edges: edges.to_vec(),
            tips,
            sizes,
            member,
        })
    }
    pub fn align(&self, out: &mut Level) {
        self.place(out, false, false);
    }
    pub fn align_with_caps(&self, out: &mut Level, hold: bool) {
        self.place(out, true, hold);
    }
    fn place(&self, out: &mut Level, caps: bool, hold: bool) {
        // Reserve a fraction of a display pixel on either side for
        // the edges of the snow. Very broad sheets in the last level
        // otherwise flatten when constrained by the fine silhouette.
        let tol = if caps && out.until.is_infinite() {
            0.14
        } else {
            0.005
        };
        let mut shift = vec![DVec3::ZERO; self.sizes.len()];
        let mut extent = vec![f64::NEG_INFINITY; AXES.len() * shift.len()];
        for s in &self.tips {
            let p = s.at(out);
            let card = self.member[s.face[0] as usize];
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
                    if over > tol {
                        *z -= axis * (over - tol)
                    }
                    if over > best.0 {
                        best = (over, i)
                    }
                }
                if fill && best.0 < -0.005 {
                    shift[best.1] -= 0.62 * axis * (best.0 + 0.005)
                }
            }
        }
        for (i, (r, mut delta)) in self.sizes.iter().zip(shift).enumerate() {
            let group = &mut out.corners[r.clone()];
            if hold && group[0].rank == 0. {
                continue;
            }
            if !caps || !out.until.is_infinite() {
                for v in group {
                    v.position = (pos(v) + delta).as_vec3().to_array()
                }
                continue;
            }
            // A sheet carrying a wide cap can overshoot two faces at
            // once. Project the centre and width together, constraining
            // the tips to the envelope of the snow-covered crown.
            let centre = group.iter().map(pos).sum::<DVec3>() / group.len() as f64;
            let mut shrink = 0.;
            for _ in 0..5 {
                let mut done = true;
                for ((&axis, &reach), distances) in AXES
                    .iter()
                    .zip(&self.edges)
                    .zip(extent.chunks_exact(self.sizes.len()))
                {
                    let d = distances[i];
                    let width = (d - centre.dot(axis)).max(0.);
                    let over = d + delta.dot(axis) - reach - shrink * width;
                    if over > tol {
                        let by = (over - tol) / (1. + width * width);
                        delta -= axis * by;
                        shrink = (shrink + by * width).min(0.7);
                        done = false;
                    }
                }
                if done {
                    break;
                }
            }
            for v in group {
                v.position = (pos(v) + delta - shrink * (pos(v) - centre))
                    .as_vec3()
                    .to_array();
                v.arm = v.arm.map(|a| a * (1. - shrink as f32));
            }
        }
    }
}
