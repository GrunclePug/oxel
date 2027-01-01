//! Many bolts that share a plate.
use glam::{DQuat as Q, DVec3 as V};
use oxel_bodies::bolts::{
    Assembly, Flange, Joint, Stuff,
    bed::Sheet,
    flex::Ring,
    m,
    part::{Mass, Part, first},
    stand::H,
};
use oxel_soil::matter::{Curve, Grip, Soft};
use std::f64::consts::TAU;

fn flange() -> Assembly {
    Assembly::flange(&Flange {
        ring: Ring {
            inner: 0.0575,
            outer: 0.1145,
            thick: 0.024,
            metal: Stuff::STEEL,
            hub: 2.6e6,
            pair: true,
        },
        joint: Joint::new(m(16., 2.), 0.051),
        bolts: 8,
        circle: 0.095_25,
        gasket: [0.0575, 0.0786],
        sheet: Sheet::FIBRE,
        stands: 0.02,
    })
}
fn tighten(all: &mut Assembly, i: usize, pull: f64) {
    all.turn(i, Some((-0.5 * TAU, 1e4)));
    for _ in 0..4000 {
        all.step(H);
        if all.tension(i) >= pull {
            break;
        }
    }
    all.turn(i, None);
}

/// All of it floats and turns. Whatever the nuts, the gasket and the bending do
/// to each other, nothing pushes from outside.
#[test]
fn a_floating_flange_keeps_its_momentum() {
    let mut all = flange();
    let base = Mass::Own(5., V::new(0.02, 0.03, 0.02));
    all.all.parts[all.base] = Part::new(V::Y * -0.012, Q::IDENTITY, base);
    let spin = V::new(0.5, 1., -0.3);
    for p in &mut all.all.parts {
        p.set(spin.cross(p.at), spin);
    }
    let sum = |all: &Assembly| {
        let there = all.all.parts.iter().filter(|p| !p.off);
        there.fold([0.; 6], |sum, p| {
            std::array::from_fn(|i| sum[i] + p.momentum[i])
        })
    };
    // A nut without contacts is not a body.
    [0, 4].into_iter().for_each(|i| all.wake(i));
    for part in 0..all.all.parts.len() {
        let at = all.all.parts[part].at;
        all.all.parts[part].set(spin.cross(at), spin);
    }
    let before = sum(&all);
    for i in [0, 4] {
        all.turn(i, Some((-0.5 * TAU, 40.)));
    }
    for _ in 0..1500 {
        all.all.step(H);
    }
    let after = sum(&all);
    let pulls = [0, 4].map(|i| all.tension(i));
    assert!(
        pulls.iter().all(|p| *p > 5e3),
        "nothing was tightened: {pulls:?}"
    );
    for (a, b) in before.iter().zip(&after) {
        assert!((a - b).abs() < 1e-8, "{before:?} became {after:?}");
    }
}

/// A hand takes a tight nut and leaves it again, and nobody can tell.
#[test]
fn a_nut_that_wakes_sits_as_before() {
    let mut all = flange();
    all.all.gravity = V::Y * -9.81;
    for pull in [5e3, 20e3] {
        (0..8).for_each(|i| {
            tighten(&mut all, i, pull);
            (0..100).for_each(|_| all.step(H));
        });
    }
    (0..480).for_each(|_| all.step(H));
    assert!(all.is_asleep());
    let pulls = all.tensions();
    for i in 0..8 {
        let (at, turn) = all.nut(i);
        all.wake(i);
        let (there, round) = all.nut(i);
        assert!((at - there).length() < 1e-12 && turn.angle_between(round) < 1e-7);
        let mut most = 0f64;
        for _ in 0..240 {
            all.step(H);
            for (a, b) in pulls.iter().zip(all.tensions()) {
                most = most.max((b / a - 1.).abs());
            }
        }
        assert!(!all.is_awake(i), "nut {i} finds no rest");
        assert!(most < 2e-3, "pulls jump by {most} when nut {i} wakes");
    }
}

/// Pressure in the pipe pulls the flanges apart. The bolts take a part of it,
/// the gasket gives the rest, and it comes back.
#[test]
fn a_flange_bears_pressure() {
    let mut all = flange();
    all.all.gravity = V::Y * -9.81;
    for pull in [5e3, 20e3, 20e3] {
        for i in [0, 4, 2, 6, 1, 5, 3, 7] {
            tighten(&mut all, i, pull);
            (0..100).for_each(|_| all.step(H));
        }
    }
    let sum = |all: &Assembly| all.tensions().iter().sum::<f64>();
    let (bolts, bed) = (sum(&all), all.gasket().unwrap().load);
    let push = 30e3;
    all.load([0., push, 0., 0., 0., 0.]);
    (0..960).for_each(|_| all.step(H));
    let (more, less) = (sum(&all) - bolts, bed - all.gasket().unwrap().load);
    assert!(
        (more + less - push).abs() < 5.,
        "{more} and {less} of {push}"
    );
    assert!(more > 0.1 * push && less > 0.1 * push, "{more} and {less}");
    all.load([0.; 6]);
    (0..960).for_each(|_| all.step(H));
    assert!((sum(&all) / bolts - 1.).abs() < 0.01);
    assert!(first(&all.all.parts[all.plate].momentum).length() < 1e-6);
}

/// One bolt through two plates with a soft layer between them. A side load
/// beyond the friction moves the plate through the play of its hole, and what
/// is left goes into the bolt, which gives a little.
#[test]
fn a_bolt_stops_a_plate_that_slides() {
    // Any soft layer does here. This one is nobody's measurement.
    let sheet = Sheet {
        thick: 5e-3,
        soft: Soft {
            density: 1000.,
            curve: Curve::Fibre {
                grows: [2e6, 3.],
                known: 0.4,
                back: [0., 0., 3.5],
                stays: 0.05,
            },
            eases: 0.,
            grip: Grip::even(0.6),
        },
    };
    let joint = Joint {
        parts: Stuff::ALUMINIUM,
        ..Joint::new(m(12., 1.75), 0.025)
    };
    let ring = Ring {
        inner: 0.007,
        outer: 0.04,
        thick: 0.01,
        metal: Stuff::ALUMINIUM,
        hub: 0.,
        pair: true,
    };
    let mut all = Assembly::flange(&Flange {
        ring,
        joint,
        bolts: 1,
        circle: 0.,
        gasket: [0.007, 0.04],
        sheet,
        stands: 0.03,
    });
    let play = 0.5 * (joint.hole - joint.size.d);
    let go = |all: &mut Assembly, seconds: f64| {
        (0..(seconds * 60.) as usize).for_each(|_| all.step(1. / 60.));
        (all.all.parts[all.plate].at, all.tension(0))
    };
    all.turn(0, Some((-6., 15.)));
    go(&mut all, 4.);
    all.turn(0, None);
    let (start, pull) = go(&mut all, 1.);
    let bears = all.gasket().unwrap().load;
    assert!(
        (bears / pull - 1.).abs() < 0.01,
        "{bears:.0} N of {pull:.0} N"
    );
    for (side, far) in [(0.3, 0.1..0.7), (0.9, 0.8..1.3), (1.5, 0.8..1.7)] {
        all.load([side * pull, 0., 0., 0., 0., 0.]);
        let went = (go(&mut all, 0.5).0 - start) / play;
        assert!(far.contains(&went.x), "{side} of the pull moves it {went}");
        assert!(went.y.hypot(went.z) < 0.05, "{side} of the pull: {went}");
        all.load([0.; 6]);
        go(&mut all, 0.5);
    }
}
