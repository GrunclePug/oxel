//! Light on its way through the air: what arrives at the ground, how the air
//! glows, and how much of each colour it scatters.
use crate::air::SIGMA;
use crate::gas::{Mix, R};
use std::f64::consts::PI;

const AVOGADRO: f64 = 6.022_140_76e23;
/// The three colours that a picture is made of, m.
pub const COLOURS: [f64; 3] = [680e-9, 550e-9, 440e-9];

/// Sunlight on level ground under a clear sky of Earth, W/m2. Lacis and Hansen
/// 1974: vapour (`water` in cm of rain), 3 mm of ozone, clean air, then haze.
/// `up` is the sine of the height of the sun and `air` the pressure over that
/// at sea level.
pub fn clear(beam: f64, up: f64, water: f64, haze: f64, albedo: f64, air: f64) -> f64 {
    if up <= 0. {
        return 0.;
    }
    let path = 35. / (1224. * up * up + 1.).sqrt();
    let (y, x) = (water * path, 0.3 * path);
    let vapour = 2.9 * y / ((1. + 141.5 * y).powf(0.635) + 5.925 * y);
    let ozone = 0.02118 * x / (1. + 0.042 * x + 3.23e-4 * x * x)
        + 1.082 * x / (1. + 138.6 * x).powf(0.805)
        + 0.0658 * x / (1. + (103.6 * x).powi(3));
    let back = air * 0.28 / (1. + 6.43 * up);
    beam * up
        * ((0.647 - back - ozone) / (1. - 0.0685 * albedo) + 0.353 - vapour)
        * (-haze * path.min(ON)).exp()
}
/// Haze swallows little and sends most of what it catches on. So it takes no more
/// than on so many times the way straight down. That fits Bird and
/// Hulstrom 1981 within a tenth
/// with the sun 5 to 20 degrees up in dry air.
const ON: f64 = 2.;

/// Water above a place, cm, and how well its air glows (Prata 1996). `e` is the
/// pressure of the vapour in hPa.
pub fn vapour_glow(e: f64, t: f64) -> (f64, f64) {
    let w = 46.5 * e / t;
    (w, 1. - (1. + w) * (-(1.2 + 3. * w).sqrt()).exp())
}

/// Sunlight below a veil of dust, share of what fell on it. `depth` is its
/// optical depth. A tenth of the caught light is lost and most goes on forwards.
pub fn dusty(up: f64, depth: f64) -> f64 {
    let (lost, back) = (0.06 * depth, 0.15 * depth);
    (-lost * 1.66 / up.max(0.15)).exp() / (1. + back / (0.5 + up))
}

/// How much of `level`, the light of a clear sky of Earth on level ground, comes
/// straight from the sun, on a face that looks at it, W/m2. Bird and Hulstrom 1981,
/// with the numbers of [`clear`].
pub fn straight(beam: f64, up: f64, water: f64, haze: f64, air: f64, level: f64) -> f64 {
    if up <= 0. {
        return 0.;
    }
    // Kasten 1966, from the height of the sun in degrees.
    let high = up.min(1.).asin().to_degrees();
    let path = 1. / (up + 0.15 * (high + 3.885).powf(-1.253));
    let m = path * air;
    let clean = (-0.0903 * m.powf(0.84) * (1. + m - m.powf(1.01))).exp();
    let gases = (-0.0127 * m.powf(0.26)).exp();
    let ozone = ozone(0.3 * path);
    let y = water * path;
    let vapour = 1. - 2.4959 * y / ((1. + 79.034 * y).powf(0.6828) + 6.385 * y);
    let hazy = haze.powf(0.873) * (1. + haze - haze.powf(0.7088)) * path.powf(0.9108);
    let hazy = (-hazy).exp();
    // Haze swallows a tenth of what it catches and sends most of the rest on.
    let swallows = 1. - 0.1 * (1. - path + path.powf(1.06)) * (1. - hazy);
    let turned = hazy / swallows;
    let straight = 0.9662 * clean * gases * ozone * vapour * hazy;
    let sky =
        up * 0.79 * ozone * gases * vapour * swallows * (0.5 * (1. - clean) + 0.84 * (1. - turned))
            / (1. - path + path.powf(1.02));
    // The sun sets bit by bit: it is half a degree wide.
    let seen = (up / 0.0093).min(1.);
    seen * (level * straight / (straight * up + sky)).min(beam * straight)
}

/// Share of the sunlight that gets through so much ozone, atm cm (Bird and Hulstrom 1981).
fn ozone(x: f64) -> f64 {
    let visible = 0.002715 * x / (1. + 0.044 * x + 0.0003 * x * x);
    1. - 0.1611 * x * (1. + 139.48 * x).powf(-0.3035) - visible
}

/// Share of the clear sunlight that a sky lets through of which clouds cover
/// `cover`, 0 to 1. Kasten and Czeplak 1980, ten years at Hamburg.
pub fn clouded(cover: f64) -> f64 {
    1. - 0.75 * cover.clamp(0., 1.).powf(3.4)
}

