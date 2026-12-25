//! What a picture needs to know of a jet: how long and wide it glows, where its
//! shocks stand, and the light of its parts. Plain numbers that follow the
//! engine from step to step.
use crate::plume::{Plume, WARMTH};
use crate::table::Chamber;
use std::f64::consts::PI;
use terrain_systems::Air;

/// Length of a shock cell over what a perfect jet has (Prandtl and Pack, 1.306).
/// Measured cells of jets with 2.7 to 7.7 times the outside pressure are 0.86 to
/// 0.90 times as long (Norum and Seiner, NASA TM-84521).
pub const CELL: f64 = 1.306 * 0.885;
/// Cells until the air has eaten them. The same tests saw 5.8 to 7.4.
pub const CELLS: f64 = 7.;
/// Visible length of a burning jet over the width that it has with the density of
/// the air, times the share of fuel at which nothing is left over. Hydrogen that
/// leaves as fast as sound scatters between 15 and 30 (SAND2019-9998).
const LONG: f64 = 23.;
/// K above which hydrogen and carbon monoxide catch fire in air by themselves.
const CATCHES: f64 = 900.;
/// K that exhaust must keep to be seen by its own light.
const GLOWS: f64 = 1500.;
/// Share of the light of a black body, per metre through gas of 1 bar at 1500 K:
/// clean gas, and gas full of soot or hot dust. A flame of hydrogen 0.4 m wide has
/// 0.01 in all, nearly none of it to be seen (Bureau of Mines RI 5707). No
/// measurement of the light of an exhaust was found, so these are guesses.
const CLEAR: f64 = 0.003;
const SOOTY: f64 = 2.;
/// Light of carbon monoxide that burns, W/(m² sr) in red, green and blue for each
/// metre, bar and share of it. It glows so too where no air burns it: what the heat
/// split joins up again as the gas cools.
///
/// How bright this is, is a guess. Compare it with the nine methane engines from close
/// by at night in the Astronomy Picture of the Day of 6 April 2023, a developed photo and
/// no measurement. Blue begins at the lip of each nozzle, with 0.3 to 0.4 as much green
/// in it and no red. The spots behind the shocks are at least two to five times as
/// bright, the edge turns violet, and only some widths farther down it is warm.
const BLUE: [f64; 3] = [1., 14., 40.];
/// Share of the light of a black body, per metre through hot air of 1 bar at 1500 K.
/// Shock tubes at 7.3 to 8.6 km/s and 1 to 93 Pa gave 0.01 to 0.26 for the first 4 cm
/// (worked out with [`shocked`] from table 6 of Cruden and Brandis, 2017), and dense air
/// at 6 km/s 0.04 (from the 125 kW in IDA D-4792). In flight at 6 km/s and 55 to 80 km it
/// was 20 times darker than foreseen (NASA TN D-4937), so this is the lowest of them.
const AIR: f64 = 0.01;
/// Nitrogen shines in red and violet, less in between. How much less is a guess.
const PINK: [f64; 3] = [1., 0.5, 1.];

/// A jet as a picture sees it. Distances in m from the nozzle along the jet.
/// Light in W/(m² sr) as it leaves the side, in the primaries of sRGB. It is the
/// share that the eye takes in, so a renderer needs one exposure for all of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flame {
    /// Where the last of it stops to glow.
    pub length: f64,
    /// Width once its pressure is that of the air, and radians by which its edge
    /// leaves the axis at the nozzle. Negative where the air presses it together.
    pub width: f64,
    pub opens: f64,
    /// Length of the first bright cell, 0 where there is none. The others shrink
    /// to two thirds of it by the ninth. About [`CELLS`] can be seen.
    pub cell: f64,
    /// ln of the pressure at the exit over that outside. Far from 0 the cells are
    /// strong, at 0 there are none.
    pub uneven: f64,
    /// m to the flat shock behind which all of the gas is hot again, and 0 while
    /// there is none.
    pub disk: f64,
    /// Light of the gas right at the nozzle, before it widens and cools.
    pub mouth: [f64; 3],
    /// Light of the jet, of the bright spots behind its shocks, and of its end,
    /// where it burns with the air.
    pub body: [f64; 3],
    pub spots: [f64; 3],
    pub tail: [f64; 3],
    /// Radius of the shock that it begins at, m, or 0 at a nozzle.
    pub bow: f64,
}

