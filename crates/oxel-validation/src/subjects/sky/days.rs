//! Days that prove the column of ground and near air: two deserts, a coast, a
//! mast, the Moon and Mars, and the books that must balance on all of them.
use super::{
    TARGETS,
    air::put,
    table::{Row, table},
};
use crate::{Rig, scaled};
use oxel_sky::{
    Orbit, Planet,
    air::SIGMA,
    gas::Mix,
    ground::{Crossed, Down, Ground, Lowest, SUBLIME, Soil, ZERO, saturated},
    light::{clear, dusty, vapour_glow},
    near::{LEVELS, Near, Rough},
    planet::{EARTH, MARS as RED},
};
use std::f64::consts::PI;

/// A place whose days repeat.
struct Place {
    orbit: Orbit,
    mix: Mix,
    gravity: f64,
    latitude: f64,
    season: f64,
    /// Daily means to hold: air at 1.5 m (K), its humidity (0 to 1), wind (m/s).
    t: f64,
    rh: f64,
    wind: f64,
    /// Share of the clear sunlight that arrives.
    open: f64,
    /// Haze for each cm of water in the air. Deep, moist air is also dusty air.
    haze: f64,
    ground: Ground,
    rough: Rough,
    /// Time that air has spent over land since the sea, s.
    ashore: Option<f64>,
    p: f64,
    /// Optical depth of dust, for Mars.
    dust: Option<f64>,
}

/// One hour of a day.
#[derive(Clone, Copy, Default)]
struct Hour {
    sun: f64,
    surface: f64,
    air: f64,
    deep: f64,
    low: f64,
    high: f64,
    warmer: f64,
}

/// Repeats a day until it settles and returns the last one.
fn day(mut place: Place, days: usize) -> Vec<Hour> {
    let (beam, ..) = place.orbit.light(place.season);
    // A minute, on Earth.
    let per_hour = (60. / scaled(1.)).round() as usize;
    let dt = place.orbit.day / (24 * per_hour) as f64;
    let e = place.rh * 1.608 * saturated(place.t, place.p) * place.p / 100.;
    let q = 0.622 * e * 100. / place.p;
    let (water, shines) = vapour_glow(e, place.t);
    let start = place.mix.air(place.p, place.t, q);
    let mut air = Near::new(&LEVELS, &start, place.gravity, 0.004);
    air.rough = place.rough;
    air.coriolis = place.orbit.coriolis(place.latitude);
    air.free = [2. * place.wind, 0.];
    let sea = air.theta.clone();
    let mut surface = place.t;
    let mut trend = 0.;
    let mut hours = Vec::new();
    for _ in 0..days {
        hours.clear();
        let (mut sum_t, mut sum_u) = (0., 0.);
        for h in 0..24 {
            let mut hour = Hour::default();
            for m in 0..per_hour {
                let at = (f64::from(h) + (m as f64 + 0.5) / per_hour as f64) / 24.;
                let up = place.orbit.stands(place.latitude, place.season, at).at[1].max(0.);
                let (sun, glow) = match place.dust {
                    Some(d) => {
                        // Dust and the 15 um band of CO2 glow with the air a few
                        // hundred metres up.
                        let veil = 1. - (-0.35 * d).exp() * 0.87;
                        (beam * up * dusty(up, d), veil * SIGMA * air.t(6).powi(4))
                    }
                    None => {
                        let cloud = 1. - place.open;
                        let shines = shines + (1. - shines) * cloud;
                        let haze = place.haze * water;
                        let thin = place.p / 101_325.;
                        (
                            place.open * clear(beam, up, water, haze, place.ground.albedo, thin),
                            shines * SIGMA * air.t(2).powi(4),
                        )
                    }
                };
                let low = air.lowest(surface, dt);
                let down = Down {
                    sun,
                    glow,
                    ..Down::default()
                };
                let c = place.ground.step(&down, &low, dt);
                air.finish(&c, dt);
                surface = c.surface;
                for (t, sea) in air.theta.iter_mut().zip(&sea) {
                    *t += trend * dt;
                    if let Some(time) = place.ashore {
                        *t += (sea - *t) * (1. - (-dt / time).exp());
                    }
                }
                air.q.fill(q);
                let share = 1. / per_hour as f64;
                hour.sun += share * sun;
                hour.surface += share * surface;
                hour.air += share * air.t(0);
                hour.deep += share * place.ground.at_depth(0.2);
                let to_2m = (2f64 / 1.5).ln() / (5f64 / 1.5).ln();
                hour.low += share * (air.speed(0) + (air.speed(1) - air.speed(0)) * to_2m);
                hour.high += share * (0.77 * air.speed(4) + 0.23 * air.speed(5));
                hour.warmer += share * (0.77 * air.t(4) + 0.23 * air.t(5) - air.t(0));
            }
            sum_t += hour.air / 24.;
            sum_u += hour.low / 24.;
            hours.push(hour);
        }
        // Air from elsewhere holds the daily mean. The pressure drives the mean wind.
        if place.ashore.is_none() {
            trend += 0.2 * (place.t - sum_t) / place.orbit.day;
            air.theta
                .iter_mut()
                .for_each(|t| *t += 0.5 * (place.t - sum_t));
        }
        air.free[0] = (air.free[0] * (place.wind / sum_u).powf(0.5)).min(40.);
    }
    hours
}

