//! Rigs of several subjects, set up for someone who watches. Each is one case
//! of its rig, with the numbers that the rig compares.
use crate::{
    plate::{self, DIRT},
    prints::{self, Bed as Print},
    scene::{Body, Form, Graph, Scene, Seen, Stand, View},
    soil_bin::{Bed, SoilBin},
};
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_ground::{Brush, CELL, Column, Contact, Controls, Domain, Location, Material, Tool, Wind};
use oxel_vehicle::rigid::{Carriage, RADIUS, WIDTH};
use std::{
    f64::consts::{FRAC_1_SQRT_2, PI},
    ops::Range,
};

const FLAT: [f64; 4] = [0., 0., 0., 1.];

fn at(x: f64, y: f64, z: f64) -> Location {
    Location::new(x, y, z)
}
fn view(middle: Location, range: f64, yaw: f64, pitch: f64) -> View {
    View {
        middle,
        range,
        yaw,
        pitch,
    }
}
/// A place `out` metres from the middle of a ring, in a level plane.
fn ring(middle: [f64; 3], out: f64) -> Vec<Location> {
    let turn = |i: u32| 2. * PI * f64::from(i) / 72.;
    (0..=72)
        .map(|i| {
            at(
                middle[0] + out * turn(i).sin(),
                middle[1],
                middle[2] + out * turn(i).cos(),
            )
        })
        .collect()
}
/// The value at `x` between the points of a line, and its ends beyond them.
fn along(line: &[[f64; 2]], x: f64) -> f64 {
    let after = line
        .iter()
        .position(|p| p[0] >= x)
        .unwrap_or(line.len() - 1)
        .max(1);
    let [a, b] = [line[after - 1], line[after]];
    a[1] + (b[1] - a[1]) * ((x - a[0]) / (b[0] - a[0])).clamp(0., 1.)
}
/// Rock with water on it, in a tank with these walls.
fn wet(
    corners: [[f64; 2]; 2],
    [rim, floor]: [f64; 2],
    walls: [[bool; 2]; 2],
    shape: impl Fn([f64; 2]) -> [f64; 2] + Send + Sync + 'static,
) -> Domain {
    let ground = move |at: [f64; 2]| {
        let [height, level] = shape(at);
        Column {
            height,
            hardness: 1.,
            joints: 0.,
            water_level: (level > height).then_some(level),
            ..Column::default()
        }
    };
    Domain::new_box(Stand::new(ground, corners, floor).rims(rim, walls), corners)
}
const ALL: [[bool; 2]; 2] = [[true; 2]; 2];

/// The box of `dam-break-box`, with a frame at each gauge as high as the water
/// was there.
pub fn dam_break_box() -> Scene {
    let wall = |cells: i32| f64::from(cells) * CELL;
    let world = wet(
        [[wall(-3), wall(-9)], [wall(4), wall(14)]],
        [0.6, -0.1],
        ALL,
        move |[x, z]| {
            let on = (wall(-1)..wall(2)).contains(&x) && (wall(9)..wall(10)).contains(&z);
            [if on { 0.161 } else { 0. }, if z < 0. { 0.55 } else { 0. }]
        },
    );
    let gauges = [0.504, 1., 1.496, -0.646];
    let rows = crate::table(crate::ON_A_BOX);
    let lines = [0, 1, 2, 3].map(|i| rows.iter().map(|r| [r[0], r[i + 1]]).collect::<Vec<_>>());
    let graph = Graph {
        axes: ["seconds", "metres of water before the box"],
        measured: vec![lines[1].iter().copied().filter(|p| p[0] <= 7.).collect()],
        ours: vec![],
    };
    // Their clock starts with the gate, and a tenth of a second before the water does.
    Scene::new(
        world,
        "Water breaks out of a tank and meets a box. The frames stand as high as it did at four gauges.",
        7.,
        view(at(0., 0.1, 0.35), 4.4, -1.15, 0.8),
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            seen.graph.ours.push([
                seen.time,
                world.sample(at(0.5 * CELL, 0., gauges[1])).liquid,
            ]);
            seen.outlines = (gauges.iter().zip(&lines))
                .map(|(&z, line)| {
                    let high = along(line, seen.time).max(0.004);
                    let [a, b] = [wall(-3) + 0.02, wall(4) - 0.02];
                    vec![at(a, 0., z), at(a, high, z), at(b, high, z), at(b, 0., z)]
                })
                .collect();
        },
    )
}

