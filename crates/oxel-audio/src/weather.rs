//! Recorded wind and water, wire vibration and the patter of rain.
pub use crate::rustle::Source;
use crate::{
    SAMPLE_RATE,
    ambience::{self, Tape},
    live::low_pass,
    rustle::Rustle,
};
use glam::Vec3;

/// Source credits and licences for the wind and water banks.
pub const CREDIT: &str = include_str!("../recordings/NOTICES.md");

#[derive(Clone, Copy, Default)]
pub struct Weather {
    /// Relative air velocity in head axes (right, up, forward), m/s.
    pub wind: Vec3,
    pub cab: bool,
    pub crowns: Source,
    pub grass: Source,
    pub wires: Source,
    pub brook: Source,
    pub river: Source,
    pub shore: Source,
    pub falls: Source,
    pub rain_on_water: Source,
    /// Liquid precipitation, kg/(m² s).
    pub rain: f32,
    pub roof: bool,
    pub water: bool,
}

pub struct Air {
    ears: [Ear; 2],
    gusts: Tape,
    field: [Tape; 2],
    rain: [Tape; 2],
    plants: [Rustle; 2],
    wires: Rustle,
    pond: Rustle,
    water: [Rustle; 4],
}

impl Default for Air {
    fn default() -> Self {
        Self {
            ears: Default::default(),
            gusts: Tape::new(ambience::GUSTS.bytes(), 0),
            field: [
                Tape::new(ambience::FIELD.bytes(), 1),
                Tape::new(ambience::FIELD.bytes(), 2),
            ],
            rain: [
                Tape::new(ambience::RAIN.bytes(), 0),
                Tape::new(ambience::RAIN.bytes(), 1),
            ],
            plants: [
                Rustle::new(ambience::LEAVES.bytes(), 0.16, 1),
                Rustle::new(ambience::GRASS.bytes(), 0.12, 2),
            ],
            wires: Rustle::new(ambience::FIELD.bytes(), 0.08, 3),
            pond: Rustle::new(ambience::POND.bytes(), 0.12, 4),
            water: [
                Rustle::new(ambience::BROOK.bytes(), 0.14, 5),
                Rustle::new(ambience::RIVER.bytes(), 0.13, 6),
                Rustle::new(ambience::SHORE.bytes(), 0.12, 7),
                Rustle::new(ambience::ROCKS.bytes(), 0.15, 8),
            ],
        }
    }
}

