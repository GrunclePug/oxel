//! Gas downstream of the valves. A hot charge can leave some fuel behind.
//! The free jet starts at the lip, after the silencer.
use super::motor::{Cycle, RATE, Ring, noise};

#[derive(Default)]
struct Eddy {
    phase: f32,
    step: f32,
    strength: f32,
}

impl Eddy {
    // One convecting structure lasts four oscillations. Use the piecewise
    // quadratic approximation of a sine on each half wave.
    fn sample(&mut self, speed: f32, seed: &mut u32) -> f32 {
        if self.phase >= 4. || self.step == 0. {
            // Estimated shear layer scale of 18 mm. Strouhal number
            // near 0.2 (Yamamoto and Arndt, 1979), spread over eddy sizes.
            self.step = speed * (0.18 + 0.065 * noise(seed)) / (0.018 * RATE);
            self.phase = 0.;
            self.strength = noise(seed);
        }
        let x = self.phase.fract() * 2. - 1.;
        let window = self.phase * (4. - self.phase) * 0.25;
        self.phase += self.step;
        self.strength * window * window * x * (1. - x.abs()) * 4.
    }
}

pub(super) struct Exhaust {
    seed: u32,
    eddies: [Eddy; 3],
    velocity: f32,
    hot: f32,
    residual: f32,
    mixed: f32,
    release: f32,
    pressure: f32,
    bubble: Ring,
}

impl Exhaust {
    pub fn new(seed: u32) -> Self {
        Self {
            seed: (seed ^ 0x8970_a3b1).max(1),
            eddies: Default::default(),
            velocity: 0.,
            hot: 0.,
            residual: 0.,
            mixed: 0.,
            release: 0.,
            pressure: 0.,
            bubble: Ring::default(),
        }
    }

    pub fn jet(&mut self, target: f32, pressure: f32) -> f32 {
        // Allow for the gas held in the silencer. An individual
        // skipped cylinder cannot empty the whole pipe at once.
        self.velocity += (target - self.velocity) / (0.025 * RATE);
        if self.velocity < 1e-6 {
            self.velocity = 0.;
        }
        if self.velocity < 20. {
            return 0.;
        }
        // Lighthill (1952), subsonic jet power scales as speed^8.
        // The outgoing pressure wave modulates the mean discharge.
        let speed = self.velocity.min(300.);
        let v = speed / 300.;
        let amplitude = v * v * v * v;
        let shear: f32 = self
            .eddies
            .iter_mut()
            .map(|e| e.sample(speed, &mut self.seed))
            .sum();
        0.19 * amplitude * (1. + 1.8 * pressure).clamp(0., 2.) * shear
    }

    pub fn afterfire(&mut self, c: Cycle, stroke: bool) -> f32 {
        // Residence in the header is estimated at 45 ms, with slower
        // cooling at the wall. Track fuel masses in kg, never a timer
        // triggered by the pedal. Cold pipes purge the mixture unburnt.
        self.hot += (c.kelvin - self.hot) / (0.24 * RATE);
        let purge = 1. - 1. / (0.045 * RATE);
        self.residual = self.residual * purge + c.surplus / RATE;
        let reacted = self.residual.min(c.oxygen / RATE);
        self.residual -= reacted;
        self.mixed = self.mixed * purge + reacted;
        if self.residual < 1e-14 {
            self.residual = 0.;
        }
        if self.mixed < 1e-14 {
            self.mixed = 0.;
        }
        if stroke && self.hot > 800. && self.mixed > 3e-6 && c.oxygen > 0. {
            self.release += (self.mixed * 55000.).min(1.8);
            self.mixed = 0.;
        }
        // Finite rise of the new pressure front, followed by expansion.
        self.pressure += 0.18 * (self.release - self.pressure);
        self.release *= 0.976;
        if self.pressure < 1e-10 && self.release < 1e-10 {
            self.pressure = 0.;
            self.release = 0.;
        }
        self.pressure
    }

    pub fn hub(&mut self, flow: f32, stroke: bool) -> f32 {
        if stroke && flow > 0. {
            // Minnaert (1933), f ≈ 3.3 / radius in metres.
            let radius = 0.012 + 0.007 * noise(&mut self.seed);
            let force = (flow / 0.2).min(1.).sqrt() * (0.21 + 0.14 * noise(&mut self.seed));
            self.bubble.strike(3.3 / radius, 0.009, force);
        }
        self.bubble.sample()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn afterfire_requires_hot_residual_fuel_and_air_together() {
        fn lift(kelvin: f32, surplus: f32, oxygen: f32) -> f32 {
            let mut pipe = Exhaust::new(11);
            for i in 0..48000 {
                let pull = Cycle {
                    kelvin,
                    surplus,
                    ..Cycle::default()
                };
                assert_eq!(pipe.afterfire(pull, i % 200 == 0), 0.);
            }
            let off = Cycle {
                kelvin: 420.,
                oxygen,
                ..Cycle::default()
            };
            let mut peak = 0_f32;
            for i in 0..48000 {
                let pulse = pipe.afterfire(off, i % 200 == 0);
                peak = peak.max(pulse);
                if i > 12000 {
                    assert_eq!(pulse, 0.);
                }
            }
            peak
        }
        assert!(lift(1050., 0.0015, 0.005) > 0.5);
        assert_eq!(lift(520., 0.0015, 0.005), 0.);
        assert_eq!(lift(1050., 0., 0.005), 0.);
        assert_eq!(lift(1050., 0.0015, 0.), 0.);
    }

    #[test]
    fn no_bubbles_with_all_the_flow_through_the_relief() {
        let mut pipe = Exhaust::new(1);
        for i in 0..4800 {
            assert_eq!(pipe.hub(0., i % 500 == 0), 0.);
        }
        assert!(pipe.hub(0.05, true) > 0.);
    }

    #[test]
    fn faster_flow_moves_the_eddy_band_and_increases_power() {
        let measure = |v| {
            let mut jet = Exhaust::new(31);
            let (mut energy, mut crossings, mut previous) = (0., 0, 0.);
            for i in 0..48000 {
                let sample = jet.jet(v, 0.);
                if i >= 4800 {
                    energy += sample * sample;
                    crossings += u32::from(sample > 0. && previous <= 0.);
                }
                previous = sample;
            }
            (energy, crossings)
        };
        let (slow, low) = measure(140.);
        let (fast, high) = measure(280.);
        assert!((200. ..320.).contains(&(fast / slow)));
        assert!((1950..3200).contains(&high) && high * 10 > 17 * low);
    }
}
