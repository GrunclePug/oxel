//! The weather of the Earth against its climate. How it was tuned stands in
//! `Climate::earth`, and `cargo run --release --example climate -p terrain-sky`
//! prints more of a year than these rigs judge.
use super::TARGETS;
use crate::Rig;
use terrain_sky::{
    Planet, Weather,
    weather::{Books, Climate, Site, earth},
};

mod year;
use year::Year;

/// Length of a step, s, and steps in a day.
const STEP: f64 = 1800.;
const DAY: usize = 48;

/// What the books of a run are off by: air, water over what is in the air, and
/// heat, W/m2.
fn off(start: Books, end: Books, gained: f64, days: f64) -> [f64; 3] {
    [
        (end.air / start.air - 1.).abs(),
        ((end.water - start.water) / end.vapour).abs(),
        ((end.heat - start.heat) - gained).abs() / (days * 86_400.),
    ]
}

/// One year stands for the climate, and two numbers are close enough to their
/// limits to leave them in some years. Of nine years `w-storms-s` was too low in
/// four, with a mean of 4.1 hPa, and `w-jet` in one, with a mean of 30.4 m/s.
pub const EARTH: Rig = Rig::new(
    "sky/a-year-of-the-earth",
    "NCEP/NCAR reanalysis and GPCP 2.3, means of 1991 to 2020",
    |b| {
        // From the first of October on. The first winter is too cold in the north.
        let mut weather = Weather::earth().starting(273. * 86_400.);
        (0..(92 + 365) * DAY).for_each(|_| weather.step(STEP));
        let start = weather.books();
        let year = Year::watch(&mut weather, 365, STEP, |_| ());
        let end = weather.books();
        for (id, value) in year.numbers() {
            let reading = b.target(&TARGETS, id, value);
            // 5.2 to 5.3 K/km in nine years against 5.42 at least: dry summer air
            // over deserts mixes higher than these layers let it.
            if id == "c-lapse-30n-jul" {
                reading.gap("known gap");
            }
        }
        let [air, water, _] = off(start, end, 0., 365.);
        b.target(&TARGETS, "w-air-book", air);
        b.target(&TARGETS, "w-water-book", water);
    },
)
.slow();

/// A ridge 2 km high in the west wind of a planet of sea, from January to
/// March, when that wind is strong and steady.
pub const RIDGE: Rig = Rig::new(
    "sky/rain-on-a-ridge",
    "own estimate: at least twice as much on the windward side",
    |b| {
        const WIDTH: f64 = 6e5;
        let planet = Planet::earth();
        let radius = planet.radius;
        let east = |lat: f64, lon: f64| {
            let lon = (lon + 180.).rem_euclid(360.) - 180.;
            lon.to_radians() * lat.to_radians().cos() * radius / WIDTH
        };
        let land = |lat: f64, lon: f64| {
            let height = 2000. * (-east(lat, lon).powi(2) - ((lat - 45.) / 20.).powi(4)).exp();
            Site {
                sea: height < 100.,
                height,
            }
        };
        let weather = Weather::new(&planet, Climate::earth(), 24, land);
        // Two months to settle first.
        let start = planet.orbit.year - 60. * 86_400.;
        let mut weather = weather.expect("Earth has air").starting(start);
        (0..60 * DAY).for_each(|_| weather.step(STEP));
        let mut rain = [0.; 2];
        for _ in 0..90 * 4 {
            (0..DAY / 4).for_each(|_| weather.step(STEP));
            for lat in 35..=55 {
                for lon in -20..20 {
                    let (lat, lon) = (f64::from(lat), f64::from(lon) + 0.5);
                    let side = east(lat, lon);
                    if side.abs() < 2. {
                        let sky = weather.over(lat, lon);
                        let area = lat.to_radians().cos();
                        rain[usize::from(side > 0.)] += area * (sky.rain + sky.snow);
                    }
                }
            }
        }
        b.target(&TARGETS, "w-ridge", rain[0] / rain[1]);
    },
)
.slow();

pub const BOOKS: Rig = Rig::new(
    "sky/books-of-the-weather",
    "bookkeeping: air, water and heat only move",
    |b| {
        let mut weather = Weather::new(&Planet::earth(), Climate::earth(), 12, earth());
        let weather = weather.as_mut().expect("Earth has air");
        let days = 20;
        let (start, mut gained) = (weather.books(), 0.);
        let mut fastest = 0f64;
        for _ in 0..days * DAY {
            weather.step(STEP);
            let books = weather.books();
            gained += (books.kept - books.sent) * STEP;
            for i in 0..24 {
                let sky = weather.over(f64::from(i) * 7. - 80., f64::from(i) * 15.);
                fastest = sky
                    .layers
                    .iter()
                    .fold(fastest, |f, l| f.max(l.wind[0].hypot(l.wind[1])));
            }
        }
        let [air, water, heat] = off(start, weather.books(), gained, days as f64);
        b.within(
            "air gained or lost in 20 days, relative",
            "1",
            air,
            0. ..=1e-12,
        )
        .must();
        b.within("water, over what is in the air", "1", water, 0. ..=1e-11)
            .must();
        b.within(
            "heat against sunlight kept and heat sent out",
            "W/m2",
            heat,
            0. ..=1e-6,
        )
        .must();
        // A step that is too long shows here first.
        b.within("fastest wind", "m/s", fastest, 5. ..=130.).must();
    },
);
