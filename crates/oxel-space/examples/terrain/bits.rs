//! One number for the ground at a few places, to see whether a change that
//! should only be faster gives the same bits.
use oxel_space::terrain::{fine, noise::hash, sphere::unit, store, tile::World};
fn main() {
    let w = World::new(std::sync::Arc::new(
        store::Globe::open(7, 10, &store::folder()).expect("open the globe"),
    ));
    for p in [
        [-0.52, 0.31, 0.2],
        [0.1, 0.9, 0.3],
        [0.7, -0.6, -0.3],
        [-0.2, -0.8, 0.5],
    ] {
        for pixel in [0.14, 3.] {
            let h = fine::look(&w, unit(p), pixel, 200).iter().fold(0, |h, s| {
                let c = &s.column;
                [
                    c.height,
                    c.soil[0],
                    c.soil[1],
                    c.soil[3],
                    c.moisture,
                    c.water_level.unwrap_or(9.),
                    c.snow_depth,
                    s.rock as f64,
                ]
                .iter()
                .fold(h, |h, v| hash(h, v.to_bits()))
            });
            println!("{p:?} every {pixel} m: {h:x}");
        }
    }
}
