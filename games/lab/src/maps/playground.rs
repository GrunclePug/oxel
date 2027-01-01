//! A level training yard. Looking up the sprint lanes, clearances and climbs are
//! on the left, mounts and balance on the right. See tools/places/playground.py
//! for the dimensions of the things in each lane, in metres.
use super::{
    CELL, Column, Domain, Geology, Location, Map, Site, WaterKind, berth, climate,
    noise::{hills, smooth},
    site, sky, wind,
};
use egui::Color32;
use oxel_ground_render::{Coat, Form, Mark};
use oxel_plants::{
    Tree, floor,
    species::{BIRCH, PINE},
    woods::Plan,
};
use oxel_bodies::props::{
    Kind, Thing,
    kinds::{self, Hold, Matter},
};
use oxel_server::grounds;
use std::f64::consts::PI;

const AIR: f64 = 17.;
struct Yard;
impl Geology for Yard {
    fn column(&self, cell: [i128; 2]) -> Column {
        let at @ [x, z] = cell.map(|c| (c as f64 + 0.5) * CELL);
        let edge = (x.abs() - 32.).max((z - 19.).abs() - 31.);
        if edge < 0. {
            // Level three-metre run-ups to the ramps. Start on asphalt,
            // then use the five dry and damp lanes of Grounds.
            if (23.0..26.).contains(&z) {
                for (lane, strip) in [1, 2, 0, 3, 4].into_iter().enumerate() {
                    let centre = 11. + 4. * lane as f64;
                    if (x - centre).abs() < 1. {
                        return grounds::column([grounds::strips::middle(strip), 80.]);
                    }
                }
            }
            return Column {
                asphalt: 1.,
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            };
        }
        Column {
            height: smooth(5., 96., edge) * (17. + 24. * hills(at, 92., 316)),
            soil: [0., 0.1, 0.22, 0.],
            turf: [0.55, 0.19, 0., 0.04],
            ..Column::default()
        }
    }
    fn temperature(&self) -> f64 {
        AIR
    }
    fn spawn(&self) -> Location {
        Location::new(-10., 0., -8.)
    }
}

const TREES: Plan = Plan {
    cover: None,
    holds: None,
    far: None,
    site: |at| {
        let [x, _, z] = at.relative_to(Location::ZERO);
        let in_yard = (x.abs() - 32.).max((z - 19.).abs() - 31.) < 0.;
        floor::Site {
            grown: in_yard.then_some([0.; 4]),
            ..floor::Site::of(&Yard.column(at.cell), 10.)
        }
    },
    ground: |at| Yard.column(at.cell).height,
    single: Some(|| {
        let mut row = Vec::new();
        for side in [-1., 1.] {
            for k in -3..=3 {
                let along = 9. * f64::from(k);
                for (x, z) in [(35. * side, 19. + along), (along, 19. + 34. * side)] {
                    let kind = if k % 3 == 0 { &PINE } else { &BIRCH };
                    let tree = Tree::alone(kind, 0.17 + 0.035 * (x + z).sin());
                    row.push((tree, Location::new(x, 0., z), 0.7 * x + z));
                }
            }
        }
        row
    }),
};

pub fn map() -> Map {
    macro_rules! lane {
        ($key:literal, $label:literal, $x:expr, $z:expr) => {
            Site {
                helm: Some("person"),
                ..site($key, $label, const { &[berth("person", [$x, $z], 0.)] })
            }
        };
    }
    Map {
        key: "playground",
        label: "Playground",
        sites: vec![
            lane!("sprint", "Sprint and turn", 1.2, -2.),
            lane!("clearance", "Bars and tunnels", 7., 0.),
            lane!("stairs", "Steps and stairs", 15., 0.),
            lane!("ramps", "Six slopes", 7., 22.),
            lane!("mount", "Ledges and walls", -15., 0.),
            lane!("balance", "Gaps and beams", -7., 22.),
            lane!("grip", "Slippery patch", -27., 0.),
        ],
        sun: sky(140., 38.),
        temperature: AIR,
        wind: wind(2., 0.9, 0.005),
        climate: climate([48., 2., 100.], 160.),
        water: WaterKind::ClearMountain,
        paint: [0.07, 0.27, 0.31],
        colour: Color32::from_rgb(60, 199, 174),
        build: |_, _, _| Domain::new_with_pickup(Yard),
        woods: |_| Some(&TREES),
        name: None,
        poles: Vec::new,
        marks: |_| marks(),
        things: |_| things(),
    }
}

