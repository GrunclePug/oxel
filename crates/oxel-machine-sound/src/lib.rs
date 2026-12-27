//! Sounds made by the running gear. One place in the mix per vehicle or outboard.
//! A game hands in the same slot on successive ticks, even if it changes drivers.
mod motor;
mod tyres;

use glam::DVec3;
use oxel_audio::{
    live::{Path, Scene, Voice},
    weather::{Air, Weather},
};
use oxel_burn::piston::{Make, Motor as Piston};
use oxel_systems::{params, params::unit};
use oxel_vehicle::Vehicle;

pub use motor::Drive;
pub use tyres::Road;

params! {
    #[derive(Debug, Clone, Copy)]
    pub struct Sound {
        /// Turn off sound to close the audio device and release its buffers.
        pub enabled: bool = true, "enabled";
        /// Keep playing silently. Unmute to hear what happens now.
        pub mute: bool = false, "mute";
        /// How loud everything is. Mute silences it without losing this setting.
        pub volume: f64 = 0.45, "volume" [0.0..=1., unit::PERCENT, 0.01];
        /// Lower the pitch in slow motion, down to four octaves at 1/16 speed.
        pub deepen: bool = true, "deeper in slow motion";
        /// Ease back loud passages and lift quiet ones. A peak limiter always stays on.
        pub level: bool = true, "even out loudness";
        /// Effective exhaust length relative to the distance from intake to tailpipe.
        pub pipe: f64 = 1.1, "pipe length factor" [0.4..=2., "×", 0.05];
        /// Level of engines and exhausts.
        pub engine: f64 = 1., "engines" [0.0..=2., unit::PERCENT, 0.05];
        /// Rolling, loose stones and sliding.
        pub tyres: f64 = 1., "tyres" [0.0..=2., unit::PERCENT, 0.05];
        /// Gusts at the ears and rain on the roof, ground or water.
        pub weather: f64 = 1., "wind and rain" [0.0..=2., unit::PERCENT, 0.05];
    }
}

impl Drive {
    /// Each cylinder fires once every two turns. Manifold pressure follows the
    /// air charge even while a shift or a hill changes the load at a fixed rpm.
    pub fn piston(
        make: &Make,
        motor: &Piston,
        crank: f64,
        gear: i32,
        pipe: f64,
        marine: bool,
    ) -> Self {
        let charge = motor.p / motor.air.pressure.max(1.);
        Self {
            hz: if motor.fires {
                (crank * make.cylinders / (2. * std::f64::consts::TAU)) as f32
            } else {
                0.
            },
            load: ((charge - 0.32) / 0.68).clamp(0., 1.) as f32,
            gear,
            pipe: pipe as f32,
            marine,
        }
    }
}

#[derive(Default, Clone, Copy)]
pub struct Machine {
    pub path: Path,
    pub drive: Drive,
    pub road: Road,
}

impl Machine {
    pub fn vehicle(path: Path, v: &Vehicle) -> Self {
        let d = &v.power.drive;
        let body = &v.build.body;
        let pipe = DVec3::from(body.intake).distance(DVec3::from(body.pipe));
        let drive = Drive::piston(&v.power.make, &d.motor, d.crank, d.gear, pipe, false);
        let mut road = Road::default();
        let mut total = 0.;
        let mut standing = 0.;
        for w in &v.wheels {
            standing += w.mount.load();
            if !w.grounded || w.normal_load <= 0. {
                continue;
            }
            let load = w.normal_load * (1. - w.afloat).clamp(0., 1.);
            let patch = w.patches[0];
            let across = DVec3::from(patch.normal).cross(patch.forward.into());
            let velocity = DVec3::from(w.velocity);
            let side = velocity.dot(across);
            let speed = velocity
                .dot(patch.forward.into())
                .abs()
                .max(w.omega.abs() * w.mount.tyre.radius);
            road.speed += (speed * load) as f32;
            road.slip += (libm::hypot(speed * w.slip, side) * load) as f32;
            if let Some(weight) = road.weight.get_mut(w.material as usize) {
                *weight += load as f32;
            }
            total += load;
        }
        if total > 0. {
            road.speed /= total as f32;
            road.slip /= total as f32;
            road.weight = road.weight.map(|w| w / standing.max(total) as f32);
        }
        Self { path, drive, road }
    }
}

#[derive(Clone, Copy)]
pub struct Tick<const N: usize> {
    pub machines: [Machine; N],
    pub weather: Weather,
    pub sound: Sound,
}
impl<const N: usize> Default for Tick<N> {
    fn default() -> Self {
        Self {
            machines: [Machine::default(); N],
            weather: Weather::default(),
            sound: Sound::default(),
        }
    }
}

fn generators(i: usize) -> (motor::Motor, tyres::Tyres) {
    (
        motor::Motor::new(0xdec4_051b ^ i as u32),
        tyres::Tyres::new(0xf109_0d41 ^ i as u32),
    )
}

struct Running {
    voice: Voice,
    motor: motor::Motor,
    tyres: tyres::Tyres,
}

pub struct Traffic<const N: usize> {
    slots: Box<[Running]>,
    air: Air,
    gains: [f32; 3],
    target: [f32; 3],
}

impl<const N: usize> Default for Traffic<N> {
    fn default() -> Self {
        let slots = (0..N)
            .map(|i| {
                let (motor, tyres) = generators(i);
                Running {
                    voice: Voice::default(),
                    motor,
                    tyres,
                }
            })
            .collect();
        Self {
            slots,
            air: Air::default(),
            gains: [0.; 3],
            target: [0.; 3],
        }
    }
}

impl<const N: usize> Scene for Traffic<N> {
    type Tick = Tick<N>;
    fn tune(&mut self, tick: &Self::Tick) {
        let sound = tick.sound;
        self.target = [sound.engine, sound.tyres, sound.weather].map(|v| {
            if v.is_finite() {
                v.clamp(0., 2.) as f32
            } else {
                0.
            }
        });
        for (i, (slot, source)) in self.slots.iter_mut().zip(&tick.machines).enumerate() {
            if slot.voice.aim(source.path) {
                (slot.motor, slot.tyres) = generators(i);
            }
            let mut drive = source.drive;
            drive.pipe *= sound.pipe as f32;
            slot.motor.tune(drive);
            slot.tyres.tune(source.road);
        }
        self.air.tune(tick.weather);
    }

    fn sample(&mut self) -> [f32; 2] {
        for (gain, target) in self.gains.iter_mut().zip(self.target) {
            *gain += 0.003 * (target - *gain);
        }
        let [engine, road, weather] = self.gains;
        let mut frame = self.air.sample().map(|s| s * weather);
        for slot in &mut self.slots {
            slot.voice.mix(&mut frame, || {
                engine * slot.motor.sample() + road * slot.tyres.sample()
            });
        }
        frame
    }
}
