//! Bolts in bodies that move.
use glam::{DQuat as Q, DVec3 as V};
use oxel_bodies::bolts::{
    Cluster, Joint, Stand, m,
    part::{Mass, Part, Six},
    stand::H,
};
use std::f64::consts::{PI, TAU};

fn sum(all: &Cluster) -> Six {
    std::array::from_fn(|i| {
        all.parts
            .iter()
            .filter(|p| !p.is_told())
            .map(|p| p.momentum[i])
            .sum()
    })
}

/// A plate of 1 kg spins in weightlessness. Its bolt runs through it, and
/// somebody who stands on the plate tightens the nut.
#[test]
fn a_light_free_plate_keeps_its_spin_while_its_bolt_is_tightened() {
    let joint = Joint::new(m(12., 1.75), 0.03);
    let mut all = Cluster::default();
    let turn = Q::from_rotation_z(0.8);
    let plate = all.add(Part::new(
        V::new(0.1, 0.3, -0.2),
        turn,
        Mass::Own(1., V::new(3e-3, 5e-3, 3e-3)),
    ));
    let hole = V::new(0.02, 0.015, 0.);
    let bolt = all.bolt(&joint, plate, plate, hole, 1e-4);
    // All turn together about the middle of the plate.
    let (spin, middle) = (V::new(2., 3., -1.), all.parts[plate].at);
    for p in &mut all.parts {
        p.set(spin.cross(p.at - middle), spin);
    }
    let before = sum(&all);
    let size = before.iter().fold(0f64, |m, x| m.max(x.abs()));
    all.turn(&bolt, Some((-0.5 * TAU, 60.)));
    for _ in 0..(1.5 / H) as usize {
        all.step(H);
    }
    let pull = all.shank(&bolt).tension();
    let law = 60. / joint.arms().iter().sum::<f64>();
    assert!(
        (pull / law - 1.).abs() < 0.03,
        "{pull} N, the torque gives {law}"
    );
    for (a, b) in sum(&all).iter().zip(&before) {
        assert!((a - b).abs() < 1e-9 * size, "{a} after {b}");
    }
    // The nut was turned by hand against the plate, so the plate has the rest.
    all.turn(&bolt, None);
    (0..48).for_each(|_| all.step(H));
    let angle = all.angle(&bolt);
    (0..2 * 480).for_each(|_| all.step(H));
    let turned = (all.angle(&bolt) - angle).to_degrees();
    assert!(turned.abs() < 0.01, "the nut goes on by {turned} degrees");
    assert!((all.shank(&bolt).tension() / pull - 1.).abs() < 0.01);
    assert_eq!(all.work.open, 0, "steps without an end");
}

/// A wheel nut on its cone of 60 degrees rubs twice as hard as on a flat seat.
#[test]
fn a_cone_takes_more_of_the_torque() {
    let flat = Joint {
        flats: 0.019,
        steel: [940e6, 1040e6],
        rub: [0.15; 2],
        ..Joint::new(m(12., 1.5), 0.02)
    };
    let cone = Joint {
        cone: PI / 3.,
        ..flat
    };
    let pull = |j: &Joint| {
        let mut s = Stand::new(j, 1e-4);
        s.tighten(110., |_| false);
        assert!((s.tension() * j.arms().iter().sum::<f64>() / 110. - 1.).abs() < 0.02);
        s.tension() * 1e-3
    };
    let (flat, cone) = (pull(&flat), pull(&cone));
    assert!((45. ..48.).contains(&flat), "flat {flat} kN");
    assert!((29. ..33.).contains(&cone), "cone {cone} kN");
}
