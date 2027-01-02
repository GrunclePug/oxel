//! Rest for an unattended vehicle. A road with tile revisions can skip even
//! the wheel samples while everything nearby stays as it was.
use super::*;
use crate::build::MOST_WHEELS;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default)]
struct Support {
    clearance: f64,
    coating: f64,
    material: u32,
    moisture: f64,
}

/// Keep one beside each vehicle that can be parked. Wake it on a push,
/// relocation, change of build or when someone takes the controls.
#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
pub struct Parking {
    still: f64,
    asleep: bool,
    revision: u64,
    reach: f64,
    support: [Support; MOST_WHEELS],
    /// It rests in water. A save leaves this out: whoever calls [`Self::wades`] keeps the
    /// vehicle only as long as the program runs.
    #[serde(skip)]
    soaked: Option<Soaked>,
}

/// What the water does to a vehicle that stands still in it.
#[derive(Clone, Copy, Default)]
struct Soaked {
    /// Push in N and N m, as it was [`SETTLES`] seconds into the rest.
    push: [f64; 6],
    /// Seconds that it rests.
    rested: f64,
    /// Height of the shoe of the side stand over the ground, m.
    shoe: Option<f64>,
}
/// The ground takes a change of the push up to this without anything moving, in N and N m.
/// The pickup has the same limit.
const HIDDEN: f64 = 100.;
/// Time in seconds in which the push still settles after the last full step.
const SETTLES: f64 = 0.1;

impl Parking {
    pub fn asleep(&self) -> bool {
        self.asleep
    }
    /// Whether it rests in water, so that it needs [`Self::wades`] in each step.
    pub fn is_soaked(&self) -> bool {
        self.soaked.is_some()
    }
    pub fn wake(&mut self) {
        self.still = 0.;
        self.asleep = false;
        self.soaked = None;
    }
    // A moving support can reach a parked vehicle without changing the ground.
    fn approached(&self, v: &Vehicle, road: &dyn Road) -> bool {
        road.obstacles().is_some_and(|(origin, pieces)| {
            pieces.moves() && pieces.near(origin.translated(v.position), self.reach)
        })
    }
    /// Try before stepping. One that rests in water has to call [`Self::wades`] instead.
    /// Even a slow change is measured from the bed at the start of rest, so repeated small
    /// changes eventually wake it.
    pub fn rests(&mut self, v: &Vehicle, road: &dyn Road) -> bool {
        if !self.asleep
            || self.soaked.is_some()
            || (v.build.rider.is_some() && !v.chassis_grounded && v.stand_load() <= 0.)
        {
            return false;
        }
        let limits = v.build.aids;
        let clear = road.unchanged(v, self.reach, self.revision);
        // The chassis can rest on a ridge between the wheels. Hub samples
        // alone cannot show that the ridge was dug away.
        if !clear && (v.chassis_grounded || v.stand_load() > 0.) {
            self.wake();
            return false;
        }
        let same = v.wheels.iter().zip(&self.support).all(|(w, was)| {
            if (w.coating_kg - was.coating).abs() > limits.wake_mass {
                return false;
            }
            if clear {
                return true;
            }
            let [x, y, z] = w.position;
            let here = road.sample(x, z);
            (y - here.height - was.clearance).abs() < limits.wake_depth
                && here.water_depth < limits.wake_depth
                && here.material == was.material
                && (here.moisture - was.moisture).abs() < limits.wake_moisture
        });
        if !same
            || self.approached(v, road)
            || road.gravity() != v.gravity
            || limits.sleep_after <= 0.
        {
            self.wake();
            return false;
        }
        self.revision = road.revision();
        true
    }