fn most(h: &[Hour], f: impl Fn(&Hour) -> f64) -> f64 {
    h.iter().map(f).fold(f64::MIN, f64::max)
}
fn least(h: &[Hour], f: impl Fn(&Hour) -> f64) -> f64 {
    h.iter().map(f).fold(f64::MAX, f64::min)
}
fn range(h: &[Hour], f: impl Fn(&Hour) -> f64 + Copy) -> f64 {
    most(h, f) - least(h, f)
}
/// Hours after noon of the highest value, from a parabola through three hours.
fn latest(h: &[Hour], f: impl Fn(&Hour) -> f64) -> f64 {
    let i = (1..23)
        .max_by(|&a, &b| f(&h[a]).total_cmp(&f(&h[b])))
        .expect("a day has hours");
    let (a, b, c) = (f(&h[i - 1]), f(&h[i]), f(&h[i + 1]));
    i as f64 + 0.5 + 0.5 * (a - c) / (a - 2. * b + c) - 12.
}

/// A stony desert: constants fitted to Yuma in July.
fn desert(t: f64) -> Ground {
    let mut g = Ground::soil(12, 0.01, 1.4, Soil::new(1.4e6, 0.30), 10., t);
    g.albedo = 0.27;
    g.emits = 0.93;
    g.wet = Some(0.);
    g
}
fn station(name: &str, month: u32, sample: &str) -> (Vec<Row>, Place) {
    let rows: Vec<Row> = table!("day.csv")
        .into_iter()
        .filter(|r| r.text("station") == name)
        .collect();
    let fact = |what: &str| {
        let row = rows.iter().find(|r| r.text("name") == what);
        row.expect("every station has its latitude and height")
            .need("value")
    };
    let (latitude, height) = (fact("latitude"), fact("height"));
    let season = EARTH.season((f64::from(month) * 30.4 - 15.) * EARTH.day);
    let hours: Vec<Row> = rows
        .into_iter()
        .filter(|r| {
            r.text("part") != "fact"
                && r.number("month") == Some(f64::from(month))
                && r.text("sample") == sample
        })
        .collect();
    let mean = |c: &str| {
        let v: Vec<f64> = hours.iter().filter_map(|r| r.number(c)).collect();
        v.iter().sum::<f64>() / v.len() as f64
    };
    let t = mean("t_air_K");
    let place = Place {
        orbit: EARTH,
        mix: Mix::earth(),
        gravity: 9.80665,
        latitude,
        season,
        t,
        rh: mean("rh"),
        wind: mean("wind_1p5m_m_s"),
        open: 1.,
        haze: 0.10,
        ground: desert(t),
        rough: Rough::default(),
        ashore: None,
        p: 101_325. * (-height / 8400.).exp(),
        dust: None,
    };
    (hours, place)
}
const STATIONS: &str = "U.S. Climate Reference Network 2022, `crates/oxel-sky/data/day.csv`";

pub const YUMA_JULY: Rig = Rig::new("sky/desert-in-july", STATIONS, |b| {
    let (rows, place) = station("yuma", 7, "clear");
    let h = day(place, 25);
    put(
        b,
        [
            ("g-yuma-jul-sun", most(&h, |h| h.sun)),
            ("g-yuma-jul-ground", range(&h, |h| h.surface)),
            ("g-yuma-jul-air", range(&h, |h| h.air)),
            ("g-yuma-jul-ground-lag", latest(&h, |h| h.surface)),
        ],
    );
    // Ours is warmest too early. Real air is warmed until evening by wind from
    // hotter ground elsewhere.
    b.target(&TARGETS, "g-yuma-jul-air-lag", latest(&h, |h| h.air))
        .gap("known gap");
    // Clocks are off from the sun by 0.709 hours.
    let sun = |hour: f64| (hour - 0.709 + 24.) % 24.;
    let mut seen: Vec<_> = rows.iter().map(|r| (sun(r.need("hour_mid")), r)).collect();
    seen.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (name, column) in [("ground", "t_ground_K"), ("air", "t_air_K")] {
        let points = seen
            .iter()
            .filter_map(|(at, r)| Some([*at, r.number(column)?]));
        b.curve(&format!("measured {name}"), ["h", "K"], points);
    }
    let at = |f: fn(&Hour) -> f64| (0..24).map(move |i| (i, f));
    for (name, f) in [("ground", at(|h| h.surface)), ("air", at(|h| h.air))] {
        b.curve(name, ["h", "K"], f.map(|(i, f)| [i as f64 + 0.5, f(&h[i])]));
    }
});

