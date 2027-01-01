//! Sounds made by the running gear. One slot per vehicle or outboard.
//! A game hands in the same slot on successive ticks, even if it changes drivers.
mod bank;
mod contacts;
mod exhaust;
mod fire;
mod gravel;
mod head;
mod knocks;
mod motor;
mod outdoors;
mod pipe;
mod recording;
pub mod tools;
pub use fire::Fire;
mod passage;
mod tyres;
mod water;
pub use water::{Surf, Water};

use glam::DVec3;
use oxel_audio::{
    live::{Path, Scene, Voice, calls, impacts::Events},
    weather::{Air, Weather},
};
use oxel_systems::{params, params::unit};
use oxel_vehicle::Vehicle;
use oxel_vehicle::burn::piston::{Make, Motor as Piston};

pub use bank::Engine;
pub use motor::{Cycle, Drive};
pub use tyres::Road;

/// Read the outdoor and engine recordings on a loading thread, before
/// connecting a live mixer or sending the first calls to it.
pub fn prepare_recordings() {
    oxel_audio::prepare_recordings();
    bank::prepare();
    recording::prepare();
}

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
        /// Level of engines, exhausts and the motorcycle drivetrain.
        pub engine: f64 = 1., "engines" [0.0..=2., unit::PERCENT, 0.05];
        /// Rolling, loose stones and sliding.
        pub tyres: f64 = 1., "tyres" [0.0..=2., unit::PERCENT, 0.05];
        /// Knocks, boots, gear levers, breaking wood and tools.
        pub knocks: f64 = 1., "impacts and steps" [0.0..=2., unit::PERCENT, 0.05];
        /// Bow wave, splashes, runoff and wake.
        pub water: f64 = 1., "water" [0.0..=2., unit::PERCENT, 0.05];
        /// Rockets and flames.
        pub fire: f64 = 1., "rockets and fire" [0.0..=2., unit::PERCENT, 0.05];
        /// Gusts at the ears and rain on the roof, ground or water.
        pub weather: f64 = 1., "wind and rain" [0.0..=2., unit::PERCENT, 0.05];
        /// Birds, frogs and insects in the landscape.
        pub animals: f64 = 1., "animal calls" [0.0..=2., unit::PERCENT, 0.05];
    }
}

impl Engine {
    /// The road fours retain their compression ratios (10, 12.5, 13)
    /// even when the player changes power, inertia or the limiter.
    pub fn road(make: &Make) -> Self {
        match make.cylinders as u32 {
            1 | 2 => Self::Motorcycle,
            3 | 4 if make.cycle.ratio >= 12.75 => Self::Sedan,
            3 | 4 if make.cycle.ratio >= 11. => Self::Rally,
            3 | 4 => Self::Buggy,
            5 | 6 => Self::Pickup,
            _ => Self::SixWheeler,
        }
    }
}

impl Drive {
    /// Split the outboard's discharge between the propeller and the bypass
    /// on the leg. Both flows in m³/s at the cooled exhaust temperature.
    pub fn discharge(&mut self, total: f64, through_hub: f64) {
        self.cycle.hub = through_hub as f32;
        self.cycle.relief = if total > 0. {
            (1. - through_hub / total) as f32
        } else {
            0.
        };
    }

