//! Follow the crank through the dyno recordings and the adjustable pipe.

use super::Engine;
use std::f32::consts::TAU;

pub(super) const RATE: f32 = oxel_audio::SAMPLE_RATE as f32;
const ROUND_TRIP: f32 = 2.0 * RATE / 480.0;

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
pub struct Drive {
    /// Keep this bank for the lifetime of an active voice.
    pub engine: Engine,
    /// Combustions per second over all cylinders. Zero when stalled.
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

const HISTORY: usize = 2048;

pub struct Motor {
    target: Drive,
    speed: Smoother,
    charge: Smoother,
    seed: u32,
    hz: f32,
    load: f32,
    gain: f32,
    shift: f32,
    phase: f64,
    mean: f32,
    delay: f32,
    exhaust: [f32; HISTORY],
    cursor: usize,
    echo: f32,
    marine: f32,
    bubble: Ring,
    submerged: f32,
}

impl Motor {
    pub fn new(seed: u32) -> Self {
        Self {
            target: Drive::default(),
            speed: Smoother::new(0.010, 0.015),
            charge: Smoother::new(0.014, 0.025),
            seed: (seed ^ 0x9e37_79b9).max(1),
            hz: 0.0,
            load: 0.0,
            gain: 0.0,
            shift: 0.0,
            // Give identical engines on the same hull separate crank positions.
            phase: 192. * f64::from(seed.wrapping_mul(0x9e37_79b9)) / f64::from(u32::MAX),
            mean: 0.0,
            delay: 1.0,
            exhaust: [0.0; HISTORY],
            cursor: 0,
            echo: 0.0,
            marine: 0.0,
            bubble: Ring::default(),
            submerged: 0.0,
        }
    }

    pub fn tune(&mut self, drive: Drive) {
        if !(drive.hz.is_finite() && drive.pipe.is_finite() && drive.load.is_finite()) {
            self.target.hz = 0.0;
            return;
        }
        if self.target.hz > 0.0 && self.target.gear != drive.gear {
            self.shift = 1.0;
        }
        self.target = drive;
        self.target.hz = drive.hz.clamp(0.0, 1000.0);
        self.target.load = drive.load.clamp(0.0, 1.0);
        self.target.pipe = drive.pipe.clamp(0.1, 10.0);
    }

    /// Pressure release at the open end reverses the sign. The round trip
    /// assumes 480 m/s in hot gas. Interpolate as the pipe length changes.
    fn pipe(&mut self, puff: f32) -> f32 {
        self.delay += (self.target.pipe * ROUND_TRIP - self.delay) * 0.001;
        let whole = self.delay as usize;
        let i = (self.cursor + HISTORY - whole) % HISTORY;
        let a = self.exhaust[i];
        let b = self.exhaust[(i + HISTORY - 1) % HISTORY];
        let reflected = a + (b - a) * (self.delay - whole as f32);
        self.echo += 0.23 * (reflected - self.echo);
        self.exhaust[self.cursor] = puff - 0.42 * self.echo;
        self.cursor = (self.cursor + 1) % HISTORY;
        puff - 0.21 * self.echo
    }

    fn fire(&mut self) {
        if self.target.marine {
            // Minnaert (1933), f ≈ 3.3 / radius in metres.
            let radius = 0.012 + 0.007 * noise(&mut self.seed);
            let force = 0.21 + 0.14 * noise(&mut self.seed);
            self.bubble.strike(3.3 / radius, 0.009, force);
        }
    }

    /// One sample at 48 kHz. The clock follows firing rate independently
    /// of variations in pressure and valve duration.
    pub fn sample(&mut self) -> f32 {
        if self.gain == 0.0 {
            if self.target.hz == 0.0 {
                return 0.0;
            }
            self.hz = self.target.hz;
            self.load = self.target.load;
            self.marine = f32::from(self.target.marine);
            self.delay = self.target.pipe * ROUND_TRIP;
        }
        let running = self.target.hz > 0.;
        if running {
            self.hz = self.speed.step(self.hz, self.target.hz);
        }
        self.load = self.charge.step(self.load, self.target.load);
        follow(&mut self.marine, f32::from(self.target.marine));
        // The clutch unloads the engine briefly. The actual gear ratio and
        // crank acceleration are already reflected in the incoming rate.
        self.shift = (self.shift - 1.0 / (0.11 * RATE)).max(0.0);
        let running = self.target.hz > 0.0;
        // More gas passes the pipe per second as the crank speeds up.
        let flow = 0.88 + 0.34 * (self.hz / 280.).min(1.);
        let level = flow * (0.34 + 0.78 * self.load) * (1.0 - 0.74 * self.shift);
        self.gain += 0.004 * (f32::from(running) * level - self.gain);
        if !running && self.gain < 1e-6 {
            self.gain = 0.0;
            // No pressure or clutch transient should survive a long stop.
            self.shift = 0.0;
            self.mean = 0.0;
            self.echo = 0.0;
            self.exhaust.fill(0.0);
            self.bubble = Ring::default();
            self.submerged = 0.0;
            return 0.0;
        }

        let previous = self.phase;
        self.phase += f64::from(self.hz) / f64::from(RATE);
        if self.phase as u64 != previous as u64 {
            self.fire();
        }
        let gas = self.target.engine.sample(self.hz, self.load, self.phase);
        let pressure = self.pipe(gas);
        self.submerged += 0.065 * (pressure - self.submerged);
        let water = self.submerged + self.bubble.sample();
        let sound = pressure + self.marine * (water - pressure);
        self.mean += 0.0014 * (sound - self.mean);
        self.gain * (sound - self.mean)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressure(motor: &mut Motor) -> f32 {
        (0..1600).map(|_| motor.sample().abs()).sum::<f32>() / 1600.0
    }

    #[test]
    fn changing_the_pipe_only_changes_the_wave_after_the_first_round_trip() {
        let mut short = Motor::new(4);
        let mut long = Motor::new(4);
        let drive = Drive {
            hz: 150.0,
            pipe: 1.0,
            ..Drive::default()
        };
        short.tune(drive);
        long.tune(Drive { pipe: 2.0, ..drive });
        let first = short.sample();
        assert_eq!(first, long.sample());
        for _ in 1..200 {
            assert_eq!(short.sample(), long.sample());
        }
        // The polarity of the recorded pressure depends on crank position.
        assert!((short.sample() - long.sample()) * first < 0.);
    }

    #[test]
    fn load_gear_and_stall_change_pressure_without_restarting_the_clock() {
        let mut motor = Motor::new(21);
        let mut drive = Drive {
            hz: 150.0,
            pipe: 2.85,
            gear: 1,
            ..Drive::default()
        };
        motor.tune(drive);
        pressure(&mut motor);
        let idle = pressure(&mut motor);
        drive.load = 1.0;
        motor.tune(drive);
        pressure(&mut motor);
        let pulling = pressure(&mut motor);
        assert!(pulling > 2.0 * idle);
        drive.gear = 2;
        motor.tune(drive);
        assert!(pressure(&mut motor) < 0.75 * pulling);
        for _ in 0..5 {
            motor.tune(drive);
            pressure(&mut motor);
        }
        assert!(pressure(&mut motor) > 0.85 * pulling);
        motor.tune(Drive::default());
        for _ in 0..3 {
            pressure(&mut motor);
        }
        assert_eq!(motor.sample(), 0.0);
    }
}
