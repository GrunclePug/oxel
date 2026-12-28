//! The weather of a whole planet as it passes over one map. [`Weather`] goes on
//! in half hours of the planet, one ahead, on a thread of its own, and what it
//! says of a moment lies between two of them.
//!
//! That depends on the clock of the planet alone, and not on how fast it runs, how
//! often somebody asks or which thread is done first: who comes too early waits.
use crate::ground::saturated;
use crate::pattern::LEAST;
use crate::place::{Site, Sky, Spell};
use crate::planet::Planet;
use crate::weather::{Aloft, Weather};
use rayon::ThreadPool;
use std::collections::VecDeque;
use std::sync::Arc;
use std::thread::{JoinHandle, spawn};

const STEP: f64 = Weather::LONGEST;
/// Hills of the weather are as wide as its cells. Real ground that is higher is
/// colder by so much for each metre, K/m, as in the standard air.
const LAPSE: f64 = 0.0065;
/// Wind so high above the ground does not feel it any more, m.
const FREE: f64 = 1000.;
/// Layers of air of which all rain falls in showers, and in which none does, by
/// how much warmer they are for each metre up, K/m. No measurement was found: the
/// middle is the mean of Earth, where half of it does.
const SHOWERS: [f64; 2] = [0.001, 0.006];

pub struct Passing {
    site: Site,
    /// Pull of the planet over the heat capacity and over the gas constant of its
    /// air, K/m.
    cools: f64,
    thins: f64,
    /// Steps in a day, and the warmth of each of the last ones: at the ground,
    /// which is that of day or night, and in the second layer, which is not.
    day: usize,
    warmth: VecDeque<[f64; 2]>,
    ends: [(f64, Spell); 2],
    /// The step after the last of these, on its way.
    next: Option<JoinHandle<Weather>>,
    /// One thread, so that no tick ever waits for this.
    slow: Arc<ThreadPool>,
}

impl Passing {
    /// Weather over a site from a clock of the planet on. The day before it is
    /// worked out here and now, with the calendar of that clock, so the weather
    /// should come from its season.
    ///
    /// # Panics
    /// On a planet without air, and when the system gives no thread.
    pub fn new(weather: Weather, planet: &Planet, site: Site, clock: f64) -> Self {
        let air = crate::Profile::of(planet)
            .expect("weather needs air")
            .at(site.height);
        let day = (planet.orbit.day.abs() / STEP).ceil().clamp(1., 500.) as usize;
        let slow = rayon::ThreadPoolBuilder::new().num_threads(1).build();
        let mut passing = Self {
            site,
            cools: planet.pull(site.height) / air.capacity(),
            thins: planet.pull(site.height) / air.gas,
            day,
            warmth: VecDeque::new(),
            ends: [(clock, Spell::usual(planet, site.height)); 2],
            next: None,
            slow: Arc::new(slow.expect("a thread")),
        };
        let mut weather = weather.starting(clock - day as f64 * STEP);
        for _ in 0..day {
            weather.step(STEP);
            passing.sees(&weather);
        }
        passing.goes_on(weather);
        passing
    }
    /// The weather at large at a time of the planet. It never asks for one
    /// earlier than the last.
    pub fn at(&mut self, clock: f64) -> Spell {
        while self.ends[1].0 < clock {
            let next = self.next.take().and_then(|n| n.join().ok());
            let mut weather = next.expect("one step is always on its way");
            self.sees(&weather);
            // Days that pass at once are worth all threads.
            while weather.time() < clock {
                weather.step(STEP);
                self.sees(&weather);
            }
            self.goes_on(weather);
        }
        let [(from, a), (to, b)] = &self.ends;
        a.part(b, ((clock - from) / (to - from)).clamp(0., 1.))
    }
    fn goes_on(&mut self, mut weather: Weather) {
        let slow = self.slow.clone();
        self.next = Some(spawn(move || {
            slow.install(|| weather.step(STEP));
            weather
        }));
    }
    fn sees(&mut self, weather: &Weather) {
        let aloft = weather.over(self.site.latitude, self.site.longitude);
        if self.warmth.len() == self.day {
            self.warmth.pop_front();
        }
        self.warmth
            .push_back([aloft.temperature, aloft.layers[1].temperature]);
        self.ends = [self.ends[1], (weather.time(), self.spell(&aloft))];
    }
    fn spell(&self, aloft: &Aloft) -> Spell {
        let mean =
            |k: usize| self.warmth.iter().map(|w| w[k]).sum::<f64>() / self.warmth.len() as f64;
        // A front shows in the air above, day and night at the ground.
        let near = mean(0) + aloft.layers[1].temperature - mean(1);
        let higher = self.site.height - aloft.ground;
        let t = near - LAPSE * higher;
        let [low, next] = [0, 1].map(|i| &aloft.layers[i]);
        let rise = next.height - low.height;
        let (firm, showers) = showers(aloft, self.cools);
        let rain = aloft.rain + aloft.snow;
        let up = ((aloft.ground + FREE - low.height) / rise).clamp(0., 1.);
        Spell {
            pressure: aloft.pressure * (t / near).powf(self.thins / LAPSE),
            t,
            humidity: (aloft.humidity / saturated(near, aloft.pressure)).clamp(0.05, 1.),
            wind: [0, 1].map(|k| low.wind[k] + (next.wind[k] - low.wind[k]) * up),
            firm: firm.clamp(0., 0.01),
            cloud: 1. - (1. - aloft.cover) * (1. - heaped(rain)),
            rain,
            showers,
            dust: 0.,
        }
    }
}
/// How much warmer the lowest air is for each metre up than air that rises, K/m, and how much
/// of its rain falls in showers. Such air cools by `cools`, K/m.
pub(crate) fn showers(aloft: &Aloft, cools: f64) -> (f64, f64) {
    let [low, next] = [0, 1].map(|i| &aloft.layers[i]);
    let firm = (next.temperature - low.temperature) / (next.height - low.height) + cools;
    let share = (SHOWERS[1] - firm) / (SHOWERS[1] - SHOWERS[0]);
    (firm, share.clamp(0., 1.))
}
/// Share of the sky under the clouds of so much rain, kg/(m2 s). The weather of the
/// planet makes some rain without a cloud, and no rain falls without one. Slingo 1987,
/// for the rain of showers in mm a day.
fn heaped(rain: f64) -> f64 {
    let least = if rain > 0. { LEAST } else { 0. };
    (0.247 + 0.126 * (rain * 86_400.).max(1e-9).ln()).clamp(least, 0.8)
}

