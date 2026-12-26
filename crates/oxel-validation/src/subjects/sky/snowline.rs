//! The height where a year's snow just survives, from the free air above a
//! mountain, its snowfall and the heat of the ground.
use super::{TARGETS, table::table};
use crate::Rig;
use oxel_sky::{
    air::SIGMA,
    ground::{Down, Ground, ICE, Lowest, Matter, Slab, ZERO, saturated},
    light::{clear, vapour_glow},
    near::stirs,
    planet::EARTH,
};
use rayon::prelude::*;

const LEVELS: [&str; 6] = ["1000", "925", "850", "700", "600", "500"];
/// Days from one storm to the next.
const SPELL: usize = 4;

/// One month of the free air: (height, K, ln p, humidity, wind) at each level.
struct Month {
    air: Vec<[f64; 5]>,
    /// kg/(m2 s)
    falls: f64,
}

fn months(site: &str) -> Vec<Month> {
    table!("glacier-climate.csv")
        .iter()
        .filter(|r| r.text("site") == site)
        .map(|r| {
            let near = |what: &str, l: &str, tail: &str| {
                // Humidity and wind start at 850 hPa.
                let l = if l.len() == 4 || l == "925" { "850" } else { l };
                r.need(&format!("{what}{l}{tail}"))
            };
            let level = |l: &&str| {
                [
                    r.need(&format!("z{l}_m")),
                    r.need(&format!("t{l}_K")),
                    (l.parse::<f64>().expect("a level is a number of hPa") * 100.).ln(),
                    near("rh", l, ""),
                    near("wind", l, "_m_s"),
                ]
            };
            Month {
                air: LEVELS.iter().map(level).collect(),
                falls: r.need("precip_mm_day") / 86_400.,
            }
        })
        .collect()
}
fn at(month: &Month, z: f64) -> [f64; 5] {
    let i = month
        .air
        .partition_point(|a| a[0] < z)
        .clamp(1, month.air.len() - 1);
    let (a, b) = (month.air[i - 1], month.air[i]);
    // Beyond the levels temperature and pressure go on, humidity and wind stay.
    let w = (z - a[0]) / (b[0] - a[0]);
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * if k < 3 { w } else { w.clamp(0., 1.) })
}

/// Cloud cover from the monthly humidity of the free air. Its two numbers were
/// fitted to four glaciers.
fn cover(rh: f64) -> f64 {
    ((rh - 0.1) / 0.6).clamp(0., 1.)
}

