//! Crank-timed induction, combustion and contact forces on the head.
//! The two outputs radiate from the air box and the block respectively.
use super::{
    Engine,
    motor::{RATE, noise},
};
use std::f32::consts::TAU;

// Sample a damped sinusoidal impulse response by a two-pole recurrence.
// Impacts superpose, including when a valve closes during another burn.
struct Mode {
    a: f32,
    b: f32,
    impulse: f32,
    x: f32,
    y: f32,
}

impl Mode {
    fn new(hz: f32, decay_ms: f32, level: f32) -> Self {
        let r = libm::expf(-1000. / (decay_ms * RATE));
        let (sin, cos) = libm::sincosf(TAU * hz / RATE);
        Self {
            a: 2. * r * cos,
            b: r * r,
            impulse: level * sin,
            x: 0.,
            y: 0.,
        }
    }

    fn excite(&mut self, force: f32) -> f32 {
        let next = self.a * self.x - self.b * self.y + force * self.impulse;
        if next.abs() + self.x.abs() < 1e-12 {
            self.x = 0.;
            self.y = 0.;
        } else {
            self.y = self.x;
            self.x = next;
        }
        self.x
    }
}

pub(super) struct Head {
    engine: Engine,
    cylinders: f64,
    intake: [Mode; 6],
    casting: [Mode; 4],
    seats: [Mode; 3],
    injector: [Mode; 2],
    seed: u32,
    burn: f32,
    offset: f32,
    timing: f32,
    pressure: f32,
}

impl Head {
    pub fn new(engine: Engine, seed: u32) -> Self {
        // Estimated mouth-to-plenum length (m) and plenum volume (L).
        let (cylinders, duct, litres) = match engine {
            Engine::Pickup => (6., 0.43, 6.02),
            Engine::Rally => (4., 0.28, 2.80),
            Engine::Motorcycle => (2., 0.21, 0.96),
            Engine::Buggy => (4., 0.36, 3.44),
            Engine::SixWheeler => (8., 0.51, 8.35),
            Engine::Outboard => (4., 0.24, 3.90),
        };
        let quarter = 343. / (4. * duct);
        let helmholtz = 343. / TAU * (0.0035_f32 / (litres * 0.001 * duct)).sqrt();
        Self {
            engine,
            cylinders,
            seed,
            burn: 1.,
            pressure: 1.,
            timing: 0.,
            offset: 0.,
            intake: [
                Mode::new(helmholtz, 8., 0.04),
                Mode::new(quarter, 4.8, 0.08),
                Mode::new(3. * quarter, 2.4, 0.22),
                Mode::new(5. * quarter, 1.5, 0.14),
                // Shorter modes radiate the opening transient most
                // strongly with the throttle plate clear of the duct.
                Mode::new(11. * quarter, 0.72, 0.065),
                Mode::new(15. * quarter, 0.48, 0.080),
            ],
            casting: [
                Mode::new(114., 9., 0.16),
                Mode::new(327., 4.1, 0.20),
                Mode::new(733., 2.8, 0.17),
                Mode::new(1580., 1.2, 0.14),
            ],
            seats: [
                Mode::new(2470., 1.1, 0.046),
                Mode::new(4310., 0.75, 0.05),
                Mode::new(6930., 0.52, 0.04),
            ],
            injector: [Mode::new(5500., 0.46, 0.05), Mode::new(9370., 0.32, 0.045)],
        }
    }

    // Angle between plug firings and distance to the near face of
    // the block vary independently. Odd and even cylinders are on
    // opposite sides of the manifold on the V and opposed engines.
    fn visibility(&self, index: usize) -> f32 {
        let gap = match self.engine {
            Engine::Pickup => [0., 2., 2., 1., 1., 0.][index],
            Engine::SixWheeler => [0., 3., 3., 0., 2., 2., 1., 1.][index],
            Engine::Buggy => [0., 1., 0., 1.][index],
            Engine::Rally | Engine::Outboard => [0., 2., 3., 1.][index],
            Engine::Motorcycle => index as f32,
        };
        1.15 - 0.11 * gap
    }

    // In units of mean firings. The parallel twin has gaps of 270 and
    // 450 crank degrees. All other stock layouts have even firing gaps.
    fn crossing(&self, start: f64, end: f64, degrees: f64) -> Option<usize> {
        // Test the half-open interval (start, end]. Use the same addition
        // on both endpoints to avoid counting an exact hit again.
        let offset = self.cylinders * (1. - degrees / 720.);
        let a = start + offset;
        let b = end + offset;
        if self.engine == Engine::Motorcycle {
            let first = 2. * ((b * 0.5) as u64 as f64);
            if a < first {
                return Some(0);
            }
            return (a < first + 0.75 && b >= first + 0.75).then_some(1);
        }
        let n = b as u64;
        (a < n as f64).then(|| (n % self.cylinders as u64) as usize)
    }