    /// Each cylinder fires once every two turns. Positive brake torque as a
    /// fraction of full charge at this speed sets the load. The crank keeps
    /// driving the pistons and valves when the governor cuts fuel.
    pub fn piston(
        engine: Engine,
        make: &Make,
        motor: &Piston,
        crank: f64,
        gear: i32,
        pipe: f64,
        marine: bool,
    ) -> Self {
        // Compare at the same temperature and back pressure, even at altitude.
        // Neither the starter nor the limiter belongs in the full-load reference.
        let mut reference = *motor;
        reference.pedal.starter = false;
        let made = reference.at(make, crank);
        let torque = made.torque;
        reference.fires = true;
        reference.p = motor.air.pressure;
        // Near the governor, compare fuel per kg of air with the same
        // pedal just below the cut. Enrichment otherwise hides skipped
        // charges. The closed pedal uses the stoichiometric ratio.
        let governed = 0.99 * make.limit;
        let air_fuel = if crank > governed && motor.pedal.gas > 0. {
            let uncut = reference.at(make, governed);
            uncut.air / uncut.fuel.max(1e-12)
        } else {
            oxel_vehicle::burn::piston::FULL
        };
        reference.pedal.gas = 1.;
        let full = reference.at(make, crank.abs().min(governed));
        let cut = (1. - made.fuel * air_fuel / made.air.max(1e-12)).clamp(0., 1.);
        let fuel = made.fuel * oxel_vehicle::burn::piston::FULL;
        let volume =
            (made.air + made.fuel) * motor.air.gas * made.exhaust / motor.air.pressure.max(1.);
        // Estimate a single 52 mm outlet on the 4.3 L, area scaled with size.
        let area = 0.002124 * make.size / 0.0043;
        Self {
            recorded: engine == Engine::Pickup
                || (engine == Engine::Motorcycle && make.cylinders == 2.),
            hz: (crank.abs() * make.cylinders / (2. * std::f64::consts::TAU)) as f32,
            cycle: Cycle {
                cut: cut as f32,
                coasting: !motor.pedal.on || motor.pedal.gas <= 0.,
                // Throttle can stay wide open through a limiter cut.
                induction: if motor.pedal.gas > 0. {
                    (cut * made.air / full.air.max(1e-12)) as f32
                } else {
                    0.
                },
                starter: motor.pedal.starter && crank < make.starter[1],
                brake: if gear != 0 {
                    (-torque / full.torque.max(1.)).clamp(0., 1.) as f32
                } else {
                    0.
                },
                // Fuel equivalent in kg/s. Exclude governor cuts from overrun.
                surplus: ((fuel - made.air * (1. - cut)).max(0.) / oxel_vehicle::burn::piston::FULL)
                    as f32,
                oxygen: if motor.pedal.gas <= 0. && motor.pedal.on {
                    ((made.air - fuel).max(0.) / oxel_vehicle::burn::piston::FULL) as f32
                } else {
                    0.
                },
                kelvin: made.exhaust as f32,
                jet: (volume / area.max(1e-6)) as f32,
                hub: if marine { volume as f32 } else { 0. },
                relief: 0.,
            },
            load: (torque / full.torque.max(1.)).clamp(0., 1.) as f32,
            engine,
            gear,
            pipe: pipe as f32,
            marine,
        }
    }
}

#[derive(Default, Clone, Copy)]
pub struct Footprint {
    /// Ground material number, as in the vehicle.
    pub material: u32,
    /// Normal force in N, rolling and sliding speed in m/s.
    pub load: f32,
    pub speed: f32,
    pub slip: f32,
    /// Tyre radius and compressed patch dimensions, m.
    pub radius: f32,
    pub length: f32,
    pub width: f32,
    /// Surface moisture fraction and fraction of load carried by water.
    pub wetness: f32,
    pub afloat: f32,
    /// Depth of the imprint and free water over the bed, metres.
    pub sunk: f32,
    pub water: f32,
    /// Median exposed stone diameter in metres, zero when unknown.
    pub gravel_d50_m: f32,
}

/// What the final drive transmits to the rear wheel on a motorcycle.
#[derive(Default, Clone, Copy)]
pub struct Chain {
    /// Rear wheel angular speed (rad/s) and axle torque command (N m).
    pub omega: f32,
    pub torque: f32,
    /// Estimated friction power across the slipping clutch, W.
    pub slip: f32,
}

impl Chain {
    fn read(v: &Vehicle) -> Option<Self> {
        let d = &v.power.drive;
        let ratio = d.ratio(&v.power.gears, v.power.is_low());
        let omega = v.wheels.last()?.omega;
        let torque = v.power.pulls();
        let slip = if d.locked || d.gear <= 0 || ratio <= 0. {
            0.
        } else {
            ((torque / ratio) * (d.crank - omega * ratio)).abs()
        };
        Some(Self {
            omega: omega as f32,
            torque: torque as f32,
            slip: slip as f32,
        })
    }
}

#[derive(Default, Clone, Copy)]
pub struct Machine {
    pub path: Path,
    pub drive: Drive,
    /// Paths to the tailpipe, intake mouth and cylinder head. When absent,
    /// all three follow the machine centre (e.g. a small distant source).
    pub engine_paths: Option<[Path; 3]>,
    pub road: Road,
    pub chain: Option<Chain>,
    /// Wheel order is stable. Unloaded and absent wheels have zero load.
    pub feet: [Footprint; 6],
}

