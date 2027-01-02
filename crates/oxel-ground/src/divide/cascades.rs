//! Drainage, slope position and wind and solar exposure for the Cascade ford.
use super::lattice::{mix, smooth};
use crate::CELL;

/// Derived at one metre before the road is cut. These values describe
/// hillslope position, not instantaneous flow or a measured snow event.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hillslope {
    /// Vertical rise from the first downstream D8 channel, in metres.
    pub hand: f64,
    /// Relative height above three local means in units of their RMS.
    pub position: f64,
    /// Mean upwind shelter angle in radians.
    pub upwind: f64,
    /// Integrated direct-beam exposure per unit surface relative to flat.
    pub sun: f64,
    /// Smooth support for local quantities at the surveyed perimeter.
    pub weight: f64,
}
const FIELD_N: usize = 561;
const FIELDS: &[u8; 4 * FIELD_N * FIELD_N] = include_bytes!("../../data/divide/field.bin");

pub(crate) fn hillslope(key: [i128; 2]) -> Hillslope {
    const EMPTY: Hillslope = Hillslope {
        hand: 0.,
        position: 0.,
        upwind: 0.,
        sun: 1.,
        weight: 0.,
    };
    if key.iter().any(|q| q.unsigned_abs() > 2200) {
        return EMPTY;
    }
    let [x, n] = key.map(|q| (q as f64 + 0.5) * CELL);
    let z = n - 16.2;
    let r2 = x * x + z * z;
    if r2 >= 278. * 278. {
        return EMPTY;
    }
    let weight = 1. - smooth(220., 278., r2.sqrt());
    let (u, v) = (x + 280., z + 280.);
    let (i, j) = (u as usize, v as usize);
    let (a, b) = (u - i as f64, v - j as f64);
    let k = 4 * (i + j * FIELD_N);
    let row = |off: usize| {
        let p = &FIELDS[off..off + 8];
        // Decode heights before interpolation. The square-root encoding
        // concentrates resolution along the channel but does not change
        // the interpolated slope between posts.
        let read = |base: usize| {
            [
                (f64::from(p[base]) * (6. / 255.)).powi(2),
                f64::from(p[base + 1]) * (6. / 255.) - 3.,
                f64::from(p[base + 2]) * (1.2 / 255.) - 0.6,
                f64::from(p[base + 3]) * (2. / 255.),
            ]
        };
        let l = read(0);
        let r = read(4);
        std::array::from_fn::<_, 4, _>(|i| mix(l[i], r[i], a))
    };
    let (s, n) = (row(k), row(k + 4 * FIELD_N));
    let [hand, position, upwind, sun] = std::array::from_fn(|i| mix(s[i], n[i], b));
    Hillslope {
        hand,
        position,
        upwind,
        sun,
        weight,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_local_fields_end_without_repeating_at_the_address_period() {
        let k = 1_i128 << 112;
        assert_eq!(hillslope([0, 115]).weight, 1.);
        assert_eq!(hillslope([-k, 115]).weight, 0.);
        assert_eq!(hillslope([0, 115 + k]).weight, 0.);
        let mut previous = 1.;
        for k in 1500..=2050 {
            let w = hillslope([k, 115]).weight;
            assert!(w <= previous && previous - w < 0.004);
            previous = w;
        }
        assert_eq!(previous, 0.);
    }
}
