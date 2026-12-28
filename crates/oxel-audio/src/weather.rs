//! Wind at the ears and the patter of rain, independent in the two ears.
use crate::{SAMPLE_RATE, live::low_pass};

#[derive(Clone, Copy, Default)]
pub struct Weather {
    /// Air velocity relative to the listener, m/s.
    pub wind: f32,
    /// Liquid precipitation, kg/(m² s).
    pub rain: f32,
    pub roof: bool,
    pub water: bool,
}

#[derive(Default)]
pub struct Air {
    ears: [Ear; 2],
}

impl Air {
    pub fn tune(&mut self, mut weather: Weather) {
        if !weather.wind.is_finite() {
            weather.wind = 0.;
        }
        if !weather.rain.is_finite() {
            weather.rain = 0.;
        }
        for (side, ear) in self.ears.iter_mut().enumerate() {
            if ear.seed == 0 {
                ear.seed = [0x4851_1935, 0x9a98_64ab][side];
            }
            let speed = weather.wind.clamp(0., 75.);
            let strength = speed / 25.;
            ear.wind = (strength * strength).min(2.);
            ear.band = low_pass(120. + 14. * speed);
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
        self.ears.each_mut().map(Ear::sample)
    }
}

#[derive(Default)]
struct Ear {
    seed: u32,
    wind: f32,
    speed: f32,
    band: f32,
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
        self.gust += self.band * (hiss - self.gust);
        self.bass += 0.004 * (self.gust - self.bass);
        let wind = self.speed * (self.gust - self.bass + 0.025 * hiss);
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
                wind,
                rain,
                roof,
                water,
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