    pub fn sample(&mut self, start: f64, phase: f64, load: f32) -> (f64, f32, f32, f32) {
        let mut thrust = 0.;
        if let Some(index) = self.crossing(start, phase, 0.) {
            // Idle has greater residual-gas and charge variation. Draw
            // one burn strength and one timing error per firing, never
            // add a broadband signal to the output.
            self.burn = 1. + (0.095 - 0.052 * load) * noise(&mut self.seed);
            self.offset = (2.5 - 1.3 * load) * noise(&mut self.seed) * self.cylinders as f32 / 720.;
            thrust = self.burn * self.visibility(index) * (1. + 0.1 * load);
        }
        // Smooth timing over a firing. Even the V8's worst 5° change
        // over its 90° interval perturbs the read rate by less than 6%.
        let step = (phase - start) as f32;
        let previous = self.timing;
        self.timing += step * (self.offset - self.timing);
        self.pressure += 8. * step * (self.burn - self.pressure);

        // Crank speed fluctuates through a power stroke. The cam sees a
        // fraction of the burn timing error. Advance both interval ends
        // by their respective offsets so a seat can never strike twice.
        let cam_start = start + 0.35 * f64::from(previous);
        let cam_end = phase + 0.35 * f64::from(self.timing);
        // Approximate events after firing TDC. The seat of the exhaust
        // valve closes near overlap. The intake shuts after bottom centre.
        let induction = if let Some(index) = self.crossing(cam_start, cam_end, 370.) {
            self.visibility(index) * (0.22 + 1.45 * load) * (1. + 0.23 * noise(&mut self.seed))
        } else {
            0.
        };
        let mut contact = 0.;
        if let Some(index) = self.crossing(cam_start, cam_end, 358.) {
            contact += self.visibility(index) * (0.90 + 0.20 * noise(&mut self.seed));
        }
        if let Some(index) = self.crossing(cam_start, cam_end, 571.) {
            contact += self.visibility(index) * (0.73 + 0.16 * noise(&mut self.seed));
        }
        let needle = if let Some(index) = self.crossing(cam_start, cam_end, 302.) {
            self.visibility(index) * (0.8 + 0.25 * noise(&mut self.seed))
        } else {
            0.
        };
        let sum =
            |modes: &mut [Mode], force| modes.iter_mut().map(|m| m.excite(force)).sum::<f32>();
        // Above 180 firings/s the overlapping strikes would keep
        // growing in RMS with the square root of event density. Match
        // the constant level of the dyno bands before overall flow gain.
        let rate = step * RATE;
        let scale = (180. / rate.max(180.)).sqrt();
        let mouth = scale * sum(&mut self.intake, induction);
        let steel = sum(&mut self.seats, contact) + sum(&mut self.injector, needle);
        let impact = 0.55 + 1.10 * (rate / 150.).min(1.);
        let block = scale * (sum(&mut self.casting, thrust) + impact * steel);
        (phase + f64::from(self.timing), self.pressure, mouth, block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_twin_alternates_short_and_long_gaps() {
        let head = Head::new(Engine::Motorcycle, 1);
        let strikes: Vec<_> = (0..1440)
            .filter_map(|angle| {
                let phase = f64::from(angle) / 360.;
                head.crossing(f64::from(angle - 1) / 360., phase, 0.)
                    .map(|i| (angle, i))
            })
            .collect();
        assert_eq!(strikes, [(0, 0), (270, 1), (720, 0), (990, 1)]);
    }

    #[test]
    fn successive_burns_vary_without_a_pitch_jump() {
        let mut head = Head::new(Engine::SixWheeler, 41);
        let step = 47. / f64::from(RATE);
        let mut last = 0.;
        let mut min = 1_f32;
        let mut max = 1_f32;
        for i in 0..48000 {
            let (phase, strength, _, _) =
                head.sample(f64::from(i) * step, f64::from(i + 1) * step, 0.);
            let rate = (phase - last) / step;
            assert!((0.94..=1.06).contains(&rate));
            min = min.min(strength);
            max = max.max(strength);
            last = phase;
        }
        assert!(max - min > 0.1);
    }
}
