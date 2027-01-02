//! Cloth that falls, slides and lies.
use super::{DOWN, Rows, all, crossings, step};
use crate::{tick, ticks};
use glam::{DQuat, DVec3, Vec3A};
use oxel_bodies::cloth::{Cloth, Fabric, Form, Pin, Sheet, Solid, Weave, place::MOST};
use std::f64::consts::{FRAC_PI_2, PI};

const GRIP: f64 = 0.3;

/// How fast a small cloth slides down a slope after each half of `time`, m/s.
fn slide(slope: f64, time: f64) -> [f64; 2] {
    let f = Fabric {
        grip: [GRIP; 2],
        ..Fabric::cotton()
    };
    let mut c = Cloth::new(Weave::new(Sheet::rectangle([9, 9], 0.05, &f), f), |p| {
        DVec3::new(p.x, f.thick, p.y)
    });
    c.air.density = 0.;
    let mut floor = [Solid {
        grip: GRIP as f32,
        ..Solid::fixed(Form::Floor, DVec3::ZERO)
    }];
    let g = 9.81 * DVec3::new(slope.sin(), -slope.cos(), 0.);
    [0; 2].map(|_| {
        let mut speed = 0.;
        for _ in 0..ticks(0.5 * time) {
            let before = c.middle();
            c.tick(tick() as f32, MOST, g.as_vec3a(), &mut floor);
            speed = (c.middle() - before).x / tick();
        }
        speed
    })
}
/// A band over a post. One end is drawn down slowly, a weight hangs from the other. Pull
/// on both sides, over exp(mu pi).
fn capstan() -> f64 {
    let (grip, radius, cell, load) = (0.23, 0.1, 0.02, 5.);
    let f = Fabric {
        grip: [grip; 2],
        stretch: [1e5; 2],
        ..Fabric::woven(0.2, 2e-3, [2e-5; 3], 100.)
    };
    let round = radius + f.thick;
    let size = [61, 6];
    // More of it lies on the side of the weight.
    let mut c = Cloth::new(Weave::new(Sheet::rectangle(size, cell, &f), f), |p| {
        let (s, quarter) = (p.x - 0.2, round * FRAC_PI_2);
        if s.abs() < quarter {
            DVec3::new(round * (s / round).sin(), round * (s / round).cos(), p.y)
        } else {
            DVec3::new(round * s.signum(), quarter - s.abs(), p.y)
        }
    });
    let post = Solid {
        turn: DQuat::from_rotation_x(FRAC_PI_2),
        grip: grip as f32,
        ..Solid::fixed(Form::Cylinder(radius as f32, 1.), DVec3::ZERO)
    };
    let hung = c.x[0];
    let weight = Solid {
        fall: DOWN,
        ..Solid::free(
            Form::None,
            hung,
            DQuat::IDENTITY,
            load as f32,
            Vec3A::splat(1e3),
        )
    };
    let mut solids = [post, Solid::fixed(Form::None, DVec3::ZERO), weight];
    for j in 0..size[1] {
        let k = c.weave.at(0, j);
        c.pins.push(Pin::new(k, 2, (c.x[k] - hung).as_vec3a()));
        let k = c.weave.at(size[0] - 1, j);
        c.pins.push(Pin::new(k, 1, c.x[k].as_vec3a()));
    }
    let (mut pull, mut count) = (0., 0.);
    let all = ticks(1.);
    for n in 0..all {
        let speed = -0.1 * (6. * f64::from(n + 1) / f64::from(all)).min(1.);
        solids[1].speed = Vec3A::Y * speed as f32;
        c.tick(tick() as f32, MOST, DOWN, &mut solids);
        solids[1].at.y += speed * tick();
        let gone = solids[2].gone.as_dvec3();
        solids[2].at += gone;
        if 2 * n >= all {
            let drawn = c.pins.iter().filter(|p| p.solid == 1);
            pull += drawn.map(|p| f64::from(p.load.length())).sum::<f64>();
            count += 1.;
        }
    }
    pull / count / (load * 9.81) / (grip * PI).exp()
}
pub fn friction() -> Rows {
    let a = 30f64.to_radians();
    let runs = all([(a, 1.), ((0.9 * GRIP).atan(), 2.)], |(slope, time)| {
        slide(slope, time)
    });
    let speed = (runs[0][1] - runs[0][0]) / (f64::from(ticks(0.5)) * tick());
    vec![
        (
            "slope.speed".into(),
            speed / (9.81 * (a.sin() - GRIP * a.cos())),
        ),
        ("slope.hold".into(), runs[1][1].abs()),
        ("capstan".into(), capstan()),
    ]
}

/// A bed sheet of 2 m on a ball, on a crate that is `turned` or on its own lower edge:
/// most crossings at any look, and when it sleeps.
fn fall((onto, turned): (&str, f64)) -> [f64; 2] {
    const N: usize = 32;
    let f = Fabric {
        stretch: [2e4, 1.5e4],
        ..Fabric::woven(0.15, 2e-3, [10e-6, 7e-6, 6e-6], 107.)
    };
    let sheet = Sheet::rectangle([N, N], 2. / (N - 1) as f64, &f);
    let mut c = Cloth::new(Weave::new(sheet, f), |p| match onto {
        "pile" => DVec3::new(p.x, 1.1 + p.y, 0.02 * p.y),
        _ => DVec3::new(p.x, 1.25, p.y),
    });
    let mut solids = vec![Solid::fixed(Form::Floor, DVec3::ZERO)];
    let at = DVec3::Y * 0.8;
    match onto {
        "ball" => solids.push(Solid::fixed(Form::Ball(0.4), at)),
        "box" => solids.push(Solid {
            turn: DQuat::from_rotation_y(turned),
            ..Solid::fixed(Form::Box(Vec3A::new(0.4, 0.3, 0.3)), at)
        }),
        _ => {}
    }
    let (mut most, mut time) = (0., f64::INFINITY);
    let look = ticks(0.1);
    for n in 1..=ticks(20.) {
        step(&mut c, &mut solids);
        let rests = c.rests();
        if n % look == 0 || rests {
            most = f64::max(most, crossings(&c));
        }
        if rests {
            time = f64::from(n) * tick();
            break;
        }
    }
    [most, time]
}
pub fn rests() -> Rows {
    // How long the corners wave on a crate depends on how they come down. So it is the
    // middle one of nine, and the last one has a limit of its own.
    let boxes = (0..9).map(|k| ("box", 0.1 * f64::from(k)));
    let seen = all([("ball", 0.), ("pile", 0.)].into_iter().chain(boxes), fall);
    let row = |name: &str, seen: &[[f64; 2]]| {
        let mut times: Vec<f64> = seen.iter().map(|s| s[1]).collect();
        times.sort_by(f64::total_cmp);
        let crossed = seen.iter().map(|s| s[0]).fold(0., f64::max);
        [
            (format!("cross.{name}"), crossed),
            (format!("rest.{name}"), times[times.len() / 2]),
        ]
    };
    let last = seen[2..].iter().map(|s| s[1]).fold(0., f64::max);
    let mut rows = [
        row("ball", &seen[..1]),
        row("box", &seen[2..]),
        row("pile", &seen[1..2]),
    ]
    .concat();
    rows.push(("rest.box.last".into(), last));
    rows
}