impl Machine {
    // The lab fills the footprints from the terrain after building the
    // machine. Keep hand-authored roads for sources without wheel reports.
    fn surface(&self) -> Road {
        let mut road = self.road;
        let (mut load, mut water, mut gravel, mut diameter) = (0., 0., 0., 0.);
        for foot in &self.feet {
            let force = foot.load * (1. - foot.afloat).clamp(0., 1.);
            load += force;
            water += force * foot.wetness.max(foot.afloat);
            if foot.material == 1 && foot.gravel_d50_m > 0. {
                gravel += force;
                diameter += force * foot.gravel_d50_m;
            }
        }
        if load > 0. {
            road.wetness = water / load;
        }
        if gravel > 0. {
            road.gravel_d50_m = diameter / gravel;
        }
        road
    }

    /// Whether nothing of it turns, rolls or slips, as in one that is parked. Tyres that
    /// creep by less than a centimetre a second count as at rest.
    pub fn is_silent(&self) -> bool {
        const CREEP: f32 = 0.01;
        self.drive.hz == 0.
            && self.road.speed.max(self.road.slip) < CREEP
            && self
                .chain
                .is_none_or(|c| c.omega.abs() < CREEP && c.slip == 0.)
    }

    /// Offsets from the centre of mass in body axes, in the order of
    /// engine_paths. Estimate the head just inboard of the air box.
    pub fn engine_offsets(v: &Vehicle) -> [DVec3; 3] {
        let body = &v.build.body;
        let mouth = DVec3::from(body.intake);
        let head = DVec3::new(0., mouth.y - 0.12, mouth.z * 0.8);
        [DVec3::from(body.pipe), mouth, head]
    }

    /// Outside a vehicle, use one acoustic centre. The pipe, intake
    /// and block share a firing cycle. Delaying their correlated pressures
    /// independently creates moving comb filters as the ear circles them.
    /// Both the ear and the outlets are relative to the centre in body axes.
    pub fn radiate(&mut self, pipe: DVec3, ear: DVec3, submerged: [bool; 3]) {
        let pipe = pipe.with_y(0.).normalize_or_zero();
        // Broad exhaust lobe, about 2.1 dB from one end to the other.
        let pressure = 1. + 0.12 * pipe.dot(ear.normalize_or_zero()) as f32;
        self.engine_paths = Some(submerged.map(|wet| self.path.emitted(pressure, wet)));
    }

