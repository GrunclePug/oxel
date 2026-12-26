//! `poses <folder> [steps a second] [movement]...`: every joint of somebody who starts,
//! turns, jumps and so on, as `<movement>.csv` with one line for each picture at 60 a
//! second: the seconds, then x, y and z of all joints in metres. For films without a
//! graphics card and for curves beside measured ones.
use oxel_ground::{Column, Domain, Location};
use oxel_walker::{Intent, Person};
use std::{f64::consts::PI, fmt::Write};

/// From this second on: the way to go as yaw or none, and what else is held.
type Beat = (f64, Option<f64>, &'static str);
const MOVES: &[(&str, &[Beat], f64)] = &[
    ("walk", &[(0.5, Some(0.), "")], 5.),
    ("run", &[(0.5, Some(0.), "run")], 5.),
    (
        "stop",
        &[
            (0., Some(0.), ""),
            (2., None, ""),
            (3.5, Some(0.), "run"),
            (5.5, None, ""),
        ],
        7.,
    ),
    ("jump", &[(0.8, None, "jump"), (1.1, None, "")], 2.8),
    (
        "leap",
        &[
            (0.2, Some(0.), "run"),
            (2.2, Some(0.), "run jump"),
            (2.4, Some(0.), "run"),
        ],
        4.2,
    ),
    (
        "hop",
        &[
            (0.2, Some(0.), ""),
            (2.2, Some(0.), "jump"),
            (2.4, Some(0.), ""),
        ],
        4.2,
    ),
    (
        "around",
        &[(0.2, Some(0.), ""), (2., Some(PI), ""), (4., Some(0.), "")],
        6.,
    ),
    (
        "square",
        &[
            (0.2, Some(0.), ""),
            (1.5, Some(0.5 * PI), ""),
            (3., Some(PI), ""),
            (4.5, Some(-0.5 * PI), ""),
        ],
        6.,
    ),
    (
        "wheel",
        &[
            (0.2, Some(0.), "run"),
            (2., Some(PI), "run"),
            (4., Some(0.5 * PI), "run"),
        ],
        6.,
    ),
    (
        "aside",
        &[
            (0.3, Some(0.5 * PI), "face"),
            (2.5, Some(-0.5 * PI), "face"),
            (4.7, None, "face"),
        ],
        6.,
    ),
    ("back", &[(0.3, Some(PI), "face"), (4., None, "face")], 5.),
    (
        "spin",
        &[
            (0.5, None, "face 1.57"),
            (2., None, "face -1.57"),
            (3.5, None, "face 1.57"),
        ],
        5.,
    ),
    (
        "crouch",
        &[
            (0.5, None, "crouch"),
            (2., Some(0.), "crouch"),
            (4., None, ""),
        ],
        5.,
    ),
    ("stand", &[(0., None, "")], 14.),
    ("up", &[(0.3, Some(0.), "")], 5.),
    ("down", &[(0.3, Some(0.), "")], 5.),
    ("stairs", &[(0.3, Some(0.), ""), (6., Some(PI), "")], 11.),
    (
        "trip",
        &[
            (0.2, Some(0.), "run"),
            (1.5, None, "shove 420"),
            (1.6, None, ""),
        ],
        8.,
    ),
    ("knocked", &[(0.5, None, "shove -330"), (0.6, None, "")], 8.),
    ("powder", &[(0.3, Some(0.), "run")], 6.),
    ("wade", &[(0.3, Some(0.), "")], 9.),
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = args.first().expect("a folder to write to");
    let rate: f64 = args
        .get(1)
        .map_or(60., |r| r.parse().expect("steps a second"));
    std::fs::create_dir_all(folder).expect("the folder can be made");
    for (name, beats, whole) in MOVES {
        if args.len() > 2 && !args[2..].iter().any(|a| a == name) {
            continue;
        }
        let name: &str = name;
        // Packed snow, and behind 5 m powder that gets deeper.
        let snow = matches!(name, "powder" | "wade");
        let depth = move |z: f64| 0.3 + 0.4 * ((z - 5.) / 2.5).clamp(0., 1.);
        let firm = move |[_, z]: [f64; 2]| Column {
            snow_depth: if snow { depth(z) } else { 0. },
            snow_density: if z > 5. { 120. } else { 500. },
            snow_bond: if z > 5. { 0. } else { 0.7 },
            snow_grain_mm: 0.3,
            height: match name {
                "powder" | "wade" => -depth(z),
                "up" => 0.3 * z,
                "down" => -0.3 * z,
                // Five steps of 0.2 m by 0.4 m.
                "stairs" => 0.2 * (((z - 1.5) / 0.4).floor() + 1.).clamp(0., 5.),
                _ => 0.,
            },
            hardness: 1.,
            joints: 0.,
            ..Column::default()
        };
        let mut world = Domain::new_box(firm, [[-9., -9.], [9., 24.]]);
        let mut who = Person::new(Location::ZERO, 0.);
        let mut out = String::new();
        let (mut time, mut next, mut last) = (0., 0., who.shown());
        let mut struck = false;
        while time < *whole {
            let beat = beats.iter().rev().find(|b| b.0 <= time);
            let (_, way, held) = beat.copied().unwrap_or((0., None, ""));
            let mut words = held.split(' ');
            let face = words.clone().any(|w| w == "face");
            let turned = words.find_map(|w| w.parse::<f64>().ok());
            who.intent = Intent {
                go: way.map_or([0.; 2], |yaw| [yaw.sin(), yaw.cos()]),
                run: held.contains("run"),
                jump: held.contains("jump"),
                crouch: held.contains("crouch"),
                face: face.then_some(turned.unwrap_or(0.)),
                ..Intent::default()
            };
            if held.contains("shove") && !struck {
                who.shove([0., 0., turned.unwrap_or(0.)], 0.5);
                struck = true;
            }
            let at = who.at();
            world.step_with(1. / rate, at, |ground, origin, dt| {
                who.meet(ground, origin, dt)
            });
            time += 1. / rate;
            let shown = who.shown();
            while next <= time {
                // Between two steps as the game shows it.
                let part = 1. - (time - next) * rate;
                let pose = last.blend(&shown, part.clamp(0., 1.)).pose();
                write!(out, "{next:.4}").expect("a string takes any text");
                for joint in &pose.joints {
                    let [x, y, z] = pose.place.translated(joint.at).relative_to(Location::ZERO);
                    write!(out, ",{x:.4},{y:.4},{z:.4}").expect("a string takes any text");
                }
                out.push('\n');
                next += 1. / 60.;
            }
            last = shown;
        }
        std::fs::write(format!("{folder}/{name}.csv"), out).expect("the folder takes files");
        let books = who.books();
        println!("{name}: {} steps, {} falls", books.steps, books.falls);
    }
}
