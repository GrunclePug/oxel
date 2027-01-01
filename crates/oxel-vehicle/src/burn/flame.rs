//! What a picture needs to know of a jet: how long and wide it glows, where its
//! shocks stand, and the light of its parts. Plain numbers that follow the
//! engine from step to step.
use crate::burn::plume::{Plume, WARMTH};
use crate::burn::table::Chamber;
use oxel_systems::Air;
use std::f64::consts::PI;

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
/// 0.01 in all, nearly none of it to be seen (Bureau of Mines RI 5707), so a tenth of
/// that counts here. No measurement of the light of an exhaust was found, so these are
/// guesses.
const CLEAR: f64 = 0.0003;
const SOOTY: f64 = 2.;
/// The same where exhaust burns with the air, for each share of carbon monoxide in it:
/// too rich a flame makes a little soot of its own. A guess that gives the warm end of a
/// methane jet at sea level some 80 W/(m² sr) in red.
const BURNT: f64 = 0.07;
/// Light of carbon monoxide that burns, W/(m² sr) in red, green and blue for each
/// metre, bar and share of it, at 2000 K. It grows from nothing at 1000 K. It glows so
/// too where no air burns it: what the heat split joins up again as the gas cools.
///
/// How bright this is, is a guess. Compare it with the nine methane engines from close
/// by at night in the Astronomy Picture of the Day of 6 April 2023, a developed photo and
/// no measurement. Blue begins at the lip of each nozzle, with 0.3 to 0.4 as much green
/// in it and no red. The spots behind the shocks are at least two to five times as
/// bright, the edge turns violet, and only some widths farther down it is warm. The
/// little red here stands for that violet.
const BLUE: [f64; 3] = [150., 350., 1000.];
/// Widths of the nozzle within which exhaust in a vacuum gets too thin to see, along it
/// and across. A guess.
const FREE: f64 = 12.;
/// ln of a ratio of pressures beyond which a jet looks no different.
const FAR: f64 = 5.;
/// Share of oxygen by mass in the air of the Earth.
const OXYGEN: f64 = 0.232;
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
    /// to two thirds of it by the ninth. About [`CELLS`] can be seen. In next to no
    /// air it is longer than the jet, which then ends before the first shock.
    pub cell: f64,
    /// ln of the pressure at the exit over that outside. Far from 0 the cells are
    /// strong, at 0 there are none. Always finite, also in a vacuum.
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
    /// metal. `oxygen` is the share by mass in the air, 0.232 on Earth. Nothing jumps on
    /// the way from thick air to none, nor while an engine goes out.
    pub fn flame(&self, gas: &Chamber, air: &Air, soot: f64, oxygen: f64) -> Flame {
        if self.force <= 0. {
            return Flame::default();
        }
        let p = self.exit_pressure();
        // Below 1 Pa the jet turns no further, and the laws for air would run off to
        // infinity. What they say counts less and less from 100 Pa on.
        let thin = Air {
            pressure: air.pressure.max(1.),
            ..*air
        };
        let s = self.stream(&thin);
        let held = air.pressure / (air.pressure + 100.);
        let mix = |free: f64, in_air: f64| free + (in_air - free) * held;
        // Thinner exhaust is lost to sight sooner.
        let free = FREE * self.exit * p / (p + 100.);
        // A jet that pushes hardly more than the air on its throat is a weak puff. It
        // leaves the nozzle hotter than a strong one, so without this it would flare up as
        // the engine goes out.
        let push = self.force / (0.25 * PI * self.throat * self.throat * air.pressure);
        let strong = -(-push / 50.).exp_m1();

        let past = (s.mach * s.mach - 1.).max(0.).sqrt();
        let uneven = (p / air.pressure).ln().clamp(-FAR, FAR);
        // It mixes until its warmth no longer glows. If it burns with the air, it
        // is seen until its fuel has met all the oxygen that it needs.
        let [monoxide, hydrogen] = [2, 3].map(|i| gas.shares[i] / gas.mass);
        let needs = (monoxide + hydrogen) * 16. / oxygen.max(1e-9);
        let burns = if oxygen > 0. && self.t0 > CATCHES && needs > 0.05 {
            1. + needs
        } else {
            1.
        };
        let hot = (self.t0 - air.temperature) / (GLOWS - air.temperature);
        let same = self.same_width(&thin);
        let (seen, glows) = if hot > 1. {
            (free, self.keeps(&thin, &s) + WARMTH * same * hot)
        } else {
            (0., 0.)
        };
        let reaches = if burns > 1. {
            glows.max(LONG * burns * same)
        } else {
            glows
        };
        let length = mix(seen, reaches * strong.sqrt());
        let cell = if uneven.abs() > 0.02 {
            (CELL * past * s.width).min(2. * length.max(free))
        } else {
            0.
        };
        // What the fuel in it adds as it burns, with 283 MJ/kmol of monoxide and
        // 242 of hydrogen, in gas thinned by the air that this takes.
        let heat = if burns > 1. {
            (monoxide * 283e6 + hydrogen * 242e6) / (1300. * burns)
        } else {
            0.
        };
        let mixed = (air.temperature + (self.t0 - air.temperature) / burns + heat).min(2400.);
        let bar = air.pressure;
        // A little soot hardly shows, much of it hides the blue and leaves less to shine.
        let soot2 = SOOTY * soot * soot;
        let radicals = gas.shares[2] * (1. - soot);
        let light = |t: f64, excited: f64, p: f64, through: f64| {
            let share = share(CLEAR + soot2, t, p, through);
            let (hot, blue) = (glow(t), radicals * excites(excited, p, through));
            std::array::from_fn(|i| strong * (share * hot[i] + (1. - share) * BLUE[i] * blue))
        };
        // The gas leaves the nozzle before its radicals have settled to its own warmth.
        let mouth: [f64; 3] = light(self.t, 0.5 * (self.t + self.t0), p, self.exit);
        // Where it goes on expanding it carries some of that light along.
        let carried = 0.25 * p / (p + bar);
        // What the air presses together gets hot in the shocks, which the spots show, and
        // not over all of its width.
        let calm = s.t.min(self.t);
        let body: [f64; 3] = light(calm, calm, bar, s.width);
        // Behind a shock the gas is nearly as hot as in the chamber, and pressed together.
        // How much of the jet goes through one is told by `uneven`, not by this light. Soot
        // glows with the warmth of the whole width, which shocks raise less: a guess.
        let again = 0.9 * self.t0;
        let (warm, pressed) = (
            calm + 0.25 * (again - calm),
            bar * (5. + uneven.abs().min(1.)),
        );
        // The outer pressure turns the edge until both are the same.
        let edge = |m: f64| turn(self.gamma, m);
        Flame {
            length,
            width: mix(free, s.width),
            opens: edge(s.mach) - edge(self.mach),
            cell,
            uneven,
            disk: if uneven > 1.4 { self.disk(&thin) } else { 0. },
            mouth,
            body: std::array::from_fn(|i| body[i] + carried * mouth[i]),
            spots: light(warm, again, pressed, 0.5 * s.width),
            // Its monoxide has burnt by then, so nothing blue is left.
            tail: if length > 0. {
                let own = if burns > 1. {
                    BURNT * gas.shares[2]
                } else {
                    0.
                };
                let share = share(CLEAR + own + soot2 / burns, mixed, bar, 2. * s.width);
                glow(mixed).map(|v| strong * share * v)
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
    // The hot layer ahead of it is only about a seventh as thick as the body is wide, a
    // guess for a flat face.
    let seen = share(AIR, t, dense * speed * speed, 0.15 * width);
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
/// with his densities and with 15.4 and 33.6 MJ/kg, from memory. Above some 9000 K the
/// atoms lose electrons, which takes about 100 MJ/kg by the law of Saha for nitrogen. Its
/// density is that at 10 000 K.
fn shocked(dense: f64, t: f64, speed: f64) -> f64 {
    // Such air is about 12 times as dense behind a shock.
    let split = |t: f64, share: f64, limit: f64, needs: f64| {
        let k = limit / (12. * dense * share) * (-needs / t).exp();
        0.5 * ((k * k + 4. * k).sqrt() - k)
    };
    let takes = |t: f64| {
        1290. * t
            + OXYGEN * 15.4e6 * split(t, OXYGEN, 1.5e5, 59_500.)
            + (1. - OXYGEN) * 33.6e6 * split(t, 1. - OXYGEN, 1.3e5, 113_000.)
            + 1e8 * split(t, 1., 250., 169e3)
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
/// How much of the light of [`BLUE`] comes from gas with radicals as hot as this. It
/// shines through itself, so twice the gas gives twice the light.
fn excites(t: f64, p: f64, through: f64) -> f64 {
    p / 1e5 * through * (t / 1000. - 1.).max(0.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::burn::gas::{Gas, METHANE, OXYGEN as LIQUID};
    use crate::burn::nozzle::{Feed, Nozzle, jet};
    use crate::burn::table::Table;
    use std::sync::LazyLock;

    static METHALOX: LazyLock<Table> = LazyLock::new(|| Table::pair(&Gas::nasa(), METHANE, LIQUID));
    /// Vacuum thrust, chamber pressure and area ratio of a booster engine, and of the
    /// main and a small engine of a lander.
    const BOOSTER: [f64; 3] = [885e3, 250e5, 30.];
    const MAIN: [f64; 3] = [250e3, 200e5, 60.];
    const SMALL: [f64; 3] = [12e3, 12e5, 80.];

    fn air(pressure: f64) -> Air {
        Air {
            pressure,
            temperature: if pressure > 0. { 250. } else { 2.7 },
            ..Air::default()
        }
    }
    /// A methane engine at a share of its chamber pressure.
    fn burning([thrust, pc, area]: [f64; 3], share: f64, pressure: f64, soot: f64) -> Flame {
        let run = |throat: f64, pc: f64, outside: f64| {
            let feed = Feed::burnt(&METHALOX, METHALOX.place(3.5, 1.), pc);
            (jet(Nozzle { throat, area }, &feed, outside), feed.chamber)
        };
        let mut throat = thrust / (1.8 * pc);
        for _ in 0..8 {
            throat *= thrust / run(throat, pc, 0.).0.thrust;
        }
        let (jet, gas) = run(throat, share * pc, pressure);
        let plume = Plume::of(&jet, Nozzle { throat, area }.throat_d(), share * pc, &gas);
        let oxygen = if pressure > 0. { OXYGEN } else { 0. };
        plume.flame(&gas, &air(pressure), soot, oxygen)
    }
    /// How bright an eye finds it.
    fn bright(light: [f64; 3]) -> f64 {
        0.2126 * light[0] + 0.7152 * light[1] + 0.0722 * light[2]
    }
    fn finite(f: &Flame) -> bool {
        let shape = [f.length, f.width, f.opens, f.cell, f.uneven, f.disk];
        let light = [f.mouth, f.body, f.spots, f.tail];
        shape
            .iter()
            .chain(light.as_flattened())
            .all(|v| v.is_finite())
    }

    #[test]
    fn methane_burns_blue_and_soot_yellow() {
        let clean = burning(BOOSTER, 1., 101325., 0.02);
        let [r, g, b] = clean.body;
        assert!((80.0..250.).contains(&b) && b > g && g > r, "{clean:?}");
        let [r, g, b] = clean.spots;
        assert!(b > g && b > r, "{clean:?}");
        let more = bright(clean.spots) / bright(clean.body);
        assert!((3.0..6.).contains(&more), "{more} times as bright");
        let [r, g, b] = clean.tail;
        assert!((60.0..140.).contains(&r) && r > g && g > b, "{clean:?}");
        let sooty = burning(BOOSTER, 1., 101325., 0.8);
        for [r, g, b] in [sooty.body, sooty.spots, sooty.tail] {
            assert!(r > g && g > b && r > 200., "{sooty:?}");
        }
    }
    #[test]
    fn a_jet_in_a_vacuum_is_a_wide_blue_fan() {
        let [main, small] = [MAIN, SMALL].map(|e| burning(e, 1., 0., 0.02));
        let exit = main.width / FREE;
        assert!((0.6..0.75).contains(&exit), "{main:?}");
        for f in [main, small] {
            assert!(finite(&f) && f.opens > 0.5, "{f:?}");
            let [r, g, b] = f.mouth;
            assert!(b > g && b > r, "{f:?}");
            assert!((0.15..=0.26).contains(&(f.body[2] / b)), "{f:?}");
        }
        assert!((60.0..250.).contains(&main.mouth[2]), "{main:?}");
        assert!(small.mouth[2] < 0.1 * main.mouth[2], "{small:?}");
    }
    /// No step on the way up, at 1 Pa or anywhere else.
    #[test]
    fn a_jet_changes_smoothly_until_the_air_ends() {
        let parts = |f: Flame| {
            assert!(finite(&f), "{f:?}");
            [
                f.length,
                f.width,
                f.opens + 2.,
                bright(f.mouth) + 1.,
                bright(f.body) + 1.,
                bright(f.spots) + 1.,
                bright(f.tail) + 1.,
            ]
        };
        for engine in [BOOSTER, MAIN, SMALL] {
            let near = |a: f64, b: f64, by: f64| {
                let [a, b] = [a, b].map(|p| parts(burning(engine, 1., p, 0.02)));
                for (i, (a, b)) in a.iter().zip(b).enumerate() {
                    assert!((a / b - 1.).abs() < by, "number {i}: {a} and {b}");
                }
            };
            near(1.01, 0.99, 0.02);
            near(1e-6, 0., 0.01);
            for i in 0..80 {
                let p = 1e4 * 0.8_f64.powi(i);
                near(p, 0.8 * p, 0.25);
            }
        }
    }
    #[test]
    fn a_jet_shrinks_and_dims_as_its_engine_goes_out() {
        for engine in [BOOSTER, MAIN, SMALL] {
            for pressure in [101325., 2e4, 1e3, 0.] {
                let all = |share: f64| {
                    let f = burning(engine, share, pressure, 0.02);
                    assert!(finite(&f), "{f:?}");
                    let light = [f.mouth, f.body, f.spots, f.tail].map(bright);
                    [f.length, light[0], light[1], light[2], light[3]]
                };
                let mut last = all(1.);
                let full = last;
                for i in (1..50).rev() {
                    let now = all(0.02 * f64::from(i));
                    // Less than 0.01 is not to be seen.
                    for (now, last) in now.iter().zip(last) {
                        assert!(
                            *now <= last * 1.001 + 0.01,
                            "{engine:?} at {i}/50 and {pressure} Pa: {now} after {last}"
                        );
                    }
                    last = now;
                }
                assert!(last[0] < full[0] && last[2] < 0.25 * full[2], "{last:?}");
            }
        }
    }
    #[test]
    fn a_ship_back_from_the_moon_glows_no_hotter_than_atoms_allow() {
        for pressure in [0.1, 1., 10., 80.] {
            let dense = air(pressure).density();
            let t = shocked(dense, 250., 11e3);
            assert!((8000.0..14e3).contains(&t), "{t} K at {pressure} Pa");
        }
        // Clean thick air at 6 km/s would be a black body of some 3e6 W/(m² sr).
        let slow = pushed(&air(80.), 6000., 8.);
        assert!(slow.mouth.iter().all(|v| *v < 5000.), "{slow:?}");
    }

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
