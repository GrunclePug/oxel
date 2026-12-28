//! Making skins.
use super::{Face, Form};
use crate::{
    math::{Quat, Vec3, cross, norm, sub},
    turned,
};
use std::f64::consts::PI;

fn mix(a: Vec3, b: Vec3, s: f64) -> Vec3 {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * s)
}

impl Form {
    /// Roughness of smooth steel.
    const STEEL: f64 = 0.5;

    /// A closed skin over ribs, one after the other like those of a boat. Each has
    /// the same number of corners in m, in turn, seen from the next rib against the
    /// clock. A rib may shrink to a point. No face is longer than `pitch`.
    ///
    /// The four corners of the section of a blade from its hub to its tip make a
    /// propeller blade, with its cutting edge and its tip.
    pub fn loft(ribs: &[Vec<Vec3>], pitch: f64) -> Self {
        let mut form = Self {
            faces: vec![],
            rough: Self::STEEL,
        };
        for pair in ribs.windows(2) {
            let n = pair[0].len();
            assert!(
                n >= 3 && pair[1].len() == n,
                "ribs of {n} and {} corners",
                pair[1].len()
            );
            for i in 0..n {
                let j = (i + 1) % n;
                form.panel([pair[0][i], pair[0][j], pair[1][j], pair[1][i]], pitch);
            }
        }
        let [Some(first), Some(last)] = [ribs.first(), ribs.last()] else {
            return form;
        };
        form.lid(&first.iter().rev().copied().collect::<Vec<_>>(), pitch);
        form.lid(last, pitch);
        form
    }
    /// A box with these sides around its origin, m. One that is thin is a plate
    /// with its edges.
    pub fn block(size: Vec3, pitch: f64) -> Self {
        let [x, y, z] = size.map(|s| 0.5 * s);
        let rib = |z: f64| vec![[-x, -y, z], [x, -y, z], [x, y, z], [-x, y, z]];
        Self::loft(&[rib(-z), rib(z)], pitch)
    }
    /// Round about Z, through these radii and places along Z in m, from the lowest
    /// to the highest: a ball, a drum, a cone, a post.
    pub fn round(profile: &[[f64; 2]], pitch: f64) -> Self {
        let widest = profile.iter().map(|p| p[0]).fold(0., f64::max);
        let n = ((2. * PI * widest / pitch).ceil() as usize).clamp(8, 48);
        // Corners a little outside, so that a section keeps its area.
        let out = (2. * PI / n as f64 / (2. * PI / n as f64).sin()).sqrt();
        let rib = |&[r, z]: &[f64; 2]| {
            (0..n)
                .map(|i| (2. * PI * i as f64 / n as f64).sin_cos())
                .map(|(s, c)| [r * out * c, r * out * s, z])
                .collect()
        };
        Self::loft(&profile.iter().map(rib).collect::<Vec<_>>(), pitch)
    }
    pub fn ball(radius: f64, pitch: f64) -> Self {
        let n = ((PI * radius / pitch).ceil() as usize).clamp(6, 24);
        let profile: Vec<_> = (0..=n)
            .map(|i| (PI * i as f64 / n as f64).sin_cos())
            .map(|(s, c)| [radius * s, -radius * c])
            .collect();
        Self::round(&profile, pitch)
    }
    /// Turned and then moved.
    pub fn moved(mut self, turn: Quat, by: Vec3) -> Self {
        for f in &mut self.faces {
            let at = turned(turn, f.at);
            *f = Face {
                at: std::array::from_fn(|k| at[k] + by[k]),
                out: turned(turn, f.out),
                velocity: turned(turn, f.velocity),
                ..*f
            };
        }
        self
    }
    /// Both as one. Where they touch, both keep their faces.
    pub fn plus(mut self, other: Self) -> Self {
        self.faces.extend(other.faces);
        self
    }
    pub fn rough(self, rough: f64) -> Self {
        Self { rough, ..self }
    }
    /// Volume inside, m³.
    pub fn volume(&self) -> f64 {
        self.faces
            .iter()
            .map(|f| f.area * (0..3).map(|k| f.at[k] * f.out[k]).sum::<f64>())
            .sum::<f64>()
            / 3.
    }
    /// Its farthest face from the centre of mass, m.
    pub fn reach(&self) -> f64 {
        self.faces.iter().map(|f| norm(f.at)).fold(0., f64::max)
    }