pub const YUMA_JANUARY: Rig = Rig::new("sky/desert-in-january", STATIONS, |b| {
    let h = day(station("yuma", 1, "clear").1, 25);
    put(
        b,
        [
            ("g-yuma-jan-ground", range(&h, |h| h.surface)),
            (
                "g-yuma-jan-night",
                least(&h, |h| h.surface) - least(&h, |h| h.air),
            ),
        ],
    );
});

pub const MERCURY: Rig = Rig::new("sky/high-desert", STATIONS, |b| {
    let april = day(station("mercury", 4, "clear").1, 25);
    b.target(
        &TARGETS,
        "g-mercury-apr-ground",
        range(&april, |h| h.surface),
    );
    let h = day(station("mercury", 1, "clear").1, 25);
    b.target(&TARGETS, "g-mercury-jan-sun", most(&h, |h| h.sun));
    // One desert ground for all stations. The soil at Mercury conducts better.
    b.target(&TARGETS, "g-mercury-jan-deep", range(&h, |h| h.deep))
        .gap("known gap");
});

/// Moist grass, and air that left the sea 700 m ago.
pub const BODEGA: Rig = Rig::new("sky/coast", STATIONS, |b| {
    let (rows, mut place) = station("bodega", 7, "all");
    place.ground = Ground::soil(12, 0.01, 1.4, Soil::new(1.5e6, 1.), 250., place.t);
    place.ground.albedo = 0.2;
    place.ground.wet = Some(0.5);
    place.ashore = Some(700. / place.wind);
    // The sunlight that the station got, over that of a clear day here.
    let (beam, ..) = EARTH.light(place.season);
    let e = place.rh * 1.608 * saturated(place.t, place.p) * place.p / 100.;
    let water = vapour_glow(e, place.t).0;
    let sunny = |i: i32| {
        let hour = f64::from(i) / 240.;
        let up = EARTH.stands(place.latitude, place.season, hour).at[1];
        clear(beam, up, water, place.haze * water, 0.2, 1.) / 240.
    };
    let seen = rows
        .iter()
        .filter_map(|r| r.number("sun_W_m2"))
        .sum::<f64>()
        / 24.;
    place.open = seen / (0..240).map(sunny).sum::<f64>();
    place.rough = Rough {
        wind: 0.03,
        heat_share: Some(0.1),
    };
    // The sea keeps the coldest air of the night.
    let cold = rows.iter().filter_map(|r| r.number("t_air_K"));
    place.t = cold.fold(f64::MAX, f64::min) + 0.5;
    let h = day(place, 15);
    // Air from the sea changes from day to day. Ours is the same each day.
    b.target(&TARGETS, "g-bodega-jul-air", range(&h, |h| h.air))
        .gap("known gap");
});

/// Loose dust, inertia 55 J/(m2 K s^0.5), no air at all.
pub const MOON: Rig = Rig::new(
    "sky/ground-of-the-moon",
    "Hayne and others 2017, Diviner",
    |b| {
        let dust = Soil::new(1.1e6, 55. * 55. / 1.1e6);
        let mut ground = Ground::soil(14, 0.004, 1.35, dust, 0., 220.);
        (ground.albedo, ground.emits) = (0.12, 0.95);
        let (month, steps) = (Planet::moon().orbit.day, 5000);
        let (mut top, mut dawn) = (0f64, 400f64);
        for k in 0..steps * 6 {
            let up = -(2. * PI * f64::from(k) / f64::from(steps)).cos();
            let down = Down {
                sun: 1361. * up.max(0.),
                ..Down::default()
            };
            let t = ground
                .step(&down, &Lowest::NONE, month / f64::from(steps))
                .surface;
            if k >= steps * 5 {
                top = top.max(t);
                dawn = dawn.min(t);
            }
        }
        put(b, [("g-moon-noon", top), ("g-moon-dawn", dawn)]);
    },
);