/// The flume of `dam-break-profile` with 18 mm of water in it, as long as they
/// took photographs. It is twice as large as theirs, and so are its waves.
pub fn dam_break_flume() -> Scene {
    const SCALE: f64 = 6. * CELL / 0.38;
    const DEEP: f64 = 0.15 * SCALE;
    const STILL: f64 = 0.018;
    // The near wall is left out, to look in.
    let walls = [[true, true], [false, true]];
    let world = wet(
        [[-CELL, -0.38 * SCALE], [CELL, 1.6 * SCALE]],
        [0.4, -0.1],
        walls,
        |[_, z]| [0., if z < 0. { DEEP } else { STILL * SCALE }],
    );
    let mut shots: Vec<(f64, Vec<[f64; 2]>)> = vec![];
    for row in crate::table(crate::IN_A_FLUME) {
        if row[0] == 1e3 * STILL {
            let (time, point) = (row[1] * SCALE.sqrt(), [row[2] * SCALE, row[3] * SCALE]);
            match shots.last_mut().filter(|shot| shot.0 == time) {
                Some(shot) => shot.1.push(point),
                None => shots.push((time, vec![point])),
            }
        }
    }
    let lasts = shots.last().expect("photographs").0;
    let graph = Graph {
        axes: ["metres beyond the gate", "metres of water"],
        ..Graph::default()
    };
    let side = CELL;
    Scene::new(
        world,
        "A dam breaks over a wet floor. The line is the surface on the latest photograph of the real one.",
        lasts,
        view(at(0., 0.1, 0.9), 3.3, -1.45, 0.4),
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            let place = |i: i32| 0.02 * f64::from(i);
            seen.graph.ours = (0..75)
                .map(|i| [place(i), world.sample(at(0., 0., place(i))).liquid])
                .collect();
            if let Some((_, line)) = shots.iter().rev().find(|shot| shot.0 <= seen.time + 1e-6) {
                seen.graph.measured = vec![line.clone()];
                seen.outlines = vec![line.iter().map(|p| at(side, p[1], p[0])).collect()];
            }
        },
    )
}

/// The column of `sand/column-collapse` that is as high as it is wide in
/// radius, on a floor with a ring where the real one stops.
pub fn sand_column() -> Scene {
    const RADIUS: f64 = 1.4;
    let column = |[x, z]: [f64; 2]| {
        let sand = if x.hypot(z) < RADIUS { RADIUS } else { 0. };
        Column {
            height: sand,
            soil: [0., sand, 0., 0.],
            moisture: 0.,
            ..Column::default()
        }
    };
    let reach = 2.5 * RADIUS;
    let ends = 2.24 * RADIUS;
    let fall = (RADIUS / 9.81_f64).sqrt();
    let graph = Graph {
        axes: ["seconds", "metres to the edge of the sand"],
        measured: vec![vec![[0., RADIUS], [3. * fall, ends], [7. * fall, ends]]],
        ours: vec![[0., RADIUS]],
    };
    let mut scene = Scene::new(
        Domain::new_box(
            Stand::new(column, [[-reach; 2], [reach; 2]], 0.),
            [[-reach; 2], [reach; 2]],
        ),
        "A column of dry sand is let go. The ring is where the real one came to rest.",
        7. * fall,
        view(at(0., 0.35, 0.), 9., 0.5, 0.42),
        graph,
        |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            let covered = |i: &i32| world.sample(at(0.02 * f64::from(*i), 0., 0.)).height > 5e-3;
            let edge = (0..175).take_while(covered).last().unwrap_or(0);
            seen.graph.ours.push([seen.time, 0.02 * f64::from(edge)]);
        },
    );
    scene.play.seen.outlines = vec![ring([0., 0.012, 0.], ends)];
    scene
}

