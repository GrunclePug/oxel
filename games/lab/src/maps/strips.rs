use super::Pole;
use oxel_ground::Location;
pub use oxel_server::grounds::strips::*;

/// Poles along the strips, as on a piste, on a surface.
pub fn poles(surface: fn([f64; 2]) -> f64) -> Vec<Pole> {
    const COLOURS: [[f32; 3]; 6] = [
        [0.02, 0.2, 0.75],
        [0.02, 0.45, 0.16],
        [0.75, 0.03, 0.02],
        [0.85, 0.42, 0.01],
        [0.02, 0.5, 0.55],
        [0.3, 0.05, 0.5],
    ];
    let mut all = Vec::new();
    for (i, colour) in COLOURS.into_iter().enumerate() {
        for side in [-1., 1.] {
            let x = middle(i) + side * (0.5 * WIDE + 0.4);
            for k in 0..=8 {
                let z = ENDS[0] + 20. * f64::from(k);
                all.push(Pole {
                    at: Location::new(x, surface([x, z]), z),
                    colour,
                });
            }
        }
    }
    all
}
