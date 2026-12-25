use terrain_hydro::{mixing_flux, Cell, BED_DRAG_CF};

#[test]
fn mixing_respects_dry_sills_and_counts_upwind_dispersion_once() {
    let mut a = Cell::<16> {
        depth: 0.3,
        vx: 1.,
        vz: -2.,
        ..Default::default()
    };
    let mut b = a;
    b.depth = 0.2;
    b.vz = 4.;
    let flow = |width, axis, q| mixing_flux(&a, &b, axis, width, 0.25, q);
    let dy = 0.15 * 3. * BED_DRAG_CF.sqrt() * 0.2;
    let q = dy * 0.2 / 0.25;
    assert_eq!(flow(0., 0, 0.), 0.);
    assert!((flow(0.2, 0, 0.) - q).abs() < 1e-16);
    assert!((flow(0.2, 1, 0.) - q / 3.).abs() < 1e-16);
    assert!((flow(0.2, 0, q) - q / 2.).abs() < 1e-16);
    assert_eq!(flow(0.2, 0, q), mixing_flux(&b, &a, 0, 0.2, 0.25, -q));
    assert_eq!(flow(0.2, 0, -3. * q), 0.);
    assert!((flow(0.1, 0, 0.) - q / 4.).abs() < 1e-16);
    a.depth = 0.;
    assert_eq!(mixing_flux(&a, &b, 0, 0.2, 0.25, 0.), 0.);
}

#[test]
fn transverse_dye_release_spreads_with_the_correct_second_moment() {
    let h = 0.2;
    let u = 1.1;
    let a = Cell::<1> {
        depth: h,
        vz: u,
        ..Default::default()
    };
    let dx = 0.01;
    let dt = 1. / 60.;
    let steps = 360;
    let d = 0.15 * h * u * BED_DRAG_CF.sqrt();
    let per_face = mixing_flux(&a, &a, 0, h, dx, 0.) * dt / (dx * h);
    let n = (2. * per_face / 0.45).ceil().max(1.);
    let mut dye = [0.; 401];
    dye[200] = 1.;
    for _ in 0..steps * n as usize {
        let before = dye;
        for i in 1..dye.len() {
            let mass = per_face / n * (before[i - 1] - before[i]);
            dye[i - 1] -= mass;
            dye[i] += mass;
        }
    }
    assert!(dye.iter().all(|&c| (0. ..=1.).contains(&c)));
    assert!((dye.iter().sum::<f64>() - 1.).abs() < 1e-13);
    let variance: f64 = dye
        .iter()
        .enumerate()
        .map(|(i, m)| m * ((i as f64 - 200.) * dx).powi(2))
        .sum();
    assert!((variance - 2. * d * steps as f64 * dt).abs() < 1e-13);
}
