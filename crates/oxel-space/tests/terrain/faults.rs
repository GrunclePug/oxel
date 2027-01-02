//! Places where the grid of the planet must not show.
use glam::DVec3;
use oxel_space::Relief;
use oxel_space::terrain::{
    fine::LAST,
    land::Land,
    sphere::pitch,
    store::{self, Globe},
};

/// Three faces of the cube meet at a corner, and nothing lies behind it.
#[test]
fn no_spike_stands_at_the_corners_of_the_cube() {
    let land = Land::new(Globe::open(7, 8, &store::folder()).expect("a globe"));
    let sphere = &land.world().globe.sphere;
    let last = f64::from(1 << LAST);
    // Two opposite faces have all eight.
    for face in [0, 2] {
        for corner in 0..4 {
            for k in 0..9 {
                // Within three nodes of it.
                let [x, y] = [
                    (corner & 1, f64::from(k % 3)),
                    (corner >> 1, f64::from(k / 3)),
                ]
                .map(|(far, k)| {
                    let off = 0.1 + 1.3 * k;
                    if far == 1 { last - off } else { off }
                });
                let up = DVec3::from(sphere.at(LAST, face, x, y));
                let (near, far) = (land.column(up).height, land.height(up, pitch(LAST)));
                assert!(
                    (near - far).abs() < 40.,
                    "{near:.0} m at corner {corner} of face {face}, in land at {far:.0} m"
                );
            }
        }
    }
}
