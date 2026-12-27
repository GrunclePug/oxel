//! Hull wash, spray and the bubbles left astern.
use super::contacts::{Contact, Impact, Material};
use super::motor::{RATE, Ring, follow, noise};
use oxel_audio::live::Path;

#[derive(Clone, Copy, Default)]
pub struct Water {
    pub path: Path,
    /// Speed through the water in m/s. Zero for a dry hull.
    pub speed: f32,
    /// Dynamic lift on the forward part of the wet hull, N.
    pub bow: f32,
    /// Water thrown off the chines, m³/s.
    pub spray: f32,
    /// Shaft power left in the wake after thrust, W.
    pub wash: f32,
}

#[derive(Default)]
pub struct Surf {
    target: [f32; 4],
    level: [f32; 4],
    seed: u32,
    bands: [f32; 4],
    steady: f32,
    chine: Option<Impact>,
    loaded: bool,
    foam: f32,
    large: Ring,
    small: Ring,
}

impl Surf {
    pub fn tune(&mut self, water: Water) {
        if self.seed == 0 {
            self.seed = 0x99f6_e502;
        }
        // Half levels for the mix. The wake is driven by power, so its
        // pressure amplitude grows as the square root of that fraction.
        let level = |x: f32, half: f32| {
            if x.is_finite() && x > 0. {
                x / (half + x)
            } else {
                0.
            }
        };
        self.target = [
            level(water.speed, 7.),
            level(water.bow, 5_000.),
            level(water.spray, 0.1),
            level(water.wash, 70_000.).sqrt(),
        ];
    }

    // Minnaert (1933), f ≈ 3300 / radius in mm. Small pockets trapped by
    // falling spray ring higher and die sooner than those in the wake.
    fn bubbles(&mut self, splash: f32) -> f32 {
        let chance = (noise(&mut self.seed) + 1.) * (0.5 * RATE);
        let fine = 320. * splash;
        if chance < fine {
            let radius = 1.65 + noise(&mut self.seed);
            self.small.strike(3300. / radius, 0.0018, 0.065 * splash);
        } else if chance < fine + 125. * self.foam {
            let radius = 8. + 5. * noise(&mut self.seed);
            self.large.strike(3300. / radius, 0.006, 0.09 * self.foam);
        }
        self.small.sample() + self.large.sample()
    }

    /// One mono sample at 48 kHz.
    pub fn sample(&mut self) -> f32 {
        for (level, target) in self.level.iter_mut().zip(self.target) {
            follow(level, target);
        }
        let [speed, bow, spray, wash] = self.level;
        // A sharp rise in support slaps the bow. Aerated water breaks up
        // for longer, even when the propeller has stopped.
        self.steady += (bow - self.steady) / (0.07 * RATE);
        self.foam += (wash + 0.3 * speed - self.foam) / (0.18 * RATE);
        if self.steady < 1e-7 {
            self.steady = 0.;
        }
        if self.foam < 1e-7 {
            self.foam = 0.;
        }
        // Detect re-entry on the smoothed bow force, independent of how
        // often the simulation reports it. Re-arm after the crest passes.
        let slap = (bow - self.steady).max(0.);
        if slap < 0.055 {
            self.loaded = false;
        } else if !self.loaded && slap > 0.18 {
            self.loaded = true;
            let chine = self.chine.get_or_insert_with(|| Impact::new(self.seed));
            // Approximate a 12 ms pressure pulse on the forward panels.
            let impulse = 0.012 * 5000. * bow / (1. - bow).max(0.05);
            chine.strike(Contact {
                materials: [Material::Hull, Material::Water],
                impulse,
                speed: 0.45 + 2. * speed,
                wetness: 1.,
                ..Contact::default()
            });
        }
        let transient = self.chine.as_mut().map_or(0., Impact::sample);
        if speed + bow + spray + wash == 0. && self.foam < 1e-5 {
            self.foam = 0.;
            return transient;
        }
        let splash = spray + 0.5 * slap;
        let roughness = noise(&mut self.seed);
        for (band, pole) in self.bands.iter_mut().zip([0.006, 0.032, 0.12, 0.48]) {
            *band += pole * (roughness - *band);
        }
        let [slow, low, mid, high] = self.bands;
        let hull = (0.65 * speed + 0.72 * bow + 1.1 * slap) * (low - slow);
        let wake = (0.18 * speed + 0.38 * self.foam) * (mid - low);
        let hiss = 0.24 * splash * (high - mid);
        libm::tanhf(transient + hull + wake + hiss + self.bubbles(splash))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(surf: &mut Surf, count: usize) -> (f32, f32) {
        let (mut energy, mut difference, mut last) = (0., 0., 0.);
        for _ in 0..count {
            let s = surf.sample();
            assert!(s.abs() < 1.);
            energy += s * s;
            difference += (s - last) * (s - last);
            last = s;
        }
        (energy / count as f32, difference / count as f32)
    }

    #[test]
    fn repeated_reports_do_not_restart_the_bubbles() {
        let water = Water {
            speed: 11.,
            bow: 6000.,
            spray: 0.18,
            wash: 32_000.,
            ..Water::default()
        };
        let mut continuous = Surf::default();
        let mut ticked = Surf::default();
        continuous.tune(water);
        for i in 0..48_000 {
            if i % 192 == 0 {
                ticked.tune(water);
            }
            assert_eq!(continuous.sample(), ticked.sample());
        }
    }

    #[test]
    fn spray_is_brighter_than_the_hull_and_the_wake_outlasts_thrust() {
        let mut surf = Surf::default();
        let mut water = Water::default();
        surf.tune(water);
        assert_eq!(measure(&mut surf, 4800).0, 0.);
        water.speed = 2.;
        surf.tune(water);
        let slow = measure(&mut surf, 24_000).0;
        water.speed = 12.;
        surf.tune(water);
        let (hull, dull) = measure(&mut surf, 24_000);
        assert!(slow > 0. && hull > 4. * slow);
        water.bow = 8_000.;
        surf.tune(water);
        assert!(measure(&mut surf, 24_000).0 > 1.5 * hull);
        water.spray = 0.2;
        surf.tune(water);
        let (total, bright) = measure(&mut surf, 24_000);
        assert!(bright / total > 2. * dull / hull);

        let mut prop = Surf::default();
        prop.tune(Water {
            wash: 32_000.,
            ..Water::default()
        });
        let washing = measure(&mut prop, 48_000).0;
        prop.tune(Water::default());
        let trailing = measure(&mut prop, 24_000).0;
        assert!(trailing > 0. && trailing < washing);
        measure(&mut prop, 96_000);
        assert_eq!(prop.sample(), 0.);
    }
}
