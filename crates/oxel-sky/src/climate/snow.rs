//! A seasonal pack, in metres of water over horizontal ground. Keep supply
//! and potential melt separate until the shape of the ground is known.
use super::{Belt, EARTH, Year, params, smooth};
use crate::ground::{FUSION, WATER};
use crate::stations::{RISES, corners};

params! {
    /// A radiation-enhanced temperature index (Pellicciotti et al. 2005).
    /// Coefficients are a fit for old snow, not measurements at a site.
    #[derive(Clone, Copy, Debug)]
    pub struct Snow {
        /// Melt per positive degree day away from direct sunlight.
        pub degree: f64 = 0.0015, "degree day melt" [0.0..=0.01, "m/K/day", 0.0001];
        /// Fraction of clear-sky light absorbed by melting snow, including clouds.
        pub beam: f64 = 0.22, "sun melt" [0.0..=0.5, "", 0.01];
        /// Share of incident radiation reaching open snow through trees.
        pub shade: f64 = 0.4, "light under trees" [0.0..=1., "", 0.05];
        /// Share of snowfall intercepted by a closed canopy.
        pub caught: f64 = 0.3, "tree interception" [0.0..=1., "", 0.05];
        /// Change in deposition per radian of upwind shelter (Winstral et al. 2002).
        pub wind: f64 = 0.65, "lee deposition" [0.0..=4., "/rad", 0.1];
        /// Change per RMS height above nearby ground (Liston et al. 2007).
        pub scour: f64 = 0.06, "ridge scour" [0.0..=0.5, "", 0.01];
        /// Slopes lose snow from here to the angle of bare rock, rise over run.
        pub slips: f64 = 0.5, "snow slides" [0.0..=0.9, "", 0.05];
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Pack {
    /// Total snowfall over the previous year.
    pub annual: f64,
    /// Snowfall since the last thaw, untouched by earlier melt.
    pub fresh: f64,
    /// Potential melt from the air and from sunlight respectively.
    pub air: f64,
    pub sun: f64,
}
impl Pack {
    /// What remains at this spot. Rise over run, upwind angle in radians,
    /// relative height in RMS units, canopy cover and unblocked light in 0..1.
    pub fn left(
        self,
        law: Snow,
        slope: f64,
        shelter: f64,
        rib: f64,
        trees: f64,
        light: f64,
    ) -> f64 {
        let drift = (1. + law.wind * shelter - law.scour * rib).clamp(0., 2.);
        let stays = 1. - smooth(law.slips, 1., slope);
        let supply = drift * (1. - law.caught * trees) * stays;
        let sun = self.sun * light * (1. - (1. - law.shade) * trees);
        (self.annual * supply - self.air - sun).max(self.fresh * supply)
    }
}

const SIDES: usize = RISES.len();
const COUNT: usize = SIDES * SIDES;
/// Midpoint quadrature over the preceding year. These are integration
/// points, independent of the simulation clock and length of a day.
const SAMPLES: usize = 128;

/// One date across a valley. Build once, then interpolate for each column.
pub struct Winter {
    bottom: f64,
    step: f64,
    rows: Vec<Row>,
}
struct Row {
    flat: Pack,
    sun: [f64; COUNT],
}
impl Winter {
    /// Time in seconds, heights and distance inland in m, yearly precipitation
    /// in m of water. The last height is one step below the end of the range.
    pub fn new(
        belt: Belt,
        inland: f64,
        rain: f64,
        time: f64,
        heights: std::ops::Range<i32>,
        step: f64,
        law: Snow,
    ) -> Self {
        assert!(!heights.is_empty() && step > 0.);
        let light: Vec<[f64; COUNT]> = times(belt, time)
            .map(|t| {
                std::array::from_fn(|i| belt.sunlight(t, [RISES[i % SIDES], RISES[i / SIDES]]))
            })
            .collect();
        let bottom = f64::from(heights.start) * step;
        let rows = heights
            .map(|h| {
                let year = belt.year(inland, f64::from(h) * step);
                integrate(year, rain, time, law, &light)
            })
            .collect();
        Self { bottom, step, rows }
    }

    /// Height in m, rise towards east and north in m/m.
    pub fn at(&self, height: f64, rise: [f64; 2]) -> Pack {
        let last = self.rows.len() - 1;
        let h = ((height - self.bottom) / self.step).clamp(0., last as f64);
        let i = h as usize;
        let (a, b) = (&self.rows[i], &self.rows[(i + 1).min(last)]);
        let (ids, weights) = corners(rise);
        let mix = |x, y| x + (h - i as f64) * (y - x);
        let mut p = Pack {
            annual: mix(a.flat.annual, b.flat.annual),
            fresh: mix(a.flat.fresh, b.flat.fresh),
            air: mix(a.flat.air, b.flat.air),
            sun: 0.,
        };
        for (j, w) in ids.into_iter().zip(weights) {
            p.sun += w * mix(a.sun[j], b.sun[j]);
        }
        p
    }
}
fn times(belt: Belt, time: f64) -> impl Iterator<Item = f64> {
    (0..SAMPLES).map(move |k| time - (k as f64 + 0.5) * belt.orbit.year / SAMPLES as f64)
}

fn integrate(year: Year, rain: f64, time: f64, law: Snow, light: &[[f64; COUNT]]) -> Row {
    // One warm interval and one cold interval in the annual harmonic.
    // Partition storms at 1 °C (Jennings et al. 2018). The year ending
    // today contains at most one winter's supply, even on perennial ice.
    let threshold = 1.;
    let cold = ((year.mean - threshold) / year.swing.max(f64::EPSILON))
        .clamp(-1., 1.)
        .acos()
        * year.period
        / std::f64::consts::PI;
    let thaw = year.peak - (year.period - cold) * 0.5;
    let age = (time - thaw).rem_euclid(year.period);
    let fresh = (age - (year.period - cold)).max(0.);
    let mut pack = Pack {
        annual: rain * cold / year.period,
        fresh: rain * fresh / year.period,
        ..Pack::default()
    };
    // Intersect the quadrature cells with the melt season. Earlier melt
    // can never spend the snow deposited after it (see Pack::left).
    let step = year.period / SAMPLES as f64;
    let mut sun = [0.; COUNT];
    for (k, dose) in light.iter().enumerate() {
        let start = (k as f64 * step).max(fresh);
        let end = ((k + 1) as f64 * step).min(age);
        if end <= start {
            continue;
        }
        let dt = end - start;
        let t = year.temperature(time - 0.5 * (start + end));
        pack.air += law.degree * (t - threshold).max(0.) * dt / EARTH.day;
        let melt = law.beam * dt / (FUSION * WATER);
        for (total, flux) in sun.iter_mut().zip(dose) {
            *total += melt * flux;
        }
    }
    Row { flat: pack, sun }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::climate::Balance;

    #[test]
    fn snow_lasts_longer_in_the_shade() {
        // Vercauteren et al., JAMC (2014), doi:10.1175/JAMC-D-13-0217.1.
        // 20 more days of cover on north aspects on Sweden's High Coast.
        // Representative 27° slopes, 200 m above sea level.
        let belt = Balance::default().belt(EARTH, 62.7);
        // Isolate aspect with Härnösand 1991–2020 normals (StatsClimat,
        // station 2707684). Assume July peak and uniform precipitation.
        let year = Year {
            mean: 4.7 - 200. * super::super::LAPSE,
            swing: 10.75,
            peak: 200. * EARTH.day,
            period: EARTH.year,
        };
        let law = Snow::default();
        let days = |north| {
            (0..365)
                .filter(|&day| {
                    let time = day as f64 * EARTH.day;
                    let light: Vec<_> = times(belt, time)
                        .map(|t| [belt.sunlight(t, [0., north]); COUNT])
                        .collect();
                    let row = integrate(year, 0.711, time, law, &light);
                    let p = Pack {
                        sun: row.sun[0],
                        ..row.flat
                    };
                    p.left(law, 0.5, 0., 0., 0., 1.) > 1e-3
                })
                .count()
        };
        let (north, south) = (days(-0.5), days(0.5));
        println!("High Coast north {north}, south {south}");
        assert!((12..=28).contains(&(north - south)));
    }

    #[test]
    fn the_pack_follows_the_seasons() {
        let belt = Balance::default().belt(EARTH, 39.6);
        let law = Snow::default();
        for day in [25, 150, 220] {
            let w = Winter::new(belt, 1.2e6, 0.65, day as f64 * EARTH.day, 26..27, 100., law);
            let p = w.at(2600., [0., 0.]);
            let left = |north| w.at(2600., [0., north]).left(law, 0.4, 0., 0., 0., 1.);
            println!(
                "{day} {p:.4?} N {:.4} flat {:.4} S {:.4}",
                left(-0.4),
                left(0.),
                left(0.4)
            );
            if day == 25 {
                assert!(left(0.) > 0.05 && p.annual <= 0.65);
                // The previous summer's melt cannot consume new snow.
                assert_eq!(left(0.), p.fresh);
                assert!(p.left(law, 0., 0.1, -1., 0., 1.) > left(0.));
                assert!(p.left(law, 0., 0., 0., 1., 1.) < left(0.));
                assert_eq!(p.left(law, 1., 0., 0., 0., 1.), 0.);
            }
            if day == 150 {
                assert!(left(-0.4) > left(0.4));
            }
            if day == 220 {
                assert_eq!(left(0.), 0.);
            }
        }
    }
}
