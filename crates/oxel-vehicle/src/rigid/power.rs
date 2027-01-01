//! The engine and the gearbox of a build, from `oxel_vehicle::burn`, as they run.
use super::Controls;
use super::dynamics::Constraint;
use super::dynamics::Motion;
use crate::build::Build;
use crate::burn::gears::{Drive, Feel, Gears, Lever, Pull};
use crate::burn::piston::Make;
use oxel_systems::Air;
use std::sync::Arc;

/// Below this an engine that is off no longer gets over its next compression, as
/// a share of its idle speed.
const COMPRESSES: f64 = 0.25;

/// Estimated free space below the air filter, m³. Once it fills, the
/// engine stays off until this pocket drains.
const SUMP: f64 = 0.45e-3;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
enum Intake {
    Breathing,
    Submerged,
    Draining,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Power {
    pub make: Arc<Make>,
    pub gears: Arc<Gears>,
    /// The engine as it stands: `drive.crank` in rad/s, `drive.gear`, and what it
    /// burns under `drive.made`.
    pub drive: Drive,
    /// Speed of the wheels in rad/s from which the engine gets no more fuel.
    governed: f64,
    /// And up to which the low range goes in.
    creeps: f64,
    /// The low range is in.
    low: bool,
    /// Water held below the air filter, m³.
    water: f64,
    intake: Intake,
    pub(super) pull: Pull,
    /// Total mass of fuel burned since starting this engine, kg.
    pub fuel_kg: f64,
    /// Speed of the driven wheels in the last step, rad/s.
    turned: f64,
}
/// What a step of the engine finds around it.
#[derive(Clone, Copy, Default)]
pub(super) struct Around {
    pub air: Air,
    /// Water entering the air box, m³/s.
    pub intake_flow: f64,
    /// A motorcycle has no reverse gear. The rider pushes it in neutral.
    pub walking_back: bool,
    /// Mean speed of the driven wheels, rad/s.
    pub wheels: f64,
    /// See [`Aids::dries`](crate::build::Aids::dries).
    pub dries: f64,
    pub idle_release: f64,
    /// The share of the pedal by which the gears change.
    pub unhurried: f64,
    /// The share of the pedal let through by traction control, and
    /// N m on the wheels up to which it lets the clutch bite.
    pub eases: f64,
    pub bears: f64,
    /// On a motorcycle the rider shifts by the speed the rear wheel
    /// would have if it rolled, rad/s.
    pub rider_roll: Option<f64>,
    /// See [`Feel::keeps`].
    pub keeps: bool,
}
impl PartialEq for Power {
    fn eq(&self, o: &Self) -> bool {
        (self.drive, self.pull, self.governed) == (o.drive, o.pull, o.governed)
            && (self.low, self.water, self.intake) == (o.low, o.water, o.intake)
            && self.fuel_kg == o.fuel_kg
            && Arc::ptr_eq(&self.make, &o.make)
            && Arc::ptr_eq(&self.gears, &o.gears)
    }
}
impl Power {
    /// Its wheels have been stopped from outside.
    pub(super) fn stands(&mut self) {
        self.turned = 0.;
    }
    /// Nobody waits for the last turns of an engine that is off.
    pub fn stop(&mut self) {
        self.drive.crank = 0.;
        self.drive.motor.fires = false;
        self.drive.made = Default::default();
        self.pull = Pull::default();
    }
    /// Warm and at idle.
    pub fn new(build: &Build, air: Air) -> Self {
        let [governed, creeps] = limits(build);
        Self {
            drive: Drive::running(&build.engine, air),
            make: build.engine.clone(),
            gears: build.gears.clone(),
            governed,
            creeps,
            low: false,
            water: 0.,
            intake: Intake::Breathing,
            pull: Pull::default(),
            fuel_kg: 0.,
            turned: 0.,
        }
    }
    /// Run on with the engine and the gears of another build.
    pub(super) fn refit(&mut self, build: &Build) {
        self.drive.refit(&build.gears);
        (self.make, self.gears) = (build.engine.clone(), build.gears.clone());
        [self.governed, self.creeps] = limits(build);
    }
    /// The low range is in, which takes a stand or nearly one.
    pub fn is_low(&self) -> bool {
        self.low
    }
    /// N m of the engine on all driven wheels together.
    pub fn pulls(&self) -> f64 {
        self.pull.torque
    }
    /// It drew water and stands.
    pub fn drowned(&self) -> bool {
        self.intake != Intake::Breathing
    }
    /// The inlet is clear but the air filter cannot yet breathe.
    pub fn draining(&self) -> bool {
        self.intake == Intake::Draining
    }
    pub(crate) fn valid_intake(&self) -> bool {
        (0. ..=SUMP).contains(&self.water)
            && if self.drowned() {
                self.water > 0.
            } else {
                self.water < SUMP
            }
    }
    /// Water in the air box keeps filling or draining even at a standstill.
    pub fn has_water(&self) -> bool {
        self.water > 0.
    }
    fn breathe(&mut self, around: Around, dt: f64) {
        if around.intake_flow > 0. {
            self.water = (self.water + around.intake_flow * dt).min(SUMP);
            if self.water >= SUMP || self.drowned() {
                self.intake = Intake::Submerged;
            }
        } else if self.water > 0. {
            self.water = (self.water - SUMP * dt / around.dries.max(dt)).max(0.);
            if self.drowned() {
                self.intake = if self.water > 0. {
                    Intake::Draining
                } else {
                    Intake::Breathing
                };
            }
        }
    }
    /// One step. Without the pedal a gear stays in as long as the wheels turn the engine. Then it lets go, for
    /// nobody holds the brake of a car that creeps.
    pub(super) fn step(&mut self, input: Controls, around: Around, dt: f64) {
        let Around { air, wheels, .. } = around;
        self.turned = wheels;
        self.low = input.low_gear && (self.low || wheels.abs() < self.creeps);
        self.breathe(around, dt);
        // Gas and brake are two pedals. Only a gear against the brake is not worth a shift.
        let asked = if around.walking_back || input.engine_off {
            0.
        } else if input.brake {
            input.throttle.clamp(0., 1.)
        } else {
            input.throttle.clamp(-1., 1.)
        };
        let sign = if around.walking_back {
            0.
        } else if asked == 0. {
            f64::from(self.drive.gear)
        } else {
            asked
        };
        let lever = match sign {
            s if s > 0. => Lever::Drive,
            s if s < 0. => Lever::Reverse,
            _ => Lever::Neutral,
        };
        // A spinning rear wheel can pass road top speed well below
        // redline. Only the crank limiter cuts fuel on a motorcycle.
        let mut asks = asked.abs();
        if around.rider_roll.is_none() {
            asks *= (self.governed - wheels.abs()).clamp(0., 1.);
        }
        self.pull = self.drive.step(
            &self.make,
            &self.gears,
            lever,
            Feel {
                gas: asks * around.eases,
                asks: asks * around.unhurried,
                bears: if around.rider_roll.is_some() {
                    f64::INFINITY
                } else {
                    around.bears
                },
                drags: if around.rider_roll.is_some() {
                    around.bears
                } else {
                    f64::INFINITY
                },
                lifts: around.rider_roll.is_none(),
                goes: around.rider_roll.unwrap_or(f64::INFINITY),
                keeps: around.keeps,
            },
            !self.drowned() && !input.engine_off,
            self.low,
            air,
            wheels,
            dt,
        );
        self.fuel_kg += self.drive.made.fuel * dt;
        if input.engine_off && self.drive.crank < COMPRESSES * self.make.idle {
            self.stop();
        }
        let creeps = self.drive.crank < around.idle_release * self.make.idle;
        if asked == 0. && self.pull.torque * sign > 0. && creeps {
            self.pull = Pull::default();
            self.drive.gear = 0;
        }
    }
    /// The impulse on the shaft at the speed that it leaves the step with.
    pub(super) fn solve<const W: usize>(
        &self,
        c: &mut Constraint<W>,
        m: &mut Motion<W>,
        h: f64,
        drag: f64,
    ) {
        let free = c.speed(m) - c.impulse * c.k;
        // A linear clutch response can run through the drag limit
        // when the road spins the rear wheel up within this step.
        let torque = self.pull.torque(free) / (1. - h * self.pull.slope * c.k);
        c.set(m, h * torque.max(-drag));
    }
}
/// Speeds of the driven wheels on their squeezed tyres, rad/s: where the engine gets no
/// more fuel, and up to which the low range goes in.
fn limits(build: &Build) -> [f64; 2] {
    let pulls = |i: usize| {
        build
            .axles
            .iter()
            .any(|a| a.pulls(false) && a.all().contains(&i))
    };
    let first = (0..build.mounts.len()).find(|&i| pulls(i)).unwrap_or(0);
    let mount = &build.mounts[first];
    [build.governed, build.aids.creeps].map(|v| v / (mount.tyre.radius - mount.squeezed()))
}
