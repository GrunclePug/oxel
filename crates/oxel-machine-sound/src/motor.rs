//! One valve opening per firing, with a damped return from the open tailpipe.

use std::f32::consts::TAU;

pub(super) const RATE: f32 = 48_000.0;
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
    /// Combustions per second over all cylinders. Zero when stalled.
    pub hz: f32,
    /// Fraction of full load.
    pub load: f32,
    /// Effective length of the exhaust in metres.
    pub pipe: f32,
    pub gear: i32,
    pub marine: bool,
}

const HISTORY: usize = 2048;

pub struct Motor {
    target: Drive,
    seed: u32,
    hz: f32,
    load: f32,
    gain: f32,
    shift: f32,
    phase: f32,
    size: f32,
    width: f32,
    turbulence: f32,
    filtered: f32,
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
            seed: (seed ^ 0x9e37_79b9).max(1),
            hz: 0.0,
            load: 0.0,
            gain: 0.0,
            shift: 0.0,
            phase: 1.0,
            size: 1.0,
            width: 1.0,
            turbulence: 0.0,
            filtered: 0.0,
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
        self.size = 1.0 + 0.085 * noise(&mut self.seed);
        self.width = 0.49 - 0.08 * self.load + 0.035 * noise(&mut self.seed);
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
        follow(&mut self.hz, self.target.hz);
        follow(&mut self.load, self.target.load);
        follow(&mut self.marine, f32::from(self.target.marine));
        // The clutch unloads the engine briefly. The actual gear ratio and
        // crank acceleration are already reflected in the incoming rate.
        self.shift = (self.shift - 1.0 / (0.11 * RATE)).max(0.0);
        let running = self.target.hz > 0.0;
        // More gas passes the pipe per second as the crank speeds up.
        let flow = 0.88 + 0.34 * (self.hz / 280.).min(1.);
        let level = flow * (0.22 + 0.47 * self.load) * (1.0 - 0.74 * self.shift);
        self.gain += 0.004 * (f32::from(running) * level - self.gain);
        if !running && self.gain < 1e-6 {
            self.gain = 0.0;
            self.phase = 1.0;
            // No pressure or clutch transient should survive a long stop.
            self.shift = 0.0;
            self.mean = 0.0;
            self.turbulence = 0.0;
            self.filtered = 0.0;
            self.echo = 0.0;
            self.exhaust.fill(0.0);
            self.bubble = Ring::default();
            self.submerged = 0.0;
            return 0.0;
        }

        self.phase += self.hz / RATE;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            self.fire();
        }
        // Quick rise, slower release. Both ends meet zero, so a new
        // cylinder can have a different strength without a step.
        let x = (self.phase / self.width).min(1.0);
        let tail = 1.0 - x;
        let puff = self.size * 9.48 * x * tail * tail * tail;
        self.turbulence += 0.26 * (noise(&mut self.seed) - self.turbulence);
        let gas = puff * (1.0 + (0.12 + 0.19 * self.load) * self.turbulence);
        self.filtered += 0.37 * (gas - self.filtered);
        let pressure = self.pipe(self.filtered);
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
        for _ in 0..200 {
            assert_eq!(short.sample(), long.sample());
        }
        assert!(short.sample() < long.sample());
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
