//! What hits a person on land or in water, in the frame of the hips.
use crate::Person;
use oxel_systems::{
    Body, Push,
    pieces::{Gives, Meets, Piece, Pieces, Shape},
};
use std::sync::LazyLock;

/// Part of a body, so far over the hips and to the left. A chest gives way by a metre for
/// each 26 kN, from memory of tests on the dead by Kroell.
pub(crate) fn part(shape: Shape, above: f64, left: f64) -> Piece {
    Piece::new(shape).at([left, above, 0.]).gives(Gives {
        stiff: 26e3,
        springs: 0.3,
        grip: 0.4,
    })
}
/// Half as wide as somebody is who stands there.
pub(crate) const GIRTH: f64 = 0.21;
/// Upright and round, so that nobody catches on an edge. The hips are 0.95 m over the
/// soles. What is lower than half a metre their feet step onto, so for bodies they begin
/// there. Nobody can stand on a trunk.
fn upright(low: f64, top: f64) -> Pieces {
    let from = |bottom| {
        let capsule = Shape::Capsule {
            radius: GIRTH,
            half: 0.5 * (top - bottom) - GIRTH,
        };
        part(capsule, 0.5 * (top + bottom), 0.)
    };
    Pieces::new([
        from(low).meets(Meets::BODIES),
        from(-0.85).meets(Meets::TRUNKS.and(Meets::GRAINS)),
    ])
}
static UPRIGHT: LazyLock<Pieces> = LazyLock::new(|| upright(-0.45, 0.8));
// The spine bends too, and on a high step the knees come up beside the trunk.
static LOW: LazyLock<Pieces> = LazyLock::new(|| upright(-0.45, 0.69));
static OVER: LazyLock<Pieces> = LazyLock::new(|| upright(-0.21, 0.72));
/// The extent of the head, trunk and legs when swimming.
static LYING: LazyLock<Pieces> = LazyLock::new(|| {
    let long = |radius, half| Shape::Capsule { radius, half };
    Pieces::new([
        part(Shape::ball(0.11), 0.70, 0.),
        part(long(0.15, 0.2), 0.27, 0.),
        part(long(0.08, 0.38), -0.45, 0.1),
        part(long(0.08, 0.38), -0.45, -0.1),
    ])
});

impl Person {
    /// Mass and shape for one tick of the world's contact solver.
    pub fn solid(&self) -> (Body, Pieces) {
        if let Some(falling) = self.falling_solid() {
            return falling;
        }
        let who = self;
        let [x, y, z] = who.velocity();
        let mut mobility = [[0.; 6]; 6];
        (0..3).for_each(|i| mobility[i][i] = 1. / who.mass());
        let mut turn = [0., 0., 0., 1.];
        let pieces = if let Some(floats) = who.floats() {
            turn = floats;
            &LYING
        } else if self.mount.is_some() && self.spring.is_none_or(|s| s.speed > 0.) {
            &OVER
        } else if self.limbs.crouches() > 0.68 {
            &LOW
        } else {
            &UPRIGHT
        };
        let body = Body {
            at: who.hips(),
            turn,
            twist: [x, y, z, 0., 0., 0.],
            mobility,
            free: [0.; 6],
        };
        (body, LazyLock::force(pieces).clone())
    }

    /// Apply the impulse at its height above the hips.
    pub fn hit(&mut self, push: Push) {
        let [x, y, z, a, b, c] = push.six;
        let height = ((a * z - c * x) / (x * x + z * z).max(1e-9)).clamp(-0.9, 0.9);
        if !self.lies() {
            self.knock([x, y, z], [a, b, c], height);
        } else if !(self.stands() && self.keeps_footing([x, y, z], height)) {
            self.world_hit([x, y, z], [a, b, c]);
        }
    }
}
