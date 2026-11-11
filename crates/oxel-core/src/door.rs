//! Doors: a leaf turning about a hinge, opening and closing over a few
//! ticks, with an optional timer that closes it again (SPEC 5.22).
//!
//! A [`Door`] is simulation data. It knows where its leaf is at any moment;
//! the physics crate turns that into a collider that swings with it and
//! holds the leaf back when a character stands in its way, and the navmesh
//! crate opens and closes the path through the doorway with it. The game
//! decides who may open a door (a key, a lock) and calls [`Door::toggle`].

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::save::Registry;
use crate::sim::{EntityKey, Sim, TICK_DT};

/// Registers [`Door`] with a save registry, as `"Door"`.
pub fn register(registry: &mut Registry) {
    registry.component::<Door>("Door");
}

/// How close to either end of its swing a door counts as there, so the
/// rounding of adding a tick's share many times can't cost a tick.
const END: f64 = 1e-9;

/// Where a door is in its swing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DoorState {
    /// Shut, the leaf across the doorway.
    Closed,
    /// Swinging open.
    Opening,
    /// Fully open.
    Open,
    /// Swinging shut.
    Closing,
}

/// The line a door's leaf turns about.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hinge {
    /// The foot of the hinge line, in realm coordinates.
    pub pos: DVec3,
    /// Heading of the closed leaf in degrees: the leaf runs from the hinge
    /// along +X turned by this about +Y.
    pub yaw: f64,
    /// Degrees the leaf turns about the hinge when fully open, positive
    /// counter-clockwise seen from above (the same sense as `yaw`), so a
    /// positive swing moves the free edge toward the closed leaf's -Z side.
    pub swing: f64,
}

/// A hinged door. Its leaf is a box `leaf` (width along the closed leaf
/// from the hinge, height, thickness) standing on the hinge's foot.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Door {
    /// The hinge.
    pub hinge: Hinge,
    /// Leaf width, height and thickness in metres.
    pub leaf: DVec3,
    /// Where it is in its swing.
    pub state: DoorState,
    /// How far open, 0 closed to 1 fully open. The leaf's angle eases in
    /// and out of each end ([`Door::angle`]).
    pub open: f64,
    /// Average swing speed in degrees per second. Default 180, so a quarter
    /// turn takes half a second.
    pub swing_speed: f64,
    /// Ticks a fully open door waits before closing by itself; `None` stays open.
    pub auto_close: Option<u32>,
    /// Ticks it has stood fully open.
    pub held: u32,
}

impl Door {
    /// A closed door with the default speed and no auto-close.
    pub fn new(hinge: Hinge, leaf: DVec3) -> Self {
        Self {
            hinge,
            leaf,
            state: DoorState::Closed,
            open: 0.0,
            swing_speed: 180.0,
            auto_close: None,
            held: 0,
        }
    }

    /// The leaf's angle from closed, in degrees: `hinge.swing` times
    /// `open` eased with a smoothstep, so the leaf starts and stops gently.
    pub fn angle(&self) -> f64 {
        let t = self.open.clamp(0.0, 1.0);
        self.hinge.swing * t * t * (3.0 - 2.0 * t)
    }

    /// The closed leaf's rotation.
    pub fn closed_rotation(&self) -> DQuat {
        DQuat::from_rotation_y(self.hinge.yaw.to_radians())
    }

    /// The leaf's rotation now: the model's rotation, about its hinge.
    pub fn rotation(&self) -> DQuat {
        DQuat::from_rotation_y((self.hinge.yaw + self.angle()).to_radians())
    }

    /// The leaf's centre and rotation now, for its collider.
    pub fn leaf_pose(&self) -> (DVec3, DQuat) {
        let rot = self.rotation();
        let centre = self.hinge.pos + rot * DVec3::new(self.leaf.x / 2.0, self.leaf.y / 2.0, 0.0);
        (centre, rot)
    }

