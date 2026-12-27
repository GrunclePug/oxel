//! A rigid shape's bounds move with it. The camera, each map of the sun and
//! rays need different sets of instances.
use glam::{Mat4, Quat, Vec3, Vec4};

/// A ball around the mesh, in metres. The origin of a part can lie far outside it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ball {
    pub centre: Vec3,
    pub radius: f32,
}

impl Ball {
    pub fn enclosing(points: &[[f32; 3]]) -> Self {
        let Some(first) = points.first() else {
            return Self::default();
        };
        let (mut lo, mut hi) = (Vec3::from(*first), Vec3::from(*first));
        for &p in points {
            lo = lo.min(Vec3::from(p));
            hi = hi.max(Vec3::from(p));
        }
        let centre = (lo + hi) * 0.5;
        let radius = points
            .iter()
            .map(|&p| centre.distance_squared(p.into()))
            .fold(0., f32::max)
            .sqrt();
        Self { centre, radius }
    }

    pub fn placed(&self, turn: Quat, offset: Vec3) -> Self {
        Self {
            centre: turn * self.centre + offset,
            // The shader rotates each vertex. Leave room for rounding in either order.
            radius: self.radius
                + 1e-5 * (1. + self.radius + self.centre.length() + offset.length()),
        }
    }
}

/// Side planes, with distances in metres. Works for both perspective and
/// orthographic projections, including the reversed infinite camera.
pub struct View([Vec4; 4]);

impl View {
    pub fn new(matrix: &Mat4) -> Self {
        let [x, y, w] = [0, 1, 3].map(|i| matrix.row(i));
        Self([w + x, w - x, w - y, w + y].map(|p| p / p.truncate().length()))
    }
    pub fn sees(&self, ball: Ball) -> bool {
        self.0
            .iter()
            .all(|p| p.dot(ball.centre.extend(1.)) >= -ball.radius)
    }
    /// The direction below water has the same azimuth and is steeper.
    /// In a map looking along the sunlight with Y up, water_unbent can
    /// only push a vertex up. Keep casters below the lower edge in this case.
    pub fn lit(&self, ball: Ball, water: bool) -> bool {
        self.0[..if water { 3 } else { 4 }]
            .iter()
            .all(|p| p.dot(ball.centre.extend(1.)) >= -ball.radius)
    }
}

/// Per camera. The world and its simulation are independent of these choices.
#[derive(Clone, Copy, Debug, Default)]
pub struct Culling {
    pub view: bool,
    pub occlusion: bool,
    pub faces: bool,
    pub near_first: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Amount {
    pub pieces: u64,
    pub triangles: u64,
}

impl std::ops::AddAssign for Amount {
    fn add_assign(&mut self, other: Self) {
        self.pieces += other.pieces;
        self.triangles += other.triangles;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub drawn: Amount,
    pub outside: Amount,
    pub hidden: Amount,
    pub enclosed: u64,
}

impl Count {
    pub fn record(&mut self, visible: bool, pieces: u64, triangles: u64) {
        let to = if visible {
            &mut self.drawn
        } else {
            &mut self.outside
        };
        *to += Amount { pieces, triangles };
    }
}

impl std::ops::AddAssign for Count {
    fn add_assign(&mut self, other: Self) {
        self.drawn += other.drawn;
        self.outside += other.outside;
        self.hidden += other.hidden;
        self.enclosed += other.enclosed;
    }
}

/// A submission to two shadow maps counts twice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Visibility {
    pub eye: Count,
    pub shadow: Count,
}

impl std::ops::AddAssign for Visibility {
    fn add_assign(&mut self, other: Self) {
        self.eye += other.eye;
        self.shadow += other.shadow;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_offset_mesh_turns_about_its_origin() {
        let ball = Ball::enclosing(&[[8., 0., 0.], [10., 0., 0.]]);
        let placed = ball.placed(
            Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            -Vec3::Y * 9.,
        );
        let view = View::new(&Mat4::IDENTITY);
        assert!(!view.sees(ball));
        assert!(view.sees(placed));
        assert!(view.sees(Ball {
            centre: Vec3::X * 2.,
            radius: 1.
        }));
    }
    #[test]
    fn a_shadow_can_enter_from_below_under_water() {
        let view = View::new(&Mat4::IDENTITY);
        let rock = Ball {
            centre: Vec3::NEG_Y * 3.,
            radius: 0.5,
        };
        assert!(!view.lit(rock, false));
        assert!(view.lit(rock, true));
        assert!(!view.lit(
            Ball {
                centre: -rock.centre,
                ..rock
            },
            true
        ));
    }
}
