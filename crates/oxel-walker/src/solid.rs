//! What hits a person on land or in water, in the frame of the hips.
use crate::Person;
use glam::{DMat3, DQuat, DVec3};
use oxel_systems::{
    Body, Push,
    pieces::{Gives, Meets, Piece, Pieces, Shape},
};
use std::sync::LazyLock;

/// Part of a body, so far over the hips and to the left. A chest gives way by a metre for
/// each 26 kN, from memory of tests on the dead by Kroell.
fn part(shape: Shape, above: f64, left: f64) -> Piece {
    Piece::new(shape).at([left, above, 0.]).gives(Gives {
        stiff: 26e3,
        springs: 0.3,
        grip: 0.4,
    })
}
/// Upright and round, so that nobody catches on an edge. The hips are 0.95 m over the
/// soles. What is lower than half a metre their feet step onto, so for bodies they begin
/// there. Nobody can stand on a trunk.
fn upright(low: f64, top: f64) -> Pieces {
    let from = |bottom| {
        let capsule = Shape::Capsule {
            radius: 0.21,
            half: 0.5 * (top - bottom) - 0.21,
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
/// Somebody who fell: head, trunk and both legs. It turns, so it tips off what is narrow.
static LYING: LazyLock<Pieces> = LazyLock::new(|| {
    let long = |radius, half| Shape::Capsule { radius, half };
    Pieces::new([
        part(Shape::ball(0.11), 0.70, 0.),
        part(long(0.15, 0.2), 0.27, 0.),
        part(long(0.08, 0.38), -0.45, 0.1),
        part(long(0.08, 0.38), -0.45, -0.1),
    ])
});
/// On hands and knees, on the way up.
static TUCKED: LazyLock<Pieces> = LazyLock::new(|| Pieces::new([part(Shape::ball(0.2), 0.1, 0.)]));

impl Person {
    /// Mass and shape for one tick of the world's contact solver.
    pub fn solid(&self) -> (Body, Pieces) {
        let who = self;
        let [x, y, z] = who.velocity();
        let mut mobility = [[0.; 6]; 6];
        (0..3).for_each(|i| mobility[i][i] = 1. / who.mass());
        // Only their feet turn them while they stand.
        let (mut turn, mut spin, mut pieces) = ([0., 0., 0., 1.], [0.; 3], &UPRIGHT);
        match who.tumbles() {
            Some((lies, turns)) if !who.rises() => {
                (turn, spin, pieces) = (lies, turns, &LYING);
                let own = DMat3::from_quat(DQuat::from_array(lies));
                let light = DVec3::from_array(who.inertia()).recip();
                let all = own * DMat3::from_diagonal(light) * own.transpose();
                for (i, row) in mobility.iter_mut().skip(3).enumerate() {
                    row[3..].copy_from_slice(&all.row(i).to_array());
                }
            }
            Some(_) => pieces = &TUCKED,
            // They swim as long as they are, but nothing turns them.
            None => {
                if let Some(floats) = who.floats() {
                    (turn, pieces) = (floats, &LYING);
                } else if self.mount.is_some() && self.spring.is_none_or(|s| s.speed > 0.) {
                    pieces = &OVER;
                } else if self.limbs.crouches() > 0.68 {
                    pieces = &LOW;
                }
            }
        }
        let body = Body {
            at: who.hips(),
            turn,
            twist: [x, y, z, spin[0], spin[1], spin[2]],
            mobility,
            free: [0.; 6],
        };
        (body, LazyLock::force(pieces).clone())
    }

    /// Apply the impulse at its height above the hips.
    pub fn hit(&mut self, push: Push) {
        let [x, y, z, a, b, c] = push.six;
        if self.lies() {
            self.strike([x, y, z], [a, b, c]);
        } else {
            let height = (a * z - c * x) / (x * x + z * z).max(1e-9);
            self.shove([x, y, z], height.clamp(-0.9, 0.9));
        }
    }
}