    /// The leaf's half extents, for its collider.
    pub fn half_extents(&self) -> DVec3 {
        self.leaf / 2.0
    }

    /// The middle of the doorway on the floor: where the closed leaf's
    /// centre stands.
    pub fn doorway(&self) -> DVec3 {
        self.hinge.pos + self.closed_rotation() * DVec3::new(self.leaf.x / 2.0, 0.0, 0.0)
    }

    /// The horizontal direction across the doorway: the closed leaf's +Z,
    /// the side a positive swing opens away from.
    pub fn across(&self) -> DVec3 {
        self.closed_rotation() * DVec3::Z
    }

    /// Whether a character can go through: the door is fully open.
    pub fn passable(&self) -> bool {
        self.state == DoorState::Open
    }

    /// Starts it opening if it is closed or closing, or closing if it is
    /// open or opening. A door reverses mid-swing from where it is.
    pub fn toggle(&mut self) {
        self.state = match self.state {
            DoorState::Closed | DoorState::Closing => DoorState::Opening,
            DoorState::Open | DoorState::Opening => DoorState::Closing,
        };
        self.held = 0;
    }

    /// The door one tick on: a swinging door moves by its speed and stops
    /// at either end, and an open door with `auto_close` counts toward
    /// closing. [`Door::step`] applies it; the physics crate applies it only
    /// when the leaf's new place is clear.
    pub fn stepped(&self) -> Self {
        let mut d = *self;
        let span = self.hinge.swing.abs();
        let rate = if span > 0.0 {
            self.swing_speed * TICK_DT / span
        } else {
            1.0
        };
        match d.state {
            DoorState::Closed => {}
            DoorState::Opening => {
                d.open += rate;
                if d.open >= 1.0 - END {
                    d.open = 1.0;
                    d.state = DoorState::Open;
                    d.held = 0;
                }
            }
            DoorState::Open => {
                if let Some(wait) = d.auto_close {
                    d.held = d.held.saturating_add(1);
                    if d.held >= wait {
                        d.state = DoorState::Closing;
                        d.held = 0;
                    }
                }
            }
            DoorState::Closing => {
                d.open -= rate;
                if d.open <= END {
                    d.open = 0.0;
                    d.state = DoorState::Closed;
                }
            }
        }
        d
    }

    /// Steps the door one tick ([`Door::stepped`]).
    pub fn step(&mut self) {
        *self = self.stepped();
    }

    /// Whether the leaf moves this tick: it is opening or closing.
    pub fn swinging(&self) -> bool {
        matches!(self.state, DoorState::Opening | DoorState::Closing)
    }

    /// Horizontal distance from `point` to the middle of the doorway, or
    /// `None` when `point` is more than the leaf's height above or below
    /// the doorway's floor.
    pub fn reach(&self, point: DVec3) -> Option<f64> {
        let d = point - self.doorway();
        (d.y.abs() <= self.leaf.y).then(|| libm::hypot(d.x, d.z))
    }
}

