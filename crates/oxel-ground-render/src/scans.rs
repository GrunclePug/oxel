//! Scans of real ground for the natural style, see `assets/ground/ATTRIBUTION.md`.
//!
//! Six layers hold colour over the mean colour of the scan, a quarter of it as a root, and
//! height. Three more hold the slopes of two scans each. `natural/ground.wgsl` brings the mean
//! colours. `tools/ground/scans.py` makes the files.
use crate::pack::Map;
use image::{GrayImage, ImageFormat, RgbImage, RgbaImage};
use std::sync::{Arc, OnceLock};

const SIDE: u32 = 2048;
macro_rules! scan {
    ($name:literal) => {
        (
            include_bytes!(concat!("../assets/ground/", $name, ".jpg")),
            include_bytes!(concat!("../assets/ground/", $name, "-shape.jpg")),
        )
    };
}
/// Colour, and slopes above height, in the order that the shader has them.
const FILES: [(&[u8], &[u8]); 6] = [
    scan!("gravel"),
    scan!("sand"),
    scan!("dirt"),
    scan!("mud"),
    scan!("rock"),
    scan!("asphalt"),
];

struct Scan {
    colour: RgbImage,
    shape: GrayImage,
}
impl Scan {
    fn read((colour, shape): (&[u8], &[u8])) -> Self {
        let read = |file| {
            image::load_from_memory_with_format(file, ImageFormat::Jpeg).expect("an embedded scan")
        };
        let (colour, shape) = (read(colour).into_rgb8(), read(shape).into_luma8());
        assert!(colour.dimensions() == (SIDE, SIDE) && shape.height() == 3 * shape.width());
        Self { colour, shape }
    }
    /// One of slope along x, slope along y and height, as wide as the colour. It wraps around.
    fn plane(&self, which: u32) -> Vec<u8> {
        let side = self.shape.width();
        let times = SIDE / side;
        let texels = &self.shape.as_raw()[(which * side * side) as usize..];
        // For each texel two neighbours, and how much of the second one.
        let taps: Vec<(usize, usize, u32)> = (0..SIDE)
            .map(|at| {
                let twice = 2 * at + 1 + 2 * SIDE - times;
                let low = twice / (2 * times);
                let share = 128 * (twice % (2 * times)) / times;
                ((low % side) as usize, ((low + 1) % side) as usize, share)
            })
            .collect();
        let side = side as usize;
        let mut out = Vec::with_capacity((SIDE * SIDE) as usize);
        for &(y0, y1, down) in &taps {
            let (a, b) = (&texels[y0 * side..][..side], &texels[y1 * side..][..side]);
            out.extend(taps.iter().map(|&(x0, x1, across)| {
                let row = |r: &[u8]| u32::from(r[x0]) * (256 - across) + u32::from(r[x1]) * across;
                ((row(a) * (256 - down) + row(b) * down + (1 << 15)) >> 16) as u8
            }));
        }
        out
    }
}
fn picture(texels: impl Iterator<Item = [u8; 4]>) -> Arc<RgbaImage> {
    let texels: Vec<[u8; 4]> = texels.collect();
    Arc::new(RgbaImage::from_raw(SIDE, SIDE, texels.into_flattened()).expect("a texel per pixel"))
}
fn load() -> Vec<Map> {
    let scans: Vec<(Map, [Vec<u8>; 2])> = std::thread::scope(|threads| {
        FILES
            .map(|files| {
                threads.spawn(move || {
                    let scan = Scan::read(files);
                    let height = scan.plane(2);
                    let image = picture(
                        scan.colour
                            .pixels()
                            .zip(&height)
                            .map(|(c, &h)| [c[0], c[1], c[2], h]),
                    );
                    (Map { image, roots: true }, [scan.plane(0), scan.plane(1)])
                })
            })
            .into_iter()
            .map(|thread| thread.join().expect("a readable scan"))
            .collect()
    });
    let slopes = scans.as_chunks::<2>().0.iter().map(|[a, b]| {
        let [[ax, ay], [bx, by]] = [&a.1, &b.1];
        let image = picture((0..ax.len()).map(|i| [ax[i], ay[i], bx[i], by[i]]));
        Map {
            image,
            roots: false,
        }
    });
    let slopes: Vec<_> = slopes.collect();
    scans
        .into_iter()
        .map(|(map, _)| map)
        .chain(slopes)
        .collect()
}

pub fn maps() -> Vec<Map> {
    static MAPS: OnceLock<Vec<Map>> = OnceLock::new();
    MAPS.get_or_init(load).clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The mean colours of the ground are laws of their own. A scan may not change them.
    #[test]
    fn scans_keep_the_mean_colour_and_lie_level() {
        for (k, map) in maps().iter().enumerate() {
            let mut sum = [0f64; 4];
            for p in map.image.pixels() {
                for (s, &v) in sum.iter_mut().zip(&p.0) {
                    let v = f64::from(v) / 255.;
                    *s += if map.roots {
                        4. * v * v
                    } else {
                        4. * (v - 0.5)
                    };
                }
            }
            let mean = sum.map(|s| s / f64::from(SIDE * SIDE));
            if map.roots {
                assert!(
                    mean[..3].iter().all(|m| (m - 1.).abs() < 0.03),
                    "{k}: {mean:?}"
                );
            } else {
                assert!(mean.iter().all(|m| m.abs() < 0.03), "{k}: {mean:?}");
            }
        }
    }
}
