//! The natural style's relief tile: 1024 texels over 2.5 m, seamless.
//! R is soil height, G stone height, B stone height times burial rank and
//! A stone height times tone. Height weighting keeps the rank and tone of a
//! stone steady up to its rim in every mip.
use image::RgbaImage;
use std::sync::{Arc, OnceLock};

const SIZE: usize = 1024;

struct Random(u64);
impl Random {
    fn unit(&mut self) -> f32 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

/// Soil lumps. Each finer band is warped by the coarser relief.
fn soil(rng: &mut Random) -> Vec<f32> {
    let mut height = vec![0f32; SIZE * SIZE];
    for (cells, amplitude) in [
        (17, 0.29),
        (37, 0.27),
        (73, 0.23),
        (137, 0.17),
        (263, 0.11),
        (451, 0.065),
    ] {
        let warp = height.clone();
        let knots: Vec<f32> = (0..cells * cells).map(|_| rng.unit() - 0.5).collect();
        let lattice = |at: usize, warp: f32| {
            let u = cells as f32 + (at as f32 + 0.5) * cells as f32 / SIZE as f32 + warp;
            let f = u.fract();
            (
                u as usize % cells,
                (u as usize + 1) % cells,
                f * f * (3. - 2. * f),
            )
        };
        for y in 0..SIZE {
            for x in 0..SIZE {
                let i = y * SIZE + x;
                let (x0, x1, tx) = lattice(x, 1.25 * warp[i]);
                let (y0, y1, ty) = lattice(y, -1.6 * warp[x * SIZE + y]);
                let row = |y: usize| {
                    let (a, b) = (knots[y * cells + x0], knots[y * cells + x1]);
                    a + (b - a) * tx
                };
                let (a, b) = (row(y0), row(y1));
                let d = a + (b - a) * ty;
                height[i] += amplitude * (0.76 * d + 0.48 * (0.185 - d.abs()));
            }
        }
    }
    height
}

/// Rotated, chipped stones over the soil, largest first so that the small
/// ones fill the gaps between them.
fn bake() -> RgbaImage {
    let mut rng = Random(0x51_2ca57);
    let soil = soil(&mut rng);
    let byte = |v: f32| (255. * v.clamp(0., 1.)).round() as u8;
    let mut texels: Vec<[u8; 4]> = soil
        .iter()
        .map(|s| [byte(0.5 + 1.45 * s), 0, 0, 0])
        .collect();
    for (count, small, large) in [
        (540, 11., 23.),
        (2800, 5., 11.),
        (8500, 2.7, 5.7),
        (13500, 1.5, 3.),
    ] {
        for _ in 0..count {
            let [x, y] = [0; 2].map(|_| rng.unit() * SIZE as f32);
            let r = rng.range(small, large);
            let (sa, ca) = (std::f32::consts::TAU * rng.unit()).sin_cos();
            let aspect = rng.range(0.59, 1.);
            let [tone, rank] = [0; 2].map(|_| rng.unit());
            let height = (r / 21. * rng.range(0.48, 1.12)).min(0.99);
            let cut = [rng.range(0.58, 1.06), rng.range(0.53, 1.12)];
            let tilt = rng.range(-0.36, 0.36);
            let reach = (r * 1.18).ceil() as i32;
            let wrap = |v: i32| v.rem_euclid(SIZE as i32) as usize;
            for py in y as i32 - reach..=y as i32 + reach {
                for px in x as i32 - reach..=x as i32 + reach {
                    let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
                    let u = (ca * dx + sa * dy) / r;
                    let v = (ca * dy - sa * dx) / (r * aspect);
                    let i = wrap(py) * SIZE + wrap(px);
                    let edge = 1. - u * u - v * v + soil[i] * 0.48;
                    if edge <= 0. {
                        continue;
                    }
                    let plane = (cut[0] - u).min(cut[1] + v).min(1.07 + 0.6 * u - 0.82 * v);
                    let cap = edge.sqrt().min(plane * 2.45).min(0.9 + u * tilt + 0.21 * v);
                    let z = byte(height * cap);
                    if z > texels[i][1] {
                        let share = |s: f32| (f32::from(z) * s).round() as u8;
                        texels[i][1..].copy_from_slice(&[z, share(rank), share(tone)]);
                    }
                }
            }
        }
    }
    RgbaImage::from_raw(SIZE as u32, SIZE as u32, texels.into_flattened())
        .expect("one RGBA texel per pixel")
}

pub fn tile() -> Arc<RgbaImage> {
    static TILE: OnceLock<Arc<RgbaImage>> = OnceLock::new();
    TILE.get_or_init(|| Arc::new(bake())).clone()
}

#[cfg(test)]
mod tests {
    #[test]
    fn stones_cover_most_of_a_tile_and_leave_soil_between_them() {
        let tile = super::tile();
        let stone = tile.pixels().filter(|p| p[1] > 8).count() as f32 / (1024. * 1024.);
        assert!((0.6..0.95).contains(&stone), "{stone}");
        assert!(tile.pixels().all(|p| p[2] <= p[1] && p[3] <= p[1]));
    }
}
