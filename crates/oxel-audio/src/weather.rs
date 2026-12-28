//! Wind at the ears and the patter of rain, independent in the two ears.
pub use crate::rustle::Source;
use crate::{SAMPLE_RATE, live::low_pass, rustle::Rustle};
use glam::Vec3;

#[derive(Clone, Copy, Default)]
pub struct Weather {
    /// Relative air velocity in head axes (right, up, forward), m/s.
    pub wind: Vec3,
    pub cab: bool,
    pub crowns: Source,
    pub grass: Source,
    pub wires: Source,
    pub river: Source,
    pub spray: Source,
    pub falls: Source,
    pub rain_on_water: Source,
    /// Liquid precipitation, kg/(m² s).
    pub rain: f32,
    pub roof: bool,
    pub water: bool,
}

#[derive(Default)]
pub struct Air {
    ears: [Ear; 2],
    nearby: [Rustle; 7],
}

impl Air {
    pub fn tune(&mut self, mut weather: Weather) {
        if !weather.wind.is_finite() {
            weather.wind = Vec3::ZERO;
        }
        if !weather.rain.is_finite() {
            weather.rain = 0.;
        }
        for (i, source) in [
            weather.crowns,
            weather.grass,
            weather.wires,
            weather.river,
            weather.spray,
            weather.falls,
            weather.rain_on_water,
        ]
        .into_iter()
        .enumerate()
        {
            self.nearby[i].tune(source, i);
        }
        for (side, ear) in self.ears.iter_mut().enumerate() {
            if ear.seed == 0 {
                ear.seed = [0x4851_1935, 0x9a98_64ab][side];
            }
            let speed = weather.wind.length().min(75.);
            let direction = weather.wind.normalize_or_zero();
            // Air moving to the right hits the left ear first.
            let facing = if side == 0 { direction.x } else { -direction.x };
            let strength = speed / 25.;
            let shelter = if weather.cab { 0.13 } else { 1. };
            ear.wind =
                (strength * strength).min(2.) * shelter * (1. + 0.55 * facing - 0.1 * direction.z);
            ear.band = low_pass(
                (120. + 14. * speed) * (1. + 0.58 * facing) * if weather.cab { 0.38 } else { 1. },
            );
            ear.edge = if weather.cab {
                0.
            } else {
                0.024 * (1. + 0.95 * facing)
            };
            // Nearby strikes on about 0.15 square metres per ear. Assume
            // drops of 2 mg. Distant strikes merge into a softer wash.
            ear.rate = (weather.rain * 0.15 / 2e-6 / SAMPLE_RATE as f32).clamp(0., 0.2);
            let (hz, decay) = if weather.roof {
                (710., 0.996)
            } else if weather.water {
                (2850., 0.984)
            } else {
                (1650., 0.97)
            };
            ear.resonance =
                2. * decay * libm::cosf(std::f32::consts::TAU * hz / SAMPLE_RATE as f32);
            ear.loss = decay * decay;
        }
    }

    pub fn sample(&mut self) -> [f32; 2] {
        self.mix(1., 1.)
    }

    pub fn mix(&mut self, weather: f32, water: f32) -> [f32; 2] {
        let mut air = self.ears.each_mut().map(Ear::sample);
        let mut wet = [0.; 2];
        for (i, source) in self.nearby.iter_mut().enumerate() {
            source.mix(if (3..6).contains(&i) {
                &mut wet
            } else {
                &mut air
            });
        }
        std::array::from_fn(|i| air[i] * weather + wet[i] * water)
    }
}

#[derive(Default)]
struct Ear {
    seed: u32,
    wind: f32,
    speed: f32,
    band: f32,
    edge: f32,
    rough: f32,
    filter: f32,
    gust: f32,
    bass: f32,
    rate: f32,
    rain: f32,
    drops: [f32; 2],
    resonance: f32,
    loss: f32,
}

impl Ear {
    fn noise(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as f32 / u32::MAX as f32
    }

    fn sample(&mut self) -> f32 {
        let hiss = self.noise() - 0.5;
        self.speed += 0.001 * (self.wind - self.speed);
        self.filter += 0.001 * (self.band - self.filter);
        self.rough += 0.001 * (self.edge - self.rough);
        self.gust += self.filter * (hiss - self.gust);
        self.bass += 0.004 * (self.gust - self.bass);
        let wind = self.speed * (self.gust - self.bass + self.rough * hiss);
        self.rain += 0.001 * (self.rate - self.rain);
        let hit = if self.noise() < self.rain {
            0.009 * hiss
        } else {
            0.
        };
        let [last, before] = self.drops;
        let drop = hit + self.resonance * last - self.loss * before;
        self.drops = [drop, last];
        wind + drop + 0.4 * self.rain.sqrt() * hiss
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wind_grows_with_speed_and_rain_rings_where_it_lands() {
        let energy = |wind, rain, roof, water| {
            let mut air = Air::default();
            air.tune(Weather {
                wind: Vec3::Z * wind,
                rain,
                roof,
                water,
                ..Default::default()
            });
            (0..SAMPLE_RATE)
                .map(|_| {
                    let [a, b] = air.sample();
                    a * a + b * b
                })
                .sum::<f32>()
        };
        assert_eq!(energy(f32::NAN, f32::NAN, false, false), 0.);
        let breeze = energy(5., 0., false, false);
        assert!(breeze > 0. && energy(20., 0., false, false) > 4. * breeze);
        let soil = energy(0., 0.01, false, false);
        let lake = energy(0., 0.01, false, true);
        let roof = energy(0., 0.01, true, true);
        assert!(soil > 0. && lake > 0. && roof > soil.max(lake));
        assert!((soil - lake).abs() > 0.01 * soil);
    }
}

#[cfg(test)]
mod direction {
    use super::*;

    #[test]
    fn a_turn_exchanges_windward_and_lee_ears_and_a_cab_shields_both() {
        let energy = |wind, cab| {
            let mut air = Air::default();
            air.tune(Weather {
                wind,
                cab,
                ..Default::default()
            });
            let mut p = [0.; 2];
            for _ in 0..SAMPLE_RATE {
                for (sum, x) in p.iter_mut().zip(air.sample()) {
                    *sum += x * x;
                }
            }
            p
        };
        let [a, b] = energy(Vec3::X * 16., false);
        let [c, d] = energy(-Vec3::X * 16., false);
        assert!(a > 6. * b && d > 6. * c);
        let [e, f] = energy(Vec3::X * 16., true);
        assert!(e + f < 0.02 * (a + b));
    }
}
