//! What of a ship is solid: whatever one sees of it from outside.
use crate::craft::bumps::Hull;
use glam::DVec3;
use std::{f64::consts::TAU, sync::Arc};
use terrain_bodies::{Part, Shape, Solid};
use terrain_plants::around::Shape as Bark;
use terrain_space::{Form, Kind, Set, Ship, Shown};

/// What its form follows from: the parts that it still has, and to a centimetre
/// where its feet, its ramp and its middle of mass are.
#[derive(PartialEq)]
struct Stance {
    has: Vec<bool>,
    moved: Vec<i64>,
}
impl Stance {
    fn of(ship: &Ship) -> Self {
        // The far edge of the ramp goes about 5 m.
        let moved = ship
            .legs
            .iter()
            .map(|l| ship.foot(l).y)
            .chain([5. * ship.ramp[0]])
            .chain(ship.weighed.centre.to_array());
        Self {
            has: ship.has.clone(),
            moved: moved.map(|m| (100. * m).round() as i64).collect(),
        }
    }
}

/// The form of one ship, made anew only when it has changed.
#[derive(Default)]
pub struct Kept(Option<(Stance, Arc<Hull>)>);
impl Kept {
    pub fn of(&mut self, ship: &Ship) -> Arc<Hull> {
        let now = Stance::of(ship);
        if let Some((_, hull)) = self.0.as_ref().filter(|(was, _)| *was == now) {
            return hull.clone();
        }
        let hull = Arc::new(Hull::new(solid(ship), Bark::hard));
        self.0 = Some((now, hull.clone()));
        hull
    }
}

/// From its middle of mass.
fn solid(ship: &Ship) -> Solid {
    let seen = ship.shown();
    let outside = |one: &&Shown| {
        // Nothing of note hangs on a thruster of the size of a fist.
        let small =
            matches!(ship.design.parts[one.part].kind, Kind::Motor(m) if m.set == Set::Jets);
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
    let part = |one: &Shown| {
        Part::new(shape(one.form), 1.)
            .at((one.at - ship.weighed.centre).to_array())
            .turned(one.turn.to_array())
    };
    Solid::of(seen.iter().filter(outside).map(part))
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
    use terrain_space::Design;

    /// The walls hide what is on board, and once they have torn off it shows.
    #[test]
    fn what_one_sees_of_a_ship_is_solid() {
        let mut ship = Ship::new(Arc::new(Design::lander()));
        let names = |ship: &Ship| -> Vec<Shape> {
            solid(ship).parts.into_iter().map(|p| p.shape).collect()
        };
        let whole = names(&ship);
        let tank = Shape::Cylinder {
            radius: 1.2,
            half: 2.13,
        };
        // Frame, walls, 8 engines, 4 legs with their feet, the ramp and the ladder.
        assert!(whole.len() == 20 && !whole.contains(&tank), "{whole:?}");
        let mut kept = Kept::default();
        let first = kept.of(&ship);
        assert!(Arc::ptr_eq(&first, &kept.of(&ship)));
        let walls = ship
            .design
            .parts
            .iter()
            .position(|p| p.name == "walls")
            .unwrap();
        ship.cut(walls);
        assert!(names(&ship).contains(&tank));
        assert!(!Arc::ptr_eq(&first, &kept.of(&ship)));
    }
}