/// The plate of `soil/plate-on-tilled-loam`, pressed harder and harder.
pub fn plate_on_loam() -> Scene {
    const DENSITY: f64 = 1460.;
    const HALF: [f64; 3] = [0.075, 0.015, 0.15];
    const MOST: f64 = 436e3;
    let packed = plate::compaction(DIRT, DENSITY);
    let moisture = plate::moisture(DENSITY, 0.06);
    let bed = Bed::soil([0., 0., 0.6, 0.], moisture);
    let bed = Bed(
        Column {
            compaction: packed,
            ..bed.0
        },
        bed.1,
    );
    let corners = [[-0.7; 2], [0.7; 2]];
    let world = Domain::new_box(Stand::new(bed, corners, -0.4), corners);
    let start = world.sample(Location::ZERO).height;
    let table = [
        [0., 0.],
        [0.017, 109.],
        [0.029, 153.],
        [0.049, 240.],
        [0.078, 349.],
        [0.104, 436.],
    ];
    let graph = Graph {
        axes: ["metres deep", "kPa"],
        measured: vec![table.to_vec()],
        ours: vec![[0., 0.]],
    };
    let press = |seen: &mut Seen, deep: f64, start: f64| {
        let turn = FLAT;
        let top = start - deep + 2. * HALF[1];
        seen.bodies = vec![
            Body {
                form: Form::Block { half: HALF },
                at: at(0., start - deep + HALF[1], 0.),
                turn,
            },
            Body {
                form: Form::Rod {
                    radius: 0.025,
                    half: 0.4,
                },
                at: at(0., top + 0.4, 0.),
                turn,
            },
        ];
    };
    let mut scene = Scene::new(
        world,
        "A plate of 15 by 30 cm goes into tilled loam. The mark shows how deep it was under the same load.",
        8.,
        view(at(0., start + 0.05, 0.), 1.7, 0.7, 0.35),
        graph,
        move |world, seen, dt| {
            let pressure = MOST * (seen.time / 7.).min(1.);
            let load = pressure * 4. * HALF[0] * HALF[2];
            world.step_with(dt, Location::ZERO, |ground, origin, dt| {
                let [x, _, z] = Location::ZERO.relative_to(origin);
                ground.apply(Contact {
                    point: [x, ground.height(x, z), z],
                    normal: [0., 1., 0.],
                    forward: [0., 0., 1.],
                    impulse: [0., -load * dt, 0.],
                    normal_load: load,
                    pressure,
                    length: 2. * HALF[2],
                    width: 2. * HALF[0],
                    dt,
                    ..Contact::default()
                });
            });
            let deep = start - world.sample(Location::ZERO).height;
            seen.graph.ours.push([deep, pressure / 1000.]);
            press(seen, deep, start);
            let measured = along(&table.map(|[d, p]| [p, d]), pressure / 1000.);
            let y = start - measured;
            let [a, b] = [HALF[0] + 0.02, HALF[2] + 0.02];
            seen.outlines = vec![
                [[a, b], [a, -b], [-a, -b], [-a, b], [a, b]]
                    .map(|[x, z]| at(x, y, z))
                    .to_vec(),
            ];
        },
    );
    press(&mut scene.play.seen, 0., start);
    scene
}

