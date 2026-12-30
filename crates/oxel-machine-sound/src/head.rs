//! Crank-timed induction, combustion and contact forces on the head.
//! The two outputs radiate from the air box and the block respectively.
use super::{
    Cycle, Engine,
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

pub(super) struct Stroke {
    pub phase: f64,
    pub charge: f32,
    pub opening: bool,
    pub pumping: f32,
    pub mouth: f32,
    pub block: f32,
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
    skipped: f32,
    fired: [bool; 8],
    pumping: Mode,
    starter: [Mode; 2],
    pinion: f64,
    offset: f32,
    timing: f32,
    pressure: f32,
}

impl Head {
    pub fn new(engine: Engine, seed: u32) -> Self {
        // Estimated mouth-to-plenum length (m) and plenum volume (L).
        let (cylinders, duct, litres) = match engine {
            Engine::Pickup => (6., 0.43, 6.02),
            Engine::Sedan => (4., 0.48, 2.80),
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
            skipped: 0.,
            fired: [true; 8],
            pumping: Mode::new(174., 2.4, 0.55),
            starter: [Mode::new(820., 1.8, 0.085), Mode::new(2170., 0.82, 0.06)],
            pinion: 0.,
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
                if engine == Engine::Pickup {
                    Mode::new(78., 7.5, 0.19)
                } else {
                    Mode::new(114., 9., 0.16)
                },
                Mode::new(327., 4.1, 0.31),
                Mode::new(733., 2.8, 0.35),
                Mode::new(1580., 1.2, 0.23),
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
            Engine::Rally | Engine::Sedan | Engine::Outboard => [0., 2., 3., 1.][index],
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

    pub fn prime(&mut self, cycle: Cycle) {
        self.burn = 1. - cycle.cut;
        self.pressure = self.burn;
        self.fired.fill(self.burn > 0.);
    }

    pub fn sample(&mut self, start: f64, phase: f64, load: f32, cycle: Cycle) -> Stroke {
        let mut thrust = 0.;
        let mut rocking = 0.;
        let mut compression = 0.;
        if let Some(index) = self.crossing(start, phase, 0.) {
            // Idle has greater residual-gas and charge variation. Draw
            // one burn strength and one timing error per firing, never
            // add a broadband signal to the output.
            // Distribute the governor's mean cut across individual charges.
            self.skipped += cycle.cut;
            self.fired[index] = self.skipped < 1.;
            self.skipped -= f32::from(!self.fired[index]);
            self.burn = f32::from(self.fired[index])
                * (1. + (0.095 - 0.052 * load) * noise(&mut self.seed));
            if !self.fired[index] {
                compression = self.visibility(index)
                    * (0.24 + 2.8 * cycle.brake + 0.7 * f32::from(cycle.starter));
            }
            self.offset = (2.5 - 1.3 * load) * noise(&mut self.seed) * self.cylinders as f32 / 720.;
            thrust = self.burn * self.visibility(index) * (1. + 0.1 * load);
            // Opposite heads push across the mounts in opposite directions.
            // Follow the bank of each firing, including consecutive hits on
            // the same side of a cross-plane V8.
            let side = match self.engine {
                Engine::Pickup => [1., -1., 1., -1., 1., -1.][index],
                Engine::SixWheeler => [1., -1., 1., -1., -1., 1., -1., 1.][index],
                Engine::Buggy => [1., 1., -1., -1.][index],
                _ => 0.,
            };
            // The pickup body radiates the two banks unevenly. Vary the
            // impulse passed to the mounts without changing the crank.
            rocking = if self.engine == Engine::Pickup {
                side * thrust * (0.50 + 1.85 * load) * (1. + 0.63 * noise(&mut self.seed))
            } else {
                side * thrust * (0.25 + 1.65 * load)
            };
        }
        // Smooth timing over a firing. Even the V8's worst 5° change
        // over its 90° interval perturbs the read rate by less than 6%.
        let step = (phase - start) as f32;
        let previous = self.timing;
        self.timing += step * (self.offset - self.timing);
        self.pressure += (8. * step).max(0.01) * (self.burn - self.pressure);

        if self.pressure < 1e-10 {
            self.pressure = 0.;
        }
        // Crank speed fluctuates through a power stroke. The cam sees a
        // fraction of the burn timing error. Advance both interval ends
        // by their respective offsets so a seat can never strike twice.
        let cam_start = start + 0.35 * f64::from(previous);
        let cam_end = phase + 0.35 * f64::from(self.timing);
        // Approximate events after firing TDC. The seat of the exhaust
        // valve closes near overlap. The intake shuts after bottom centre.
        let induction = if let Some(index) = self.crossing(cam_start, cam_end, 370.) {
            self.visibility(index)
                * (0.22 + 1.45 * (load + cycle.induction).min(1.))
                * (1. + 0.23 * noise(&mut self.seed))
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
        // A cylinder without a burn draws a rarefaction into the header
        // on opening. The pressure difference rises under engine braking.
        let opening = self.crossing(cam_start, cam_end, 130.);
        let vacuum = opening
            .filter(|&i| !self.fired[i])
            .map_or(0., |i| -self.visibility(i) * (0.10 + 3.0 * cycle.brake));
        let pumping = self.pumping.excite(vacuum);
        let needle = if let Some(index) = self.crossing(cam_start, cam_end, 302.)
            && self.fired[index]
        {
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
        // The number of valve and injector impacts per second already
        // falls at idle. Keep the strength of each contact.
        let steel = sum(&mut self.seats, contact) + sum(&mut self.injector, needle);

        // Approximate a 120-tooth ring gear. Pinion impacts slow down
        // on each compression and stop as the overrunning clutch releases.
        let mut tooth = 0.;
        if cycle.starter {
            let last = self.pinion;
            let t = phase.fract() as f32 - 0.5;
            let drag = 1.08 - 0.96 * t * t;
            self.pinion += 240. * f64::from(step * drag) / self.cylinders;
            if self.pinion as u64 != last as u64 {
                tooth = 0.8 + 0.15 * noise(&mut self.seed);
            }
        }
        let force = thrust + compression;
        let low = self.casting[0].excite(force + rocking);
        let body = sum(&mut self.casting[1..], force);
        // The hood screens the higher casting and valve sounds.
        let block = if self.engine == Engine::Pickup {
            low + 0.55 * (body + 1.65 * steel)
        } else {
            low + body + 1.65 * steel
        };
        let block = scale * block + sum(&mut self.starter, tooth);
        Stroke {
            phase: phase + f64::from(self.timing),
            charge: self.pressure,
            opening: opening.is_some(),
            pumping,
            mouth,
            block,
        }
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
    fn pinion_drives_the_block_before_the_first_combustion() {
        let mut cycle = Cycle {
            cut: 1.,
            starter: true,
            ..Cycle::default()
        };
        let mut head = Head::new(Engine::Pickup, 11);
        head.prime(cycle);
        let mut block = 0.;
        let step = 16. / f64::from(RATE);
        for i in 0..24000 {
            let stroke = head.sample(f64::from(i) * step, f64::from(i + 1) * step, 0., cycle);
            assert_eq!(stroke.charge, 0.);
            block += stroke.block * stroke.block;
        }
        assert!(block > 10.);
        cycle.cut = 0.;
        cycle.starter = false;
        for i in 24000..28000 {
            head.sample(f64::from(i) * step, f64::from(i + 1) * step, 0., cycle);
        }
        assert!(head.pressure > 0.8);
    }

    #[test]
    fn a_half_cut_skips_alternate_charges_without_stopping_the_valves() {
        let cycle = Cycle {
            cut: 0.5,
            ..Cycle::default()
        };
        let mut head = Head::new(Engine::Pickup, 37);
        let mut openings = 0;
        let mut burns = 0;
        for i in 0..48000 {
            let stroke = head.sample(f64::from(i) / 200., f64::from(i + 1) / 200., 0., cycle);
            openings += usize::from(stroke.opening);
            if i % 200 == 199 && head.burn > 0. {
                burns += 1;
            }
        }
        assert_eq!((openings, burns), (240, 120));
    }

    #[test]
    fn successive_burns_vary_without_a_pitch_jump() {
        let mut head = Head::new(Engine::SixWheeler, 41);
        let step = 47. / f64::from(RATE);
        let mut last = 0.;
        let mut min = 1_f32;
        let mut max = 1_f32;
        for i in 0..48000 {
            let Stroke {
                phase,
                charge: strength,
                ..
            } = head.sample(
                f64::from(i) * step,
                f64::from(i + 1) * step,
                0.,
                Cycle::default(),
            );
            let rate = (phase - last) / step;
            assert!((0.94..=1.06).contains(&rate));
            min = min.min(strength);
            max = max.max(strength);
            last = phase;
        }
        assert!(max - min > 0.1);
    }
}
