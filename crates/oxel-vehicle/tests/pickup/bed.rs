//! The law of a wheel on ground that gives way, by itself.
use oxel_systems::ground::Strength;
use oxel_vehicle::fleet::pickup::TYRE;
use oxel_vehicle::rigid::bed::{Bed, Footing, Track};
use oxel_vehicle::rigid::{PLATE_PRESSURES, WIDTH};

/// A plate of the width of the tyre on ground whose stress grows as `stiff` in Pa
/// per m to the power of `exponent`.
fn bed(stiff: f64, exponent: f64, cohesion: f64, friction: f64, shear: [f64; 2]) -> Bed {
    let plates = PLATE_PRESSURES.map(|p| {
        let sinkage = (p / stiff).powf(1. / exponent);
        Strength {
            shear_pa: cohesion + friction * p,
            shear_length: shear[0] + shear[1] * sinkage,
            sinkage,
            rolling: 0.,
        }
    });
    Bed::from_plates(PLATE_PRESSURES, plates).expect("the plates sink in")
}
/// Dry sand as the ground has it without its lateral stress.
fn sand() -> Bed {
    bed(1531342., 1.1, 1040., 0.5317, [0., 0.55])
}

#[test]
fn a_wheel_agrees_with_a_finer_sum_over_its_arc() {
    // Load in N, slip, grip, drag in the hole that it digs and depth in m by an
    // independent sum of 40 points in each half of the arc.
    let clay = bed(7.3e5, 0.5, 4140., 0.2309, [0.006, 0.]);
    for (bed, load, slip, grip, drag, depth) in [
        (sand(), 2000., 0., 0., 0.14035, 0.0411),
        (sand(), 2000., 0.2, 0.39713, 0.1886, 0.0548),
        (sand(), 4050., 0., 0., 0.16327, 0.06171),
        (sand(), 4050., 0.05, 0.12847, 0.17684, 0.06646),
        (sand(), 4050., 0.7, 0.53235, 0.4485, 0.16139),
        (sand(), 14000., 0., 0., 0.21695, 0.12725),
        (sand(), 14000., 0.2, 0.28089, 0.30483, 0.16966),
        (clay, 4050., 0., 0., 0.02866, 0.00802),
        (clay, 4050., 0.2, 0.30149, 0.03882, 0.01069),
        (clay, 14000., 0.05, 0.21828, 0.06364, 0.03175),
        (clay, 14000., 1., 0.2889, 0.2476, 0.11793),
    ] {
        let got = Track::new(bed, 1.5, &TYRE).footing(load, slip);
        let deep = got.sinkage + got.dragged;
        assert!(
            (got.grip - grip).abs() < 0.02
                && (got.drag + got.deeper - drag).abs() < 0.012 + 0.03 * drag
                && (deep - depth).abs() < 0.04 * depth,
            "{load} N at slip {slip}: {got:?} against {grip} {drag} {depth}"
        );
    }
}

#[test]
fn load_and_slip_change_a_wheel_without_steps() {
    let mut track = Track::new(sand(), 3., &TYRE);
    let far = |a: Footing, b: Footing| {
        [
            a.grip - b.grip,
            a.drag - b.drag,
            a.sinkage - b.sinkage,
            a.dragged - b.dragged,
        ]
        .into_iter()
        .fold(0., |most: f64, d| most.max(d.abs()))
    };
    let mut last: Option<Vec<Footing>> = None;
    for step in 0..900 {
        let load = 100. * 1.01_f64.powi(step);
        let row: Vec<_> = (0..=200)
            .map(|i| track.footing(load, f64::from(i) / 200.))
            .collect();
        for pair in row.windows(2) {
            assert!(pair[1].grip >= pair[0].grip, "slip never costs grip");
            assert!(far(pair[0], pair[1]) < 0.12, "{load} N: {pair:?}");
        }
        // From a locked wheel over one that rolls to one that spins on the spot.
        let row: Vec<_> = (-200..=200)
            .map(|i| track.footing(load, f64::from(i) / 200.))
            .collect();
        for pair in row.windows(2) {
            assert!(far(pair[0], pair[1]) < 0.12, "{load} N: {pair:?}");
        }
        if let Some(last) = &last {
            for (a, b) in last.iter().zip(&row) {
                assert!(far(*a, *b) < 0.02, "{load} N: {a:?} {b:?}");
            }
        }
        last = Some(row);
    }
}