    /// Four corners against the clock, seen from outside.
    fn panel(&mut self, [a, b, c, d]: [Vec3; 4], pitch: f64) {
        let parts = |p: f64, q: f64| (p.max(q) / pitch - 1e-9).ceil().max(1.) as usize;
        let (n, m) = (
            parts(norm(sub(b, a)), norm(sub(c, d))),
            parts(norm(sub(d, a)), norm(sub(c, b))),
        );
        let at = |i: usize, j: usize| {
            let (s, t) = (i as f64 / n as f64, j as f64 / m as f64);
            mix(mix(a, b, s), mix(d, c, s), t)
        };
        for (i, j) in (0..n).flat_map(|i| (0..m).map(move |j| (i, j))) {
            let [p, q, r, s] = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            let twice = cross(sub(r, p), sub(s, q));
            let size = norm(twice);
            // A side that has shrunk to nothing.
            if size > 1e-14 {
                // The middle of its two triangles, by their areas.
                let [u, v] = [cross(sub(q, p), sub(r, p)), cross(sub(r, p), sub(s, p))].map(norm);
                let middle = std::array::from_fn(|k| {
                    (u * (p[k] + q[k] + r[k]) + v * (p[k] + r[k] + s[k])) / (3. * (u + v))
                });
                self.faces.push(Face {
                    at: middle,
                    out: twice.map(|v| v / size),
                    area: 0.5 * size,
                    velocity: [0.; 3],
                });
            }
        }
    }
    fn lid(&mut self, rib: &[Vec3], pitch: f64) {
        if let &[a, b, c, d] = rib {
            return self.panel([a, b, c, d], pitch);
        }
        let n = rib.len();
        let middle = std::array::from_fn(|k| rib.iter().map(|p| p[k]).sum::<f64>() / n as f64);
        for i in 0..n {
            self.panel([middle, middle, rib[i], rib[(i + 1) % n]], pitch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leak(form: &Form) -> f64 {
        norm(std::array::from_fn(|k| {
            form.faces.iter().map(|f| f.area * f.out[k]).sum()
        }))
    }

    #[test]
    fn skins_are_closed_and_hold_their_volume() {
        let twisted = |z: f64| {
            let (s, c) = (2. * z).sin_cos();
            [[-0.1, -0.004], [0.1, -0.004], [0.1, 0.004], [-0.1, 0.004]]
                .map(|[x, y]| [x * c - y * s, x * s + y * c, z])
                .to_vec()
        };
        let blade: Vec<_> = (0..=8).map(|i| twisted(0.05 * f64::from(i))).collect();
        for (form, volume, spread) in [
            (Form::block([0.3, 0.2, 0.01], 0.05), 0.0006, 1e-9),
            (Form::ball(0.1, 0.02), 0.004_188_8, 0.02),
            (Form::round(&[[0.2, 0.], [0.2, 0.5]], 0.05), PI * 0.02, 1e-9),
            (Form::round(&[[0., 0.], [0.3, 0.6]], 0.05), PI * 0.018, 1e-9),
            (Form::loft(&blade, 0.05), 0.2 * 0.008 * 0.4, 0.02),
        ] {
            assert!(leak(&form) < 1e-12, "{}", leak(&form));
            assert!(
                (form.volume() / volume - 1.).abs() < spread,
                "{} m³ and not {volume}",
                form.volume()
            );
            assert!(form.faces.iter().all(|f| (norm(f.out) - 1.).abs() < 1e-12));
        }
    }
}
