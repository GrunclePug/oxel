//! One burst per passage of the free surface. A thin film parts under a
//! sole, deeper water closes behind it, and submerged legs push a longer
//! wave. The water returning to the surface travels separately from the boot.
use crate::motor::{RATE, noise};
use oxel_audio::live::{
    calls::{Kind, Take},
    impacts::{Wade, WadeAction},
};

/// Draw without replacement. Even across a refill, don't choose the
/// gesture we just heard. The bank guard limits this to 31 takes.
#[derive(Default)]
struct Choices {
    left: u32,
    last: u32,
}

impl Choices {
    fn draw(&mut self, bank: Kind, seed: &mut u32) -> Take {
        if self.left == 0 {
            self.left = (1 << bank.variants()) - 1;
        }
        let mut choices = self.left & !self.last;
        noise(seed);
        for _ in 0..*seed % choices.count_ones() {
            choices &= choices - 1;
        }
        let index = choices.trailing_zeros();
        self.last = 1 << index;
        self.left &= !self.last;
        bank.take(index as u8)
    }
}

#[derive(Clone, Copy, Default)]
struct Layer {
    take: Take,
    gain: f32,
    rate: f32,
    start: usize,
    end: usize,
}

#[derive(Default)]
pub(super) struct Passage {
    layers: [Layer; 3],
    count: usize,
    frame: usize,
    pub length: usize,
}

impl Passage {
    fn add(&mut self, take: Take, gain: f32, rate: f32, delay: f32) {
        let start = (delay * RATE).round() as usize;
        let end = start + (take.seconds() * f64::from(RATE) / f64::from(rate)).ceil() as usize;
        self.layers[self.count] = Layer {
            take,
            gain,
            rate,
            start,
            end,
        };
        self.count += 1;
        self.length = self.length.max(end);
    }

    pub fn sample(&mut self) -> f32 {
        let frame = self.frame;
        self.frame += 1;
        let mut pressure = 0.;
        for layer in &self.layers[..self.count] {
            if (layer.start..layer.end).contains(&frame) {
                pressure += layer.gain
                    * layer
                        .take
                        .pressure_at((frame - layer.start) as f32 * layer.rate);
            }
        }
        pressure
    }
}

#[derive(Default)]
pub(super) struct Boots {
    puddle: Choices,
    wading: Choices,
    slosh: Choices,
    lift: Choices,
    cloth: Choices,
}