impl Plume {
    /// `soot` runs from 0 for clean exhaust to 1 for kerosene or a solid with
    /// metal. `oxygen` is the share by mass in the air, 0.232 on Earth.
    pub fn flame(&self, gas: &Chamber, air: &Air, soot: f64, oxygen: f64) -> Flame {
        if self.force <= 0. {
            return Flame::default();
        }
        let p = self.exit_pressure();
        if air.pressure < 1. {
            // It widens until it is too thin to see, within some widths, and opens as
            // it did in the last of the air.
            let mach = self
                .stream(&Air {
                    pressure: 1.,
                    ..*air
                })
                .mach;
            return Flame {
                length: 8. * self.exit,
                width: 16. * self.exit,
                opens: turn(self.gamma, mach) - turn(self.gamma, self.mach),
                uneven: f64::INFINITY,
                mouth: light(self.t, p, self.exit, soot, gas.shares[2]),
                ..Flame::default()
            };
        }
        let s = self.stream(air);
        let past = (s.mach * s.mach - 1.).max(0.).sqrt();
        let uneven = (p / air.pressure).ln();
        let cell = if uneven.abs() > 0.02 {
            CELL * past * s.width
        } else {
            0.
        };
        // It mixes until its warmth no longer glows. If it burns with the air, it
        // is seen until its fuel has met all the oxygen that it needs.
        let [monoxide, hydrogen] = [2, 3].map(|i| gas.shares[i] * [28.01, 2.016][i - 2] / gas.mass);
        let needs = (monoxide * 16. / 28.01 + hydrogen * 16. / 2.016) / oxygen.max(1e-9);
        let burns = if oxygen > 0. && self.t0 > CATCHES && needs > 0.05 {
            1. + needs
        } else {
            1.
        };
        let hot = (self.t0 - air.temperature) / (GLOWS - air.temperature);
        let same = self.same_width(air);
        let glows = if hot > 1. {
            self.keeps(air, &s) + WARMTH * same * hot
        } else {
            0.
        };
        let length = if burns > 1. {
            glows.max(LONG * burns * same)
        } else {
            glows
        };
        // What the fuel in it adds as it burns, with 10 MJ/kg of monoxide and
        // 120 of hydrogen, in gas thinned by the air that this takes.
        let heat = if burns > 1. {
            (monoxide * 10.1e6 + hydrogen * 120e6) / (1300. * burns)
        } else {
            0.
        };
        let mixed = (air.temperature + (self.t0 - air.temperature) / burns + heat).min(2400.);
        let bar = air.pressure;
        let again = s.t + (0.9 * self.t0 - s.t) * uneven.abs().min(1.);
        // The outer pressure turns the edge until both are the same.
        let edge = |m: f64| turn(self.gamma, m);
        Flame {
            length,
            width: s.width,
            opens: edge(s.mach) - edge(self.mach),
            cell,
            uneven,
            disk: if uneven > 1.4 { self.disk(air) } else { 0. },
            mouth: light(self.t, p, self.exit, soot, gas.shares[2]),
            body: light(s.t, bar, s.width, soot, gas.shares[2]),
            spots: light(again, bar, 0.5 * s.width, soot, gas.shares[2]),
            tail: if length > 0. {
                light(
                    mixed,
                    bar,
                    2. * s.width,
                    soot / burns,
                    gas.shares[2] / burns,
                )
            } else {
                [0.; 3]
            },
            bow: 0.,
        }
    }
}
/// The air that a blunt body `width` m across pushes together ahead of it, as a jet that
/// flows back from there, spreads around the body and goes dark. Nothing below some
/// 2 km/s. It takes any air for that of the Earth.
pub fn pushed(air: &Air, speed: f64, width: f64) -> Flame {
    let dense = air.density();
    if dense <= 0. || speed < 1000. {
        return Flame::default();
    }
    let t = shocked(dense, air.temperature, speed);
    let seen = share(AIR, t, dense * speed * speed, width);
    let hot = glow(t);
    let mouth: [f64; 3] = std::array::from_fn(|i| seen * hot[i] * PINK[i]);
    if mouth.iter().all(|v| *v < 0.01) {
        return Flame::default();
    }
    Flame {
        length: 6. * width,
        width: 4. * width,
        opens: 0.35 * PI,
        mouth,
        bow: width,
        ..Flame::default()
    }
}
/// K of air of this density, kg/m³, and temperature once a shock at `speed` has stopped
/// it. Splitting its oxygen and nitrogen takes most of the heat, by the law of Lighthill
/// with his densities and with 15.4 and 33.6 MJ/kg, from memory.
fn shocked(dense: f64, t: f64, speed: f64) -> f64 {
    // Such air is about 12 times as dense behind a shock.
    let split = |t: f64, share: f64, limit: f64, needs: f64| {
        let k = limit / (12. * dense * share) * (-needs / t).exp();
        0.5 * ((k * k + 4. * k).sqrt() - k)
    };
    let takes = |t: f64| {
        1290. * t
            + 0.232 * 15.4e6 * split(t, 0.232, 1.5e5, 59_500.)
            + 0.768 * 33.6e6 * split(t, 0.768, 1.3e5, 113_000.)
    };
    let has = 0.5 * speed * speed + 1005. * t;
    let (mut low, mut high) = (0.5 * t, 3e4);
    for _ in 0..40 {
        let t = 0.5 * (low + high);
        if takes(t) < has { low = t } else { high = t }
    }
    low
}
/// Radians by which gas has turned to reach a Mach number (Prandtl and Meyer).
fn turn(g: f64, mach: f64) -> f64 {
    let k = ((g + 1.) / (g - 1.)).sqrt();
    if mach.is_infinite() {
        return (k - 1.) * 0.5 * PI;
    }
    let past = (mach * mach - 1.).max(0.).sqrt();
    k * (past / k).atan() - past.atan()
}
/// Light of a black body in the three primaries, W/(m² sr) over bands of 100, 80
/// and 80 nm around 610, 545 and 460 nm. Enough for the colour of a flame.
pub fn glow(t: f64) -> [f64; 3] {
    [(610e-9, 100e-9), (545e-9, 80e-9), (460e-9, 80e-9)].map(|(wave, band): (f64, f64)| {
        1.191_043e-16 / wave.powi(5) / ((0.014_387_77 / (wave * t.max(300.))).exp() - 1.) * band
    })
}
/// m bar of gas along a way through it, if it had 1500 K.
fn thick(t: f64, p: f64, through: f64) -> f64 {
    p / 1e5 * 1500. / t.max(300.) * through
}
/// Share of the light of a black body that so much gas gives off.
fn share(clear: f64, t: f64, p: f64, through: f64) -> f64 {
    -(-clear * thick(t, p, through)).exp_m1()
}
fn light(t: f64, p: f64, through: f64, soot: f64, monoxide: f64) -> [f64; 3] {
    let thick = thick(t, p, through);
    let share = share(CLEAR + (SOOTY - CLEAR) * soot, t, p, through);
    let (hot, blue) = (glow(t), (thick * monoxide).min(1.) * (t / 3000.).min(1.));
    std::array::from_fn(|i| share * hot[i] + BLUE[i] * blue)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4 cm of the air behind a shock at 8.3 km/s in 18.7 Pa gave 810 W/(m² sr) between
    /// 370 and 500 nm and 450 up to 700 nm (Cruden and Brandis 2017).
    #[test]
    fn air_behind_a_shock_shines_about_as_measured() {
        let dense = 18.7 / 287. / 296.;
        let t = shocked(dense, 296., 8290.);
        assert!((6000.0..8000.).contains(&t), "{t} K");
        let light: f64 = glow(t)
            .iter()
            .map(|v| v * share(AIR, t, dense * 8290. * 8290., 0.04))
            .sum();
        assert!((1260. / 15.0..1260.).contains(&light), "{light} W/(m² sr)");
    }
    /// White at first, then orange, and gone at two kilometres a second.
    #[test]
    fn what_glows_before_a_ship_fades_as_it_slows_down() {
        let air = Air {
            pressure: 0.05e2,
            temperature: 220.,
            gas: 287.,
            gamma: 1.4,
            ..Air::default()
        };
        let [fast, slow, last] = [7500., 3000., 1800.].map(|v| pushed(&air, v, 8.));
        let [r, _, b] = fast.mouth;
        assert!(r > 100. && (0.5..1.5).contains(&(b / r)), "{fast:?}");
        let [r, g, b] = slow.mouth;
        assert!((1.0..100.).contains(&r) && r > 3. * g && g > b, "{slow:?}");
        assert_eq!(last, Flame::default());
        assert!(fast.width > 8. && fast.bow > 0. && fast.length > 8.);
        assert_eq!(
            pushed(
                &Air {
                    pressure: 0.,
                    ..air
                },
                7500.,
                8.
            ),
            Flame::default()
        );
    }
    /// Its light must not jump where the air ends and the other formula begins.
    #[test]
    fn a_jet_begins_the_same_in_thin_air_and_in_none() {
        let gas = Chamber {
            t: 3500.,
            mass: 22.,
            shares: [0.2, 0.4, 0.2, 0.1, 0.05, 0.05],
            ..Chamber::default()
        };
        let plume = Plume {
            force: 40e3,
            flow: 12.,
            t0: 3500.,
            r: 380.,
            t: 1300.,
            mach: 4.5,
            exit: 1.2,
            throat: 0.15,
            pc: 20e5,
            gamma: 1.2,
        };
        let [thin, none] = [1.01, 0.99].map(|pressure| {
            plume.flame(
                &gas,
                &Air {
                    pressure,
                    temperature: 250.,
                    gas: 287.,
                    gamma: 1.4,
                    ..Air::default()
                },
                0.,
                0.232,
            )
        });
        assert_eq!(thin.mouth, none.mouth);
        assert!(none.mouth[2] > none.mouth[0], "{:?}", none.mouth);
        assert!(
            (thin.opens - none.opens).abs() < 0.01,
            "{} and {}",
            thin.opens,
            none.opens
        );
    }
}