/// Gale crater. Inertia 300 (loose rock and sand), dust of the season, then the
/// storm, which peaked at 8.5 and thinned out over the 30 degrees of the row.
pub const MARS: Rig = Rig::new("sky/ground-of-mars", "Curiosity REMS, public feed", |b| {
    let gale = |dust: f64| {
        let mut ground = Ground::soil(
            12,
            0.008,
            1.4,
            Soil::new(1.2e6, 300. * 300. / 1.2e6),
            0.,
            235.,
        );
        (ground.albedo, ground.emits) = (0.2, 0.97);
        let place = Place {
            orbit: RED,
            mix: Mix::mars(),
            gravity: 3.7255,
            latitude: -4.6,
            season: 195.,
            t: 235.,
            rh: 0.,
            wind: 5.,
            open: 1.,
            haze: 0.,
            ground,
            rough: Rough::default(),
            ashore: None,
            p: 772.,
            dust: Some(dust),
        };
        day(place, 25)
    };
    let h = gale(0.8);
    b.target(&TARGETS, "g-mars-ground", range(&h, |h| h.surface));
    // CO2 next to the ground is warmed by its glow, which is missing here, and
    // the rover warms its own sensor.
    let cooler = most(&h, |h| h.surface) - most(&h, |h| h.air);
    b.target(&TARGETS, "g-mars-air", cooler).gap("known gap");
    b.target(&TARGETS, "g-mars-storm", range(&gale(5.), |h| h.surface));
});

/// Calm days of January, dry winter grass at 1.8 km.
pub const CALM: Rig = Rig::new(
    "sky/calm-days-on-a-mast",
    "NREL M2 mast, Colorado, January 2019",
    |b| {
        let mut place = station("mercury", 1, "clear").1;
        (place.latitude, place.t, place.rh, place.wind) = (39.91, 273., 0.5, 2.4);
        (place.p, place.open) = (82_000., 0.8);
        place.rough = Rough {
            wind: 0.01,
            heat_share: Some(0.1),
        };
        place.ground = Ground::soil(12, 0.01, 1.4, Soil::new(1.5e6, 0.7), 60., 273.);
        place.ground.wet = Some(0.);
        let h = day(place, 25);
        let night = |f: fn(&Hour) -> f64| (19..29).map(|i| f(&h[i % 24])).sum::<f64>() / 10.;
        let noon = |f: fn(&Hour) -> f64| (10..15).map(|i| f(&h[i])).sum::<f64>();
        b.target(&TARGETS, "n-calm-night-dt", night(|h| h.warmer));
        // Real calm nights are never steady. Weak waves and breezes stir them.
        b.target(
            &TARGETS,
            "n-calm-night-wind",
            night(|h| h.high) / night(|h| h.low),
        )
        .gap("known gap");
        b.target(
            &TARGETS,
            "n-calm-day-wind",
            noon(|h| h.high) / noon(|h| h.low),
        );
    },
);

/// A steady wind over rough land without heat from below.
pub const LEIPZIG: Rig = Rig::new("sky/leipzig-wind", "Lettau 1950", |b| {
    let z: Vec<f64> = (0..30).map(|i| 3. * 1.25f64.powi(i)).collect();
    let start = Mix::earth().air(1.25 * 287.05 * 280., 280., 0.);
    let mut air = Near::new(&z, &start, 9.80665, 0.0035);
    (air.rough.wind, air.free, air.coriolis) = (0.3, [17.51, 0.], 1.14e-4);
    air.u.fill(air.free);
    let dt = scaled(60.);
    // Rubbing stirs its own layer into air that was evenly stable. One day.
    for _ in 0..(86_400. / dt).round() as usize {
        let t = air.theta[0];
        air.lowest(t, dt);
        air.finish(&Crossed::default(), dt);
    }
    let ln = (1. + air.z[0] / air.rough.wind).ln();
    let friction = 0.4 * air.speed(0) / ln / 17.51;
    // Turn and top of the same profile are right.
    b.target(&TARGETS, "n-leipzig-friction", friction)
        .gap("known gap");
    let turn = (air.u[0][1] / air.u[0][0]).atan().to_degrees();
    b.target(&TARGETS, "n-leipzig-turn", turn);
    let top = (0..z.len()).max_by(|&a, &b| air.speed(a).total_cmp(&air.speed(b)));
    b.target(
        &TARGETS,
        "n-leipzig-top",
        z[top.expect("the air has levels")],
    );
});

