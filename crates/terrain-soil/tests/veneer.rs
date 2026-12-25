//! Sparse coating of loose grains on a steep paved ramp.
use terrain_soil::native::*;

fn slide(h: f64, hz: usize, slope: f64) -> (Layer, f64) {
    let dx: f64 = 9. / 64.;
    let dt = 1. / hz as f64;
    let face = Face {
        normal: [1., 0.],
        length: dx,
        distance: dx,
    };
    let area = dx * dx;
    let mut a = Layer {
        bed: -0.0663,
        soil: [h, 0., 0., 0.],
        ..Default::default()
    };
    let mut max_speed = 0_f64;
    for _ in 0..hz * 12 {
        let b = Layer {
            bed: a.bed - slope * dx,
            ..a
        };
        let c = Layer {
            bed: a.bed + slope * dx,
            ..a
        };
        let left = flux(&c, &a, face, dt);
        let right = flux(&a, &b, face, dt);
        let mut changed = Change::default();
        changed.outgoing = right.volume;
        let limit = changed.factor(&a, area);
        exchange(&c, &a, left, limit, &mut Change::default(), &mut changed);
        exchange(&a, &b, right, limit, &mut changed, &mut Change::default());
        advance(&mut a, area, dt, changed);
        max_speed = max_speed.max(a.velocity[0].abs());
        assert!((a.soil[0] / h - 1.).abs() < 1e-10, "{}", a.soil[0]);
        assert_eq!(a.soil[1..], [0.; 3]);
    }
    (a, max_speed)
}

#[test]
fn thin_coating_on_paved_ramp_dissipates_but_keeps_its_mass() {
    for h in [0.0002, 0.001] {
        let mut rates = [0.; 3];
        for (speed, hz) in rates.iter_mut().zip([60, 120, 240]) {
            let (a, peak) = slide(h, hz, 1.);
            *speed = a.velocity[0];
            assert!(peak < 1., "h={h}, hz={hz}, peak={peak} m/s");
            assert!(*speed > 0. && a.travel[0] > 0.);
        }
        assert!((rates[0] / rates[2] - 1.).abs() < 0.1, "{rates:?}");
    }
}
#[test]
fn a_dusting_and_a_gentle_slope_both_stay_put() {
    for (h, slope) in [(4.812e-12, 1.), (5e-5, 1.), (0.0002, 0.6)] {
        let (a, peak) = slide(h, 60, slope);
        assert_eq!(a.travel, [0.; 3]);
        assert_eq!(peak, 0.);
    }
}

#[test]
fn subnormal_inventory_survives_zero_flux() {
    // A subnormal thickness is still representable even though volume
    // in a fine cell rounds to zero.
    let mut a = Layer {
        bed: -0.16964802069765028,
        soil: [0., 0., f64::from_bits(13), 0.],
        velocity: [0.06433830453571347, 0.],
        travel: [0.06879432624113475, -0.05271336187548564, 7.580851063829787],
        moisture: 1.,
        ..Default::default()
    };
    let area = (9. / 64f64).powi(2);
    assert_eq!(a.loose_depth() * area, 0.);
    assert!(a.mass_per_area() * area > 0.);
    let before = a;
    advance(&mut a, area, 1. / 60., Change::default());
    assert!(a.velocity.iter().all(|v| v.is_finite()), "{a:?}");
    assert_eq!(a.soil, before.soil);
    assert_eq!(a.travel, before.travel);
    assert_eq!(a.moisture, before.moisture);
    assert!(a.courant_rate(9. / 64.).is_finite());
}

#[test]
fn subnormal_dry_settling_cannot_create_invalid_packing() {
    let mut a = Layer::default();
    let v = f64::from_bits(1);
    a.deposit([0., v, 0., 0.], 1., [0.; 2], [0.; 3]);
    assert_eq!(a.compaction, 0.);
    assert_eq!(a.depth(), v);
}

#[test]
fn subnormal_tail_receives_mass_without_underflowing_the_retained_fraction() {
    let mut a = Layer {
        bed: -0.16964802069765028,
        soil: [0., 0., f64::from_bits(13), 0.],
        velocity: [0.06433830453571347, 0.],
        moisture: 1.,
        ..Default::default()
    };
    let dx: f64 = 9. / 64.;
    let source = Layer {
        soil: [0., 0., 0.00001, 0.],
        velocity: [0.1, 0.],
        ..a
    };
    let face = Face {
        normal: [1., 0.],
        distance: dx,
        length: dx,
    };
    let f = flux(&source, &a, face, 1. / 60.);
    assert!(f.volume > 0.);
    let mut d = Change::default();
    exchange(&source, &a, f, 1., &mut Change::default(), &mut d);
    advance(&mut a, dx * dx, 1. / 60., d);
    assert!(a.soil[2] > 0. && a.compaction.is_finite(), "{a:?}");
    assert!((a.soil[2] * dx * dx / f.volume - 1.).abs() < 1e-12);
    assert!(a.travel.iter().chain(&a.velocity).all(|x| x.is_finite()));
}

#[test]
fn incoming_sparse_front_obeys_the_same_drag_on_newly_occupied_paving() {
    // Traces of soil crossing initially empty paved cells must still
    // lose momentum to surface collisions.
    let dx: f64 = 9. / 64.;
    let dt = 1. / 120.;
    for depth in [1e-151, 1e-70, 1e-10, 5e-4, 1e-3] {
        let mut donor = Layer {
            soil: [0., 0., depth, 0.],
            velocity: [5.512, 0.],
            moisture: 1.,
            ..Default::default()
        };
        let mut new = Layer::default();
        let face = Face {
            normal: [1., 0.],
            length: dx,
            distance: dx,
        };
        let f = flux(&donor, &new, face, dt);
        let (mut a, mut b) = (Change::default(), Change::default());
        exchange(&donor, &new, f, 1., &mut a, &mut b);
        let before = donor.loose_depth();
        advance(&mut donor, dx * dx, dt, a);
        advance(&mut new, dx * dx, dt, b);
        assert!(((donor.loose_depth() + new.loose_depth()) / before - 1.).abs() < 1e-12);
        // A dusting stops where it lands. A thin layer slides on, and the
        // sparser front meets at least as much of the paving as its source.
        let [front, source] = [&new, &donor].map(|l| l.velocity[0]);
        if depth < 1e-4 {
            assert_eq!([front, source], [0.; 2]);
        } else {
            assert!(
                0. < front && front <= source && source < 5.,
                "h={depth:e} {source} {front} m/s"
            );
        }
    }
}
