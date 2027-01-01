//! Triangles for rigid models, in metres. The same corners can feed a
//! renderer or a surface simulation without either one depending on the other.
use glam::{DQuat, DVec2, DVec3, dvec3};
use std::f64::consts::TAU;

/// A corner of a triangle. Colours are linear.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corner {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub colour: [f32; 3],
    pub rough: f32,
    pub metal: f32,
    /// Light of its own, as a multiple of its colour.
    pub glow: f32,
}
/// Triangles that move as one, wound counter-clockwise from outside.
#[derive(Clone, Debug, Default)]
pub struct Shape {
    pub corners: Vec<Corner>,
    pub triangles: Vec<u32>,
    /// A depth-only cover that masks the inside of an open cavity.
    pub lid: bool,
}

/// Colour, how rough it is and how much of a metal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint(pub [f32; 3], pub f32, pub f32);

impl Shape {
    fn corner(&mut self, p: DVec3, n: DVec3, paint: Paint) -> u32 {
        let Paint(colour, rough, metal) = paint;
        self.corners.push(Corner {
            position: p.as_vec3().to_array(),
            normal: n.normalize_or(DVec3::Y).as_vec3().to_array(),
            colour,
            rough,
            metal,
            glow: 0.,
        });
        self.corners.len() as u32 - 1
    }
    /// A flat plate through points that run counter-clockwise seen from outside.
    pub fn plate(&mut self, points: &[DVec3], paint: Paint) {
        let n = (points[1] - points[0]).cross(points[2] - points[0]);
        let first = self.corners.len() as u32;
        for p in points {
            self.corner(*p, n, paint);
        }
        for i in 1..points.len() as u32 - 1 {
            self.triangles.extend([first, first + i, first + i + 1]);
        }
    }
    /// Rows of points joined to a smooth skin. `closed` joins the ends of each
    /// row. Seen from outside, rows run on to the left of the way along a row.
    /// Supply at least two rows of equal length, with at least two
    /// points in each row. For a closed skin, omit the repeated endpoint.
    pub fn skin(&mut self, rows: &[Vec<DVec3>], closed: bool, paint: impl Fn(DVec3) -> Paint) {
        let (n, m) = (rows.len(), rows[0].len());
        let first = self.corners.len() as u32;
        for i in 0..n {
            for j in 0..m {
                let (up, down) = (&rows[(i + 1).min(n - 1)], &rows[i.saturating_sub(1)]);
                let row = &rows[i];
                let (next, last) = if closed {
                    (row[(j + 1) % m], row[(j + m - 1) % m])
                } else {
                    (row[(j + 1).min(m - 1)], row[j.saturating_sub(1)])
                };
                let mut normal = (next - last).cross(up[j] - down[j]);
                if normal.length() < 1e-9 {
                    // A pole: the way the skin closes.
                    normal = if i == 0 {
                        rows[0][0] - rows[1][0]
                    } else {
                        rows[n - 1][0] - rows[n - 2][0]
                    };
                }
                self.corner(row[j], normal, paint(row[j]));
            }
        }
        let across = if closed { m } else { m - 1 };
        for i in 0..n as u32 - 1 {
            for j in 0..across as u32 {
                let k = (j + 1) % m as u32;
                let [a, b] = [first + i * m as u32, first + (i + 1) * m as u32];
                self.triangles
                    .extend([a + j, a + k, b + k, a + j, b + k, b + j]);
            }
        }
    }
    /// A box with its edges cut by `cut`, from its middle, half sizes and turn.
    pub fn block(&mut self, middle: DVec3, half: DVec3, cut: f64, turn: DQuat, paint: Paint) {
        let cut = cut.min(half.min_element() * 0.9);
        let axes = [DVec3::X, DVec3::Y, DVec3::Z];
        let place = |p: DVec3| middle + turn * p;
        for i in 0..3 {
            let (u, v) = (axes[(i + 1) % 3], axes[(i + 2) % 3]);
            let (hu, hv) = (half.dot(u) - cut, half.dot(v) - cut);
            for s in [1., -1.] {
                let out = axes[i] * (s * half.dot(axes[i]));
                let ring = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)];
                let mut face: Vec<_> = ring
                    .iter()
                    .map(|(a, b)| place(out + u * (a * hu) + v * (b * hv)))
                    .collect();
                if s < 0. {
                    face.reverse();
                }
                self.plate(&face, paint);
            }
            // The four cut edges along this axis.
            let long = axes[i] * (half.dot(axes[i]) - cut);
            for (a, b) in [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)] {
                let near = u * (a * half.dot(u)) + v * (b * hv);
                let far = u * (a * hu) + v * (b * half.dot(v));
                let mut face = vec![
                    place(near - long),
                    place(far - long),
                    place(far + long),
                    place(near + long),
                ];
                let n = (face[1] - face[0]).cross(face[2] - face[0]);
                if n.dot(turn * (u * a + v * b)) < 0. {
                    face.reverse();
                }
                self.plate(&face, paint);
            }
        }
        if cut <= 0. {
            return;
        }
        // The cut corners, where three cut edges meet.
        for i in 0..8 {
            let side = |k: usize| if i >> k & 1 == 0 { 1. } else { -1. };
            let sides = DVec3::from_array(std::array::from_fn(side));
            let mut face = axes.map(|a| place(sides * (half - DVec3::splat(cut) + a * cut)));
            if sides.x * sides.y * sides.z < 0. {
                face.reverse();
            }
            self.plate(&face, paint);
        }
    }
    pub fn boxed(&mut self, low: DVec3, high: DVec3, cut: f64, paint: Paint) {
        self.block(
            0.5 * (low + high),
            0.5 * (high - low),
            cut,
            DQuat::IDENTITY,
            paint,
        );
    }
    /// A round bar through points, with flat ends.
    pub fn tube(&mut self, path: &[DVec3], radius: f64, paint: Paint) {
        const ROUND: usize = 10;
        let n = path.len();
        let along = |i: usize| (path[(i + 1).min(n - 1)] - path[i.saturating_sub(1)]).normalize();
        let mut side = along(0).any_orthonormal_vector();
        let rows: Vec<Vec<DVec3>> = (0..n)
            .map(|i| {
                let t = along(i);
                side = (side - t * side.dot(t)).normalize();
                let up = t.cross(side);
                (0..ROUND)
                    .map(|k| {
                        let (s, c) = (TAU * k as f64 / ROUND as f64).sin_cos();
                        path[i] + (side * c + up * s) * radius
                    })
                    .collect()
            })
            .collect();
        self.skin(&rows, true, |_| paint);
        let mut back = rows[0].clone();
        back.reverse();
        self.plate(&back, paint);
        self.plate(&rows[n - 1], paint);
    }
    /// A body turned about an axis: way along it and radius, from its start.
    pub fn turned(&mut self, start: DVec3, axis: DVec3, profile: &[[f64; 2]], paint: Paint) {
        const ROUND: usize = 20;
        let side = axis.any_orthonormal_vector();
        let up = axis.cross(side);
        let rows: Vec<Vec<DVec3>> = profile
            .iter()
            .map(|[way, r]| {
                (0..ROUND)
                    .map(|k| {
                        let (s, c) = (TAU * k as f64 / ROUND as f64).sin_cos();
                        start + axis * *way + (side * c + up * s) * *r
                    })
                    .collect()
            })
            .collect();
        self.skin(&rows, true, |_| paint);
    }
    /// Rounded sections one over the other: middle, half sizes along X and Z,
    /// and how square they are (2 is round).
    /// Supply the sections from bottom to top, at least two of them.
    pub fn stack(&mut self, sections: &[(DVec3, DVec2, f64)], paint: impl Fn(DVec3) -> Paint) {
        const ROUND: usize = 28;
        let rows: Vec<Vec<DVec3>> = sections
            .iter()
            .map(|(c, half, square)| {
                (0..ROUND)
                    .map(|k| {
                        // From above, so that the skin faces outwards.
                        let (s, x) = (-TAU * k as f64 / ROUND as f64).sin_cos();
                        let round = |v: f64| v.abs().powf(2. / square).copysign(v);
                        *c + dvec3(half.x * round(x), 0., half.y * round(s))
                    })
                    .collect()
            })
            .collect();
        self.skin(&rows, true, &paint);
        let top = rows.last().expect("a stack has sections").clone();
        self.plate(&top, paint(top[0]));
        let mut foot = rows[0].clone();
        foot.reverse();
        self.plate(&foot, paint(foot[0]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Each edge of a box belongs to two triangles, which run along it in opposite ways.
    #[test]
    fn a_block_is_closed() {
        let mut s = Shape::default();
        let half = DVec3::new(0.5, 1., 2.);
        s.block(
            DVec3::ONE,
            half,
            0.25,
            DQuat::IDENTITY,
            Paint([1.; 3], 1., 0.),
        );
        let at = |t: u32| s.corners[t as usize].position.map(f32::to_bits);
        let mut edges = std::collections::HashMap::new();
        for t in s.triangles.chunks(3) {
            for k in 0..3 {
                *edges.entry((at(t[k]), at(t[(k + 1) % 3]))).or_insert(0) += 1;
            }
        }
        for ((a, b), n) in &edges {
            assert!(
                *n == 1 && edges.get(&(*b, *a)) == Some(&1),
                "{a:?} to {b:?}"
            );
        }
    }
}
