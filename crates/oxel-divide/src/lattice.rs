//! The lattice uses all four limbs of each coordinate. Conversion to f64 is
//! limited to the remainder within a noise cell, even at interstellar offsets.
use oxel_ground::CELL;

#[derive(Clone, Copy)]
pub(crate) struct Point {
    pub x: i128,
    pub z: i128,
    pub fx: f64,
    pub fz: f64,
}

pub(crate) fn ease(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn smooth(low: f64, high: f64, value: f64) -> f64 {
    ease(((value - low) / (high - low)).clamp(0.0, 1.0))
}

pub(crate) fn mix(a: f64, b: f64, factor: f64) -> f64 {
    a + (b - a) * factor
}

impl Point {
    pub fn new(ax: i128, az: i128, x: f64, z: f64) -> Self {
        let ix = x.floor();
        let iz = z.floor();
        Self {
            x: ax + ix as i128,
            z: az + iz as i128,
            fx: x - ix,
            fz: z - iz,
        }
    }

    /// Centre a bounded metric distance on the nearest drainage/road axis.
    /// Warp and relief are independently keyed by the *full* address.
    pub fn band(n: i128, f: f64, bits: u32) -> f64 {
        let half = 1_i128 << (bits - 1);
        let centre = ((n + half) & ((half << 1) - 1)) - half;
        (centre as f64 + f) * CELL
    }

    /// The same place on a lattice that is turned and finer. `a` and `b` are the short
    /// sides of a triangle with a right angle in whole numbers, so no address loses a
    /// digit. Noise on lattices turned by several angles shows no squares.
    pub fn turned(self, [a, b]: [i128; 2]) -> Self {
        let (p, q) = (a as f64, b as f64);
        let x = self.x.wrapping_mul(a).wrapping_sub(self.z.wrapping_mul(b));
        let z = self.x.wrapping_mul(b).wrapping_add(self.z.wrapping_mul(a));
        Self::new(x, z, p * self.fx - q * self.fz, q * self.fx + p * self.fz)
    }

    pub fn noise(self, bits: u32, seed: u32) -> f64 {
        let ([a, b, c, d], [tx, tz]) = self.corners(bits, seed);
        mix(mix(a, b, ease(tx)), mix(c, d, ease(tx)), ease(tz))
    }

    /// Value and gradient per metre from the same four corners.
    pub fn plane(self, bits: u32, seed: u32) -> [f64; 3] {
        let ([a, b, c, d], [x, z]) = self.corners(bits, seed);
        let (u, v) = (ease(x), ease(z));
        let (l, r) = (mix(a, b, u), mix(c, d, u));
        let scale = 6. / ((1_i128 << bits) as f64 * CELL);
        [
            mix(l, r, v),
            scale * x * (1. - x) * mix(b - a, d - c, v),
            scale * z * (1. - z) * (r - l),
        ]
    }

    /// The same, and how much the noise can differ at most one cell further along X and
    /// along Z, to either side.
    pub fn noise_near(self, bits: u32, seed: u32) -> (f64, [f64; 2]) {
        let ([a, b, c, d], [tx, tz]) = self.corners(bits, seed);
        let step = 1.0 / (1_i128 << bits) as f64;
        let [sx, sz] = [ease(tx), ease(tz)];
        let value = mix(mix(a, b, sx), mix(c, d, sx), sz);
        // What stands beyond a corner is not known, but none of it is beyond 1.
        let most = |low: f64, high: f64, t: f64| {
            let to = |t: f64| {
                if t < 0.0 {
                    (low - value).abs() + ease(-t) * (1.0 + low.abs())
                } else if t > 1.0 {
                    (high - value).abs() + ease(t - 1.0) * (1.0 + high.abs())
                } else {
                    (mix(low, high, ease(t)) - value).abs()
                }
            };
            to(t - step).max(to(t + step))
        };
        let x = most(mix(a, c, sz), mix(b, d, sz), tx);
        let z = most(mix(a, b, sx), mix(c, d, sx), tz);
        (value, [x, z])
    }

    /// The values at the corners of the lattice cell and where the place lies in it.
    fn corners(self, bits: u32, seed: u32) -> ([f64; 4], [f64; 2]) {
        let period = 1_i128 << bits;
        let inv = 1.0 / period as f64;
        let x = self.x >> bits;
        let z = self.z >> bits;
        let tx = ((self.x & (period - 1)) as f64 + self.fx) * inv;
        let tz = ((self.z & (period - 1)) as f64 + self.fz) * inv;
        // Mix the high limb independently. A direct XOR makes !i indistinguishable
        // from i and collapses all negative lattice intervals next to zero.
        let key = |i: i128| {
            let mut hi = (i >> 64) as u64;
            hi = (hi ^ (hi >> 29)).wrapping_mul(0xd134_2543_de82_ef95);
            hi = (hi ^ (hi >> 35)).wrapping_mul(0xc6bc_2796_92b5_cc83);
            (i as u64).wrapping_add(hi ^ (hi >> 28))
        };
        let a = key(x).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let b = key(x + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let c = key(z).wrapping_mul(0xd1b5_4a32_d192_ed03);
        let d = key(z + 1).wrapping_mul(0xd1b5_4a32_d192_ed03);
        let sample = |x: u64, z: u64| {
            let mut h = x ^ z ^ (seed as u64).wrapping_mul(0x94d0_49bb_1331_11eb);
            h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((h ^ (h >> 31)) >> 32) as f64 / 2_147_483_648.0 - 1.0
        };
        (
            [sample(a, c), sample(b, c), sample(a, d), sample(b, d)],
            [tx, tz],
        )
    }
}
