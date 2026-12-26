use oxel_ground::{recenter, Location, CELL, PAGE_CELLS};

#[test]
fn signed_crossings_retain_submillimetres_at_stellar_distances() {
    for base in [0, 45_308_000, 1_i128 << 76, -(1_i128 << 76)] {
        let [a, b, p] = [-0.000_25, 0.000_75, -CELL * 49.]
            .map(|z| Location::at_cell(3, base).translated([0., 0., z]));
        assert_eq!(a.cell, [3, base - 1]);
        assert_eq!(b.cell, [3, base]);
        assert!((b.relative_to(a)[2] - 0.001).abs() < 1e-10);
        assert!((0.0..CELL).contains(&a.local[2]));
        assert_eq!((p.cell, p.local), ([3, base - 49], [0.; 3]));
    }
    let naive = ((1_i128 << 76) as f64) * CELL;
    assert_eq!(naive + CELL * PAGE_CELLS as f64, naive);
}

#[test]
fn origin_step_has_hysteresis_and_keeps_wheel_support_interior() {
    for m in [-101.1, -7.0, -5.75, -3.5, -2.0, 0.0, 2.0, 3.5, 6.4, 102.0] {
        let shift = recenter(m);
        assert_eq!(shift % PAGE_CELLS as i32, 0);
        let local = m - shift as f64 * CELL;
        assert!(local.abs() < 3.5);
        assert_eq!(recenter(local), 0);
    }
}

#[test]
fn rebases_only_use_complete_pages_and_residuals_are_half_open() {
    for metres in [301989888., -301989888., f64::INFINITY, f64::NAN, f64::MAX] {
        assert_eq!(recenter(metres) % 16, 0);
    }
    let p = Location::at_cell(100, 0).translated([-1e-18, 0., 0.]);
    assert_eq!(p.cell, [99, 0]);
    assert!((0.0..CELL).contains(&p.local[0]));
}