/// Light of a clear sky of Earth on level ground around sunset, as a share of the
/// sunlight across the beam above the air. `up` is the sine of the height of the
/// sun. From [`crate::Paint`], which `sky/dusk` holds against what was measured.
/// At night stars and glowing air are left, 0.002 lux. With the sun 5 degrees up
/// the light of the day takes over, so its last numbers only fade out.
pub fn dusk(up: f64) -> f64 {
    const EVERY: f64 = 2.;
    const LOGS: [f64; 10] = [
        -6.87, -5.73, -4.55, -3.47, -2.65, -2.13, -1.79, -1.6, -1.56, -1.6,
    ];
    const NIGHT: f64 = 1.5e-8;
    let at = (up.clamp(-1., 1.).asin().to_degrees() + 10.) / EVERY;
    if at >= (LOGS.len() - 1) as f64 {
        return 0.;
    }
    let i = at.max(0.) as usize;
    let log = LOGS[i] + (LOGS[i + 1] - LOGS[i]) * (at - i as f64);
    NIGHT + 10f64.powf(log)
}

/// The light at one place, W/m2.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    /// Where the sun stands: east, up and north, of length one.
    pub sun: [f64; 3],
    /// Straight from the sun, on a face that looks at it.
    pub beam: f64,
    /// Sunlight from everywhere else in the sky, on level ground.
    pub sky: f64,
    /// Infrared from the air and its clouds, on level ground.
    pub glow: f64,
}
impl Light {
    /// Sunlight on level ground.
    pub fn level(&self) -> f64 {
        self.beam * self.sun[1].max(0.) + self.sky
    }
    /// Sunlight on a slope that looks along `normal` (east, up, north) and has
    /// `lit` of the sun and `open` of the sky in view. The rest of its view is
    /// ground that sends back a share `bright`.
    pub fn on(&self, normal: [f64; 3], lit: f64, open: f64, bright: f64) -> f64 {
        let faces: f64 = (0..3).map(|k| normal[k] * self.sun[k]).sum();
        let straight = if self.sun[1] > 0. { faces.max(0.) } else { 0. };
        lit * self.beam * straight + open * self.sky + (1. - open) * bright * self.level()
    }
    /// Infrared on the same slope, whose other view is ground as warm as it is.
    pub fn glow_on(&self, open: f64, ground: f64) -> f64 {
        open * self.glow + (1. - open) * SIGMA * ground.powi(4)
    }
    pub(crate) fn mix(&self, to: &Self, s: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * s;
        Self {
            sun: std::array::from_fn(|k| mix(self.sun[k], to.sun[k])),
            beam: mix(self.beam, to.beam),
            sky: mix(self.sky, to.sky),
            glow: mix(self.glow, to.glow),
        }
    }
}

/// Rayleigh scattering of one molecule, m2, at a wavelength in m. Refraction
/// and depolarisation of each gas from He and others 2021.
fn molecule(molar: f64, wavelength: f64) -> f64 {
    let v2 = (0.01 / wavelength).powi(2);
    // (n - 1) times 1e8, King's factor, molecules per cm3 it was measured at.
    let (bend, king, n) = match (molar * 1e3).round() as u32 {
        32 => (
            20564.8 + 2.480899e13 / (4.09e9 - v2),
            1.09 + 1.385e-11 * v2 + 1.448e-20 * v2 * v2,
            2.68678e19,
        ),
        16 => (4869.8 + 4.1023e14 / (1.133e10 - v2), 1., 2.546899e19),
        44 => {
            let terms = [
                (5799.25, 128908.9f64),
                (120.05, 89223.8),
                (5.3334, 75037.5),
                (4.3244, 67837.7),
                (1.218145e-5, 2418.136),
            ];
            let sum: f64 = terms.iter().map(|(a, b)| a / (b * b - v2)).sum();
            (1.1427e11 * sum, 1.1364 + 2.53e-11 * v2, 2.546899e19)
        }
        // Nitrogen, and argon, which bends light nearly as much.
        _ => (
            5677.465 + 318.81874e12 / (1.44e10 - v2),
            1.034 + 3.17e-12 * v2,
            2.546899e19,
        ),
    };
    let n2 = (1. + bend * 1e-8).powi(2);
    24. * PI.powi(3) * v2 * v2 / (n * n) * ((n2 - 1.) / (n2 + 2.)).powi(2) * king * 1e-4
}

/// Scattering of clean air at a pressure and a temperature, 1/m.
pub fn clean_air(mix: &Mix, p: f64, t: f64, wavelength: f64) -> f64 {
    let each: f64 = mix
        .parts()
        .iter()
        .map(|(gas, share)| share * molecule(gas.molar, wavelength))
        .sum();
    each * p * AVOGADRO / (R * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Visible light and ultraviolet together, as Lacis and Hansen 1974 have them.
    #[test]
    fn ozone_takes_visible_light_too() {
        for x in [1f64, 3., 5.] {
            let visible = 0.02118 * x / (1. + 0.042 * x + 0.000323 * x * x);
            let short = 1.082 * x / (1. + 138.6 * x).powf(0.805);
            let takes = 1. - ozone(x);
            let ratio = takes / (visible + short);
            assert!((0.92..1.08).contains(&ratio), "{x}: {ratio}");
        }
    }
}