    pub fn vehicle(path: Path, v: &Vehicle) -> Self {
        let d = &v.power.drive;
        let body = &v.build.body;
        let pipe = DVec3::from(body.intake).distance(DVec3::from(body.pipe));
        let drive = Drive::piston(
            Engine::road(&v.power.make),
            &v.power.make,
            &d.motor,
            d.crank,
            d.gear,
            pipe,
            false,
        );
        let mut road = Road::default();
        let mut feet = [Footprint::default(); 6];
        let mut total = 0.;
        let mut standing = 0.;
        for (i, w) in v.wheels.iter().enumerate() {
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
            let slip = libm::hypot(speed * w.slip, side);
            road.slip += (slip * load) as f32;
            if let Some(foot) = feet.get_mut(i) {
                *foot = Footprint {
                    material: w.material,
                    load: w.normal_load as f32,
                    speed: speed as f32,
                    slip: slip as f32,
                    radius: w.mount.tyre.radius as f32,
                    length: patch.length as f32,
                    width: patch.width as f32,
                    afloat: w.afloat as f32,
                    wetness: w.moisture as f32,
                    sunk: w.sinkage as f32,
                    water: 0.,
                    gravel_d50_m: 0.,
                };
            }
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
        Self {
            path,
            drive,
            engine_paths: None,
            chain: if drive.engine == Engine::Motorcycle {
                Chain::read(v)
            } else {
                None
            },
            road,
            feet,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Tick<const N: usize> {
    pub machines: [Machine; N],
    pub weather: Weather,
    pub calls: calls::Calls,
    /// Water leaving the bodywork, on the water level control.
    pub runoff: calls::Calls,
    pub enclosed: bool,
    pub events: Events,
    pub water: Water,
    pub fire: [Fire; 3],
    pub sound: Sound,
}
impl<const N: usize> Default for Tick<N> {
    fn default() -> Self {
        Self {
            machines: [Machine::default(); N],
            weather: Weather::default(),
            calls: Default::default(),
            runoff: Default::default(),
            enclosed: false,
            events: Events::default(),
            water: Water::default(),
            fire: Default::default(),
            sound: Sound::default(),
        }
    }
}

impl Tick<1> {
    /// One vehicle followed by a level camera. The source travels with the
    /// listener, so the Doppler shift is zero. Use [Machine::vehicle] with a
    /// relative velocity for a pass-by, or separate paths for a cab.
    pub fn following(
        car: &Vehicle,
        from_eye: DVec3,
        forward: DVec3,
    ) -> (Self, oxel_audio::live::Mix) {
        let ears = oxel_audio::Listener {
            pos: DVec3::ZERO,
            forward: forward.normalize_or_zero(),
            right: forward.cross(DVec3::Y).normalize_or_zero(),
        };
        let path = Path::new(&ears, from_eye, DVec3::ZERO, false);
        let mut machine = Machine::vehicle(path, car);
        let turn = glam::DQuat::from_array(car.orientation);
        machine.radiate(
            Machine::engine_offsets(car)[0],
            turn.inverse() * -from_eye,
            [false; 3],
        );
        let tick = Self {
            machines: [machine],
            ..Self::default()
        };
        let mix = oxel_audio::live::Mix {
            volume: tick.sound.volume as f32,
            level: tick.sound.level,
            speed: 1.,
            ..Default::default()
        };
        (tick, mix)
    }
}

fn motor(i: usize) -> motor::Motor {
    motor::Motor::new(0xdec4_051b ^ i as u32)
}

fn tyres(i: usize) -> tyres::Tyres {
    tyres::Tyres::new(0xf109_0d41 ^ i as u32)
}

struct Running {
    voice: Voice,
    paths: [Voice; 3],
    motor: motor::Motor,
    reflects: bool,
    tyres: tyres::Tyres,
}

pub struct Traffic<const N: usize> {
    slots: Box<[Running]>,
    air: Air,
    calls: calls::Voices,
    runoff: calls::Voices,
    echoes: outdoors::Return,
    gains: [f32; 7],
    target: [f32; 7],
    knocks: knocks::Knocks,
    water: Voice,
    surf: Surf,
    fires: [fire::Roar; 3],
}

impl<const N: usize> Default for Traffic<N> {
    fn default() -> Self {
        let slots = (0..N)
            .map(|i| Running {
                voice: Voice::default(),
                paths: std::array::from_fn(|_| Voice::default()),
                motor: motor(i),
                reflects: false,
                tyres: tyres(i),
            })
            .collect();
        Self {
            slots,
            air: Air::default(),
            calls: Default::default(),
            runoff: Default::default(),
            echoes: Default::default(),
            gains: [0.; 7],
            target: [0.; 7],
            knocks: knocks::Knocks::default(),
            water: Voice::default(),
            surf: Surf::default(),
            fires: Default::default(),
        }
    }
}

impl<const N: usize> Scene for Traffic<N> {
    type Tick = Tick<N>;
    fn tune(&mut self, tick: &Self::Tick) {
        let sound = tick.sound;
        self.target = [
            sound.engine,
            sound.tyres,
            sound.weather,
            sound.knocks,
            sound.water,
            sound.fire,
            sound.animals,
        ]
        .map(|v| {
            if v.is_finite() {
                v.clamp(0., 2.) as f32
            } else {
                0.
            }
        });
        if self.knocks.tune(&tick.events) {
            self.air = Air::default();
            self.calls = Default::default();
            self.runoff = Default::default();
            self.echoes.reset();
            self.water.reset();
            for fire in &mut self.fires {
                fire.reset();
            }
            for slot in &mut self.slots {
                slot.voice.reset();
                for path in &mut slot.paths {
                    path.reset();
                }
            }
        }
        for (i, (slot, source)) in self.slots.iter_mut().zip(&tick.machines).enumerate() {
            let paths = source.engine_paths.unwrap_or([source.path; 3]);
            // An offset source may enter range before the centre.
            // Restart only if no audible path carried over from last tick.
            let (mut starts, mut continues) = (false, false);
            for (voice, path) in slot.paths.iter_mut().zip(paths) {
                let new = voice.aim(path);
                starts |= new;
                continues |= path.audible() && !new;
            }
            if slot.voice.aim(source.path) {
                slot.tyres = tyres(i);
            }
            if (starts && !continues) || (self.gains[0] == 0. && self.target[0] > 0.) {
                slot.motor = motor(i);
            }
            let mut drive = source.drive;
            drive.pipe *= sound.pipe as f32;
            slot.reflects = drive.recorded && !tick.enclosed;
            slot.motor.tune(drive);
            slot.tyres
                .contacts(source.surface(), &source.feet, source.chain);
        }
        self.air.tune(tick.weather);
        self.calls.tune(&tick.calls);
        self.runoff.tune(&tick.runoff);
        if self.water.aim(tick.water.path) {
            self.surf = Surf::default();
        }
        self.surf.tune(tick.water);
        for (i, flame) in self.fires.iter_mut().enumerate() {
            flame.tune(tick.fire[i], i);
        }
    }

    fn sample(&mut self) -> [f32; 2] {
        for (gain, target) in self.gains.iter_mut().zip(self.target) {
            *gain += 0.003 * (target - *gain);
            if *gain < 1e-7 && target == 0. {
                *gain = 0.;
            }
        }
        let [engine, road, weather, knocks, water, fire, animals] = self.gains;
        let mut frame = self.air.mix(weather, water);
        self.calls.mix(&mut frame, animals);
        self.runoff.mix(&mut frame, water);
        for (ear, hit) in frame.iter_mut().zip(self.knocks.sample()) {
            *ear += knocks * hit;
        }
        self.water.mix(&mut frame, || water * self.surf.sample());
        for flame in &mut self.fires {
            flame.mix(&mut frame, fire);
        }
        let mut reflected = [0.; 2];
        for slot in &mut self.slots {
            slot.voice.mix(&mut frame, || {
                engine * slot.tyres.drive() + road * slot.tyres.sample()
            });
            // A shared crank advances once, even if one of the three paths
            // falls out of earshot. A distant engine does no synthesis.
            let mut emitted = None;
            let mut direct = [0.; 2];
            for (i, voice) in slot.paths.iter_mut().enumerate() {
                voice.mix(&mut direct, || {
                    if engine == 0. {
                        return 0.;
                    }
                    engine * emitted.get_or_insert_with(|| slot.motor.sample())[i]
                });
            }
            for i in 0..2 {
                frame[i] += direct[i];
                if slot.reflects {
                    reflected[i] += direct[i];
                }
            }
        }
        self.echoes.mix(reflected, &mut frame);
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_twin_reads_its_gear_and_crank_from_the_driveline() {
        let mut v = Vehicle::new(oxel_vehicle::fleet::motorcycle());
        let ratio = v.power.gears.ratio(2, v.power.is_low());
        v.power.drive.gear = 2;
        v.power.drive.crank = 391.;
        v.power.drive.locked = false;
        v.wheels.last_mut().unwrap().omega = 18.;
        let m = Machine::vehicle(Path::default(), &v);
        assert!(m.drive.recorded && m.drive.engine == Engine::Motorcycle);
        let rpm = 391. * 60. / std::f64::consts::TAU;
        assert!((f64::from(m.drive.hz) * 60. - rpm).abs() < 0.001);
        let chain = m.chain.unwrap();
        assert_eq!(chain.omega, 18.);
        let power = (v.power.pulls() * (391. / ratio - 18.)).abs();
        assert!((f64::from(chain.slip) - power).abs() < 0.1);
        v.power.drive.locked = true;
        assert_eq!(
            Machine::vehicle(Path::default(), &v).chain.unwrap().slip,
            0.
        );
        let truck = Vehicle::new(oxel_vehicle::fleet::pickup());
        let m = Machine::vehicle(Path::default(), &truck);
        assert!(m.drive.recorded && m.chain.is_none());
    }

    #[test]
    fn loaded_footprints_set_water_and_stone_size() {
        let mut machine = Machine::default();
        for (foot, (load, material, size, wetness)) in machine.feet.iter_mut().zip([
            (1000., 1, 0.012, 0.1),
            (3000., 1, 0.028, 0.5),
            (1000., 0, 0., 0.),
            (0., 1, 0.080, 1.),
        ]) {
            *foot = Footprint {
                load,
                material,
                gravel_d50_m: size,
                wetness,
                ..Footprint::default()
            };
        }
        let road = machine.surface();
        assert!((road.gravel_d50_m - 0.024).abs() < 1e-6);
        assert!((road.wetness - 0.32).abs() < 1e-6);
    }
}
