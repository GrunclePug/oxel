//! Inclining the hull in fresh water with a fixed amount of water aboard.
use glam::{DQuat, DVec3};
use oxel_boat::{
    Boat,
    foil::RHO,
    skiff::{Design, Loads},
};
use oxel_ground::Location;

#[test]
fn once_the_high_side_dries_the_pool_is_a_wedge() {
    let skiff = Design::example().launch(Location::ZERO, 0.);
    let launch = Boat::landing_craft(Location::ZERO, 0.);
    for (mut boat, volume) in [(skiff, 0.103), (launch, 0.3)] {
        let v = &mut boat.vessel;
        let w = &mut v.wells[0];
        w.volume = volume;
        for degrees in [6.3_f64, 15., -25.] {
            let heel = degrees.to_radians();
            v.body.turn = DQuat::from_rotation_z(heel);
            let slope = heel.tan().abs();
            // A triangle with area equal to the water volume per metre of length.
            let width = (2. * volume / ((w.front - w.back) * slope)).sqrt();
            let depth = width * slope;
            assert!(width < 2. * w.half && depth < w.rim - w.floor);
            let expected = DVec3::new(
                (width / 3. - w.half) * heel.signum(),
                w.floor + depth / 3.,
                0.5 * (w.front + w.back),
            );
            let found = w.centre(&v.body);
            assert!(
                found.distance(expected) < 1e-8,
                "{degrees}° {found} vs {expected}"
            );
        }
    }
}

#[test]
fn stopping_with_103_litres_leaves_the_skiff_unstable() {
    let mut boat = Design::example().launch(Location::ZERO, 0.);
    boat.load_crew(Some(Loads {
        rower: 80.,
        ..Default::default()
    }))
    .expect("one seated rower");
    let v = &mut boat.vessel;
    let well = &mut v.wells[0];
    well.volume = 0.103;
    let kg = RHO * well.volume;
    let mass = v.body.mass + kg;
    let length = well.front - well.back;
    let beam = 2. * well.half;
    let depth = well.volume / (length * beam);
    // Hold the trim level and let the hull find its draught at each heel.
    let mut arms = |degrees: f64| {
        let heel = degrees.to_radians();
        v.body.turn = DQuat::from_rotation_z(heel);
        let (mut low, mut high) = (-1., 1.);
        for _ in 0..48 {
            v.body.at.y = (low + high) * 0.5;
            if v.hull.afloat(&v.body, v.centre).0 * RHO < mass {
                high = v.body.at.y;
            } else {
                low = v.body.at.y;
            }
        }
        let (volume, buoyancy) = v.hull.afloat(&v.body, v.centre);
        assert!((volume * RHO - mass).abs() < 1e-8);
        let fixed = DVec3::new(0., well.floor + depth * 0.5, 0.);
        [fixed, well.centre(&v.body)].map(|centre| {
            let weight = (v.body.turn * (centre - v.centre)).x * kg / mass;
            weight - buoyancy.x
        })
    };
    let [fixed, free] = arms(0.1).map(|arm| arm / 0.1_f64.to_radians().sin());
    // UK MCA, MSIS 43, Annex 1, §2.1.1, rectangular free surface.
    let correction = RHO * length * beam.powi(3) / (12. * mass);
    println!("fixed {fixed:.4} m, free {free:.4} m, correction {correction:.4} m");
    assert!((fixed - free - correction).abs() < 1e-5);
    assert!(fixed > 0. && free < 0.);
    // The free water still drives the roll at 6.3°, but by 10° buoyancy wins.
    let [_, early] = arms(6.3);
    let [_, late] = arms(10.);
    assert!((early + 0.0311).abs() < 0.001, "{early} m");
    assert!((late - 0.0065).abs() < 0.001, "{late} m");
}

#[test]
fn simultaneous_pitch_and_roll_cut_all_three_edges() {
    let mut boat = Design::example().launch(Location::ZERO, 0.);
    let v = &mut boat.vessel;
    let w = &mut v.wells[0];
    let size = DVec3::new(2. * w.half, w.rim - w.floor, w.front - w.back);
    let corner = DVec3::new(-w.half, w.floor, w.back);
    // Equal vertical rises along all three edges. In unit coordinates
    // the liquid is x+y+z <= h. At h=1.5 remove three half-edge tetrahedra
    // from the large one. At h=2.5 only a half-edge air pocket remains.
    v.body.turn = DQuat::from_rotation_arc((DVec3::ONE / size).normalize(), DVec3::Y);
    for (fill, distance) in [
        (1. / 48., 1. / 8.),
        (0.5, 35. / 96.),
        (47. / 48., 0.5 - 3. / 376.),
    ] {
        w.volume = size.x * size.y * size.z * fill;
        let found = w.centre(&v.body);
        let expected = corner + size * distance;
        assert!(
            found.distance(expected) < 1e-8,
            "{fill} {found} vs {expected}"
        );
    }
}

/// Calm fresh water. Use the end heights and heel limits of 33 CFR
/// 183.235 (empty) and 183.230 (asymmetric load) as regression bounds.
/// A swimmer puts 100 N on one gunwale here, not the certification weights.
#[test]
fn swamped_skiff_floats_with_either_rail_loaded() {
    for rate in [30, 60, 144] {
        for side in [0., -1., 1.] {
            let mut boat = Design::example().launch(Location::ZERO, 0.);
            boat.load_crew(Some(Loads::default())).unwrap();
            let skiff = boat.skiff().unwrap();
            let rail = skiff.rail_at(side, skiff.hip().z);
            let length = skiff.lines().length;
            let v = &mut boat.vessel;
            let w = v.wells[0];
            v.wells[0].volume = 2. * w.half * (w.front - w.back) * (w.rim - w.floor);
            v.body.at.y = v.centre.y - w.rim;
            let sea = oxel_boat::body::Sea::default();
            let dt = 1. / f64::from(rate);
            let steps = (120. * dt).round() as usize;
            let h = dt / steps as f64;
            let (limit, depth) = if side == 0. {
                (10., 0.1524)
            } else {
                (30., 0.3048)
            };
            let mut worst = [0_f64; 2];
            for i in 0..12 * rate {
                for _ in 0..steps {
                    let arm = v.body.turn * (rail - v.centre);
                    v.body.push(&oxel_boat::body::wrench(
                        arm,
                        DVec3::NEG_Y * (side.abs() * 100. * h),
                    ));
                    v.step(&sea, h);
                }
                if i >= 8 * rate {
                    let [stern, bow] = [0., length].map(|z| {
                        (v.body.at + v.body.turn * (DVec3::new(0., w.rim, z) - v.centre)).y
                    });
                    assert!(
                        stern.max(bow) > 0. && stern.min(bow) >= -depth,
                        "{rate} Hz, {side}: {stern} {bow}"
                    );
                    assert!(v.wells[0].volume > 0.5, "must still be swamped");
                    worst[0] = worst[0].max(v.heel().abs());
                    worst[1] = worst[1].max(v.trim().abs());
                }
            }
            eprintln!("{rate} Hz side {side} max heel and trim {worst:.2?}");
            assert!(worst[0] <= limit && worst[1] < 6.);
        }
    }
}