/// Thirty hard days: cold with snow, thaw with rain, frost, drying sun.
pub const BOOKS: Rig = Rig::new("sky/thirty-hard-days-balance", "bookkeeping", |b| {
    let mut ground = Ground::soil(12, 0.01, 1.4, Soil::new(1.5e6, 1.), 200., 268.);
    ground.wet = Some(0.7);
    let start = Mix::earth().air(1e5, 268., 0.002);
    let mut air = Near::new(&LEVELS, &start, 9.80665, 0.004);
    (air.free, air.coriolis) = ([8., 2.], 1e-4);
    let total = |g: &Ground, a: &Near| (g.heat() + a.heat(), g.water() + a.vapour());
    let before = total(&ground, &air);
    let (mut inside, mut water, mut moved, mut wet) = (0., 0., 0., 0.);
    let (mut surface, dt) = (268., scaled(60.));
    let a_day = (86_400. / dt).round() as i32;
    for k in 0..30 * a_day {
        let hour = f64::from(k % a_day) / f64::from(a_day);
        let day = f64::from(k) / f64::from(a_day);
        let snow = if (2. ..4.).contains(&day) { 1.5e-4 } else { 0. };
        let rain = if (12. ..13.).contains(&day) { 3e-4 } else { 0. };
        let down = Down {
            sun: 500. * (-(2. * PI * hour).cos()).max(0.) * (day / 15.).min(1.),
            glow: 230. + 5. * day,
            rain,
            snow,
            t_fall: if snow > 0. { 266. } else { 277. },
            ..Down::default()
        };
        let low = air.lowest(surface, dt);
        let c = ground.step(&down, &low, dt);
        air.finish(&c, dt);
        surface = c.surface;
        inside += c.sun + c.glow + c.fell_heat - c.ran_heat;
        water += c.fell - c.ran;
        moved += c.sun + c.glow.abs() + c.heat.abs() + c.vapour.abs() * SUBLIME;
        moved += c.fell_heat.abs() + c.ran_heat.abs();
        wet += c.fell + c.ran + c.vapour.abs();
    }
    let after = total(&ground, &air);
    let heat_off = ((after.0 - before.0 - inside) / moved).abs();
    let water_off = ((after.1 - before.1 - water) / wet).abs();
    b.target(&TARGETS, "g-book", heat_off.max(water_off));
});

/// Air that the ground cannot change: 3 m/s, moist.
fn still(t: f64) -> Lowest {
    Lowest {
        t,
        q: 0.7 * saturated(t.min(ZERO), 9e4),
        exchange: 0.006,
        cp: 1005.,
        p: 9e4,
        ..Lowest::NONE
    }
}

/// Two sunny days on 300 kg/m2 of old snow at -5 degrees C, stepped as in front
/// of the player and as far away.
pub const SPRING: Rig = Rig::new("sky/snow-in-spring-near-and-far", "bookkeeping", |b| {
    let spring = |(slabs, first, growth): (usize, f64, f64), dt: f64| {
        let mut g = Ground::soil(slabs, first, growth, Soil::new(1.5e6, 1.), 200., 272.);
        (g.snow_albedo, g.wet) = (0.7, Some(0.));
        for _ in 0..3 {
            let fall = Down {
                snow: 100. / 3600.,
                t_fall: 268.,
                glow: 270.,
                ..Down::default()
            };
            g.step(&fall, &still(268.), 3600.);
        }
        let (mut melt, mut trace) = (0., Vec::new());
        for k in 0..(2. * 86_400. / dt) as usize {
            let hour = (k as f64 + 0.5) * dt / 86_400.;
            let down = Down {
                sun: 800. * (-(2. * PI * hour).cos()).max(0.),
                glow: 240.,
                ..Down::default()
            };
            let t = 273. - 5. * (2. * PI * (hour - 0.1)).cos();
            let c = g.step(&down, &still(t), dt);
            melt += c.melt - c.froze.iter().sum::<f64>();
            if (k + 1) % (3600. / dt) as usize == 0 {
                trace.push((c.surface, melt));
            }
        }
        trace
    };
    let fine = spring((12, 0.01, 1.4), 1.);
    let coarse = spring((3, 0.05, 3.), 300.);
    b.target(&TARGETS, "g-far-melt", coarse[47].1 / fine[47].1);
    let jump = |h: usize| (fine[h].0 - coarse[h].0).abs();
    b.target(
        &TARGETS,
        "g-far-jump",
        (24..48).map(jump).fold(0., f64::max),
    );
    for (name, trace) in [("near", &fine), ("far", &coarse)] {
        let hours = || trace.iter().enumerate();
        b.curve(
            &format!("melt {name}"),
            ["h", "kg/m2"],
            hours().map(|(h, t)| [h as f64 + 1., t.1]),
        );
        b.curve(
            &format!("surface {name}"),
            ["h", "K"],
            hours().map(|(h, t)| [h as f64 + 1., t.0]),
        );
    }
});