/// A sky over a place on Earth in the weather that passes there, with its own day
/// before it. It takes a second or two on a few threads of its own, so ask beside
/// the frames and hand both to a world: `Domain::set_sky`, then `Domain::pass`.
///
/// # Panics
/// When the system gives no thread.
pub fn over(site: Site, clock: f64) -> (Sky, Passing) {
    let few = rayon::ThreadPoolBuilder::new().num_threads(FEW).build();
    few.expect("a thread").install(|| {
        let planet = Planet::earth();
        let mut passing = Passing::new(earth(clock), &planet, site, clock);
        let now = passing.at(clock);
        (Sky::new(planet, site, clock, now), passing)
    })
}
/// A game goes on beside them.
const FEW: usize = 4;

/// The Earth as its weather left it in the middle of a season, after a year of its
/// own: that season in which the clock of a sky stands (`examples/seasons.rs`).
pub fn earth(clock: f64) -> Weather {
    const SEASONS: [&[u8]; 4] = [
        include_bytes!("../data/earth-january.f32"),
        include_bytes!("../data/earth-april.f32"),
        include_bytes!("../data/earth-july.f32"),
        include_bytes!("../data/earth-october.f32"),
    ];
    let part = (clock / Planet::earth().orbit.year).rem_euclid(1.);
    let numbers = SEASONS[(part * 4.) as usize % 4].as_chunks::<4>().0;
    let state: Vec<f64> = numbers
        .iter()
        .map(|b| f32::from_le_bytes(*b).into())
        .collect();
    let mut weather = Weather::earth();
    assert!(
        weather.go_on(&state),
        "seasons of other cells, make them again"
    );
    weather
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather::{Climate, earth};

    #[test]
    fn a_sky_begins_in_the_weather_that_passes() {
        let clock = 20.6 * 86_400.;
        let site = Site {
            latitude: 46.,
            longitude: 8.,
            height: 1200.,
            ..Site::default()
        };
        let (sky, mut passing) = over(site, clock);
        assert_eq!((sky.clock(), *sky.spell()), (clock, passing.at(clock)));
        // January in the Alps.
        let t = sky.moment().t[0];
        assert!((245.0..278.).contains(&t), "{t} K");
    }

    #[test]
    fn nobody_can_tell_how_often_it_was_asked() {
        let planet = Planet::earth();
        let clock = 20. * 86_400.;
        let over = || {
            let small = Weather::new(&planet, Climate::earth(), 6, earth()).unwrap();
            Passing::new(small, &planet, Site::default(), clock)
        };
        let (mut once, mut often) = (over(), over());
        for k in 1..500 {
            often.at(clock + f64::from(k) * 100.);
        }
        assert_eq!(once.at(clock + 50_000.), often.at(clock + 50_000.));
        let spell = once.at(clock + 51_000.);
        assert!(
            (250. ..310.).contains(&spell.t) && spell.pressure > 8e4,
            "{spell:?}"
        );
    }
}
