//! Tools as bodies: they push on the nut and nowhere else, leave their marks,
//! and let go of what has come off.
use glam::DVec3 as V;
use oxel_bolts::{Assembly, Driver, Exhibit, Hub, Joint, Spanner, Tool, hex::Hex, m, stand::H};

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
fn a_nut_keeps_its_rounded_corners() {
    let mut all = one(0.14);
    snug(&mut all, 5.);
    Hex::round_off(&mut all.nuts[0].outline, 0.018, 0.8);
    let before = all.nuts[0].outline.clone();
    all.take(Tool::Spanner(Spanner::new(0.018, true)), 0, 0.);
    for k in 0..960 {
        all.push(-0.5 * f64::from(k), 0.4);
        all.step(H);
    }
    all.leave();
    let worn = all.nuts[0].outline.iter().zip(&before);
    let worn = worn.map(|(a, b)| a.distance(*b)).fold(0., f64::max);
    assert!(worn > 10e-6 && worn < 1e-3, "{worn}");
    assert_eq!(all.nuts[0].outline.len(), before.len());
}

#[test]
fn a_bolt_breaks_and_a_new_nut_goes_on_by_hand() {
    let mut all = one(0.14);
    snug(&mut all, 5.);
    // Far too strong for M12.
    all.take(Tool::Driver(Driver::new(0.018).at(60.)), 0, 0.);
    all.squeeze(-1.);
    let mut left = 20. / H;
    while !all.nuts[0].gone && left > 0. {
        all.step(H);
        left -= 1.;
    }
    assert!(all.nuts[0].gone && all.tool().is_none());
    let loose = all.loose.pop().expect("the nut flies off");
    assert!(loose.stub && loose.part.at.is_finite());
    run(&mut all, 1.);
    assert!(all.is_asleep());

    all.fit(0);
    all.take(Tool::Fingers, 0, 0.);
    all.press(5., V::ZERO);
    all.squeeze(-1.);
    run(&mut all, 20.);
    let pull = all.tension(0);
    assert!(pull > 50. && pull < 500., "fingers reach {pull} N");
    all.leave();
    run(&mut all, 1.);
    assert!(all.is_asleep());
    assert_eq!(all.all.work.open, 0);
}

#[test]
fn a_nut_that_is_turned_off_is_loose() {
    let mut all = one(0.14);
    all.take(Tool::Fingers, 0, 0.);
    all.press(-2., V::ZERO);
    all.squeeze(1.);
    run(&mut all, 25.);
    assert!(all.nuts[0].gone);
    let loose = all.loose.pop().expect("it is in the hand");
    assert!(!loose.stub && loose.part.speed().length() < 1.);
}

/// Five studs on a level axle. X is up.
#[test]
fn a_wheel_hangs_on_its_studs_until_somebody_pulls_it_off() {
    let mut all = Assembly::wheel(&Hub {
        joint: Joint {
            height: 0.0165,
            cone: std::f64::consts::TAU / 6.,
            grip: 0.012,
            free: 0.005,
            ..Joint::new(m(12., 1.5), 0.012)
        },
        bolts: 5,
        circle: 0.057_15,
        face: [0.032, 0.075],
        spigot: 0.009,
        play: 0.1e-3,
        wheel: 22.,
        inertia: [0.75, 1.2],
        out: 0.03,
        stands: 0.025,
    });
    all.all.gravity = V::X * -9.81;
    for i in 0..5 {
        all.turn(i, Some((30., 20.)));
    }
    run(&mut all, 6.);
    assert_eq!(all.loose.iter().filter(|l| l.nut.is_some()).count(), 5);
    run(&mut all, 2.);
    let plate = all.all.parts[all.plate];
    assert!(
        !all.is_bare() && all.is_asleep(),
        "{} at {}",
        plate.speed(),
        plate.at
    );
    assert!(plate.at.x > -3e-3 && plate.at.y < 0.04, "{}", plate.at);
    // Two arms lift it and pull.
    let lift = V::X * 22. * 9.81 + V::Y * 60.;
    let mut left = 3. / H;
    while !all.is_bare() && left > 0. {
        all.load([lift.x, lift.y, lift.z, 0., 0., 0.]);
        all.step(H);
        left -= 1.;
    }
    let wheel = all.loose.last().expect("the wheel is off");
    assert!(wheel.nut.is_none() && wheel.part.speed().y > 0.05);
    all.mount();
    for i in 0..5 {
        all.fit(i);
        all.take(Tool::Fingers, i, 0.);
        all.press(5., V::ZERO);
        all.squeeze(-1.);
        run(&mut all, 2.);
        all.leave();
        all.turn(i, Some((-30., 5.)));
        run(&mut all, 4.);
        all.turn(i, None);
    }
    assert!(
        all.tensions().iter().all(|t| *t > 500.),
        "{:?}",
        all.tensions()
    );
}

#[test]
fn every_tool_in_the_box_grips_every_nut() {
    for kind in [Exhibit::Wheel, Exhibit::Flange] {
        for (name, tool) in kind.tools() {
            let mut all = kind.build();
            all.turn(1, Some((-6., 10.)));
            run(&mut all, 3.);
            all.turn(1, None);
            all.take(tool, 1, kind.angle(1));
            all.push(-20., 0.4);
            all.squeeze(-1.);
            let mut most = 0f64;
            for _ in 0..120 {
                all.step(H);
                most = most.max(-all.torque());
            }
            assert!(most > 0.3, "{name} on the {kind:?}: {most} N m");
        }
    }
}

#[test]
fn a_ring_turns_the_worn_nut_and_an_open_spanner_slips() {
    for kind in [Exhibit::Wheel, Exhibit::Flange] {
        let turned = [1, 2].map(|tool| {
            let (mut all, i) = (kind.build(), Exhibit::WORN);
            all.turn(i, Some((-6., 80.)));
            run(&mut all, 3.);
            all.turn(i, None);
            run(&mut all, 0.2);
            all.take(kind.tools()[tool].1, i, kind.angle(i));
            let from = all.nuts[i].turned;
            for k in 0..960 {
                all.push(330f64.min(0.5 * f64::from(k)), 0.4);
                all.step(H);
            }
            (all.nuts[i].turned - from).to_degrees()
        });
        let [open, ring] = turned;
        assert!(open < 5. && ring > 30., "{kind:?}: {turned:.1?} degrees");
    }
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
    eprintln!("RATE 1920 Hz: tension={fine_pull:10.3} N, blows={fine_blows:2}");
    assert!(
        (21..=26).contains(&fine_blows),
        "unexpected reference blow count: {fine_blows}"
    );
    for rate in [30., 60., 72., 120., 144., 960.] {
        let (pull, blows) = run_rate(rate);
        let off = (pull / fine_pull - 1.).abs();
        eprintln!("RATE {rate:4.0} Hz: tension={pull:10.3} N, blows={blows:2}, off={off:.4}");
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
