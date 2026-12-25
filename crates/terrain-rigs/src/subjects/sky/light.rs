//! Light of a clear sky from noon until night: how bright, where from, and what
//! the colours of [`Paint`] are worth.
use super::{TARGETS, air::put};
use crate::Rig;
use terrain_sky::{
    Paint, Planet, Site, Sky, Spell,
    light::{clear, dusk, straight},
    look::{LUX, bright},
};

/// Clear air of a dry day at sea level.
fn paint() -> Paint {
    let spell = Spell {
        cloud: 0.,
        humidity: 0.5,
        ..Spell::fair(0., 15.)
    };
    let sky = Sky::new(Planet::earth(), Site::default(), 172.5 * 86_400., spell);
    Paint::new(&sky.moment().veil)
}
fn sine(degrees: f64) -> f64 {
    degrees.to_radians().sin()
}

/// Light on level ground after a clear day, at sunset and when the first stars show.
pub const DUSK: Rig = Rig::new(
    "sky/dusk",
    "Electro-Optics Handbook (RCA 1974, p. 63), and Schlyter's list of the light at night",
    |b| {
        let paint = paint();
        let lux = |degrees: f64| LUX * bright(paint.level(sine(degrees)));
        // The sun sets when its middle is 50' below the horizon.
        put(b, [("r-dusk-0", lux(-0.83)), ("r-dusk-6", lux(-6.))]);
        // Everybody else asks the table made from it.
        let steps = (0..=12).map(|i| 2. - f64::from(i));
        let off = steps.map(|d| {
            let mean = paint.level(sine(d)).iter().sum::<f64>() / 3.;
            (dusk(sine(d)) / mean).log10().abs()
        });
        b.target(&TARGETS, "r-dusk-table", off.fold(0., f64::max));
        b.target(&TARGETS, "r-night", LUX * dusk(sine(-40.)));
    },
);

/// Brightness of the CIE standard clear sky of low turbidity over that at the
/// zenith: ISO 15469:2004, type 12. `high` and `off` are the angles in degrees
/// above the horizon and from the sun.
fn standard(high: f64, off: f64, sun: f64) -> f64 {
    let gradation = |sine: f64| 1. - (-0.32 / sine).exp();
    let indicatrix = |degrees: f64| {
        let x = degrees.to_radians();
        1. + 10. * ((-3. * x).exp() - (-1.5 * std::f64::consts::PI).exp()) + 0.45 * x.cos().powi(2)
    };
    indicatrix(off) * gradation(sine(high)) / (indicatrix(90. - sun) * gradation(1.))
}

/// Brightness over a clear sky, and light straight from the sun.
pub const CLEAR: Rig = Rig::new(
    "sky/clear-sky",
    "ISO 15469:2004 (CIE S 011), clear sky of low turbidity; ASTM G173-03",
    |b| {
        let paint = paint();
        let (mut sum, mut n) = (0., 0.);
        for sun in [20., 35., 50f64] {
            let (up, far) = sun.to_radians().sin_cos();
            let see = |high: f64, turn: f64| {
                let ((s, c), (z, x)) = (high.to_radians().sin_cos(), turn.to_radians().sin_cos());
                let look = [c * x, s, c * z];
                let off = (look[0] * far + s * up).acos().to_degrees();
                (bright(paint.sky(2., look, [far, up, 0.])), off)
            };
            let mut logs = Vec::new();
            for high in [10., 25., 40., 60., 80.] {
                for turn in [0., 45., 90., 135., 180.] {
                    let (light, off) = see(high, turn);
                    // The standard leaves out the glow right beside the sun.
                    if off > 15. {
                        logs.push((light / standard(high, off, sun)).ln());
                    }
                }
            }
            let mean = logs.iter().sum::<f64>() / logs.len() as f64;
            sum += logs.iter().map(|l| (l - mean).powi(2)).sum::<f64>();
            n += logs.len() as f64;
        }
        b.target(&TARGETS, "r-clear-spread", (sum / n).sqrt());
        // The standard day of the makers of solar cells: air mass 1.5, 1.42 cm of
        // water. Its haze of 0.084 at 500 nm is 0.061 over all colours, by the rule
        // that Bird and Hulstrom give.
        let up = sine(41.8);
        let level = clear(1361., up, 1.42, 0.061, 0.2, 1.);
        let beam = straight(1361., up, 1.42, 0.061, 1., level);
        b.target(&TARGETS, "r-beam-g173", beam);
    },
);