/// The door nearest `point` within `range` metres ([`Door::reach`]), the
/// lowest key on a tie: the one an interaction there toggles.
pub fn nearest(sim: &Sim, point: DVec3, range: f64) -> Option<EntityKey> {
    let mut query = sim.world.query::<(&EntityKey, &Door)>();
    let mut best: Option<(f64, EntityKey)> = None;
    for (&key, door) in query.iter() {
        let Some(d) = door.reach(point) else {
            continue;
        };
        if d > range {
            continue;
        }
        if best.is_none_or(|(bd, bk)| d < bd || (d == bd && key < bk)) {
            best = Some((d, key));
        }
    }
    best.map(|(_, k)| k)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn door() -> Door {
        Door::new(
            Hinge {
                pos: DVec3::new(1.0, 0.0, 2.0),
                yaw: 0.0,
                swing: 90.0,
            },
            DVec3::new(1.0, 2.0, 0.1),
        )
    }

    #[test]
    fn a_door_swings_open_smoothly_and_stops() {
        let mut d = door();
        d.toggle();
        assert_eq!(d.state, DoorState::Opening);
        // 90 degrees at 180 per second: 30 ticks.
        let mut angles = vec![d.angle()];
        for _ in 0..30 {
            d.step();
            angles.push(d.angle());
        }
        assert_eq!(d.state, DoorState::Open);
        assert_eq!(d.angle(), 90.0);
        // It never jumps: no tick turns it more than twice the average.
        let steps: Vec<f64> = angles.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(
            steps.iter().all(|&s| (0.0..=2.0 * 3.0 + 1e-9).contains(&s)),
            "{steps:?}"
        );
        // It eases in and out: slow at the ends, fast in the middle.
        assert!(
            steps[0] < 1.0 && steps[29] < 1.0 && steps[15] > 3.0,
            "{steps:?}"
        );
        // Halfway through, it is halfway open.
        assert!((angles[15] - 45.0).abs() < 1e-9, "{}", angles[15]);
    }

    #[test]
    fn a_door_closes_and_reverses_mid_swing() {
        let mut d = door();
        d.toggle();
        for _ in 0..10 {
            d.step();
        }
        let part = d.open;
        d.toggle();
        assert_eq!(d.state, DoorState::Closing);
        d.step();
        assert!(d.open < part);
        for _ in 0..30 {
            d.step();
        }
        assert_eq!(d.state, DoorState::Closed);
        assert_eq!(d.open, 0.0);
        assert_eq!(d.angle(), 0.0);
    }

    #[test]
    fn auto_close_waits_then_closes() {
        let mut d = Door {
            auto_close: Some(5),
            ..door()
        };
        d.toggle();
        for _ in 0..30 {
            d.step();
        }
        assert_eq!(d.state, DoorState::Open);
        for _ in 0..4 {
            d.step();
            assert_eq!(d.state, DoorState::Open);
        }
        d.step();
        assert_eq!(d.state, DoorState::Closing);
        let never = door();
        let mut open = Door {
            state: DoorState::Open,
            open: 1.0,
            ..never
        };
        for _ in 0..1000 {
            open.step();
        }
        assert_eq!(open.state, DoorState::Open);
    }

    #[test]
    fn the_leaf_turns_about_its_hinge() {
        let mut d = door();
        let (c, _) = d.leaf_pose();
        assert!((c - DVec3::new(1.5, 1.0, 2.0)).length() < 1e-12, "{c}");
        assert!((d.doorway() - DVec3::new(1.5, 0.0, 2.0)).length() < 1e-12);
        d.state = DoorState::Open;
        d.open = 1.0;
        // A positive quarter turn swings the free edge toward -Z.
        let (c, _) = d.leaf_pose();
        assert!((c - DVec3::new(1.0, 1.0, 1.5)).length() < 1e-12, "{c}");
        // The doorway doesn't move with the leaf.
        assert!((d.doorway() - DVec3::new(1.5, 0.0, 2.0)).length() < 1e-12);
    }

    #[test]
    fn the_nearest_door_in_range_is_chosen() {
        let mut sim = Sim::new(0);
        let (_, far) = sim.spawn((door(),));
        let near_door = Door {
            hinge: Hinge {
                pos: DVec3::new(4.0, 0.0, 2.0),
                ..door().hinge
            },
            ..door()
        };
        let (_, near) = sim.spawn((near_door,));
        let p = DVec3::new(4.5, 1.0, 3.0);
        assert_eq!(nearest(&sim, p, 2.0), Some(near));
        assert_eq!(nearest(&sim, DVec3::new(1.5, 1.0, 3.0), 2.0), Some(far));
        assert_eq!(nearest(&sim, DVec3::new(20.0, 0.0, 0.0), 2.0), None);
        // Above the leaf's height: out of reach.
        assert_eq!(nearest(&sim, DVec3::new(4.5, 5.0, 2.0), 2.0), None);
    }
}
