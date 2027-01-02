//! What time, warmth and water do to snow that nobody touches.
//!
//! A column of snow takes steps of an hour, so days cost nothing here.
use super::{FRESH, Sample, Snow, known};
use crate::Bench;
use oxel_hydro::{Forcing, advance_column};

const HOUR: f64 = 3600.;

/// Why rows of a table miss.
const PACE: Option<&str> = Some("bonds set at one pace here, while denser snow sets faster");
const START: Option<&str> =
    Some("our start is snow just broken, theirs was drawn back from later days");

/// Still air of some temperature for some hours.
fn wait(snow: &mut Sample, hours: f64, celsius: f64) {
    let air = Forcing {
        air_temp_c: celsius,
        heat_transfer_wm2k: 10.,
        ..Default::default()
    };
    for _ in 0..hours.round() as usize {
        snow.seconds += HOUR;
        let time_s = snow.seconds;
        advance_column(&mut snow.column, Forcing { time_s, ..air }, HOUR);
    }
}

/// Pressure in Pa that crushes a free piece of it.
fn hardness(snow: &Sample) -> f64 {
    snow.snow().hardness()
}

/// Snow sieved into a box at -10 °C and left alone. A thin cone driven in met
/// t^b times the resistance after t minutes that it met after the first one.
/// The rows are two samples of new snow in pieces and two of rounded grains,
/// after five hours. Nothing had settled, so density alone cannot tell.
///
/// The cone measures one thing and a plate another. Only the growth compares.
pub fn sieved_snow_bonds(bench: &mut Bench) {
    for (density, power, spread, gap) in [
        (104., 0.07, 0.03, None),
        (201., 0.15, 0.06, None),
        (340., 0.18, 0.02, PACE),
        (357., 0.22, 0.03, PACE),
    ] {
        let mut snow = Snow {
            depth: 0.09,
            density,
            celsius: -10.,
            ..FRESH
        }
        .sample();
        let first = hardness(&snow);
        wait(&mut snow, 5., -10.);
        let [low, high] = [power - spread, power + spread].map(|b| 300_f64.powf(b));
        let what = format!("{density} kg/m3 harder after 5 h");
        let got = hardness(&snow) / first;
        known(bench.within(&what, "", got, low..=high), gap);
    }
}

/// Snow milled, pressed to 538 kg/m³ and kept for days, then crushed. It got
/// stronger up to a common end near 1.6 MPa, the sooner the warmer it was. The
/// readings are strength over the strength at the start, which the paper found
/// by drawing the curves back over the first days. Snow that just broke is far
/// weaker than that, as the next rig shows, so the warm rows end too high here.
pub fn pressed_snow_sets(bench: &mut Bench) {
    for (celsius, days, measured, spread, gap) in [
        (-3., 16., 1.37, 0.08, START),
        (-10., 16., 1.81, 0.2, START),
        (-19., 9., 1.87, 0.17, START),
        (-38., 4., 1.35, 0.3, None),
    ] {
        let mut snow = Snow {
            depth: 0.1,
            density: 538.,
            celsius,
            ..FRESH
        }
        .sample();
        let first = hardness(&snow);
        wait(&mut snow, 24. * days, celsius);
        let what = format!("{days} days at {celsius} C");
        let got = hardness(&snow) / first;
        known(bench.near(&what, "", got, measured, spread), gap);
    }
}

/// Natural snow of -10 °C, sieved and pressed to 550 kg/m³ like a hard track,
/// then crushed after some hours, a dozen cylinders for each. It was twice as
/// strong by the evening and four times by the next morning. The spread adds
/// that of the fresh cylinders to that of the old ones.
///
/// The rig before this one grew far less from its start, because that start was
/// drawn back from the second day.
pub fn pressed_snow_hardens(bench: &mut Bench) {
    let mut snow = Snow {
        depth: 0.1,
        density: 550.,
        celsius: -10.,
        ..FRESH
    }
    .sample();
    let first = hardness(&snow);
    let mut hours = 0.;
    for (after, measured, spread) in [(5., 2.25, 0.8), (24., 4.4, 1.5), (96., 5.5, 1.8)] {
        wait(&mut snow, after - hours, -10.);
        hours = after;
        let what = format!("after {after} h over fresh");
        let got = hardness(&snow) / first;
        bench.near(&what, "", got, measured, spread).fitted();
    }
}

