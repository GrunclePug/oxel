//! Walking, running, jumping and grounding on Oxel physics. Enable `swim` for water movement.

pub mod jump;
#[cfg(feature = "swim")]
mod swim;
mod walker;

#[cfg(feature = "swim")]
pub use swim::{Stroke, Swimmer, Swims, WaterMode};
pub use walker::{Gait, Gaits, Stride, Walker};

use oxel_core::{EntityKey, Registry, TICK_DT, glam::DVec3};
use oxel_physics::{Capsule, CreatureEnvelope, Envelope, GRAVITY, HitFilter, Physics, Probe};

/// Registers the enabled character components under their stable save names.
pub fn register(registry: &mut Registry) {
    registry
        .component::<Character>("Character")
        .component::<Walker>("Walker");
    #[cfg(feature = "swim")]
    registry.component::<Swimmer>("Swimmer");
}

/// A walking character: a capsule with feet, falling under gravity.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Character {
    /// Its shape.
    pub capsule: Capsule,
    /// Where its feet are.
    pub feet: DVec3,
    /// Vertical speed in m/s (negative is falling).
    pub fall: f64,
    /// Standing on something after the last step.
    pub grounded: bool,
}

impl Character {
    /// A character standing (or about to fall) at `feet`.
    pub fn new(capsule: Capsule, feet: DVec3) -> Self {
        Self {
            capsule,
            feet,
            fall: 0.0,
            grounded: false,
        }
    }

    /// Steps one tick: walks by `walk` (metres this tick, horizontal), falling
    /// under gravity while in the air. Steps up ledges and stays on the ground
    /// going down slopes and stairs.
    pub fn step(&mut self, physics: &mut Physics, walk: DVec3) {
        // On the ground the controller's snap holds the feet down; in the air
        // gravity accumulates.
        self.fall = if self.grounded {
            0.0
        } else {
            self.fall - GRAVITY * TICK_DT
        };
        let desired = DVec3::new(walk.x, self.fall * TICK_DT, walk.z);
        let moved = physics.move_character(self.capsule, self.feet, desired);
        self.feet = moved.feet;
        self.grounded = moved.grounded;
    }
}

impl Character {
    /// Places this character's hit capsule, under `key`, where its body is now.
    pub fn place_hit_capsule(&self, physics: &mut Physics, key: EntityKey) {
        physics.set_hit_capsule(key, self.capsule, self.feet);
    }
}
