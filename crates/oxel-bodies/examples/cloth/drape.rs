//! Drops a sheet of 2 m over a ball or a box or on itself, prints what it costs
//! and draws it: `drape ball|box|pile points hz seconds [folder for pictures]`.
#[path = "draw/mod.rs"]
mod draw;
use glam::{DQuat, DVec3, Vec3A};
use oxel_bodies::cloth::{Cloth, Fabric, Form, Sheet, Solid, Weave, near::crossed};
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let num = |k: usize| a[k].parse::<f64>().expect("a number");
    let (scene, n, hz, upto) = (a[0].as_str(), num(1) as usize, num(2), num(3));
    let f = Fabric {
        stretch: [2e4, 1.5e4],
        ..Fabric::woven(0.15, 2e-3, [10e-6, 7e-6, 6e-6], 107.)
    };
    let sheet = Sheet::rectangle([n, n], 2. / (n - 1) as f64, &f);
    let mut cloth = Cloth::new(Weave::new(sheet, f), |p| match scene {
        "pile" => DVec3::new(p.x, 1.1 + p.y, 0.02 * p.y),
        _ => DVec3::new(p.x, 1.25, p.y),
    });
    let mut solids = vec![Solid::fixed(Form::Floor, DVec3::ZERO)];
    match scene {
        "ball" => solids.push(Solid::fixed(Form::Ball(0.4), DVec3::Y * 0.8)),
        "box" => {
            let turn = DQuat::from_rotation_y(0.4);
            let half = Vec3A::new(0.4, 0.3, 0.3);
            solids.push(Solid {
                turn,
                ..Solid::fixed(Form::Box(half), DVec3::Y * 0.8)
            });
        }
        _ => {}
    }
    let mut begin = Instant::now();
    for tick in 1..=(upto * 60.) as usize {
        cloth.tick(
            1. / 60.,
            1. / hz as f32,
            Vec3A::new(0., -9.81, 0.),
            &mut solids,
        );
        if tick % 30 != 0 {
            continue;
        }
        let spent = begin.elapsed().as_secs_f64() / 0.5 * 1e3;
        let bad = crossed(&cloth.weave.sheet, &cloth.x, |k| {
            k / n * cloth.weave.wide + k % n
        });
        let (lo, hi) = cloth
            .weave
            .strain(&cloth.x)
            .fold((0f64, 0f64), |a, e| (a.0.min(e), a.1.max(e)));
        println!(
            "{:.1} s: {spent:.0} ms per second, {bad} crossed, strain {lo:.3} to {hi:.3}{}",
            tick as f64 / 60.,
            if cloth.rests() { ", at rest" } else { "" }
        );
        if let Some(folder) = a.get(4) {
            let look = draw::Look {
                from: DVec3::new(2.6, 2.3, 3.2),
                to: DVec3::Y * 0.55,
                wide: 42.,
            };
            draw::picture(
                &[&cloth],
                &solids,
                &look,
                [480, 360],
                &format!("{folder}/{scene}-{tick:03}.png"),
            );
        }
        begin = Instant::now();
    }
}