fn things() -> Vec<Thing> {
    macro_rules! kind {
        ($name:literal, $grip:expr, $hold:expr) => {{
            static KIND: Kind = Kind::new(
                concat!("play_", $name),
                include_bytes!(concat!("../../data/playground/", $name, ".glb")),
                Matter {
                    density: 620.,
                    friction: $grip,
                    hold: $hold,
                },
            );
            &KIND
        }};
    }
    macro_rules! fixture {
        ($name:literal, $x:expr, $z:expr, $grip:expr) => {
            Thing::new(kind!($name, $grip, Hold::Built), [$x, $z], 0.).at_level(0.)
        };
    }
    let mut all = vec![
        fixture!("track", 3.7, 0., 0.7),
        fixture!("turn", 3.7, 40., 0.7),
        fixture!("cut", 3.7, 18.6, 0.7),
        fixture!("stand_bar", 7., 4., 0.7),
        fixture!("stoop_bar", 7., 8., 0.7),
        fixture!("duck_bar", 7., 12., 0.7),
        fixture!("crawl_bar", 7., 16., 0.7),
        fixture!("stand_tube", 11., 4., 0.7),
        fixture!("stoop_tube", 11., 8., 0.7),
        fixture!("duck_tube", 11., 12., 0.7),
        fixture!("crawl_tube", 11., 16., 0.7),
        fixture!("garden", 15., 4., 0.82),
        fixture!("switchback", 19., 4., 0.82),
        fixture!("works", 24., 4., 0.6),
        fixture!("ship", 28., 4., 0.6),
        fixture!("gentle", 7., 26., 0.82),
        fixture!("wood", 11., 26., 0.57),
        fixture!("steel", 15., 26., 0.5),
        fixture!("rubber", 19., 26., 0.95),
        fixture!("steep", 23., 26., 0.92),
        fixture!("limit", 27., 26., 1.),
        fixture!("kerbs", -7., 4., 0.82),
        fixture!("crates", -11., 4., 0.57),
        fixture!("ledges", -15., 4., 0.82),
        fixture!("fences", -19., 4., 0.57),
        fixture!("wall0", -23., 4., 0.82),
        fixture!("wall1", -23., 10., 0.82),
        fixture!("wall2", -23., 16., 0.82),
        fixture!("slide", -27., 10., 0.11),
        fixture!("gaps", -7., 26., 0.82),
        fixture!("plank", -11., 26., 0.57),
        fixture!("beam", -15., 26., 0.57),
        fixture!("stones", -19., 26., 0.82),
        fixture!("slabs", -23., 26., 0.82),
        fixture!("boards", -25.15, 25., 0.7),
    ];
    for i in 0..12 {
        let k = f64::from(i);
        all.push(Thing::new(
            kind!("loose", 0.57, Hold::Loose),
            [-27., 26. + 0.53 * k],
            0.09 * (3.5 * k).cos(),
        ));
    }
    for x in [-21., -8., 8., 21.] {
        all.push(Thing::new(&kinds::BENCH, [x, 46.], PI).locked());
    }
    all
}

fn marks() -> Vec<Mark> {
    const PALE: [f32; 3] = [0.84, 0.82, 0.7];
    const ORANGE: [f32; 3] = [0.96, 0.21, 0.027];
    const TEAL: [f32; 3] = [0.026, 0.55, 0.42];
    const BLUE: [f32; 3] = [0.08, 0.37, 0.82];
    let mut all = Vec::new();
    let mut paint = |form, colour| {
        all.push(Mark {
            form,
            coat: Coat::Paint { colour, left: 1. },
        })
    };
    let bar = |a, b, width| Form::Bar {
        ends: [a, b],
        width,
    };
    for x in [-2.4, 0., 2.4] {
        paint(bar([x, 0.], [x, 40.], 0.08), PALE);
    }
    // Metre ticks and five metre splits between the start and finish lines.
    for x in [-2.2, 2.2] {
        paint(
            Form::Dashes {
                ends: [[x, 0.], [x, 40.]],
                width: 0.4,
                dash: 0.06,
                gap: 0.94,
                start: 0.03,
            },
            PALE,
        );
    }
    for i in 0..=8 {
        let z = 5. * f64::from(i);
        if i % 4 == 0 {
            paint(bar([-2.45, z], [2.45, z], 0.2), ORANGE);
        } else {
            paint(bar([-2.4, z], [2.4, z], 0.07), PALE);
        }
    }
    for (x, z, dir) in [(1.2, 2., 1.), (-1.2, 38., -1.)] {
        paint(bar([x, z - dir], [x, z], 0.16), ORANGE);
        paint(
            Form::Triangle([[x - 0.4, z], [x + 0.4, z], [x, z + 0.7 * dir]]),
            ORANGE,
        );
    }
    paint(
        Form::Ring {
            middle: [0., 40.],
            radius: 1.2,
            width: 0.16,
            from: 0.,
            sweep: PI,
        },
        ORANGE,
    );
    paint(bar([1.2, 20.], [5.5, 20.], 0.16), ORANGE);
    paint(
        Form::Triangle([[5.5, 19.6], [5.5, 20.4], [6.2, 20.]]),
        ORANGE,
    );
    paint(bar([6.2, 18.8], [6.2, 21.2], 0.12), PALE);
    for (z, end, sign, colour) in [
        (1., 18., -1., ORANGE),
        (23., 41., -1., BLUE),
        (1., 18., 1., TEAL),
        (23., 41., 1., TEAL),
    ] {
        for i in 0..6 {
            let mut x = sign * (7. + 4. * f64::from(i));
            if sign > 0. && z < 2. && i >= 4 {
                x += 1.;
            }
            paint(bar([x - 1.2, z], [x + 1.2, z], 0.16), colour);
            paint(
                Form::Dashes {
                    ends: [[x - 1.2, z], [x - 1.2, end]],
                    width: 0.06,
                    dash: 0.72,
                    gap: 0.48,
                    start: 0.,
                },
                colour,
            );
        }
    }
    all
}

#[cfg(test)]
mod tests;
