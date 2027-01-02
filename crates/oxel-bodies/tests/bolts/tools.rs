//! Tools as bodies: they push on the nut and nowhere else, leave their marks,
//! and let go of what has come off.
use glam::DVec3 as V;
use oxel_bodies::bolts::{Assembly, Driver, Hub, Joint, Spanner, Tool, m, stand::H};

/// One M12 bolt through a plate on a base.
fn one(rub: f64) -> Assembly {
    let mut all = Assembly::wheel(&Hub {
        joint: Joint {
            rub: [rub; 2],
            ..Joint::new(m(12., 1.75), 0.03)
        },
        bolts: 1,
        circle: 0.,
        face: [0.02, 0.05],
        spigot: 0.005,
        play: 0.1e-3,
        wheel: 2.,
        inertia: [2e-3, 3e-3],
        out: 0.015,
        stands: 0.03,
    });
    all.all.gravity = V::Y * -9.81;
    all
}
fn run(all: &mut Assembly, seconds: f64) {
    (0..(seconds / H) as usize).for_each(|_| all.step(H));
}
fn snug(all: &mut Assembly, torque: f64) {
    all.turn(0, Some((-6., torque)));
    run(all, 1.5);
    all.turn(0, None);
}

#[test]
fn the_hand_and_the_nut_agree_about_the_torque() {
    let mut all = one(0.14);
    snug(&mut all, 5.);
    let spanner = Spanner::new(0.018, true);
    all.take(Tool::Spanner(spanner), 0, 0.);
    all.push(-150., 0.4);
    run(&mut all, 1.5);
    let want = 150. * spanner.length;
    assert!((-all.torque() / want - 1.).abs() < 0.02, "{}", all.torque());
    // Pull times the arm of the thread and the seat is that torque.
    let arm: f64 = all.nuts[0].joint.arms().iter().sum();
    let pull = all.tension(0);
    assert!((pull * arm / want - 1.).abs() < 0.12, "{pull}");
    // The hand lets go, the tool goes, and everything falls asleep.
    all.push(0., 0.05);
    all.leave();
    run(&mut all, 1.);
    assert!(all.is_asleep());
    assert!((all.tension(0) / pull - 1.).abs() < 0.02);
}

#[test]
fn impact_driver_delivers_steady_blows_across_step_rates() {
    let run_rate = |rate: f64| -> (f64, u32) {
        let h = 1. / rate;
        let mut all = one(0.14);
        // Snug onto the seat just like `bolts/steps` (`steps.driver`).
        snug(&mut all, 5.);
        let flats = all.nuts[0].joint.flats;
        all.take(Tool::Driver(Driver::new(flats)), 0, 0.);
        all.squeeze(-1.);
        (0..rate.round() as usize).for_each(|_| all.step(h));
        (all.tension(0), all.blows())
    };
    let (fine_pull, fine_blows) = run_rate(1920.);
    assert!(
        (21..=26).contains(&fine_blows),
        "unexpected reference blow count: {fine_blows}"
    );
    for rate in [30., 60., 72., 120., 144., 960.] {
        let (pull, blows) = run_rate(rate);
        let off = (pull / fine_pull - 1.).abs();
        assert!(
            blows.abs_diff(fine_blows) <= 1,
            "{rate} Hz dropped/added blows: {blows} vs {fine_blows} (tension {pull} vs {fine_pull})"
        );
        assert!(
            off < 0.05,
            "{rate} Hz tension drifted by {off:.4}: {pull} vs {fine_pull}"
        );
    }
}