#[test]
fn a_driven_wheel_pulls_most_at_a_quarter_of_slip() {
    // Turnage 1972, WES TR 3-666 report 8, figure 3a, a tyre on dry Yuma sand.
    let mut track = Track::new(sand(), 1.5, &TYRE);
    let mut pull = |slip: f64| {
        let f = track.footing(4050., slip);
        f.grip - f.resistance(f64::INFINITY, true)
    };
    let most = pull(0.26).max(pull(0.3));
    for (slip, share) in [(0.4, 0.91), (0.6, 0.75), (0.8, 0.73), (0.95, 0.86)] {
        let got = pull(slip) / most;
        assert!(
            (got - share).abs() < 0.13,
            "{got} at slip {slip}, measured {share}"
        );
    }
}

#[test]
fn equal_wheels_deepen_a_rut_with_the_root_of_their_number() {
    let mut bed = sand();
    let first = Track::new(bed, 1.5, &TYRE).footing(4096., 0.);
    for wheel in 1..=32 {
        let next = Track::new(bed, 1.5, &TYRE).footing(4096., 0.);
        assert!((next.first - first.first).abs() < 1e-9);
        assert!(next.drag <= first.drag);
        bed.rut += next.sinkage;
        let expected = first.sinkage * f64::from(wheel).sqrt();
        assert!((bed.rut - expected).abs() < 1e-9, "wheel {wheel}");
    }
}

#[test]
fn ground_that_a_plate_does_not_press_down_is_no_bed() {
    let hard = Strength {
        shear_pa: 1.,
        ..Strength::default()
    };
    assert_eq!(Bed::from_plates(PLATE_PRESSURES, [hard; 2]), None);
    // A plate that reached the rock under either pressure.
    let rock = Strength {
        shear_pa: 1e4,
        shear_length: 0.01,
        sinkage: 0.02,
        rolling: 0.,
    };
    let bed = Bed::from_plates(PLATE_PRESSURES, [rock; 2]).unwrap();
    let got = Track::new(bed, 1., &TYRE).footing(4000. * WIDTH, 0.);
    assert!(got.sinkage < 0.03);
    let got = Track::new(bed, 1., &TYRE).footing(4000. * WIDTH, 0.5);
    assert!(got.grip.is_finite() && got.drag.is_finite());
}

#[test]
fn only_the_horizontal_part_of_shear_brakes_the_axle() {
    // Without shear the resistance is all from normal pressure. With
    // shear the extra drag cannot exceed the pull along the curved tread.
    let smooth = Bed {
        friction: 0.,
        cohesion: 0.,
        ..sand()
    };
    for slip in [-0.3, -0.6, -1.] {
        let plain = Track::new(smooth, 1.5, &TYRE).footing(4096., slip);
        let rough = Track::new(sand(), 1.5, &TYRE).footing(4096., slip);
        let drag = |f: Footing| f.drag + f.deeper + f.grip;
        let added = drag(rough) - drag(plain);
        assert!(
            added > 0. && added < rough.grip,
            "{slip}: {added} vs {}",
            rough.grip
        );
    }
}

#[test]
fn firm_sand_supports_a_rolling_wheel_until_it_ploughs() {
    let mut loose = Track::new(Bed { sand: 1., ..sand() }, 1.5, &TYRE);
    let mut firm = Track::new(
        Bed {
            sand: 1.,
            packing: 1.,
            ..sand()
        },
        1.5,
        &TYRE,
    );
    let load = 9205.;
    let rolls = firm.footing(load, 0.).sinkage;
    let skids = firm.footing(load, -0.2).sinkage;
    assert!(rolls < skids && skids < loose.footing(load, -0.2).sinkage);
    assert!(firm.footing(load, -1.).sinkage >= loose.footing(load, -1.).sinkage);
    for slip in [0.3, 1.] {
        assert_eq!(firm.footing(load, slip), loose.footing(load, slip));
    }
    for slip in [-1e-8, 1e-8] {
        assert!((firm.footing(load, slip).sinkage - rolls).abs() < 1e-7);
    }
}

#[test]
fn braking_digs_with_the_square_of_skid_between_the_samples() {
    let mut track = Track::new(sand(), 1.5, &TYRE);
    // In loose sand the arc under shear and its travel both grow with
    // skid. Stay short of lock and the limit where we touch the hub.
    for load in [2048., 3072., 4096.] {
        let at_thirty = track.footing(load, -0.3).dragged;
        assert!(at_thirty > 0.);
        for skid in [0.05_f64, 0.1, 0.2, 0.45, 0.71, 0.74] {
            let ratio = track.footing(load, -skid).dragged / at_thirty;
            assert!(
                (ratio - (skid / 0.3).powi(2)).abs() < 1e-10,
                "{ratio} times as deep at {skid} as at 0.3, {load} N"
            );
        }
    }
}
