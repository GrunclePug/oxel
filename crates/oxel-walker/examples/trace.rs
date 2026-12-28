//! `trace [scene]...`: somebody does something on a simple ground. Writes a table
//! of what the body does and a strip of stick figures to `target/captures/walker`.
use oxel_ground::{Column, Domain, Location};
use oxel_walker::{Intent, Person, Shown, skeleton::Joint::*};
use std::fmt::Write;

const DT: f64 = 1. / 60.;

fn figure(svg: &mut String, shown: &Shown, x: f64, y: f64) {
    let pose = shown.pose();
    // Seen from the left side of somebody who goes along +Z.
    let p = |j: oxel_walker::skeleton::Joint| {
        let a = pose.joints[j as usize].at;
        let [_, up, z] = pose.place.translated(a).relative_to(Location::ZERO);
        [z * 100. + x, y - up * 100.]
    };
    for (colour, bones) in [
        (
            "#888",
            [
                (Pelvis, ThighR),
                (ThighR, ShinR),
                (ShinR, FootR),
                (FootR, ToesR),
                (UpperArmR, ForearmR),
                (ForearmR, HandR),
            ],
        ),
        (
            "#111",
            [
                (Pelvis, Spine),
                (Spine, Chest),
                (Chest, Neck),
                (Neck, Head),
                (Neck, UpperArmL),
                (Neck, UpperArmR),
            ],
        ),
        (
            "#c33",
            [
                (Pelvis, ThighL),
                (ThighL, ShinL),
                (ShinL, FootL),
                (FootL, ToesL),
                (UpperArmL, ForearmL),
                (ForearmL, HandL),
            ],
        ),
    ] {
        for (a, b) in bones {
            let ([x, y], [u, v]) = (p(a), p(b));
            writeln!(svg, r#"<line x1="{x:.1}" y1="{y:.1}" x2="{u:.1}" y2="{v:.1}" stroke="{colour}" stroke-width="3"/>"#).expect("a string takes any text");
        }
    }
    let [x, y] = p(Head);
    writeln!(
        svg,
        r##"<circle cx="{x:.1}" cy="{:.1}" r="9" fill="none" stroke="#111" stroke-width="3"/>"##,
        y - 8.
    )
    .expect("a string takes any text");
}

fn main() {
    for scene in std::env::args().skip(1) {
        trace(scene, 6.);
    }
}

fn trace(scene: String, seconds: f64) {
    let mut table = String::new();
    let kind = scene.clone();
    let ground = move |[_, z]: [f64; 2]| {
        let firm = Column {
            soil: [0.; 4],
            hardness: 1.,
            joints: 0.,
            ..Column::default()
        };
        match kind.as_str() {
            "snow" => Column {
                height: 0.,
                snow_depth: 0.5,
                snow_density: 200.,
                ..firm
            },
            "regolith" => Column {
                height: 0.1 * (0.3 * z).sin(),
                soil: [0., 0.5, 0., 0.],
                moisture: 0.,
                ..Column::default()
            },
            "sand" => Column {
                soil: [0., 0.6, 0., 0.],
                moisture: 0.02,
                ..Column::default()
            },
            "hill" => Column {
                height: 0.4 * z.max(0.),
                ..firm
            },
            "down" => Column {
                height: -0.4 * z.max(0.),
                ..firm
            },
            "steps" => Column {
                height: 0.3 * (z / 0.7).floor().clamp(0., 8.),
                ..firm
            },
            "drop" => Column {
                height: if z > 2.5 { -2. } else { 0. },
                ..firm
            },
            "ice" => Column {
                height: 0.,
                snow_depth: 0.2,
                snow_density: 900.,
                ..firm
            },
            "ford" => Column {
                height: -0.12 * z.clamp(0., 25.),
                water_level: Some(-0.15),
                ..firm
            },
            _ => firm,
        }
    };
    let mut world = Domain::new_box(ground, [[-1.5, -3.], [1.5, 40.]]);
    let mut who = Person::new(Location::ZERO, 0.);
    if ["moon", "moonjump", "regolith"].contains(&scene.as_str()) {
        who.gravity = 1.62;
    }
    if scene == "wind" {
        who.wind = [0., 0., -18.5];
        (who.build.walk, who.build.run) = (1.25, 1.25);
    }
    let mut svg = String::new();
    let ticks = (seconds / DT) as usize;
    writeln!(table, "   t      z      y   hip    vz     vy  feet  sink        load        hold  sway  power left").expect("a string takes any text");
    let rows = std::env::var("ROWS").map_or(6, |v| v.parse().expect("ticks for each row"));
    let every = if ["run", "jump"].contains(&scene.as_str()) {
        4
    } else {
        8
    };
    for i in 0..ticks {
        let t = i as f64 * DT;
        let go = if t > 0.5 && t < seconds - 1.5 {
            [0., 1.]
        } else {
            [0.; 2]
        };
        who.intent = Intent {
            go,
            run: ["run", "ice", "moon", "drop", "wind", "regolith"].contains(&scene.as_str()),
            jump: scene.contains("jump") && (1.5..1.7).contains(&t),
            crouch: scene == "crouch",
            ..Intent::default()
        };
        let at = who.at();
        world.step_with(DT, at, |ground, origin, dt| who.meet(ground, origin, dt));
        let shown = who.shown();
        if i % every == 0 {
            let row = i / every;
            figure(
                &mut svg,
                &shown,
                60. + (row % 24) as f64 * 34.,
                260. + (row / 24) as f64 * 260.,
            );
        }
        if i % rows == 0 {
            let [_, y, z] = who.hips().relative_to(Location::ZERO);
            let v = who.velocity();
            let f = who.soles();
            let [hold, sway] = who.footing();
            writeln!(
                table,
                "{t:5.2} {z:6.2} {y:6.3} {:5.3} {:5.2} {:6.2}  {}{}  {:.3} {:.3} {:5.0} {:5.0}  {:.2} {:.3} {:5.1} {:.2} {}{}{}",
                y - world.sample(who.at()).height,
                v[2],
                v[1],
                if f[0].down { "L" } else { "-" },
                if f[1].down { "R" } else { "-" },
                f[0].sunk,
                f[1].sunk,
                f[0].push[1],
                f[1].push[1],
                hold,
                sway,
                who.power(),
                who.stamina(),
                if who.runs() { "run " } else { "" },
                if who.lies() { "lies " } else { "" },
                if who.swims() { "swims" } else { "" },
            )
            .expect("a string takes any text");
        }
    }
    let b = who.books();
    writeln!(table, "{b:?}").expect("a string takes any text");
    let sum: Vec<f64> = (0..3)
        .map(|k| b.feet[k] + b.water[k] + b.wind[k] + b.weight[k] - who.mass() * who.velocity()[k])
        .collect();
    writeln!(table, "momentum left over {sum:?}").expect("a string takes any text");
    std::fs::create_dir_all("target/captures/walker").expect("make target/captures/walker");
    let file = format!("target/captures/walker/{scene}.svg");
    let rows = ticks / every / 24 + 1;
    let long = 34. * 24. + 60. + 100. * who.at().relative_to(Location::ZERO)[2].max(1.);
    std::fs::write(&file, format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="{long:.0}" height="{}"><rect width="100%" height="100%" fill="#fff"/>{svg}</svg>"##, 260 * rows + 60)).expect("write the strip");
    std::fs::write(file.replace("svg", "txt"), table).expect("write the table");
}
