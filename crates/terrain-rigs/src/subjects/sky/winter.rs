//! A winter in the Alps: the snow of a plot under the weather that was measured
//! over it, hour by hour, from the first flakes to the last puddle.
use super::{
    air::put,
    table::{Row, table},
};
use crate::Rig;
use terrain_sky::{
    Planet, Site, Sky, Spell,
    ground::{Ground, Soil, saturated},
    near::{LEVELS, Rough},
    past::{Page, Past},
    plot::{Lie, Plot},
};

const HOUR: f64 = 3600.;

struct Day {
    mass: f64,
    depth: f64,
    /// Share of the sunlight that comes back.
    white: f64,
}

/// What the plot shows at noon of each day.
fn winter(rows: &[Row]) -> Vec<Day> {
    let site = Site {
        latitude: 45.3,
        height: 1325.,
        ..Site::default()
    };
    let air = Sky::new(
        Planet::earth(),
        site,
        0.,
        Spell::usual(&Planet::earth(), 1325.),
    )
    .gas();
    let ground = Ground::soil(8, 0.02, 1.6, Soil::new(1.3e6, 0.9), 100., 283.);
    // As at the stations that count for the ground of a map.
    let rough = Rough {
        wind: 0.01,
        heat_share: Some(0.1),
    };
    let lie = Lie {
        rough,
        ..Lie::default()
    };
    let (z, rough) = (LEVELS[0], lie.rough.wind);
    let (mut plot, mut past) = (Plot::new(ground, lie, 0.), Past::default());
    let mut days = Vec::new();
    for (hour, row) in rows.iter().enumerate() {
        let from = hour as f64 * HOUR;
        let (t, p) = (row.need("t"), 100. * row.need("p"));
        past.write(Page {
            from,
            to: from + HOUR,
            sky: row.need("sun"),
            glow: row.need("glow"),
            t,
            q: 0.01 * row.need("rh") * saturated(t, p),
            // It was measured 10 m up.
            speed: row.need("wind") * (z / rough).ln() / (10. / rough).ln(),
            pressure: p,
            rain: row.need("rain") / HOUR,
            snow: row.need("snow") / HOUR,
            t_fall: t,
            ..Page::default()
        });
        plot.catch_up(&past, &air, from + HOUR);
        if hour % 24 == 11 {
            let (mass, depth) = plot.ground.pack();
            days.push(Day {
                mass,
                depth,
                white: plot.ground.bright(),
            });
        }
    }
    days
}

pub const ALPS: Rig = Rig::new(
    "sky/winter-in-the-alps",
    "Morin and others 2012, `crates/terrain-sky/data/winter.csv`",
    |b| {
        let days = winter(&table!("winter.csv"));
        let seen = table!("winter-seen.csv");
        let off = |of: fn(&Day) -> f64, lane: &str| {
            let snowy = seen.iter().zip(&days).filter_map(|(r, d)| {
                let is = r.number(lane)?;
                (is > 0. || of(d) > 0.).then(|| (of(d) - is).powi(2))
            });
            let all: Vec<f64> = snowy.collect();
            (all.iter().sum::<f64>() / all.len() as f64).sqrt()
        };
        let most = days.iter().map(|d| d.mass).fold(0., f64::max);
        let gone = days.iter().rposition(|d| d.depth > 0.05).unwrap_or(0) + 1;
        let white: Vec<f64> = (61..182)
            .filter(|&i| seen[i].number("albedo").is_some())
            .map(|i| days[i].white)
            .collect();
        put(
            b,
            [
                ("g-winter-mass", most),
                ("g-winter-mass-off", off(|d| d.mass, "mass")),
                ("g-winter-depth-off", off(|d| d.depth, "depth")),
                ("g-winter-gone", gone as f64),
                (
                    "g-winter-white",
                    white.iter().sum::<f64>() / white.len() as f64,
                ),
            ],
        );
        for (lane, unit, of) in [
            ("mass", "kg/m2", (|d| d.mass) as fn(&Day) -> f64),
            ("depth", "m", |d| d.depth),
            ("albedo", "", |d| d.white),
        ] {
            let day = |(i, d)| [i as f64, of(d)];
            b.curve(lane, ["d", unit], days.iter().enumerate().map(day));
            let points = seen.iter().enumerate();
            let points = points.filter_map(|(i, r)| Some([i as f64, r.number(lane)?]));
            b.curve(&format!("measured {lane}"), ["d", unit], points);
        }
    },
);