/// Mass that a glacier gains in its second year at height `z`, kg/m2.
fn gains(months: &[Month], latitude: f64, more: f64, z: f64) -> f64 {
    let slab = |i| {
        let depth = 0.05 * 1.5f64.powi(i);
        Slab::at(Matter::Ice, depth, ICE * depth, 270.)
    };
    let mut ground = Ground::new((0..10).map(slab).collect());
    let whole = ground.slabs.clone();
    (ground.albedo, ground.emits) = (0.35, 0.98);
    let start = if latitude > 23. {
        273.
    } else if latitude < -23. {
        91.
    } else {
        0.
    };
    let dt = 3600.;
    let (mut surface, mut renewed, mut before) = (270., 0., 0.);
    for hour in 0..2 * 8760 {
        if hour == 8760 {
            (before, renewed) = (ground.water(), 0.);
        }
        let day = (start + f64::from(hour) / 24.) % 365.;
        let m = (day / 30.4167 - 0.5).rem_euclid(12.);
        let (a, b) = (&months[m as usize % 12], &months[(m as usize + 1) % 12]);
        let (x, y) = (at(a, z), at(b, z));
        let [_, t, p, rh, wind]: [f64; 5] =
            std::array::from_fn(|k| x[k] + (y[k] - x[k]) * m.fract());
        let p = p.exp();
        // All of it falls on one day in four. As an even drizzle it would never
        // cover the ice, and the tropics would have no glaciers.
        let storm = (day as usize).is_multiple_of(SPELL);
        let falls = if storm {
            SPELL as f64 * more * (a.falls + (b.falls - a.falls) * m.fract())
        } else {
            0.
        };
        // Air that flows down over ice is moister than the free air.
        let q = 0.5 * (1. + rh) * saturated(t, p);
        let cloud = if storm {
            1.
        } else {
            ((cover(rh) * SPELL as f64 - 1.) / (SPELL - 1) as f64).max(0.)
        };
        let at = EARTH.stands(
            latitude,
            EARTH.season(day * EARTH.day),
            (f64::from(hour % 24) + 0.5) / 24.,
        );
        let (water, shines) = vapour_glow(q * p / 62.2, t);
        let sun = clear(at.beam, at.at[1], water, 0.03, 0.6, p / 101_325.);
        // Snow turns to rain between 0 and 2 degrees C.
        let snow = (1. - (t - ZERO) / 2.).clamp(0., 1.);
        // Wind near the ice is half of that in the free air. Roughness 1 mm.
        let speed = (0.5 * wind).max(1.);
        let ri = 9.81 * 2. * (t - surface) / (t * speed * speed);
        let exchange = p / 287. / t * 0.0021 * speed * stirs(ri.clamp(-1., 0.2));
        let air = Lowest {
            t,
            q,
            exchange,
            cp: 1005.,
            p,
            ..Lowest::NONE
        };
        let down = Down {
            sun: sun * (1. - 0.7 * cloud * cloud),
            glow: (shines + (1. - shines) * 0.85 * cloud) * SIGMA * t.powi(4),
            rain: falls * (1. - snow),
            snow: falls * snow,
            t_fall: t,
            ..Down::default()
        };
        surface = ground.step(&down, &air, dt).surface;
        // The ice below never ends.
        let n = ground.snow().len();
        for (s, whole) in ground.slabs[n..].iter_mut().zip(&whole) {
            let lost = (whole.ice - s.mass()).max(0.);
            s.ice += lost;
            s.depth = whole.depth;
            renewed += lost;
        }
    }
    ground.water() - before - renewed
}

pub const SNOWLINE: Rig = Rig::new(
    "sky/snow-lines-of-eleven-glaciers",
    "WGMS Fluctuations of Glaciers 1991 to 2020; NCEP/NCAR reanalysis; GPCP 2.3",
    |b| {
        let seen = table!("glaciers.csv");
        let known: Vec<_> = seen
            .iter()
            .map(|r| {
                let name = r.text("glacier");
                let short = name
                    .split([' ', '.'])
                    .next()
                    .expect("a split has a first part")
                    .to_lowercase();
                let winter = r.number("winter_at_ela_m_we").or(r.number("winter_m_we"));
                (format!("s-{short}"), name.to_owned(), r.need("lat"), winter)
            })
            .filter(|k| TARGETS.ids().any(|id| id == k.0))
            .collect();
        let lines: Vec<f64> = known
            .par_iter()
            .map(|(_, name, latitude, winter)| {
                let year = months(name);
                // Mountains catch more snow than the grid cell. Where the
                // winter's snow was measured, it says how much more.
                let half: [usize; 7] = if *latitude > 0. {
                    [9, 10, 11, 0, 1, 2, 3]
                } else {
                    [3, 4, 5, 6, 7, 8, 9]
                };
                let grid: f64 = half.iter().map(|&m| year[m].falls * 30.4 * 86_400.).sum();
                let more = winter.map_or(1., |w| w * 1000. / grid);
                let (mut low, mut high) = (0., 7500.);
                for _ in 0..12 {
                    let mid = 0.5 * (low + high);
                    if gains(&year, *latitude, more, mid) > 0. {
                        high = mid
                    } else {
                        low = mid
                    }
                }
                high
            })
            .collect();
        for ((id, ..), line) in known.iter().zip(lines) {
            let reading = b.target(&TARGETS, id, line);
            // Weather data in cells of 2.5 degrees know neither the snowy side
            // of the New Zealand Alps.
            if id == "s-brewster" {
                reading.gap("known gap");
            }
        }
    },
);
