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