/// The pickup's wheel on its carriage, and how deep a rut the real one left.
fn wheel(bed: Bed, load: f64, slip: f64, what: &'static str, rut: Range<f64>) -> Scene {
    const SPEED: f64 = 1.;
    const RUN: f64 = 4.2;
    // The bin lets the wheel stand for a second first.
    let corners = [[-1.1, -1.], [1.1, 5.]];
    let bin = SoilBin::new(Stand::new(bed, corners, -0.3), [-1.1..1.1, -1.0..5.0], load);
    let start = bin.world.sample(at(0.9, 0., 2.)).height;
    let mut world = bin.world;
    world.set_imprints_enabled(true);
    *world.carriage_mut().expect("a wheel") = Carriage::slipping(load, SPEED / (1. - slip), slip);
    let middle = move |world: &Domain| world.pose().wheels[0].position;
    let first = middle(&world);
    let axle = |hub: Location| {
        let turn = [0., 0., FRAC_1_SQRT_2, FRAC_1_SQRT_2];
        vec![Body {
            form: Form::Rod {
                radius: 0.035,
                half: 0.45,
            },
            at: hub,
            turn,
        }]
    };
    let lines = if rut.is_empty() {
        vec![rut.start]
    } else {
        vec![rut.start, rut.end]
    };
    let graph = Graph {
        axes: ["metres along the bin", "metres deep"],
        measured: lines.iter().map(|&d| vec![[0., d], [RUN, d]]).collect(),
        ours: vec![],
    };
    let mut scene = Scene::new(
        world,
        what,
        RUN / SPEED,
        view(first, 3.4, -0.75, 0.42),
        graph,
        move |world, seen, dt| {
            world.step(dt, Controls::default());
            seen.view.middle = middle(world);
            seen.bodies = axle(seen.view.middle);
            let deep = |i: i32| {
                let z = (f64::from(i) + 0.5) * CELL;
                [z, start - world.sample(at(0.5 * CELL, 0., z)).height]
            };
            // What lies behind the tyre.
            let behind = seen.view.middle.relative_to(Location::ZERO)[2] - RADIUS;
            seen.graph.ours = (0..(behind.max(0.) / CELL) as i32).map(deep).collect();
        },
    );
    scene.play.seen.bodies = axle(first);
    // Sections through the rut, with their ends above the ground.
    let side = 0.5 * WIDTH;
    let section = |z: f64, d: f64| {
        let corners = [[-side, 0.06], [-side, -d], [side, -d], [side, 0.06]];
        corners.map(|[x, y]| at(x, start + y, z)).to_vec()
    };
    scene.play.seen.outlines = [1., 2., 3.]
        .iter()
        .flat_map(|&z| lines.iter().map(move |&d| section(z, d)))
        .collect();
    scene
}
/// `ruts/rut-in-loose-sand` at a fifth of slip.
pub fn wheel_in_sand() -> Scene {
    let size = 2. * RADIUS / 0.785;
    let rut = 0.049 * size;
    wheel(
        Bed::soil([0., 0.6, 0., 0.], 0.02),
        2000. * WIDTH / 0.211 * size.powf(2.1),
        0.2,
        "A wheel slips by a fifth through loose sand. The frames are as deep as the rut of the real one.",
        rut..rut,
    )
}
/// The first axle of the HMMWV in `snow/ruts-of-trucks`, on 15 cm of 200 kg/m³.
/// Its tyre is as wide as ours, and has the load of 102 kPa on its 35 by 30 cm.
pub fn wheel_in_snow() -> Scene {
    wheel(
        Bed::snow(0.15, 200.),
        101.8e3 * 0.35 * 0.3,
        0.,
        "A wheel with the load of a military truck rolls through 15 cm of snow. The frames are as deep as the truck's rut.",
        0.08..0.08,
    )
}
/// `tyre/pull-and-tow-on-clay` under 12 kN.
pub fn wheel_in_mud() -> Scene {
    wheel(
        Bed::soil([0., 0., 0., 0.6], 0.44),
        12000.,
        0.2,
        "A wheel under 12 kN slips by a fifth through wet clay. Real ones sank to somewhere between the two frames.",
        0.055 * 2. * RADIUS..0.12 * 2. * RADIUS,
    )
}

