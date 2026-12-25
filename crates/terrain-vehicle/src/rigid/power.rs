//! The pickup's petrol engine and gearbox from `terrain-burn`: 4.3 L, six gears
//! and a converter.
use super::dynamics::{Constraint, Motion};
use super::{Controls, CORNER_WEIGHT, RADIUS, TYRE_STIFFNESS};
use std::sync::{Arc, LazyLock};
use terrain_burn::gas::Gas;
use terrain_burn::gears::{Drive, Gears, Lever, Pull};
use terrain_burn::piston::Make;
use terrain_systems::Air;

/// Speed of the wheels in rad/s from which the engine gets no more petrol: 100 mph
/// on the squeezed tyre, as in a Chevrolet Colorado (Car and Driver, test of 2017).
const GOVERNED: f64 = 44.7 / (RADIUS - CORNER_WEIGHT / TYRE_STIFFNESS);

#[derive(Clone, Debug)]
pub struct Power {
    pub make: Arc<Make>,
    pub gears: Arc<Gears>,
    /// The engine as it stands: `drive.crank` in rad/s, `drive.gear`, and what it
    /// burns under `drive.made`.
    pub drive: Drive,
    pull: Pull,
}
impl PartialEq for Power {
    fn eq(&self, o: &Self) -> bool {
        (self.drive, self.pull) == (o.drive, o.pull)
            && Arc::ptr_eq(&self.make, &o.make)
            && Arc::ptr_eq(&self.gears, &o.gears)
    }
}
impl Power {
    /// Warm and at idle.
    pub fn new(air: Air) -> Self {
        static SHOP: LazyLock<(Arc<Make>, Arc<Gears>)> = LazyLock::new(|| {
            let make = Make::v6(&Gas::nasa());
            let gears = Gears::six(make.limit);
            (Arc::new(make), Arc::new(gears))
        });
        let (make, gears) = SHOP.clone();
        Self {
            drive: Drive::running(&make, air),
            make,
            gears,
            pull: Pull::default(),
        }
    }
    /// One step with the driven wheels at a mean speed in rad/s. Without the pedal
    /// a gear stays in as long as the wheels turn the engine. Then it lets go, for
    /// nobody holds the brake of a car that creeps.
    pub(super) fn step(&mut self, input: Controls, air: Air, wheels: f64, dt: f64) {
        let asked = if input.brake {
            0.
        } else {
            input.throttle.clamp(-1., 1.)
        };
        let sign = if asked == 0. {
            f64::from(self.drive.gear)
        } else {
            asked
        };
        let lever = match sign {
            s if s > 0. => Lever::Drive,
            s if s < 0. => Lever::Reverse,
            _ => Lever::Neutral,
        };
        let gas = asked.abs() * (GOVERNED - wheels.abs()).clamp(0., 1.);
        self.pull = self.drive.step(
            &self.make,
            &self.gears,
            lever,
            gas,
            true,
            input.low_gear,
            air,
            wheels,
            dt,
        );
        if asked == 0. && self.pull.torque * sign > 0. {
            self.pull = Pull::default();
            self.drive.gear = 0;
        }
    }
    /// The impulse on the shaft at the speed that it leaves the step with.
    pub(super) fn solve(&self, c: &mut Constraint, m: &mut Motion, h: f64) {
        let free = c.speed(m) - c.impulse * c.k;
        c.set(
            m,
            h * self.pull.torque(free) / (1. - h * self.pull.slope * c.k),
        );
    }
}
