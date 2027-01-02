//! Air torn by a jet, with a slower, intermittent wash from the hot gases.
use super::motor::{RATE, noise};
use oxel_audio::live::{Path, Voice};
use oxel_vehicle::burn::plume::Plume;

#[derive(Clone, Copy, Default)]
pub struct Fire {
    pub path: Path,
    /// Mechanical power of the exhaust, W. Zero for a flame without a jet.
    pub jet: f32,
    /// Heat carried by the flame, W.
    pub heat: f32,
    /// Effective exit diameter, m.
    pub width: f32,
}

impl Fire {
    /// Nearby nozzles share a voice. Add powers and exit areas, not pressures.
    pub fn add(&mut self, p: &Plume) {
        if p.flow > 0. {
            self.jet += (0.5 * p.force * p.force / p.flow) as f32;
            self.heat += (p.flow * p.r * p.t) as f32;
            self.width = libm::hypotf(self.width, p.exit as f32);
        }
    }
}

#[derive(Default)]
pub(super) struct Roar {
    voice: Voice,
    source: Gas,
}

impl Roar {
    pub fn reset(&mut self) {
        self.voice.reset();
    }

    pub fn tune(&mut self, fire: Fire, index: usize) {
        if self.voice.aim(fire.path) {
            self.source = Gas {
                seed: 0x489c_14e7 ^ index as u32,
                ..Gas::default()
            };
        }
        self.source.tune(fire);
    }
    pub fn mix(&mut self, out: &mut [f32; 2], gain: f32) {
        self.voice.mix(out, || gain * self.source.sample());
    }
}

#[derive(Default)]
struct Gas {
    seed: u32,
    target: [f32; 3],
    level: [f32; 3],
    low: f32,
    slow: f32,
    air: f32,
    flutter: f32,
    crackle: f32,
}

impl Gas {
    fn tune(&mut self, fire: Fire) {
        let finite = |x: f32| if x.is_finite() { x.max(0.) } else { 0. };
        // Assume 0.5% acoustic efficiency. Compress the range of powers
        // before the mix, which must still leave room for nearby boots.
        let pressure = (0.005 * finite(fire.jet)).sqrt();
        let heat = finite(fire.heat).sqrt();
        let hz = (120. / finite(fire.width).max(0.1)).clamp(48., 900.);
        self.target = [
            8. * pressure / (1300. + pressure),
            0.64 * heat / (350. + heat),
            std::f32::consts::TAU * hz / RATE,
        ];
    }

    fn sample(&mut self) -> f32 {
        for (level, target) in self.level.iter_mut().zip(self.target) {
            *level += 0.001 * (target - *level);
            if *level < 1e-7 {
                *level = 0.;
            }
        }
        let [jet, heat, pole] = self.level;
        if jet + heat == 0. {
            return 0.;
        }
        let hiss = noise(&mut self.seed);
        self.low += pole * (hiss - self.low);
        self.slow += 0.003 * (self.low - self.slow);
        self.air += 0.31 * (hiss - self.air);
        self.flutter += 0.0007 * (hiss - self.flutter);
        if hiss.abs() < 0.0006 * heat {
            self.crackle = 1.;
        }
        self.crackle *= 0.989;
        let gust = (1. + 17. * self.flutter).clamp(0.25, 2.);
        let flame = self.air * (0.23 * gust + 0.52 * self.crackle);
        // Compensation for the noise bandwidth lost as nozzle size grows.
        let roar = (self.low - self.slow) * (0.02 / pole.max(0.001)).sqrt() + 0.076 * self.air;
        jet * roar * (0.7 + 0.3 * gust) + heat * flame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_nozzle_is_deeper_and_a_fire_needs_no_thrust() {
        let mut gas = Gas {
            seed: 579,
            ..Default::default()
        };
        gas.tune(Fire {
            heat: 50_000.,
            width: 0.4,
            ..Default::default()
        });
        let narrow = gas.target[2];
        let heat = (0..24_000).map(|_| gas.sample().abs()).sum::<f32>();
        assert!(heat > 1.);
        gas.tune(Fire {
            jet: 1e9,
            width: 2.,
            ..Default::default()
        });
        assert!(gas.target[2] < narrow * 0.3);
        assert!((0..24_000).map(|_| gas.sample().abs()).sum::<f32>() > 2. * heat);
    }
}