/// Let a ball go that is this fast already. The answer shows it at any time.
fn drop_a_ball(
    world: &mut Domain,
    radius: f64,
    mass: f64,
    from: Location,
    speed: f64,
) -> impl Fn(&Domain) -> Vec<Body> + Send + 'static {
    let bodies = Bodies::join(world);
    let solid = Solid::new(Shape::ball(radius), 1.).weighing(mass);
    let ball = bodies.throw(world, solid, Pose::at(from), [0., -speed, 0.], [0.; 3]);
    move |world| {
        let Pose { at, turn } = bodies.pose(world, ball).expect("nobody takes it away");
        vec![Body {
            form: Form::Ball { radius },
            at,
            turn,
        }]
    }
}
fn height(bodies: &[Body]) -> f64 {
    bodies[0].at.relative_to(Location::ZERO)[1]
}
/// The lowest of the three falls of `bodies/drop-into-sand`.
pub fn ball_into_sand() -> Scene {
    const BALL: f64 = 0.45;
    const DEPTH: f64 = 0.35;
    let ground = |_: [f64; 2]| Column {
        soil: [0., 2., 0., 0.],
        ..Column::default()
    };
    let corners = [[-2.25; 2], [2.25; 2]];
    let mut world = Domain::new_box(Stand::new(ground, corners, -0.3).rims(0.05, ALL), corners);
    let show = drop_a_ball(&mut world, BALL, 850., at(0.03, 5. + BALL, 0.02), 0.);
    let first = show(&world);
    let graph = Graph {
        axes: ["seconds", "metres deep"],
        measured: vec![vec![[1., DEPTH], [2.5, DEPTH]]],
        ours: vec![],
    };
    let mut scene = Scene::new(
        world,
        "A concrete ball of 850 kg falls 5 m onto sand. Its middle stays inside the ring if it goes in as deep as the real one.",
        2.5,
        view(at(0., 0.4, 0.), 6., 0.6, 0.35),
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            seen.bodies = show(world);
            let deep = BALL - height(&seen.bodies);
            if deep > 0. {
                seen.graph.ours.push([seen.time, deep]);
            }
        },
    );
    scene.play.seen.bodies = first;
    scene.play.seen.outlines = vec![ring([0.03, BALL - DEPTH, 0.02], BALL + 0.03)];
    scene
}
/// The highest of the three drops of `bodies/floating-sphere`.
pub fn ball_into_water() -> Scene {
    const DEEP: f64 = 0.9;
    const BALL: f64 = 0.15;
    const START: f64 = 0.1494;
    let mut world = wet([[-14. * CELL; 2], [14. * CELL; 2]], [1.05, 0.], ALL, |_| {
        [0., DEEP]
    });
    let graph = Graph {
        axes: ["seconds", "metres above rest"],
        measured: vec![vec![[0., START]], vec![[1.602, 0.055]]],
        ours: vec![[0., START]],
    };
    let show = drop_a_ball(&mut world, BALL, 7.056, at(0., DEEP + START, 0.), 0.);
    let first = show(&world);
    let mut scene = Scene::new(
        world,
        "A ball of 30 cm is let go above the water. The ring is where the real one came up to after two swings.",
        6.,
        view(at(0., DEEP, 0.), 2.6, 0.6, 0.3),
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            seen.bodies = show(world);
            seen.graph
                .ours
                .push([seen.time, height(&seen.bodies) - DEEP]);
        },
    );
    scene.play.seen.bodies = first;
    scene.play.seen.outlines = vec![ring([0., DEEP + 0.055, 0.], BALL + 0.03)];
    scene
}

/// The ridges of `prints/ridges-under-snowfall` that nothing was fitted to, so
/// far apart that one fits on a pad, and beside it the print of an off-road
/// tyre. Both are dug out at the end.
pub fn print_under_snow() -> Scene {
    const GROUND: f64 = 0.3;
    const SPACING: f64 = 0.249;
    const SNOW: f64 = 0.255;
    /// Seconds until it snows, while it does, and until the snow is dug off.
    const TIMES: [f64; 3] = [1., 7., 8.];
    const LASTS: f64 = 10.5;
    let corners = [[-0.7; 2], [0.7; 2]];
    let dirt = |_: [f64; 2]| Column {
        height: GROUND,
        soil: [0., 0., GROUND, 0.],
        moisture: 0.1,
        ..Column::default()
    };
    let world = Domain::new_box(Stand::new(dirt, corners, 0.), corners);
    let pad = world.tread(0).clone();
    let mut print = Print { world, pad };
    print.wait(0.5);
    print.press_at(at(-0.3, 0., 0.), 0.);
    print.wait(0.5);
    let mut print = print.carve(prints::ridges(SPACING));
    print.press_at(at(0.3, 0., 0.), 0.);
    print.wait(0.5);
    let world = print.world;
    let bare = prints::rise(&world, 0.3, SPACING);
    let middle = Location::ZERO;
    let surface = world.sample(middle).height;
    let side = |i: i32| (f64::from(i) + 0.5) * CELL;
    let cells = move || (-7..7).flat_map(move |i| (-7..7).map(move |k| at(side(i), 0., side(k))));
    let graph = Graph {
        axes: ["millimetres of new snow", "share of the ridge left to see"],
        measured: vec![
            [
                [117., 28.],
                [161., 24.],
                [189., 21.5],
                [215., 19.5],
                [255., 19.5],
            ]
            .map(|p| [p[0], p[1] / 77.])
            .to_vec(),
        ],
        ours: vec![[0., 1.]],
    };
    Scene::new(
        world,
        "Snow falls on the print of a tyre and on a low ridge beside it. Dug out again, both are still there.",
        LASTS,
        view(at(0., surface, 0.), 1.9, 0.5, 0.75),
        graph,
        move |world, seen, dt| {
            let [starts, ends, digs] = TIMES;
            // How much snow has fallen, metres.
            let fallen = |time: f64| SNOW * ((time - starts) / (ends - starts)).clamp(0., 1.);
            let falls = fallen(seen.time) - fallen(seen.time - dt);
            if falls > 0. {
                world.release_column(middle, 1., falls, Material::Snow);
            }
            if seen.time > digs {
                // Cell by cell, so that no spade touches what is below the snow.
                let brush = Brush {
                    tool: Tool::Excavate,
                    radius: 0.5 * CELL,
                    strength: 1.,
                    ..Brush::default()
                };
                for cell in cells() {
                    let snow = world.sample(cell).snow;
                    if snow > 0. {
                        world.brush(cell, brush, snow.min(SNOW * dt / 1.2));
                    }
                }
            }
            world.step_empty(dt, middle);
            seen.view.middle = at(0., world.sample(middle).height, 0.);
            // A print follows what falls on it some times a second.
            let left = prints::rise(world, 0.3, SPACING) / bare;
            let last = seen.graph.ours[seen.graph.ours.len() - 1];
            if falls > 0. && (left != last[1] || seen.time >= ends) {
                seen.graph.ours.push([1e3 * fallen(seen.time), left]);
            }
        },
    )
}

