//! The far picture and the ground under the boots have one colour.
use glam::DVec3;
use oxel_space::terrain::{
    globe::id_of,
    land::Land,
    noise::hash,
    sphere::{RADIUS, pitch},
    store::{self, Globe},
};
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

/// Mean colour of the ground cell by cell in a square, beside that from afar.
#[test]
fn far_land_has_the_colour_of_the_ground_there() {
    let globe = Globe::open(7, 8, &store::folder()).expect("a globe");
    let places: Vec<DVec3> = (0..9_000)
        .map(|k| (hash(3, k) % globe.len() as u64) as usize)
        .filter(|&k| globe.mean(k) > 40.)
        .step_by(110)
        .map(|k| globe.sphere.centre(id_of(globe.level, k)).into())
        .collect();
    let land = Land::new(globe);
    // One place knows nothing of the others, so a few threads share them.
    let next = AtomicUsize::new(0);
    let all = Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(up) = places.get(next.fetch_add(1, Relaxed)) {
                    let off = compare(&land, *up);
                    all.lock().unwrap().push(off);
                }
            });
        }
    });
    let all = all.into_inner().unwrap();
    for k in 0..2 {
        let count = all.len() as f32;
        let mean = all.iter().map(|off| off[k]).sum::<f32>() / count;
        let most = all.iter().map(|off| off[k]).fold(0., f32::max);
        println!("off by {mean:.3} in the mean and {most:.3} at most, {count} places");
        assert!(count > 20. && mean < 0.03 && most < 0.1);
    }
}
/// How far the picture is off at a place, for squares of two widths, as the eye sees it.
fn compare(land: &Land, up: DVec3) -> [f32; 2] {
    let east = up.cross(DVec3::Z).normalize();
    let north = east.cross(up);
    const N: i32 = 20;
    let square: Vec<DVec3> = (0..N * N)
        .map(|j| {
            let r = hash(11, j as u64);
            let [x, y] = [(j % N, r & 1023), (j / N, r >> 10 & 1023)]
                .map(|(c, r)| ((f64::from(c) + r as f64 / 1024.) / f64::from(N) - 0.5) * 1200.);
            (up + (east * x + north * y) / RADIUS).normalize()
        })
        .collect();
    let mean = |colour: &dyn Fn(DVec3) -> [f32; 3]| {
        square.iter().fold([0f32; 3], |sum, &p| {
            let own = colour(p);
            std::array::from_fn(|c| sum[c] + own[c] / square.len() as f32)
        })
    };
    let near = mean(&|p| land.near(p));
    [2. * pitch(18), 600.].map(|wide| {
            let far = mean(&|p| land.far(p, wide).colour);
            let off = (0..3)
                .map(|c| (near[c].sqrt() - far[c].sqrt()).abs())
                .fold(0., f32::max);
            println!(
                "{wide:4.0} m  z {:5.0}  rain and warmth {:.2?}  near {near:.3?}  far {far:.3?}  off {off:.3}",
                land.far(up, wide).height,
                land.climate(up)
            );
            off
        })
}
