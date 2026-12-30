//! Mass, middle and inertia of bodies of several parts. The engine has sums of its own, but
//! looks for their axes with a tolerance in kg² m⁴. It mixes up those of what weighs some
//! grams, and those of round bodies at any size.
use rapier3d_f64::{
    math::{Matrix, Rotation, Vector},
    prelude::{MassProperties, SharedShape},
};

/// kg, m and kg m² about the middle of mass.
#[derive(Clone, Copy)]
pub(crate) struct Weight {
    pub mass: f64,
    pub middle: Vector,
    pub inertia: Matrix,
}
/// What `mass` at `off` has about here, kg m².
fn away(mass: f64, off: Vector) -> Matrix {
    (Matrix::from_diagonal(Vector::splat(off.dot(off))) - outer(off, off)) * mass
}
fn outer(a: Vector, b: Vector) -> Matrix {
    Matrix::from_cols(a * b.x, a * b.y, a * b.z)
}

impl Weight {
    pub fn of(shape: &SharedShape, density: f64) -> Self {
        let Some(hull) = shape.as_convex_polyhedron() else {
            // Known for each of these about its own axes.
            let all = shape.mass_properties(density);
            let inertia = Matrix::from_diagonal(all.principal_inertia());
            return Self {
                mass: all.mass(),
                middle: all.local_com,
                inertia,
            };
        };
        // Pyramids from one corner to each side.
        let (corners, sides) = hull.to_trimesh();
        let (mut volume, mut first, mut second) = (0., Vector::ZERO, Matrix::ZERO);
        for side in sides {
            let [a, b, c] = side.map(|k| corners[k as usize] - corners[0]);
            let (det, all) = (a.dot(b.cross(c)), a + b + c);
            volume += det / 6.;
            first += all * (det / 24.);
            second += (outer(all, all) + outer(a, a) + outer(b, b) + outer(c, c)) * (det / 120.);
        }
        let middle = first / volume;
        let second = (second - outer(middle, middle) * volume) * density;
        let trace = second.x_axis.x + second.y_axis.y + second.z_axis.z;
        Self {
            mass: volume * density,
            middle: corners[0] + middle,
            inertia: Matrix::from_diagonal(Vector::splat(trace)) - second,
        }
    }
    /// Extra mass sticking to a body, about the origin and in the axes of its solid.
    pub fn from_load(kg: f64, first: [f64; 3], second: [f64; 6]) -> Option<Self> {
        if kg <= 0. || !kg.is_finite() {
            return None;
        }
        let middle = Vector::from_array(first) / kg;
        let [xx, yy, zz, xy, yz, zx] = second;
        let s = Matrix::from_cols_array_2d(&[[xx, xy, zx], [xy, yy, yz], [zx, yz, zz]]);
        let cm = s - outer(middle, middle) * kg;
        let trace = (cm.x_axis.x + cm.y_axis.y + cm.z_axis.z).max(0.);
        let mut inertia = Matrix::from_diagonal(Vector::splat(trace)) - cm;
        for (i, col) in [
            &mut inertia.x_axis.x,
            &mut inertia.y_axis.y,
            &mut inertia.z_axis.z,
        ]
        .into_iter()
        .enumerate()
        {
            let _ = i;
            *col = col.max(0.);
        }
        Some(Self {
            mass: kg,
            middle,
            inertia,
        })
    }
    pub fn moved(self, at: Vector, turn: Rotation) -> Self {
        let axes = Matrix::from_quat(turn);
        Self {
            middle: at + turn * self.middle,
            inertia: axes * self.inertia * axes.transpose(),
            ..self
        }
    }
    pub fn sum(parts: &[Self]) -> Self {
        let mass: f64 = parts.iter().map(|p| p.mass).sum();
        // From one of them, or bodies far from their origin lose digits.
        let from = parts.first().map_or(Vector::ZERO, |p| p.middle);
        let middle = from
            + parts
                .iter()
                .map(|p| (p.middle - from) * p.mass)
                .sum::<Vector>()
                / mass;
        let inertia = parts
            .iter()
            .map(|p| p.inertia + away(p.mass, p.middle - middle))
            .fold(Matrix::ZERO, |a, b| a + b);
        Self {
            mass,
            middle,
            inertia,
        }
    }
    pub fn engine(&self) -> MassProperties {
        let (moments, frame) = axes(self.inertia);
        MassProperties::with_principal_inertia_frame(self.middle, self.mass, moments, frame)
    }
}
/// The moments of a symmetric matrix and how the axes lie about which it has them: turned
/// about one axis after the other until nothing is left beside the diagonal (Jacobi).
fn axes(of: Matrix) -> (Vector, Rotation) {
    let mut m = of.to_cols_array_2d();
    let mut turned = Matrix::IDENTITY;
    for (i, j) in [(0, 1), (0, 2), (1, 2)].into_iter().cycle().take(30) {
        // Less than that is rounding, whatever the body weighs.
        let least = f64::EPSILON * (m[i][i] * m[j][j]).abs().sqrt();
        if m[i][j].abs() <= least {
            continue;
        }
        let slope = (m[j][j] - m[i][i]) / (2. * m[i][j]);
        let tan = slope.signum() / (slope.abs() + (slope * slope + 1.).sqrt());
        let cos = 1. / (tan * tan + 1.).sqrt();
        let mut turn = Matrix::IDENTITY.to_cols_array_2d();
        (turn[i][i], turn[j][j], turn[i][j], turn[j][i]) = (cos, cos, -tan * cos, tan * cos);
        let turn = Matrix::from_cols_array_2d(&turn);
        m = (turn.transpose() * Matrix::from_cols_array_2d(&m) * turn).to_cols_array_2d();
        turned *= turn;
    }
    (
        Vector::new(m[0][0], m[1][1], m[2][2]),
        Rotation::from_mat3(&turned).normalize(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Largest difference over the largest entry, once the engine has it.
    fn off(got: &MassProperties, want: Matrix) -> f64 {
        let (got, want) = (
            got.reconstruct_inertia_matrix().to_cols_array(),
            want.to_cols_array(),
        );
        let most = want.iter().fold(0f64, |a, b| a.max(b.abs()));
        got.iter()
            .zip(want)
            .map(|(a, b)| (a - b).abs() / most)
            .fold(0., f64::max)
    }
    fn turns() -> impl Iterator<Item = Rotation> {
        let half = std::f64::consts::FRAC_PI_2;
        let axes = [
            Vector::X,
            Vector::Y,
            Vector::Z,
            Vector::new(1., 1., 0.),
            Vector::new(1., -2., 3.),
        ];
        axes.into_iter().flat_map(move |a| {
            [0., 0.5, 0.7, 1.].map(|t| Rotation::from_axis_angle(a.normalize(), t * half))
        })
    }
    /// A wheel with its hub, kg m² by hand: round bodies have two equal moments, and there
    /// the engine takes any axis for one of them. From 40 cm down to 0.4 mm, turned, and far
    /// from where it is told from.
    #[test]
    fn a_wheel_with_a_hub_is_what_it_is_by_hand() {
        let rod = |r: f64, h: f64, dense: f64| {
            let m = std::f64::consts::PI * r * r * 2. * h * dense;
            let across = m * (3. * r * r + 4. * h * h) / 12.;
            Vector::new(across, 0.5 * m * r * r, across)
        };
        for size in [1., 0.1, 0.01, 1e-3] {
            let (r, h) = (0.2 * size, 0.05 * size);
            let wheel = Weight::of(&SharedShape::cylinder(h, r), 1100.);
            let hub = Weight::of(&SharedShape::cylinder(2. * h, 0.3 * r), 7800.);
            let by_hand = Matrix::from_diagonal(rod(r, h, 1100.) + rod(0.3 * r, 2. * h, 7800.));
            for (turn, far) in turns().flat_map(|t| [0., 10., 100.].map(|f| (t, f))) {
                let at = Vector::new(far, -far, 0.5 * far);
                let all = Weight::sum(&[wheel.moved(at, turn), hub.moved(at, turn)]).engine();
                let axes = Matrix::from_quat(turn);
                // How far two places can be told apart so far away.
                let apart = (far * 1e-15 / size).max(1e-15);
                let off = off(&all, axes * by_hand * axes.transpose());
                assert!(off < 1e3 * apart, "{size} m, {far} m away, {turn}: {off}");
            }
        }
    }
    /// A block as a hull, and one cut into two that are turned as one.
    #[test]
    fn a_hull_and_two_halves_are_the_block_that_they_make() {
        let half = Vector::new(0.3, 0.12, 0.2);
        for size in [1., 0.1, 0.01, 1e-3] {
            let h = half * size;
            let block = Weight::of(&SharedShape::cuboid(h.x, h.y, h.z), 2600.);
            let corners: Vec<Vector> = (0..8)
                .map(|k| {
                    h * Vector::from_array([1, 2, 4].map(|bit| if k & bit > 0 { 1. } else { -1. }))
                })
                .collect();
            let hull = Weight::of(&SharedShape::convex_hull(&corners).unwrap(), 2600.);
            let piece = Weight::of(&SharedShape::cuboid(0.5 * h.x, h.y, h.z), 2600.);
            for turn in turns() {
                let axes = Matrix::from_quat(turn);
                let want = axes * block.inertia * axes.transpose();
                let ends =
                    [-0.5, 0.5].map(|s| piece.moved(turn * Vector::new(s * h.x, 0., 0.), turn));
                for (name, got) in [
                    ("hull", hull.moved(Vector::ZERO, turn)),
                    ("halves", Weight::sum(&ends)),
                ] {
                    let all = got.engine();
                    assert!(
                        (all.mass() / block.mass - 1.).abs() < 1e-12,
                        "{name} {} kg",
                        all.mass()
                    );
                    let off = off(&all, want);
                    assert!(off < 1e-12, "{name} of {size} m, {turn}: {off}");
                }
            }
        }
    }
}
