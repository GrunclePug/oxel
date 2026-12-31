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
}
impl Parking {
    pub fn asleep(&self) -> bool {
        self.asleep
    }
    pub fn wake(&mut self) {
        self.still = 0.;
        self.asleep = false;
    }
    /// Try before stepping. Even a slow change is measured from the bed at
    /// the start of rest, so repeated small changes eventually wake it.
    pub fn rests(&mut self, v: &Vehicle, road: &dyn Road) -> bool {
        if !self.asleep || (v.build.rider.is_some() && !v.chassis_grounded && v.stand_load() <= 0.)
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
        if !same || road.gravity() != v.gravity || limits.sleep_after <= 0. {
            self.wake();
            return false;
        }
        self.revision = road.revision();
        true
    }

    /// Call after a step with the driver out and the brake on.
    pub fn settle(&mut self, v: &mut Vehicle, road: &dyn Road, dt: f64) {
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
        for (w, bed) in v.wheels.iter().zip(&mut self.support) {
            let [x, y, z] = w.position;
            let here = road.sample(x, z);
            if here.water_depth >= limits.wake_depth {
                self.wake();
                return;
            }
            *bed = Support {
                clearance: y - here.height,
                coating: w.coating_kg,
                material: here.material,
                moisture: here.moisture,
            };
        }
        self.reach = v.build.reach();
        self.revision = road.revision();
        self.asleep = true;
        v.halt();
    }
}
impl Vehicle {
    /// Stop a parked vehicle without losing the forces that support it.
    pub fn halt(&mut self) {
        (self.velocity, self.angular_velocity) = ([0.; 3], [0.; 3]);
        self.power.stands();
        self.feels.swing = 0.;
        if let Some(s) = self.stance.as_deref_mut() {
            s.body.rest();
        }
        for w in &mut self.wheels {
            (w.velocity, w.omega, w.travel_rate) = ([0.; 3], 0., 0.);
            w.slip = 0.;
            w.patch_speed = PatchSpeed::default();
        }
    }
}
