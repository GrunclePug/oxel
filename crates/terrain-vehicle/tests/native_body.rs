use terrain_vehicle::rigid::{HALF_TRACK, HALF_WHEELBASE, HULL_BOXES, STATIC_TRAVEL};

#[test]
fn closed_shell_intercepts_spray_without_sealing_the_bed_or_wheel_wells() {
    fn occupied(p: [f64; 3]) -> bool {
        HULL_BOXES
            .iter()
            .any(|[lo, hi]| (0..3).all(|i| (lo[i]..=hi[i]).contains(&p[i])))
    }
    for [lo, hi] in HULL_BOXES {
        assert!((0..3).all(|i| lo[i] < hi[i]));
    }
    for sign in [-1., 1.] {
        for z in [-HALF_WHEELBASE, HALF_WHEELBASE] {
            assert!(!occupied([sign * HALF_TRACK, -STATIC_TRAVEL, z]));
            assert!(!occupied([sign * HALF_TRACK, 0.16, z]));
            assert!(occupied([sign * HALF_TRACK, 0.35, z]));
        }
        assert!(occupied([sign * 0.87, 0.83, 0.]));
        assert!(occupied([sign * 0.92, 0.40, -1.45]));
        assert!(occupied([sign * 0.71, 1.50, -0.2]));
    }
    assert!(occupied([0., 1.28, 0.]));
    assert!(occupied([0., 0.93, 0.47]));
    assert!(occupied([0., 0., -1.4]));
    assert!(occupied([0., 0.27, -2.22]));
    assert!(!occupied([0., 0.44, -1.45]));
    assert!(!occupied([0., 0.74, 1.1]));
    assert!(!occupied([0., 1.50, -0.2]));
}