impl Air {
    pub fn tune(&mut self, mut weather: Weather) {
        if !weather.wind.is_finite() {
            weather.wind = Vec3::ZERO;
        }
        if !weather.rain.is_finite() {
            weather.rain = 0.;
        }
        self.plants[0].tune(weather.crowns);
        self.plants[1].tune(weather.grass);
        self.wires.wire(weather.wires);
        self.pond.tune(weather.rain_on_water);
        for (sound, source) in
            self.water
                .iter_mut()
                .zip([weather.brook, weather.river, weather.shore, weather.falls])
        {
            sound.tune(source);
        }
        let speed = weather.wind.length().min(75.);
        let direction = weather.wind.normalize_or_zero();
        let strength = speed / 25.;
        let shelter = if weather.cab { 0.13 } else { 1. };
        let level = 0.034 * (strength * strength).min(2.) * shelter * (1. - 0.1 * direction.z);
        let band = (120. + 14. * speed) * if weather.cab { 0.38 } else { 1. };
        for (side, ear) in self.ears.iter_mut().enumerate() {
            if ear.seed == 0 {
                ear.seed = [0x4851_1935, 0x9a98_64ab][side];
            }
            // A rightward flow reaches the left ear first. The long waves
            // wrap around the head (about 2 dB across the ears). Shadow
            // the upper end of the gust and the local rush a little more.
            let facing = if side == 0 { direction.x } else { -direction.x };
            ear.wind = level * (1. + 0.115 * facing);
            ear.band = low_pass(band * (1. + 0.12 * facing));
            ear.edge = if weather.cab {
                0.
            } else {
                (0.07 + 0.016 * speed).min(0.45) * (1. + 0.16 * facing)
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
        // The same gust crosses the head. Higher speeds bring out the
        // more local rush of the open field, strongest on the windward ear.
        let gust = if self.ears.iter().any(|e| e.wind > 0. || e.speed > 1e-8) {
            self.gusts.sample()
        } else {
            0.
        };
        let mut air = std::array::from_fn(|i| {
            self.ears[i].sample(gust, &mut self.field[i], &mut self.rain[i])
        });
        for plants in &mut self.plants {
            plants.mix(&mut air);
        }
        self.wires.mix(&mut air);
        self.pond.mix(&mut air);
        let mut wet = [0.; 2];
        for current in &mut self.water {
            current.mix(&mut wet);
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

    fn sample(&mut self, gust: f32, field: &mut Tape, rain: &mut Tape) -> f32 {
        self.speed += 0.001 * (self.wind - self.speed);
        let wind = if self.speed < 1e-8 && self.wind == 0. {
            self.speed = 0.;
            0.
        } else {
            self.filter += 0.001 * (self.band - self.filter);
            self.rough += 0.001 * (self.edge - self.rough);
            if self.rough < 1e-8 {
                self.rough = 0.;
            }
            self.gust += self.filter * (gust - self.gust);
            self.speed * (self.gust + self.rough * field.sample())
        };
        self.rain += 0.001 * (self.rate - self.rain);
        if self.rain < 1e-8 && self.rate == 0. {
            self.rain = 0.;
            self.drops = [0.; 2];
            return wind;
        }
        let hit = if self.noise() < self.rain {
            0.009 * (self.noise() - 0.5)
        } else {
            0.
        };
        let [last, before] = self.drops;
        let drop = hit + self.resonance * last - self.loss * before;
        self.drops = [drop, last];
        wind + drop + 0.12 * self.rain.sqrt() * rain.sample()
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
    fn the_first_gust_has_no_sharp_click() {
        let mut air = Air::default();
        air.tune(Weather {
            wind: Vec3::X * 16.,
            ..Default::default()
        });
        // Listen for a short snap over the slower changes in level.
        // Compare two milliseconds of first differences with the
        // surrounding tenth of a second in the windward ear.
        let mut last = 0.;
        let mut changes = [0.; 500];
        for energy in &mut changes {
            for _ in 0..SAMPLE_RATE / 500 {
                let x = air.sample()[0];
                *energy += (x - last) * (x - last);
                last = x;
            }
        }
        for (i, span) in changes.windows(51).enumerate() {
            let average = span.iter().sum::<f32>() / span.len() as f32;
            let ratio = span[25] / average;
            assert!(
                ratio < 5.,
                "wind at {} ms peaked at {ratio} times local power",
                2 * (i + 25)
            );
        }
    }

    #[test]
    fn a_turn_exchanges_windward_and_lee_ears_and_a_cab_shields_both() {
        let energy = |wind, cab| {
            let mut air = Air::default();
            air.tune(Weather {
                wind,
                cab,
                ..Default::default()
            });
            let mut p = [0_f64; 2];
            let mut high = [0_f64; 2];
            let mut low = [0_f64; 2];
            let k = f64::from(low_pass(1200.));
            for _ in 0..12 * SAMPLE_RATE {
                for (i, x) in air.sample().into_iter().map(f64::from).enumerate() {
                    low[i] += k * (x - low[i]);
                    p[i] += x * x;
                    high[i] += (x - low[i]) * (x - low[i]);
                }
            }
            (p, high)
        };
        for speed in [5., 16., 32.] {
            for side in [0, 1] {
                let wind = [Vec3::X, Vec3::NEG_X][side] * speed;
                let (power, high) = energy(wind, false);
                let split = |p: [f64; 2]| 10. * libm::log10(p[side] / p[1 - side]);
                let (all, treble) = (split(power), split(high));
                assert!(
                    (1. ..4.).contains(&all) && (all + 0.5..7.).contains(&treble),
                    "{wind:?}: {all:.2} dB overall, {treble:.2} dB high"
                );
                let (cab, _) = energy(wind, true);
                assert!(cab[0] + cab[1] < 0.02 * (power[0] + power[1]));
            }
        }
    }
}
