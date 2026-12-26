//! What of a ship is solid: whatever one sees of it from outside.
use glam::DVec3;
use oxel_ground::systems::pieces::{Piece, Pieces, Shape};
use oxel_space::{Form, Kind, Set, Ship, Shown};
use std::f64::consts::TAU;

/// Metres that its middle of mass may move before its form follows. It creeps with
/// every kilogram that burns, and whoever runs into a ship cannot tell.
const CREEPS: f64 = 0.15;

/// The middle of mass that its pieces are told from, off by half of [`CREEPS`] at most.
fn middle(ship: &Ship) -> DVec3 {
    (ship.weighed.centre / CREEPS).round() * CREEPS
}
/// To a centimetre where its feet and its ramp are.
fn moved(ship: &Ship) -> impl Iterator<Item = i64> + '_ {
    // The far edge of the ramp goes about 5 m.
    ship.legs
        .iter()
        .map(|l| ship.foot(l).y)
        .chain([5. * ship.ramp[0]])
        .map(|m| (100. * m).round() as i64)
}

/// The form of one ship, made anew only when it has changed.
#[derive(Default)]
pub struct Kept {
    pieces: Option<Pieces>,
    /// What it follows from: the parts that it still had, where what moves was, and
    /// its middle of mass.
    has: Vec<bool>,
    moved: Vec<i64>,
    middle: DVec3,
}
impl Kept {
    pub fn of(&mut self, ship: &Ship) -> Pieces {
        let middle = middle(ship);
        let same = self.middle == middle
            && self.has == ship.has
            && self.moved.iter().copied().eq(moved(ship));
        if let Some(pieces) = self.pieces.as_ref().filter(|_| same) {
            return pieces.clone();
        }
        self.has.clone_from(&ship.has);
        self.moved.clear();
        self.moved.extend(moved(ship));
        self.middle = middle;
        self.pieces.insert(solid(ship)).clone()
    }
}

/// From about its middle of mass, see [`middle`].
fn solid(ship: &Ship) -> Pieces {
    let (seen, middle) = (ship.shown(), middle(ship));
    let outside = |one: &&Shown| {
        // Nothing of note hangs on a thruster of the size of a fist, or on what holds it.
        let part = &ship.design.parts[one.part];
        let small =
            part.name == "jets" || matches!(part.kind, Kind::Motor(m) if m.set == Set::Jets);
        // Tanks, cargo and cabin are behind walls, as long as these are there.
        let behind = |wall: &Shown| match wall.form {
            Form::Box(half) => {
                let from = wall.turn.inverse() * (one.at - wall.at);
                wall.form.volume() > one.form.volume() && from.abs().cmple(half).all()
            }
            _ => false,
        };
        !small && !seen.iter().any(behind)
    };
    let piece = |one: &Shown| {
        let form = match (ship.design.parts[one.part].kind, one.form) {
            // A bell as wide as its rim all the way: nothing gets at its throat.
            (Kind::Motor(_), Form::Round { below, above, half }) => {
                Form::tube(below.max(above), half)
            }
            (_, form) => form,
        };
        Piece::new(shape(form))
            .at((one.at - middle).to_array())
            .turned(one.turn.to_array())
    };
    Pieces::new(seen.iter().filter(outside).map(piece))
}

fn shape(form: Form) -> Shape {
    let hull = |points: Vec<DVec3>| Shape::Hull {
        points: points.into_iter().map(|p| p.to_array()).collect(),
    };
    match form {
        Form::Box(half) => Shape::cuboid(half.to_array()),
        Form::Ball(radius) => Shape::ball(radius),
        Form::Round { below, above, half } if (below - above).abs() < 0.05 * below => {
            Shape::Cylinder {
                radius: below,
                half,
            }
        }
        Form::Round { below, above, half } => {
            let ring = |radius: f64, y: f64| {
                (0..12).map(move |k| {
                    let (sin, cos) = (TAU * f64::from(k) / 12.).sin_cos();
                    DVec3::new(radius * cos, y, radius * sin)
                })
            };
            hull(ring(below, -half).chain(ring(above, half)).collect())
        }
        // The middle of its mass is a quarter of the way up.
        Form::Roof(half) => {
            let corner = |x: f64, z: f64| half * DVec3::new(x, -0.5, z);
            hull(vec![
                corner(1., 1.),
                corner(-1., 1.),
                corner(1., -1.),
                corner(-1., -1.),
                1.5 * half.y * DVec3::Y,
            ])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_space::Design;
    use std::sync::Arc;

    /// The walls hide what is on board, and once they have torn off it shows.
    #[test]
    fn what_one_sees_of_a_ship_is_solid() {
        let mut ship = Ship::new(Arc::new(Design::lander()));
        let names =
            |ship: &Ship| -> Vec<Shape> { solid(ship).iter().map(|p| p.shape.clone()).collect() };
        let whole = names(&ship);
        let tank = Shape::Cylinder {
            radius: 1.2,
            half: 2.13,
        };
        // Frame, walls, 8 engines, 4 legs with their feet, the ramp and the ladder.
        assert!(whole.len() == 20 && !whole.contains(&tank), "{whole:?}");
        let mut kept = Kept::default();
        let first = kept.of(&ship);
        assert!(first == kept.of(&ship));
        let walls = ship
            .design
            .parts
            .iter()
            .position(|p| p.name == "walls")
            .unwrap();
        ship.cut(walls);
        assert!(names(&ship).contains(&tank));
        assert!(first != kept.of(&ship));
    }

    /// Fuel that burns moves its middle a little all the time, and its feet matter at once.
    #[test]
    fn its_form_is_made_anew_only_for_what_one_would_notice() {
        let mut ship = Ship::new(Arc::new(Design::lander()));
        ship.weighed.centre = DVec3::Y * 20. * CREEPS;
        let mut kept = Kept::default();
        let first = kept.of(&ship);
        ship.weighed.centre.y += 0.4 * CREEPS;
        assert!(first == kept.of(&ship));
        ship.weighed.centre.y += 0.2 * CREEPS;
        let second = kept.of(&ship);
        assert!(first != second);
        ship.legs[0].out = 0.9;
        assert!(second != kept.of(&ship));
    }
}