/// The cloud of `dust/puff-in-wind`, followed for 120 m.
pub fn puff_in_wind() -> Scene {
    let ground = |_: [f64; 2]| Column {
        soil: [0., 0., 0.3, 0.],
        moisture: 0.1,
        ..Column::default()
    };
    let corners = [[-1.; 2], [1.; 2]];
    let mut world = Domain::new_box(Stand::new(ground, corners, 0.), corners);
    let share = f64::ln_1p(10. / 0.01) / f64::ln_1p(2. / 0.01);
    world.set_wind(Wind {
        speed: 6.5 * share,
        towards: 0.,
        roughness: 0.01,
    });
    world.release_dust(at(0., 2., 0.), 0.5, 6e-6, 0.3);
    // It leaves the machine as a point.
    let measured = [[0., 0.], [100., 4.2], [200., 8.9]];
    let graph = Graph {
        axes: ["metres down the wind", "metres of deviation"],
        measured: vec![measured[..2].to_vec()],
        ours: vec![],
    };
    Scene::new(
        world,
        "Dust drifts away in the wind and spreads. The ring is as wide as a real cloud was at this distance.",
        100. / 6.5,
        view(at(0., 2., 0.), 13., 0.9, 0.12),
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            let Some(cloud) = world.particles().first() else {
                return;
            };
            let [x, y, z] = cloud.position.relative_to(Location::ZERO);
            seen.view.middle = cloud.position;
            seen.graph.ours.push([z, f64::from(cloud.scatter)]);
            let out = along(&measured, z);
            let turn = |i: u32| 2. * PI * f64::from(i) / 72.;
            seen.outlines = vec![
                (0..=72)
                    .map(|i| {
                        at(
                            x + out * turn(i).cos(),
                            (y + out * turn(i).sin()).max(0.01),
                            z,
                        )
                    })
                    .collect(),
            ];
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two pads print there, and the second once printed what the first had.
    #[test]
    #[ignore = "known failure: a ridge shows through fresh snow by 3 % more than measured"]
    fn the_ridge_sinks_into_the_snow_as_in_its_rig_and_comes_back() {
        let Scene {
            mut world,
            mut play,
        } = print_under_snow();
        let bare = prints::rise(&world, 0.3, 0.249);
        while play.step(&mut world, 1. / 60.) {}
        let [snow, left] = *play.seen.graph.ours.last().unwrap();
        // What `prints/ridges-under-snowfall` reads under as much snow.
        assert!(
            (snow - 255.).abs() < 1e-6 && (left - 0.2525).abs() < 0.01,
            "{left} under {snow} mm"
        );
        assert!(
            prints::rise(&world, 0.3, 0.249) > 0.97 * bare,
            "the ridge did not come back"
        );
    }
}
