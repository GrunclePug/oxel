//! Wood in deep water.
use glam::{DQuat, DVec3, dvec3};
use oxel_plants::{
    around::{Around, Bed, Flow},
    math::STANDARD_GRAVITY,
    moving::Moving,
    species::*,
};

/// Branches that broke hang on by their bark: the stem still carries their weight,
/// so the water has to carry it too.
#[test]
fn a_crown_with_broken_branches_floats_as_before() {
    const LEVEL: f64 = 3.;
    let rests = |left: f64| {
        let tree = Tree::thick(&BIRCH, 0.08);
        let lies = DQuat::from_rotation_z(-std::f64::consts::FRAC_PI_2);
        let mut stem = Moving::trunk(&tree, dvec3(0., LEVEL, 0.), lies);
        let mut crown = stem.part(0.6 * tree.height).expect("two pieces");
        for link in &mut crown.links {
            link.limbs.reach.iter_mut().for_each(|r| *r *= left);
        }
        let water = Some(Flow {
            level: LEVEL,
            speed: DVec3::ZERO,
        });
        for _ in 0..60 * 30 {
            let around = Around::of(&crown, |_| Bed::flat(0.), |_| water, |_| DVec3::ZERO);
            crown.step(1. / 60., &around, &mut [], &mut []);
        }
        let [low, high] = crown.span();
        [0.1, 0.5, 0.9].map(|s| crown.point(low + (high - low) * s)[0].y - LEVEL)
    };
    let (whole, broken) = (rests(1.), rests(0.1));
    for (whole, broken) in whole.into_iter().zip(broken) {
        // The branches lie in the water as well, so the stem hangs below its surface.
        assert!(
            (-1. ..0.1).contains(&whole) && (whole - broken).abs() < 0.1,
            "{whole} and {broken} m above the water"
        );
    }
}

/// A log dips in as deep on the moon, and bobs as much slower as a pendulum swings.
#[test]
fn a_log_floats_as_deep_and_bobs_slower_on_the_moon() {
    let bobs = |gravity: f64| {
        let tree = Tree::thick(&SPRUCE, 0.3);
        let lies = DQuat::from_rotation_z(-std::f64::consts::FRAC_PI_2);
        let mut log = Moving::trunk(&tree, DVec3::ZERO, lies);
        log.part(0.3 * tree.height).expect("two pieces");
        for link in &mut log.links {
            link.limbs.reach = Default::default();
        }
        let water = Some(Flow {
            level: 0.,
            speed: DVec3::ZERO,
        });
        let middle = 0.15 * tree.height;
        let slow = (STANDARD_GRAVITY / gravity).sqrt();
        let go = |log: &mut Moving, times: usize| {
            for _ in 0..times {
                let around = Around::of(log, |_| Bed::flat(-50.), |_| water, |_| DVec3::ZERO);
                log.step(slow / 240., &around.under(gravity), &mut [], &mut []);
            }
        };
        go(&mut log, 240 * 40);
        let rests = log.point(middle)[0].y;
        // Pushed under, it is back up after a part of its period.
        log.at.y -= 0.1;
        log.speed = DVec3::ZERO;
        log.links.iter_mut().for_each(|l| l.spin = DVec3::ZERO);
        let mut time = 0.;
        while log.point(middle)[0].y < rests {
            go(&mut log, 1);
            time += slow / 240.;
            assert!(time < 30.);
        }
        [rests, time]
    };
    let ([earth, fast], [moon, slow]) = (bobs(STANDARD_GRAVITY), bobs(1.62));
    assert!((earth - moon).abs() < 0.003, "{earth:.3} and {moon:.3} m");
    let want = (STANDARD_GRAVITY / 1.62_f64).sqrt();
    assert!(
        (slow / fast / want - 1.).abs() < 0.05,
        "{fast:.3} s and {slow:.3} s"
    );
}