    /// A step of a vehicle at rest in water. It takes up its room there and feels the push
    /// once, and the ground bears both. False if it does not rest in water, or has to
    /// move: then it needs a full step.
    pub fn wades(&mut self, v: &mut Vehicle, road: &mut dyn Road, dt: f64) -> bool {
        let Some(mut soaked) = self.soaked else {
            return false;
        };
        let limits = v.build.aids;
        let same = !self.approached(v, road)
            && road.gravity() == v.gravity
            && limits.sleep_after > 0.
            && !v.chassis_grounded
            && soaked.shoe.is_some() == (v.stand_load() > 0.)
            && v.wheels.iter().zip(&self.support).all(|(w, was)| {
                let [x, y, z] = w.position;
                let here = road.sample(x, z);
                (w.coating_kg - was.coating).abs() <= limits.wake_mass
                    && (y - here.height - was.clearance).abs() < limits.wake_depth
                    && here.material == was.material
                    && (here.moisture - was.moisture).abs() < limits.wake_moisture
            })
            && soaked.shoe.is_none_or(|was| {
                over_ground(v, road).is_some_and(|now| (now - was).abs() < limits.wake_depth)
            });
        if !same {
            self.wake();
            return false;
        }
        v.halt();
        road.turns(v, dt);
        v.wade(dt, &mut Lent(road));
        let ([a, b, c], [d, e, f]) = v.momenta();
        let push = [a, b, c, d, e, f].map(|j| j / dt);
        v.halt();
        if soaked.rested < SETTLES {
            soaked.push = push;
        }
        soaked.rested += dt;
        self.soaked = Some(soaked);
        let hidden = |(now, was): (f64, f64)| (now - was).abs() < HIDDEN;
        if !push.into_iter().zip(soaked.push).all(hidden) {
            self.wake();
        }
        true
    }

    /// Call after a step with the driver out and the brake on. It finds no rest in water.
    pub fn settle(&mut self, v: &mut Vehicle, road: &dyn Road, dt: f64) {
        self.settle_in(v, road, dt, false);
    }
    /// The same for whoever calls [`Self::wades`] before each step, so that the vehicle can
    /// rest in water too.
    pub fn settle_wet(&mut self, v: &mut Vehicle, road: &dyn Road, dt: f64) {
        self.settle_in(v, road, dt, true);
    }
    fn settle_in(&mut self, v: &mut Vehicle, road: &dyn Road, dt: f64, wades: bool) {
        let limits = v.build.aids;
        let moves = v.speed().max(norm(v.angular_velocity));
        let falls = !v.chassis_grounded
            && (v.build.rider.is_some() && v.stand_load() <= 0.
                || v.wheels.iter().all(|w| !w.grounded));
        if limits.sleep_after <= 0. || moves > limits.still || falls || v.power.has_water() {
            self.wake();
            return;
        }
        self.still += dt;
        if self.still < limits.sleep_after {
            return;
        }
        let mut wet = false;
        for (w, bed) in v.wheels.iter().zip(&mut self.support) {
            let [x, y, z] = w.position;
            let here = road.sample(x, z);
            wet |= here.water_depth >= limits.wake_depth;
            *bed = Support {
                clearance: y - here.height,
                coating: w.coating_kg,
                material: here.material,
                moisture: here.moisture,
            };
        }
        // A hull on the ground has no single place to watch from step to step.
        if wet && (!wades || v.chassis_grounded) {
            self.wake();
            return;
        }
        self.soaked = wet.then(|| Soaked {
            shoe: over_ground(v, road).filter(|_| v.stand_load() > 0.),
            ..Soaked::default()
        });
        self.reach = v.build.reach();
        self.revision = road.revision();
        self.asleep = true;
        v.halt();
    }
}
/// How far the shoe of the side stand is over the ground, m.
fn over_ground(v: &Vehicle, road: &dyn Road) -> Option<f64> {
    let [x, y, z] = v.stand_shoe()?;
    Some(y - road.height(x, z))
}
impl Vehicle {
    /// Stop a parked vehicle without losing the forces that support it.
    pub fn halt(&mut self) {
        (self.velocity, self.angular_velocity) = ([0.; 3], [0.; 3]);
        self.power.stands();
        self.feels.swing = 0.;
        if let Some(s) = self.stance.as_deref_mut() {
            s.body.rest();
            s.fork = 0.;
        }
        for w in &mut self.wheels {
            (w.velocity, w.omega, w.travel_rate) = ([0.; 3], 0., 0.);
            w.slip = 0.;
            w.patch_speed = PatchSpeed::default();
        }
    }
}
