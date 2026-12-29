/// Smooth seeded noise for generating worlds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Noise {
    seed: u64,
}

impl Noise {
    /// Noise for `seed`. Different seeds are unrelated.
    pub const fn new(seed: u64) -> Self {
        Self { seed }
    }

    /// Unrelated noise for another purpose, such as each ore's veins.
    pub const fn fork(self, id: u64) -> Self {
        Self::new(mix(self.seed ^ mix(id)))
    }

    /// 64 random bits for a point.
    pub fn bits(self, x: i32, y: i32) -> u64 {
        // The casts keep every bit of the coordinates.
        let point = (u64::from(x as u32) << 32) | u64::from(y as u32);
        mix(mix(point) ^ self.seed)
    }

    /// A random number for a point, from 0 up to 1.
    pub fn unit(self, x: i32, y: i32) -> f64 {
        // The top 53 bits convert exactly.
        (self.bits(x, y) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Noise from 0 to 1 that changes smoothly over about one unit.
    pub fn smooth(self, x: f64, y: f64) -> f64 {
        let (left, top) = (x.floor(), y.floor());
        let ease = |t: f64| t * t * (3.0 - 2.0 * t);
        let (fx, fy) = (ease(x - left), ease(y - top));
        // Saturating casts: far outside any world the noise only goes flat.
        let (ix, iy) = (left as i32, top as i32);
        let at = |dx, dy| self.unit(ix.wrapping_add(dx), iy.wrapping_add(dy));
        let above = at(0, 0) + (at(1, 0) - at(0, 0)) * fx;
        let below = at(0, 1) + (at(1, 1) - at(0, 1)) * fx;
        above + (below - above) * fy
    }

    /// Noise from 0 to 1 with `octaves` layers, each twice as fine and half as strong.
    pub fn layered(self, x: f64, y: f64, octaves: u32) -> f64 {
        let (mut sum, mut total) = (0.0, 0.0);
        let (mut scale, mut weight) = (1.0, 1.0);
        for i in 0..octaves.max(1) {
            sum += self.fork(u64::from(i)).smooth(x * scale, y * scale) * weight;
            total += weight;
            scale *= 2.0;
            weight *= 0.5;
        }
        sum / total
    }
}

/// `SplitMix64`'s finalizer.
const fn mix(x: u64) -> u64 {
    let x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_in_range_and_varies() {
        let noise = Noise::new(7);
        let (mut low, mut high, mut sum) = (1.0f64, 0.0f64, 0.0);
        for i in 0..10_000 {
            let v = noise.layered(f64::from(i) * 0.37 - 900.0, f64::from(i % 91) * 0.61, 3);
            assert!((0.0..=1.0).contains(&v), "{v}");
            (low, high, sum) = (low.min(v), high.max(v), sum + v);
        }
        assert!(low < 0.2 && high > 0.8, "{low}..{high}");
        assert!((sum / 10_000.0 - 0.5).abs() < 0.05);
    }

    #[test]
    fn is_smooth_and_depends_on_the_seed() {
        let noise = Noise::new(7);
        for i in 0..1000 {
            let x = f64::from(i) * 0.013 - 6.0;
            let step = (noise.smooth(x + 0.001, 3.3) - noise.smooth(x, 3.3)).abs();
            assert!(step < 0.002, "{step} at {x}");
        }
        assert_eq!(noise.bits(-3, 9), Noise::new(7).bits(-3, 9));
        assert_ne!(noise.bits(-3, 9), Noise::new(8).bits(-3, 9));
        assert_ne!(noise.bits(-3, 9), noise.bits(9, -3));
        assert_ne!(noise.fork(1), noise.fork(2));
    }
}