/// A track rolled 2, 5 or 10 times at -15 °C. Its hardness under a ball of 2 cm
/// grew for the next 12 hours, most where it was packed most. Read off the
/// curves at 1 and at 12 hours. At 1 hour they lie close to zero, so the ratio
/// is good to a third.
///
/// The track of the morning carries what would sink in the evening before.
pub fn track_sets(bench: &mut Bench) {
    for (passes, measured, gap) in [(2, 2.7, None), (5, 5.5, PACE), (10, 14., PACE)] {
        let mut track = Snow {
            depth: 0.3,
            density: 210.,
            celsius: -15.,
            ..FRESH
        }
        .sample();
        (0..passes).for_each(|_| track.roll(31.4e3));
        wait(&mut track, 1., -15.);
        let first = hardness(&track);
        wait(&mut track, 11., -15.);
        let what = format!("{passes} passes, 12 h over 1 h");
        let got = hardness(&track) / first;
        known(bench.near(&what, "", got, measured, measured / 3.), gap);
    }
}

/// Snow grown in the laboratory, 105 kg/m³, sieved and watched for 45 hours in
/// an X-ray scanner at -20 °C, bare and under weights of 133 to 318 Pa. The last
/// is as much as 30 cm of the same snow. Two series at 318 Pa ended at 13.0 and
/// 14.7 kg/m³ more. The weights lie on it as snow here, and the reading is that
/// of the whole column, so the first row is bare snow and the others hang on
/// their middle.
pub fn new_snow_settles(bench: &mut Bench) {
    for (pascals, measured, spread) in [(5., 3.3, 0.7), (318., 13.8, 1.5)] {
        // The mean load on a column is half its weight.
        let depth: f64 = 2. * pascals / (9.81 * 105.);
        let mut snow = Snow {
            depth,
            density: 105.,
            celsius: -20.,
            ..FRESH
        }
        .sample();
        let first = snow.density();
        wait(&mut snow, 45., -20.);
        let what = format!("{pascals} Pa for 45 h adds");
        let got = snow.density() - first;
        bench.near(&what, "kg/m3", got, measured, spread).fitted();
    }
}

/// Snow gauges at four stations in the Alps gave 68 kg/m³ as the mean of new
/// snow by the hour, with a deviation of 9 between them. Two older fits to
/// snow on boards, quoted in the same paper, give 67 and 82 at -8 °C and 106
/// and 130 at -2 °C. A driver throws this snow as smoke and pushes through it.
pub fn new_snow_is_light(bench: &mut Bench) {
    for (celsius, measured, spread) in [(-8., 75., 20.), (-2., 115., 30.)] {
        let mut ground = Sample {
            column: Default::default(),
            seconds: 0.,
        };
        let sky = Forcing {
            air_temp_c: celsius,
            heat_transfer_wm2k: 10.,
            snowfall_mps: 1e-3 / HOUR,
            ..Default::default()
        };
        advance_column(&mut ground.column, sky, HOUR);
        let what = format!("one hour of snow at {celsius} C");
        bench.near(&what, "kg/m3", ground.density(), measured, spread);
    }
}

/// Snow soaked with water of 0 °C and left to drain for hours keeps 5 to 15 % of
/// its mass as water, the more the lighter it is, whatever its grains. Rows are
/// the means of two or three pieces of one sample.
pub fn wet_snow_holds(bench: &mut Bench) {
    for (density, measured, spread) in [
        (235., 0.119, 0.01),
        (400., 0.067, 0.01),
        (580., 0.055, 0.01),
    ] {
        let mut snow = Snow {
            depth: 0.3,
            density,
            celsius: 0.,
            ..FRESH
        }
        .sample();
        snow.column.snow_liquid = 0.1;
        wait(&mut snow, 4., 0.);
        let c = &snow.column;
        let got = c.snow_liquid / (c.snow_liquid + c.snow_swe);
        let what = format!("{density} kg/m3 holds by mass");
        bench.near(&what, "", got, measured, spread).fitted();
    }
}

/// Snow on a scale in the Bavarian Alps lost 0.5 to 6.8 mm of water for each day
/// and degree above zero, over ten days at a time, half of the time 1 to 3. Read
/// off the figure without the days of new snow. Sun and wind make the
/// difference. The rig has neither, so it must end in the lower half.
pub fn snow_melts(bench: &mut Bench) {
    let mut snow = Snow {
        depth: 1.,
        density: 400.,
        celsius: 0.,
        ..FRESH
    }
    .sample();
    let first = snow.column.snow_swe;
    wait(&mut snow, 240., 5.);
    let lost = 1e3 * (first - snow.column.snow_swe) / (10. * 5.);
    bench.within("melts in still air of 5 C", "mm/C/day", lost, 0.5..=3.4);
}
