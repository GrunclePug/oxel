//! Follow the crank through the dyno recordings and the adjustable pipe.

use super::{Engine, exhaust::Exhaust, head::Head, pipe::Pipe, recording::Bank};
use std::f32::consts::TAU;

pub(super) const RATE: f32 = oxel_audio::SAMPLE_RATE as f32;

/// A 10 ms time constant, settling to exactly zero before subnormal values.
pub(super) fn follow(value: &mut f32, target: f32) {
    *value += 0.002 * (target - *value);
    if *value < 1e-7 {
        *value = 0.0;
    }
}

/// Signed noise from a local xorshift32 stream (Marsaglia, 2003).
pub(super) fn noise(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed as i32 as f32 / 2_147_483_648.0
}

/// A short impact changes velocity. Keep the displacement continuous, even
/// when several stones or bubbles arrive almost at once.
#[derive(Default)]
pub(super) struct Ring {
    pressure: f32,
    velocity: f32,
    step: f32,
    loss: f32,
}

impl Ring {
    pub(super) fn strike(&mut self, hz: f32, seconds: f32, amplitude: f32) {
        self.step = TAU * hz / RATE;
        self.loss = 1.0 - 1.0 / (seconds * RATE);
        self.velocity = amplitude;
    }

    pub(super) fn sample(&mut self) -> f32 {
        self.velocity -= self.pressure * self.step;
        self.pressure = self.loss * (self.pressure + self.velocity * self.step);
        self.velocity *= self.loss;
        if self.pressure.abs() + self.velocity.abs() < 1e-8 {
            self.pressure = 0.0;
            self.velocity = 0.0;
        }
        self.pressure
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Cycle {
    /// Fraction of cylinder charges without fuel. Zero for a running dyno.
    pub cut: f32,
    /// The throttle is shut or ignition is off. Fuel can return before idle.
    pub coasting: bool,
    /// Air admitted on unfired strokes as a fraction of full flow.
    pub induction: f32,
    /// Starter pinion driving the flywheel.
    pub starter: bool,
    /// Fraction of full torque absorbed through the transmission.
    pub brake: f32,
    /// Excess fuel and capacity of fresh air to burn it, kg/s of fuel.
    pub surplus: f32,
    pub oxygen: f32,
    /// Exhaust temperature in K and estimated mean speed at the tip in m/s.
    pub kelvin: f32,
    pub jet: f32,
    /// Hot gas actually leaving a submerged propeller hub in m³/s.
    pub hub: f32,
    /// Fraction escaping above water at the idle relief.
    pub relief: f32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Drive {
    pub cycle: Cycle,
    /// Use the microphone bank when one exists for this engine.
    pub recorded: bool,
    /// Keep this bank for the lifetime of an active voice.
    pub engine: Engine,
    /// Compression strokes per second, even when ignition is off.
    pub hz: f32,
    /// Fraction of full load.
    pub load: f32,
    /// Effective length of the exhaust in metres.
    pub pipe: f32,
    pub gear: i32,
    pub marine: bool,
}

/// Per-sample exponential approach with separate rise and fall times in seconds.
struct Smoother {
    rise: f32,
    fall: f32,
}

impl Smoother {
    fn new(rise: f32, fall: f32) -> Self {
        let fraction = |time: f32| -libm::expm1f(-1. / (RATE * time));
        Self {
            rise: fraction(rise),
            fall: fraction(fall),
        }
    }

    fn step(&self, value: f32, target: f32) -> f32 {
        let delta = target - value;
        let next = value + delta * if delta >= 0. { self.rise } else { self.fall };
        if next < 1e-7 { 0. } else { next }
    }
}

pub struct Motor {
    target: Drive,
    player: crate::recording::Player,
    speed: Smoother,
    charge: Smoother,
    seed: u32,
    hz: f32,
    load: f32,
    gain: f32,
    phase: f64,
    mean: [f32; 3],
    head: Head,
    pipe: Pipe,
    marine: f32,
    relief: f32,
    induction: f32,
    exhaust: Exhaust,
    submerged: f32,
}

impl Motor {
    pub fn new(seed: u32) -> Self {
        Self {
            target: Drive::default(),
            player: Default::default(),
            speed: Smoother::new(0.010, 0.015),
            charge: Smoother::new(0.014, 0.025),
            seed: (seed ^ 0x9e37_79b9).max(1),
            hz: 0.0,
            load: 0.0,
            gain: 0.0,
            // Give identical engines on the same hull separate crank positions.
            phase: 192. * f64::from(seed.wrapping_mul(0x9e37_79b9)) / f64::from(u32::MAX),
            mean: [0.; 3],
            head: Head::new(Engine::Pickup, seed.max(1)),
            pipe: Pipe::new(),
            marine: 0.0,
            relief: 0.,
            induction: 0.,
            exhaust: Exhaust::new(seed),
            submerged: 0.0,
        }
    }

    pub fn tune(&mut self, drive: Drive) {
        if !(drive.hz.is_finite() && drive.pipe.is_finite() && drive.load.is_finite()) {
            self.target.hz = 0.0;
            return;
        }
        if self.target.engine != drive.engine {
            self.head = Head::new(drive.engine, self.seed);
        }
        if self.target.recorded != drive.recorded || self.target.engine != drive.engine {
            self.player = Default::default();
        }
        self.target = drive;
        let c = &mut self.target.cycle;
        let limit = |v: f32, max| if v.is_finite() { v.clamp(0., max) } else { 0. };
        c.cut = limit(c.cut, 1.);
        c.induction = limit(c.induction, 1.);
        c.brake = limit(c.brake, 1.);
        c.surplus = limit(c.surplus, 1.);
        c.oxygen = limit(c.oxygen, 1.);
        c.kelvin = limit(c.kelvin, 3000.);
        c.jet = limit(c.jet, 400.);
        c.hub = limit(c.hub, 1.);
        c.relief = limit(c.relief, 1.);
        self.target.hz = drive.hz.clamp(0.0, 1000.0);
        self.target.load = drive.load.clamp(0.0, 1.0);
        self.target.pipe = drive.pipe.clamp(0.1, 10.0);
    }

    /// Tailpipe, intake mouth and block at 48 kHz. The clock follows firing rate independently
    /// of variations in pressure and valve duration.
    pub fn sample(&mut self) -> [f32; 3] {
        if self.gain == 0.0 {
            if self.target.hz == 0.0 {
                return [0.; 3];
            }
            self.head.prime(self.target.cycle);
            self.hz = self.target.hz;
            self.load = self.target.load;
            self.marine = f32::from(self.target.marine);
            self.relief = self.target.cycle.relief;
            self.induction = self.target.cycle.induction;
        }
        let running = self.target.hz > 0.;
        if running {
            self.hz = self.speed.step(self.hz, self.target.hz);
        }
        self.load = self.charge.step(self.load, self.target.load);
        // More gas passes the pipe per second as the crank speeds up.
        let flow = 0.88 + 0.34 * (self.hz / 280.).min(1.);
        let mut level = flow * (0.34 + 0.78 * self.load);
        let bank = Bank::for_engine(self.target.engine).filter(|_| self.target.recorded);
        let mut response = 0.004;
        let c = self.target.cycle;
        if let Some(bank) = bank
            && running
            && c.coasting
            && !c.starter
        {
            // The spinning crank still pumps air. The recorded coast was
            // louder than idle, but lifting at light load must not swell.
            let rpm = bank.rpm(self.hz);
            let pumping = 0.34 + 0.19 * ((rpm - bank.idle()) / 700.).clamp(0., 1.);
            level = level.max((flow * pumping).min(self.gain));
            // The last unfired strokes slow and weaken together.
            level *= 1. - c.cut * (1. - (rpm / bank.idle()).min(1.));
            if level < self.gain {
                response = 1. / (0.16 * RATE);
            }
        }
        self.gain += response * (f32::from(running) * level - self.gain);
        if !running && self.gain < 1e-6 {
            self.gain = 0.0;
            // No pressure transient should survive a long stop.
            self.mean = [0.; 3];
            self.pipe.reset();
            self.player = Default::default();
            self.head = Head::new(self.target.engine, self.seed);
            self.exhaust = Exhaust::new(self.seed);
            self.submerged = 0.0;
            return [0.; 3];
        }

        let previous = self.phase;
        self.phase += f64::from(self.hz) / f64::from(RATE);
        let mut cycle = self.target.cycle;
        follow(&mut self.induction, cycle.induction);
        cycle.induction = self.induction;
        if let Some(bank) = bank {
            let mut sound =
                self.player
                    .sample(bank, self.phase, self.hz, self.load, cycle, &mut self.seed);
            for (x, mean) in sound.iter_mut().zip(&mut self.mean) {
                *mean += 0.0016 * (*x - *mean);
                *x = self.gain * (*x - *mean);
            }
            return sound;
        }
        let stroke = self.head.sample(previous, self.phase, self.load, cycle);
        let gas = self.target.engine.sample(self.hz, self.load, stroke.phase);
        let burst = self.exhaust.afterfire(cycle, stroke.opening);
        let source = gas * stroke.charge + stroke.pumping + burst;
        let mut mouth = stroke.mouth * (1. + self.induction);
        let pressure = if self.target.engine == Engine::Pickup {
            let (pipe, air) = self.pipe.truck(
                source,
                self.target.pipe,
                stroke.charge,
                cycle.jet,
                &mut self.seed,
            );
            let fan = 0.03 * (self.hz / 30.).min(1.);
            mouth = 0.4 * mouth + air * (fan + self.load + self.induction);
            pipe
        } else {
            let pressure = self.pipe.sample(source, self.target.pipe);
            let jet = self.exhaust.jet(cycle.jet, pressure);
            pressure
                + if self.target.engine == Engine::SixWheeler {
                    0.75 * jet
                } else {
                    jet
                }
        };
        let mut emitted = [pressure, mouth, stroke.block];
        if self.target.engine == Engine::Outboard {
            // On immersion, most of the coherent pressure stays in the
            // water. The gas breaking out and the bypass reach the air.
            follow(&mut self.marine, f32::from(self.target.marine));
            follow(&mut self.relief, cycle.relief);
            self.submerged += 0.065 * (pressure - self.submerged);
            let bubbles = self.exhaust.hub(cycle.hub, stroke.opening);
            let sound = pressure + self.marine * (0.18 * self.submerged - pressure);
            emitted[0] = sound * (1. - self.relief) + self.marine * bubbles;
            emitted[2] += 0.55 * self.relief * pressure;
        }
        // Repeated forces can bias the displacement of the head and
        // intake. Remove static pressure before the three paths diverge.
        for (x, mean) in emitted.iter_mut().zip(&mut self.mean) {
            *mean += 0.0026 * (*x - *mean);
            *x = self.gain * (*x - *mean);
        }
        emitted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressure(motor: &mut Motor) -> f32 {
        (0..1600).map(|_| motor.sample()[0].abs()).sum::<f32>() / 1600.0
    }

    #[test]
    fn wheels_driving_the_crank_make_a_louder_pumping_note_than_neutral() {
        let coasting = |brake| {
            let mut motor = Motor::new(55);
            motor.tune(Drive {
                hz: 185.,
                pipe: 3.7,
                cycle: Cycle {
                    cut: 1.,
                    brake,
                    ..Cycle::default()
                },
                ..Drive::default()
            });
            pressure(&mut motor);
            pressure(&mut motor)
        };
        let free = coasting(0.);
        assert!(free > 0. && coasting(0.15) > 3. * free);
    }

    #[test]
    fn the_hub_quiets_under_water_and_comes_back_when_clear() {
        let mut motor = Motor::new(5);
        let mut drive = Drive {
            engine: Engine::Outboard,
            hz: 105.,
            load: 0.8,
            pipe: 0.95,
            ..Drive::default()
        };
        motor.tune(drive);
        pressure(&mut motor);
        let dry = pressure(&mut motor);
        drive.marine = true;
        drive.discharge(0.025, 0.005);
        motor.tune(drive);
        pressure(&mut motor);
        assert!(pressure(&mut motor) < 0.3 * dry);
        drive.marine = false;
        drive.discharge(0.025, 0.025);
        motor.tune(drive);
        pressure(&mut motor);
        assert!(pressure(&mut motor) > 0.75 * dry);
    }

    #[test]
    fn load_and_stall_change_pressure_but_a_gear_number_alone_does_not() {
        let mut drive = Drive {
            hz: 150.0,
            pipe: 2.85,
            gear: 1,
            load: 1.,
            ..Drive::default()
        };
        // Compare the same firings. Turbulent flow can change the
        // level substantially over a single 33 ms window.
        let loaded = || {
            let mut motor = Motor::new(21);
            motor.tune(Drive { load: 0., ..drive });
            pressure(&mut motor);
            let idle = pressure(&mut motor);
            motor.tune(drive);
            pressure(&mut motor);
            assert!(pressure(&mut motor) > 2.0 * idle);
            motor
        };
        let mut steady = loaded();
        let mut motor = loaded();
        drive.gear = 2;
        motor.tune(drive);
        for _ in 0..9600 {
            assert_eq!(motor.sample(), steady.sample());
        }
        motor.tune(Drive::default());
        for _ in 0..3 {
            pressure(&mut motor);
        }
        assert_eq!(motor.sample(), [0.; 3]);
    }

    #[test]
    fn a_twin_keeps_turning_through_a_change_of_load_and_gear() {
        let render = |hz: usize, shift: bool| {
            let mut motor = Motor::new(469);
            let mut pcm = Vec::with_capacity(3 * 48_000);
            let stats = allocation_counter::measure(|| {
                for k in 0..3 * hz {
                    let second = k / hz;
                    motor.tune(Drive {
                        engine: Engine::Motorcycle,
                        recorded: true,
                        hz: 62.5,
                        gear: if shift && k >= hz / 2 { 3 } else { 2 },
                        load: if second == 1 { 0.86 } else { 0.08 },
                        cycle: Cycle {
                            coasting: second == 2,
                            cut: if second == 2 { 1. } else { 0. },
                            ..Cycle::default()
                        },
                        ..Drive::default()
                    });
                    for _ in k * 48_000 / hz..(k + 1) * 48_000 / hz {
                        pcm.push(motor.sample()[0]);
                    }
                }
            });
            assert_eq!(stats.count_total, 0);
            pcm
        };
        crate::prepare_recordings();
        let mono = render(60, false);
        for hz in [30, 60, 144] {
            assert!(mono == render(hz, true), "{hz} Hz");
        }
        let power = |i: usize| {
            mono[48_000 * i + 24_000..48_000 * (i + 1)]
                .iter()
                .map(|x| x * x)
                .sum::<f32>()
        };
        assert!(power(1) > 2. * power(0));
        assert!(power(2) > 0. && power(2) < power(1));
        // Fuel cut still drives the recorded, closed-throttle bank.
        assert!(mono.iter().all(|s| s.is_finite()));
    }
}
