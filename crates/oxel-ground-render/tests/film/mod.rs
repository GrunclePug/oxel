//! What neighbouring frames show that a still picture hides.
use image::RgbaImage;

/// Pixels that nobody misses when they change all at once, for each step of `film`: those
/// that are more than 12 of 255 levels lighter or darker in the next frame, as means over
/// three by three.
pub fn leaps(film: &[RgbaImage]) -> Vec<usize> {
    let soft: Vec<Vec<i32>> = film
        .iter()
        .map(|image| {
            let [wide, high] = [image.width() as usize, image.height() as usize];
            let light: Vec<i32> = image
                .pixels()
                .map(|p| p.0[..3].iter().map(|&c| i32::from(c)).sum())
                .collect();
            let around = |x: usize, y: usize| {
                (0..9)
                    .map(|k| light[(y + k / 3 - 1) * wide + x + k % 3 - 1])
                    .sum()
            };
            (1..high - 1)
                .flat_map(|y| (1..wide - 1).map(move |x| (x, y)))
                .map(|(x, y)| around(x, y))
                .collect()
        })
        .collect();
    soft.windows(2)
        .map(|w| {
            w[0].iter()
                .zip(&w[1])
                .filter(|(a, b)| (*a - *b).abs() > 12 * 27)
                .count()
        })
        .collect()
}
/// How many pixels would lack so much light if they had none, next to those in the sun.
fn shade(image: &RgbaImage) -> f64 {
    let mut light: Vec<u8> = image
        .pixels()
        .map(|p| p.0[..3].iter().copied().max().unwrap_or(0))
        .collect();
    light.sort_unstable();
    let sunlit = f64::from(light[light.len() * 9 / 10]);
    light
        .iter()
        .map(|&v| (1. - f64::from(v) / sunlit).max(0.))
        .sum()
}

/// The film by rays has about as much shade as the same by shadow maps, and no frame in which more
/// than `few` pixels change beside those that do so there. As many as `most` may always change,
/// so that calmer maps do not ask more of the rays. An edge of a shade may reach a pixel up to
/// two frames sooner or later by rays, so the calmest of those frames does not count alone.
pub fn as_steady([maps, rays]: [&[RgbaImage]; 2], few: usize, most: usize) {
    for (frame, both) in maps.iter().zip(rays).enumerate().step_by(maps.len() / 5) {
        let all = both.0.pixels().len() as f64;
        let [maps, rays] = [both.0, both.1].map(|image| shade(image) / all);
        println!("frame {frame} has {rays:.4} in the shade, {maps:.4} with shadow maps");
        assert!(
            maps > 0.001 && (0.6..1.6).contains(&(rays / maps)),
            "{rays:.4} of frame {frame} is shade, {maps:.4} with shadow maps"
        );
    }
    let [maps, rays] = [maps, rays].map(leaps);
    println!("maps {maps:?}\nrays {rays:?}");
    for (frame, rays) in rays.iter().enumerate() {
        let near = &maps[frame.saturating_sub(2)..maps.len().min(frame + 3)];
        let maps = near.iter().max().expect("the frame itself");
        assert!(
            *rays <= most.max(maps + few),
            "{rays} pixels change at once after frame {frame}, {maps} with shadow maps"
        );
    }
}
