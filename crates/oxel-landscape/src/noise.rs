//! Seeded 2D gradient noise in f64, with fractal and ridged sums.
//!
//! Only additions, multiplications and `floor`, so every platform gives the
//! same bits.

const A: f64 = 0.980_785_280_403_230_4;
const B: f64 = 0.831_469_612_302_545_2;
const C: f64 = 0.555_570_233_019_602_2;
const D: f64 = 0.195_090_322_016_128_25;

/// Sixteen unit gradients at 11.25 + k * 22.5 degrees.
const GRADS: [(f64, f64); 16] = [
    (A, D),
    (B, C),
    (C, B),
    (D, A),
    (-D, A),
    (-C, B),
    (-B, C),
    (-A, D),
    (-A, -D),
    (-B, -C),
    (-C, -B),
    (-D, -A),
    (D, -A),
    (C, -B),
    (B, -C),
    (A, -D),
];

/// SplitMix64's finaliser.
pub(crate) fn mix(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Hashes a lattice point under a seed.
pub(crate) fn hash2(seed: u64, ix: i64, iz: i64) -> u64 {
    mix(seed
        ^ ix.cast_unsigned().wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ iz.cast_unsigned().wrapping_mul(0xc2b2_ae3d_27d4_eb4f))
}

/// A uniform value in `[-1, 1)` from a hash.
pub(crate) fn signed_unit(h: u64) -> f64 {
    // 32 high bits; exact conversion.
    let v = u32::try_from(h >> 32).expect("32 bits");
    f64::from(v) / 2_147_483_648.0 - 1.0
}

fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// A gradient-noise field.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Noise {
    seed: u64,
}

impl Noise {
    pub(crate) fn new(seed: u64) -> Self {
        Self { seed: mix(seed) }
    }

    fn grad(&self, ix: i64, iz: i64, fx: f64, fz: f64) -> f64 {
        let h = hash2(self.seed, ix, iz);
        let (gx, gz) = GRADS[(h >> 60) as usize];
        gx * fx + gz * fz
    }

    /// Gradient noise, roughly in `[-1, 1]`, with features about 1 unit apart.
    pub(crate) fn perlin(&self, x: f64, z: f64) -> f64 {
        let x0 = x.floor();
        let z0 = z.floor();
        let fx = x - x0;
        let fz = z - z0;
        // Coordinates stay far inside i64 for any world the recipe allows.
        let ix = x0 as i64;
        let iz = z0 as i64;
        let n00 = self.grad(ix, iz, fx, fz);
        let n10 = self.grad(ix + 1, iz, fx - 1.0, fz);
        let n01 = self.grad(ix, iz + 1, fx, fz - 1.0);
        let n11 = self.grad(ix + 1, iz + 1, fx - 1.0, fz - 1.0);
        let u = fade(fx);
        let v = fade(fz);
        let a = n00 + (n10 - n00) * u;
        let b = n01 + (n11 - n01) * u;
        (a + (b - a) * v) * 1.414
    }

    /// Fractal sum of `octaves` layers, normalised to roughly `[-1, 1]`.
    pub(crate) fn fbm(&self, x: f64, z: f64, octaves: u32) -> f64 {
        let (mut x, mut z) = (x, z);
        let mut sum = 0.0;
        let mut amp = 1.0;
        let mut total = 0.0;
        for _ in 0..octaves {
            sum += amp * self.perlin(x, z);
            total += amp;
            amp *= 0.5;
            // Rotate by a 3-4-5 angle between octaves so lattices never line up.
            let nx = (0.8 * x - 0.6 * z) * 2.0 + 17.31;
            z = (0.6 * x + 0.8 * z) * 2.0 + 9.13;
            x = nx;
        }
        sum / total
    }

    /// Ridged fractal sum in `[0, 1]`: sharp crests where the noise crosses zero.
    pub(crate) fn ridged(&self, x: f64, z: f64, octaves: u32) -> f64 {
        let (mut x, mut z) = (x, z);
        let mut sum = 0.0;
        let mut amp = 1.0;
        let mut total = 0.0;
        let mut weight = 1.0;
        for _ in 0..octaves {
            let r = 1.0 - self.perlin(x, z).abs().min(1.0);
            let r = r * r * weight;
            weight = r.clamp(0.0, 1.0);
            sum += amp * r;
            total += amp;
            amp *= 0.5;
            let nx = (0.8 * x - 0.6 * z) * 2.0 + 17.31;
            z = (0.6 * x + 0.8 * z) * 2.0 + 9.13;
            x = nx;
        }
        sum / total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_bounded_and_seeded() {
        let a = Noise::new(1);
        let b = Noise::new(2);
        let mut differ = false;
        for k in 0..2000 {
            let x = f64::from(k) * 0.137 - 50.0;
            let z = f64::from(k) * 0.071 + 3.0;
            let v = a.perlin(x, z);
            assert!((-1.01..=1.01).contains(&v), "{v}");
            let f = a.fbm(x, z, 5);
            assert!((-1.01..=1.01).contains(&f), "{f}");
            let r = a.ridged(x, z, 4);
            assert!((0.0..=1.0).contains(&r), "{r}");
            differ |= v != b.perlin(x, z);
        }
        assert!(differ, "different seeds give different fields");
        assert_eq!(a.perlin(3.0, -7.0), 0.0, "zero on lattice points");
    }
}
