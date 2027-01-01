//! A tick of sound and instrument inputs. No audio clock or device lives here.
use super::Vehicle;
use crate::build::MOST_WHEELS;
use crate::burn::piston::Made;

/// Signed speeds in m/s in the strongest contact's frame. Zero in the air.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct PatchSpeed {
    /// Forward speed at the hub.
    pub hub: f64,
    /// Tread speed minus hub speed.
    pub slip: f64,
    /// Across the tread.
    pub lateral: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WheelReading {
    /// Angular speed in rad/s and torque in N m.
    pub omega: f64,
    pub torque: f64,
    pub speed: PatchSpeed,
    /// Signed slip ratio, normal force in N and depth in m.
    pub slip: f64,
    pub load: f64,
    pub sinkage: f64,
    pub material: u32,
}

/// A copy of the last mechanical step, small enough to pass across threads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Telemetry {
    /// Crank and limiter in rad/s. A four-stroke fires once per cylinder per two turns.
    pub crank: f64,
    pub limit: f64,
    pub cylinders: f64,
    pub fires: bool,
    pub gas: f64,
    /// Manifold pressure in Pa.
    pub pressure: f64,
    /// Torque, mass flows and exhaust temperature.
    pub made: Made,
    /// Negative in reverse, zero in neutral.
    pub gear: i32,
    /// Persistent count. Play one clash on an increment, even across substeps.
    pub missed_shifts: u64,
    /// Crank minus selected input shaft speed on the last miss, rad/s.
    pub miss_speed: f64,
    /// Current overall ratio, including the shift and transfer case.
    pub ratio: f64,
    pub low: bool,
    pub locked: bool,
    count: usize,
    wheels: [WheelReading; MOST_WHEELS],
}
impl Telemetry {
    /// In mount order, including wheels that have left the ground.
    pub fn wheels(&self) -> &[WheelReading] {
        &self.wheels[..self.count]
    }
}
impl Vehicle {
    /// Read after a tick. Nothing is collected between calls.
    pub fn telemetry(&self) -> Telemetry {
        let p = &self.power;
        let d = &p.drive;
        let mut out = Telemetry {
            crank: d.crank,
            limit: p.make.limit,
            cylinders: p.make.cylinders,
            fires: d.motor.fires,
            gas: d.motor.pedal.gas,
            pressure: d.motor.p,
            made: d.made,
            gear: d.gear,
            missed_shifts: d.missed_shifts,
            miss_speed: d.miss_speed,
            ratio: d.ratio(&p.gears, p.is_low()),
            low: p.is_low(),
            locked: d.locked,
            count: self.wheels.len(),
            wheels: [WheelReading::default(); MOST_WHEELS],
        };
        for (reading, w) in out.wheels.iter_mut().zip(&self.wheels) {
            *reading = WheelReading {
                omega: w.omega,
                torque: w.torque,
                speed: w.patch_speed,
                slip: w.slip,
                load: w.normal_load,
                sinkage: w.sinkage,
                material: w.material,
            };
        }
        out
    }
}
