//! Wind over snow.
use super::known;
use crate::Bench;
use oxel_ground::drift::law::{Grain, Snow, Surface};
use oxel_systems::GRAVITY;

/// Density of dry air in kg/m³ at a temperature, near sea level.
fn air(celsius: f64) -> f64 {
    101_325. / (287.05 * (273.15 + celsius))
}

/// Dry snow of which only the density is known.
fn plain(density: f64, celsius: f64) -> Surface {
    Snow::of(density, celsius, false).surface(air(celsius), GRAVITY)
}

/// Lowest wind in m/s, `height` m up, that moves a surface.
fn threshold(surface: Surface, height: f64) -> f64 {
    (0..5000)
        .map(|k| 0.01 * f64::from(k))
        .find(|&speed| surface.friction(speed, height, GRAVITY) >= surface.start)
        .unwrap_or(f64::INFINITY)
}

/// Observers at 16 prairie stations wrote down for six winters when snow began
/// to drift. The wind 10 m up was then 4 to 11 m/s for dry snow, 7.7 in the
/// mean, and 7 to 14 for snow that had been wet, 9.9 in the mean. Colder snow
/// drifted sooner: 9.43 + 0.18 T + 0.0033 T² m/s with a deviation of 1.97.
///
/// How the start follows temperature and wetness is theirs in the law too. The
/// level comes from a tunnel.
pub fn wind_that_lifts(bench: &mut Bench) {
    for (celsius, measured) in [(-3., 8.92), (-12., 7.75), (-25., 6.99)] {
        let what = format!("wind that drifts dry snow at {celsius} C");
        let got = threshold(plain(150., celsius), 10.);
        bench.near(&what, "m/s", got, measured, 1.97);
    }
    let wet = Snow::of(250., -3., true).surface(air(-3.), GRAVITY);
    let got = threshold(wet, 10.);
    bench.near("snow that had been wet", "m/s", got, 9.9, 1.97);
    let calm = plain(150., -10.);
    let carried = calm.load(calm.friction(2., 10., GRAVITY), air(-10.), GRAVITY);
    bench.within("carried in 2 m/s", "kg/m/s", carried, 0. ..=0.);
}

/// Natural snow in trays, taken into a cold wind tunnel of 14 m. The friction
/// speed at which drift begins, from a fit to the drift 5 cm up. Snow of larger
/// grains held longer. The spread of a row is the paper's and at least 0.05, as
/// far as two runs with the same snow lay apart.
///
/// The law takes the size of the grains and the temperature. 0.18 is the fit of
/// the paper to these runs, and stars count a third of their width because that
/// fits the one run with them.
pub fn kinds_of_snow(bench: &mut Bench) {
    for (kind, mm, celsius, measured, spread) in [
        ("stars and columns of 0.37 mm", 0.37, -13., 0.285, 0.05),
        ("stars and plates of 1.43 mm", 0.48, -7.2, 0.34, 0.05),
        ("broken new snow of 0.46 mm", 0.46, -7.9, 0.44, 0.05),
        ("small bits of 0.58 mm", 0.58, -2.2, 0.38, 0.07),
        ("sieved depth hoar of 2.17 mm", 2.17, -3.5, 0.69, 0.05),
    ] {
        let snow = Snow {
            grain: 1e-3 * mm,
            bond: 0.,
            celsius,
            wetted: false,
        };
        let got = snow.surface(air(celsius), GRAVITY).start;
        let reading = bench.near(kind, "m/s", got, measured, spread).fitted();
        known(
            reading,
            (mm == 0.46)
                .then_some("broken snow shards interlock despite bond being forced to zero here"),
        );
    }
}

/// Snow that drifts over flat land, from two places near Sapporo. Takeuchi caught
/// it in bags up to 30 cm over a swamp and drew it on to 2 m. The spread is a
/// quarter, which is how far two winds of 12 m/s and their fit lie apart.
/// Kobayashi let it fall into trenches 1.7 m wide, and found 0.03 V³ g/m/s from
/// 5 to 12 m/s with a scatter of a factor of two. Both measured the wind 1 m up.
///
/// The law was fitted to a tunnel and knows neither.
pub fn drift_in_wind(bench: &mut Bench) {
    let carried = |speed: f64, celsius: f64| {
        let surface = plain(200., celsius);
        // Drift that came from afar runs on over snow that holds.
        let on = Surface {
            start: surface.keep,
            ..surface
        };
        1000. * on.load(on.friction(speed, 1., GRAVITY), air(celsius), GRAVITY)
    };
    for (speed, celsius, measured) in [(6.9, -2., 8.8), (9.55, -2.9, 36.8), (12.1, -1.3, 94.)] {
        let what = format!("Takeuchi, {speed} m/s at 1 m carries");
        let got = carried(speed, celsius);
        let reading = bench.near(&what, "g/m/s", got, measured, measured / 4.);
        known(
            reading,
            (speed == 6.9).then_some("a tenth of a gram over, the law was fitted in a tunnel"),
        );
    }
    for speed in [5_f64, 8., 11.] {
        let measured = 0.03 * speed.powi(3);
        let what = format!("Kobayashi, {speed} m/s at 1 m carries");
        let range = measured / 2. ..=measured * 2.;
        bench.within(&what, "g/m/s", carried(speed, -4.), range);
    }
}

/// Old fine snow of 0.36 mm in a cold wind tunnel. What drifts lies in a layer
/// that thins by a factor of e every 2.5 cm at a friction speed of 0.3 m/s and
/// every 3.7 cm at 0.39, so it runs around the ankles. A cloud that hangs at eye
/// height in this wind is wrong. The amount fits 0.42 u³ kg/m/s.
pub fn drift_is_low(bench: &mut Bench) {
    let surface = plain(300., -18.);
    for (friction, lambda) in [(0.3_f64, 0.36), (0.39, 0.42)] {
        let measured = friction * friction / (lambda * 9.81);
        let what = format!("mean height at {friction} m/s of friction");
        let got = Grain::Snow.hop(friction, GRAVITY);
        bench
            .near(&what, "m", got, measured, 0.3 * measured)
            .fitted();
        let measured = 420. * friction.powi(3);
        let what = format!("carried at {friction} m/s of friction");
        let got = 1000. * surface.load(friction, air(-18.), GRAVITY);
        bench
            .near(&what, "g/m/s", got, measured, 0.15 * measured)
            .fitted();
    }
}