impl Boots {
    pub fn cross(&mut self, w: Wade, serial: u64) -> Option<Passage> {
        if ![
            w.depth, w.speed, w.normal, w.area, w.spray, w.gravity, w.when,
        ]
        .into_iter()
        .all(f32::is_finite)
            || w.depth <= 0.
            || w.area <= 0.
        {
            return None;
        }
        // Water swept aside up to ankle height. Only the toe meets the
        // horizontal flow. Compress the energy range for close listening.
        let ankle = ((w.depth - 0.01) / 0.08).clamp(0., 1.);
        let jet = (0.6 * w.spray).clamp(0., 1.);
        let mass = 1000. * w.area.min(0.1) * w.depth.min(0.1);
        let across = 0.30 * w.speed.clamp(0., 15.);
        let normal = w.normal.clamp(0., 15.);
        let energy = 0.5 * mass * (normal * normal + across * across);
        if energy <= 0. {
            return None;
        }
        let drive = (energy / 0.06).sqrt().sqrt();
        let mut seed = (serial as u32).wrapping_mul(0x9e37_79b9)
            ^ energy.to_bits()
            ^ w.area.to_bits().rotate_left(13);
        seed = seed.max(1);
        let gain = (0.54 + 0.035 * noise(&mut seed)) * drive / (0.78 + drive);
        let rate = 0.96 + 0.038 * (normal + across).min(3.) + 0.048 * noise(&mut seed);
        let mut sound = Passage::default();
        let start = w.when.clamp(0., 0.5);
        let gravity = w.gravity.max(0.1);
        let (flight, drops) = match w.action {
            WadeAction::Stride => {
                // The shin pushes the surface while the sole stays below.
                // No slap, draining cloth or returning jet.
                let wave = self.slosh.draw(Kind::Slosh, &mut seed);
                let stretch = 1. - 0.19 * w.depth.min(1.);
                sound.add(wave, gain * 0.82, rate * stretch, start);
                return Some(sound);
            }
            WadeAction::Leave => {
                let lift = self.lift.draw(Kind::Lift, &mut seed);
                sound.add(lift, gain * 0.52, rate, start);
                // Cloth drains from roughly boot height once the leg clears.
                (
                    (2. * (0.045 + 0.07 * ankle) / gravity).sqrt(),
                    0.10 + 0.12 * ankle,
                )
            }
            WadeAction::Enter => {
                if ankle < 1. {
                    let slap = self.puddle.draw(Kind::Puddle, &mut seed);
                    sound.add(slap, gain * (1. - ankle).sqrt(), rate, start);
                }
                if ankle > 0. {
                    let splash = self.wading.draw(Kind::Wading, &mut seed);
                    sound.add(splash, gain * ankle.sqrt(), rate, start);
                }
                // Time of flight from the solver's vertical ejection speed.
                (2. * w.spray / gravity, 0.24 * jet)
            }
        };
        if drops > 0. {
            let cloth = self.cloth.draw(Kind::Cloth, &mut seed);
            sound.add(
                cloth,
                gain * drops,
                1. + 0.10 * noise(&mut seed),
                start + flight.min(0.65),
            );
        }
        Some(sound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_foot_uses_every_take_before_repeating_one() {
        for bank in [
            Kind::Puddle,
            Kind::Wading,
            Kind::Slosh,
            Kind::Lift,
            Kind::Cloth,
        ] {
            let mut choices = Choices::default();
            let mut seed = 42;
            let mut last = 0;
            for _ in 0..8 {
                let mut seen = 0;
                for _ in 0..bank.variants() {
                    choices.draw(bank, &mut seed);
                    assert_ne!(last, choices.last);
                    assert_eq!(seen & choices.last, 0);
                    seen |= choices.last;
                    last = choices.last;
                }
                assert_eq!(seen.count_ones(), u32::from(bank.variants()));
            }
        }
    }

    #[test]
    fn a_larger_faster_foot_sends_more_water_up_and_it_takes_longer_to_return() {
        let base = Wade {
            depth: 0.01,
            speed: 1.5,
            normal: 0.5,
            spray: 1.,
            area: 0.014,
            gravity: 9.81,
            ..Default::default()
        };
        let first = |w| Boots::default().cross(w, 0).unwrap();
        let walk = first(base);
        let run = first(Wade {
            speed: 4.,
            normal: 1.4,
            spray: 2.,
            ..base
        });
        let broad = first(Wade {
            area: 0.033,
            ..base
        });
        let strength = |step: &Passage| step.layers[0].gain;
        assert!(strength(&run) > strength(&broad));
        assert!(strength(&broad) > strength(&walk));
        assert_eq!(
            walk.layers[1].start,
            (2. * RATE / base.gravity).round() as usize
        );
        assert_eq!(
            run.layers[1].start,
            (4. * RATE / base.gravity).round() as usize
        );
        let light = first(Wade {
            gravity: 0.5 * base.gravity,
            ..base
        });
        assert_eq!(light.layers[1].start, run.layers[1].start);
        // No heel slap or falling spray when the boot stays submerged.
        let knee = first(Wade {
            action: WadeAction::Stride,
            depth: 0.4,
            spray: 0.,
            ..base
        });
        let waist = first(Wade {
            action: WadeAction::Stride,
            depth: 1.,
            spray: 0.,
            ..base
        });
        assert_eq!(knee.count, 1);
        assert_eq!(waist.count, 1);
        assert!(waist.layers[0].rate < knee.layers[0].rate);
        let landing = first(Wade {
            depth: 1.,
            spray: 2.,
            ..base
        });
        assert_eq!(landing.count, 2);
        let later = first(Wade {
            when: 0.0125,
            ..base
        });
        for (a, b) in later.layers.iter().zip(walk.layers).take(walk.count) {
            assert_eq!(a.start, b.start + 600);
            assert_eq!(a.end, b.end + 600);
        }
        let lift = first(Wade {
            depth: 1.,
            action: WadeAction::Leave,
            spray: 0.,
            ..base
        });
        assert_eq!(lift.count, 2);
        assert!(lift.layers[1].start > 0);
        for empty in [
            Wade { area: 0., ..base },
            Wade { depth: 0., ..base },
            Wade {
                normal: 0.,
                speed: 0.,
                ..base
            },
            Wade {
                speed: f32::NAN,
                ..base
            },
        ] {
            assert!(Boots::default().cross(empty, 0).is_none());
        }
    }
}
