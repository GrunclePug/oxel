//! Rigs of several subjects, set up for someone who watches. Each is one case
//! of its rig, with the numbers that the rig compares.
use crate::scenes::{
    plate::{self, DIRT},
    prints::{self, Bed as Print},
    scene::{Body, Corner, Form, Graph, Meadow, Scene, Seen, Skin, Stand, Triangles, View},
    skin,
    soil_bin::{Bed, PITCH, Slip, SoilBin, drive_bin},
};
use glam::DVec3;
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_bodies::bolts::mesh;
use oxel_ground::{
    Brush, CELL, Column, Contact, Controls, Domain, Location, Material, Tool, TyreKind, Wind,
};
use oxel_vehicle::rigid::{RADIUS, WIDTH};
use std::{
    f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI, TAU},
    ops::Range,
    sync::Arc,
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
    // Camera sits on the +X side (yaw = -1.15), so leave out the +X rim.
    let world = wet(
        [[wall(-3), wall(-9)], [wall(4), wall(14)]],
        [0.6, -0.1],
        [[true, true], [false, true]],
        move |[x, z]| {
            let on = (wall(-1)..wall(2)).contains(&x) && (wall(9)..wall(10)).contains(&z);
            [if on { 0.161 } else { 0. }, if z < 0. { 0.55 } else { 0. }]
        },
    );
    let mut obstacle_shape = mesh::Shape::default();
    // Lifted 1 mm above and around the terrain cells so it reads clearly against the floor.
    let obs_half = [1.5 * CELL + 0.001, 0.081, 0.5 * CELL + 0.001];
    obstacle_shape.block(
        DVec3::ZERO,
        DVec3::from_array(obs_half),
        0.006,
        mesh::look([0.16, 0.17, 0.19], 0.72, 0.15),
    );
    let obstacle = Body {
        form: skin(&obstacle_shape, 1.),
        at: at(0.5 * CELL, obs_half[1], 9.5 * CELL),
        turn: FLAT,
    };
    let gauges = [0.504, 1., 1.496, -0.646];
    let rows = crate::scenes::table(crate::scenes::ON_A_BOX);
    let lines = [0, 1, 2, 3].map(|i| rows.iter().map(|r| [r[0], r[i + 1]]).collect::<Vec<_>>());
    let graph = Graph {
        axes: ["seconds", "metres of water before the box"],
        measured: vec![lines[1].iter().copied().filter(|p| p[0] <= 7.).collect()],
        ours: vec![],
    };
    let [a, b] = [wall(-3) + 0.02, wall(4) - 0.02];
    let frames = move |time: f64| {
        let mut out = Vec::with_capacity(gauges.len() + 1);
        for (i, (&z, line)) in gauges.iter().zip(&lines).enumerate() {
            let high = along(line, time).max(0.004);
            out.push(vec![
                at(a, 0., z),
                at(a, high, z),
                at(b, high, z),
                at(b, 0., z),
            ]);
            if i == 1 {
                // Double bar marks the gauge plotted on the board.
                out.push(vec![at(a, high + 0.05, z), at(b, high + 0.05, z)]);
            }
        }
        out
    };
    let first_outlines = frames(0.);
    // Their clock starts with the gate, and a tenth of a second before the water does.
    let mut scene = Scene::new(
        world,
        "Water breaks out of a tank and meets a box. Four frames show the measured depths. The graph follows the double bar at gauge H2.",
        7.,
        view(at(0., 0.1, 0.35), 4.4, -1.15, 0.8),
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            let depth = world.sample(at(0.5 * CELL, 0., gauges[1])).liquid;
            seen.graph.record([seen.time, depth], 0.03, seen.time >= 7. - 1e-6);
            seen.outlines = frames(seen.time);
        },
    )
    .cite("Kleefsman et al. 2005 (MARIN)")
    .x_bounds(Some(0.), Some(7.))
    .y_bounds(Some(0.), Some(0.6))
    .meadow(Meadow::around([[wall(-3), wall(-9)], [wall(4), wall(14)]], -0.1));
    scene.play.seen.bodies = vec![obstacle];
    scene.play.seen.outlines = first_outlines;
    scene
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
    for row in crate::scenes::table(crate::scenes::IN_A_FLUME) {
        if row[0] == 1e3 * STILL {
            let (time, point) = (row[1] * SCALE.sqrt(), [row[2] * SCALE, row[3] * SCALE]);
            match shots.last_mut().filter(|shot| shot.0 == time) {
                Some(shot) => shot.1.push(point),
                None => shots.push((time, vec![point])),
            }
        }
    }
    let lasts = shots.last().expect("photographs").0;
    let place = |i: i32| 0.02 * f64::from(i);
    let sample_profile = move |world: &Domain| -> Vec<[f64; 2]> {
        (0..75)
            .map(|i| [place(i), world.sample(at(0., 0., place(i))).liquid])
            .collect()
    };
    let side = CELL;
    // Pale laboratory backboard with 10 cm depth bands + steel release-gate frame at z = 0
    // so the transparent wave front pops cleanly in profile without altering flume physics.
    let mut flume_rig = mesh::Shape::default();
    let z_lo = -0.38 * SCALE;
    let z_hi = 1.6 * SCALE;
    let z_mid = 0.5 * (z_lo + z_hi);
    let z_half = 0.5 * (z_hi - z_lo);
    let board_look = mesh::look([0.78, 0.80, 0.82], 0.85, 0.);
    let tick_look = mesh::look([0.22, 0.25, 0.28], 0.80, 0.);
    let gate_look = mesh::look([0.14, 0.15, 0.17], 0.45, 0.82);
    flume_rig.block(
        DVec3::new(-side + 0.032, 0.19, z_mid),
        DVec3::new(0.008, 0.19, z_half),
        0.002,
        board_look,
    );
    for cm in [10, 20, 30] {
        let y = f64::from(cm) * 0.01;
        flume_rig.block(
            DVec3::new(-side + 0.041, y, z_mid),
            DVec3::new(0.002, 0.003, z_half - 0.01),
            0.,
            tick_look,
        );
    }
    // Steel dam-gate frame spanning the flume at z = 0 (lintel well above initial water).
    flume_rig.block(
        DVec3::new(-side + 0.018, 0.24, 0.),
        DVec3::new(0.014, 0.24, 0.014),
        0.003,
        gate_look,
    );
    flume_rig.block(
        DVec3::new(side - 0.018, 0.24, 0.),
        DVec3::new(0.014, 0.24, 0.014),
        0.003,
        gate_look,
    );
    flume_rig.block(
        DVec3::new(0., 0.47, 0.),
        DVec3::new(side, 0.016, 0.016),
        0.003,
        gate_look,
    );
    let rig_body = Body {
        form: skin(&flume_rig, 1.),
        at: Location::ZERO,
        turn: FLAT,
    };
    let graph = Graph {
        axes: ["metres beyond the gate", "metres of water"],
        measured: vec![],
        ours: sample_profile(&world),
    };
    let mut next = 0;
    let mut scene = Scene::new(
        world,
        "A dam breaks over a wet floor, enlarged 2.22 times. The two curves freeze at each photograph. Compare depths at its measured points.",
        lasts,
        view(at(0., 0.14, 0.65), 2.35, -1.32, 0.30),
        graph,
        move |world, seen, dt| {
            // Split at the shutter, even if a step straddles it. The two
            // plotted profiles belong to the same instant between shots.
            let mut from = seen.time - dt;
            while let Some((t, line)) = shots.get(next)
                && *t <= seen.time + 1e-10
            {
                if *t > from + 1e-10 {
                    world.step_empty(*t - from, Location::ZERO);
                }
                from = *t;
                seen.graph.ours = sample_profile(world);
                seen.outlines = vec![line.iter().map(|p| at(side, p[1], p[0])).collect()];
                let error = line.iter().map(|&[z, depth]| {
                    (world.sample(at(0., 0., z)).liquid - depth).abs()
                }).sum::<f64>() / line.len() as f64;
                seen.gauges = Some([(*t, "s photo"), (error * 1000., "mm mean error")]);
                seen.graph.measured = vec![line.clone()];
                next += 1;
            }
            if seen.time > from + 1e-10 {
                world.step_empty(seen.time - from, Location::ZERO);
            }
            if next == 0 {
                seen.graph.ours = sample_profile(world);
            }
        },
    )
    .cite("Jánosi et al. 2004 (2.22× Froude)")
    .x_bounds(Some(0.), Some(1.5))
    .y_bounds(Some(0.), Some(0.36))
    .meadow(Meadow::around([[-CELL, -0.38 * SCALE], [CELL, 1.6 * SCALE]], -0.1));
    scene.play.seen.bodies = vec![rig_body];
    scene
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
        axes: ["seconds", "metres to the sand edge"],
        measured: vec![vec![[0., ends], [7. * fall, ends]]],
        ours: vec![[0., RADIUS]],
    };
    let mut scene = Scene::new(
        Domain::new_box(
            Stand::new(column, [[-reach; 2], [reach; 2]], 0.),
            [[-reach; 2], [reach; 2]],
        ),
        "A cylinder of dry sand collapses. The ring marks the final radius predicted from the measured runout law.",
        7. * fall,
        view(at(0., 0.35, 0.), 9., 0.5, 0.42),
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            let covered = |i: &i32| world.sample(at(0.02 * f64::from(*i), 0., 0.)).height > 5e-3;
            let edge = (0..175).take_while(covered).last().unwrap_or(0);
            seen.graph.record(
                [seen.time, 0.02 * f64::from(edge)],
                0.02,
                seen.time >= 7. * fall - 1e-6,
            );
        },
    )
    .cite("Lube et al. 2004 (a = 1)")
    .legend("runout law", "sand edge")
    .x_bounds(Some(0.), Some(7. * fall))
    .y_bounds(Some(0.), Some(3.6))
    .meadow(Meadow::around([[-reach; 2], [reach; 2]], 0.));
    scene.play.seen.outlines = vec![ring([0., 0.012, 0.], ends)];
    scene
}

/// The plate of `soil/plate-on-tilled-loam`, pressed harder and harder.
pub fn plate_on_loam() -> Scene {
    const DENSITY: f64 = 1460.;
    const HALF: [f64; 3] = [0.075, 0.015, 0.15];
    const MOST: f64 = 436e3;
    const COLLAR: f64 = 0.2;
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
        axes: ["pressure, kPa", "sinkage, m"],
        measured: vec![table.map(|[d, p]| [p, d]).to_vec()],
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
            // Collar rides above the ground so the measured target stays visible.
            Body {
                form: Form::Rod {
                    radius: 0.055,
                    half: 0.012,
                },
                at: at(0., top + COLLAR, 0.),
                turn,
            },
        ];
    };
    let target =
        move |measured: f64| ring([0., start - measured + 2. * HALF[1] + COLLAR, 0.], 0.075);
    let first_target = target(0.);
    let mut scene = Scene::new(
        world,
        "Pressure on the 15 by 30 cm plate rises to 436 kPa. The collar stays above the ring when the loam resists more than measured.",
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
            seen.graph
                .record([pressure / 1000., deep], 1., seen.time >= 8. - 1e-6);
            press(seen, deep, start);
            let measured = along(&table.map(|[d, p]| [p, d]), pressure / 1000.);
            seen.outlines = vec![target(measured)];
        },
    )
    .cite("Rashidi et al. 2012 (1460 kg/m³ loam)")
    .x_bounds(Some(0.), Some(480.))
    .y_bounds(Some(0.), Some(0.16))
    .meadow(Meadow::around(corners, -0.4));
    press(&mut scene.play.seen, 0., start);
    scene.play.seen.outlines = vec![first_target];
    scene
}

/// Depth below undisturbed ground, either behind the tyre or while it
/// bears the load. A rut cannot tell how far the wheel sank on soft clay.
enum Reading {
    Rut(f64),
    Loaded(Range<f64>),
}

fn wheel(
    bed: Bed,
    load: f64,
    slip: Slip,
    tyre: TyreKind,
    what: &'static str,
    cite: &'static str,
    reading: Reading,
) -> Scene {
    const SPEED: f64 = 1.;
    const RUN: f64 = 4.2;
    // The bin lets the wheel stand for a second first.
    let corners = [[-1.1, -1.], [1.1, 5.]];
    let winter = bed.1 < 1.;
    let mut world =
        SoilBin::world_only(Stand::new(bed, corners, -0.3), [-1.1..1.1, -1.0..5.0], load);
    let start = world.sample(at(0.9, 0., 2.)).height;
    world.set_imprints_enabled(true);
    let controls = Controls {
        tyre,
        ..Controls::default()
    };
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
    let (lines, label) = match &reading {
        Reading::Rut(d) => (vec![*d], "rut depth, m"),
        Reading::Loaded(range) => (vec![range.start, range.end], "loaded sinkage, m"),
    };
    let graph = Graph {
        axes: ["metres along the bin", label],
        measured: lines.iter().map(|&d| vec![[0.8, d], [2.4, d]]).collect(),
        ours: vec![],
    };
    let top = lines.iter().copied().fold(0.06_f64, f64::max) * 1.55;
    let mut scene = Scene::new(
        world,
        what,
        RUN / SPEED,
        view(first, 3.4, -0.75, 0.42),
        graph,
        move |world, seen, dt| {
            drive_bin(world, controls, slip, dt);
            let w = world.pose().wheels[0];
            seen.view.middle = w.position;
            seen.bodies = axle(w.position);
            let [_, y, z] = w.position.relative_to(Location::ZERO);
            match reading {
                Reading::Loaded(ref band) => {
                    seen.gauges = Some([(band.start, "m min"), (band.end, "m max")]);
                    let sinkage = start + w.radius - w.compression - y;
                    seen.graph
                        .record([z, sinkage], 0.02, seen.time >= RUN / SPEED - 1e-6);
                }
                Reading::Rut(_) => {
                    // Rescan each transverse cut after the wheel passes.
                    // The deepest point can be off the centre line.
                    seen.graph.ours.clear();
                    for i in 0..((z - w.radius) / PITCH) as i32 {
                        let at_z = (f64::from(i) + 0.5) * PITCH;
                        if !(0.8..2.4).contains(&at_z) {
                            continue;
                        }
                        let deepest = (-5..5)
                            .map(|k| {
                                let x = (f64::from(k) + 0.5) * PITCH;
                                start - world.sample(at(x, 0., at_z)).height
                            })
                            .fold(f64::NEG_INFINITY, f64::max);
                        seen.graph.ours.push([at_z, deepest]);
                    }
                }
            }
        },
    )
    .cite(cite)
    .x_bounds(Some(0.), Some(RUN))
    .y_bounds(Some(0.), Some(top))
    .meadow(if winter {
        Meadow::around(corners, -0.3).winter()
    } else {
        Meadow::around(corners, -0.3)
    });
    scene.play.seen.bodies = axle(first);
    // A gauge beside each cut, in the same vertical datum as the soil.
    // The tyre top is not a depth gauge: its carcass gives under load.
    scene.play.seen.outlines = lines
        .iter()
        .flat_map(|d| {
            [-1.25, 1.25].map(|x| {
                vec![
                    at(x, start, 0.8),
                    at(x, start - d, 0.8),
                    at(x, start - d, 2.4),
                    at(x, start, 2.4),
                ]
            })
        })
        .collect();
    scene
}
/// `ruts/rut-in-loose-sand` at the held-out 60% slip.
pub fn wheel_in_sand() -> Scene {
    let size = 2. * RADIUS / 0.785;
    let rut = 0.039 * size;
    wheel(
        Bed::soil([0., 0.6, 0., 0.], 0.02),
        2000. * WIDTH / 0.211 * size.powf(2.1),
        Slip::Nominal(0.6),
        TyreKind::AllTerrain,
        "The motor aims for 60% slip in loose sand. Compare the deepest rut across each cut with the measured depth marked beside the bin.",
        "Ravichandran 2024 (1.12× scaled)",
        Reading::Rut(rut),
    )
}
/// The first axle of the HMMWV in `snow/ruts-of-trucks`, on 15 cm of 200 kg/m³.
/// Its tyre is as wide as ours, and has the load of 102 kPa on its 35 by 30 cm.
pub fn wheel_in_snow() -> Scene {
    wheel(
        Bed::snow(0.15, 200.),
        101.8e3 * 0.35 * 0.3,
        Slip::Nominal(0.),
        TyreKind::AllTerrain,
        "A truck wheel crosses 15 cm of snow. The bars beside the bin mark the 8 cm rut left by the first axle in the field.",
        "Richmond 1995 (HMMWV)",
        Reading::Rut(0.08),
    )
}
/// `tyre/pull-and-tow-on-clay` under 12 kN.
pub fn wheel_in_mud() -> Scene {
    wheel(
        Bed::soil([0., 0., 0., 0.6], 0.44),
        12000.,
        Slip::Loaded(0.2),
        TyreKind::Highway,
        "The axle carries 12 kN at 20% target slip. The loaded tyre sinks less than measured. The bars mark the measured range.",
        "Turnage 1972 (12 kN clay)",
        Reading::Loaded(0.055 * 2. * RADIUS..0.12 * 2. * RADIUS),
    )
}

/// Both shells share the equator's position and normal. Keep a row of
/// vertices for each finish so that no triangle blends the two colours.
fn smooth_ball(radius: f64, [lower, upper]: [mesh::Look; 2]) -> Form {
    const ROWS: i32 = 12;
    const SLICES: u32 = 48;
    let r = radius as f32;
    let mut mesh = Triangles::default();
    for (start, finish) in [(-ROWS, lower), (0, upper)] {
        for i in start..=start + ROWS {
            let first = mesh.corners.len() as u32;
            let (y, out) = (FRAC_PI_2 * f64::from(i) / f64::from(ROWS)).sin_cos();
            for j in 0..SLICES {
                let (s, c) = (TAU * f64::from(j) / f64::from(SLICES)).sin_cos();
                let n = [(out * c) as f32, y as f32, (out * s) as f32];
                mesh.corners.push(Corner {
                    at: n.map(|c| c * r),
                    normal: n,
                    colour: finish.colour,
                    rough: finish.rough,
                    metal: finish.metal,
                });
                if i > start {
                    let a = first + j;
                    let b = first + (j + 1) % SLICES;
                    mesh.indices
                        .extend([a - SLICES, a, b, a - SLICES, b, b - SLICES]);
                }
            }
        }
    }
    Form::Skin(Skin(Arc::new(mesh)))
}
/// Release the ball from rest. Its pose always comes from the rigid body.
fn drop_a_ball(
    world: &mut Domain,
    radius: f64,
    mass: f64,
    from: Location,
    form: Form,
) -> impl Fn(&Domain) -> Vec<Body> + Send + 'static {
    let bodies = Bodies::join(world);
    let solid = Solid::new(Shape::ball(radius), 1.).weighing(mass);
    let ball = bodies.add(world, solid, Pose::at(from));
    move |world| {
        let Pose { at, turn } = bodies.pose(world, ball).expect("nobody takes it away");
        vec![Body {
            form: form.clone(),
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
    let concrete = smooth_ball(BALL, [mesh::look([0.46, 0.45, 0.43], 0.92, 0.); 2]);
    let show = drop_a_ball(&mut world, BALL, 850., at(0.03, 5. + BALL, 0.02), concrete);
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
        view(at(0., 2.4, 0.), 10.5, 0.6, 0.35),
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            seen.bodies = show(world);
            let deep = BALL - height(&seen.bodies);
            // Frame the real drop and then the pit.
            let left = (-deep / 5.).clamp(0., 1.);
            seen.view.middle = at(0., 0.4 + 2. * left, 0.);
            seen.view.range = 6. + 4.5 * left;
            if deep > 0. {
                if seen.graph.ours.is_empty() {
                    seen.graph.ours.push([(seen.time - dt).max(0.), 0.]);
                }
                seen.graph
                    .record([seen.time, deep], 0.02, seen.time >= 2.5 - 1e-6);
            }
        },
    )
    .cite("Calvetti & di Prisco 2012")
    .x_bounds(Some(0.), Some(2.5))
    .y_bounds(Some(0.), Some(0.5))
    .meadow(Meadow::around(corners, -0.3));
    scene.play.seen.bodies = first;
    scene.play.seen.outlines = vec![ring([0.03, BALL - DEPTH, 0.02], BALL + 0.03)];
    scene
}
/// The highest of the three drops of `bodies/floating-sphere`.
pub fn ball_into_water() -> Scene {
    const DEEP: f64 = 0.9;
    const BALL: f64 = 0.15;
    // Use the actual wave basin. In the old 40-cell square, reflections
    // reached the sphere well before the end of the recording.
    let corners = [[-6.5, -4.22], [6.5, 4.22]];
    let mut world = wet(corners, [1.05, 0.], ALL, |_| [0., DEEP]);
    let trace: Vec<_> = crate::scenes::table(include_str!("../../data/scenes/sphere-heave.csv"))
        .iter()
        .map(|row| [row[0], row[1]])
        .collect();
    let start = trace[0][1];
    let crest = along(&trace, 1.602);
    let graph = Graph {
        axes: ["seconds", "metres above rest"],
        measured: vec![trace],
        ours: vec![[0., start]],
    };
    // Section 2.1 of the experiment. The upper aluminium shell was
    // painted matte black to suppress reflections during optical tracking.
    let alloy = mesh::look([0.88, 0.90, 0.92], 0.34, 1.);
    let black = mesh::look([0.018, 0.017, 0.019], 0.82, 0.);
    let sphere = smooth_ball(BALL, [alloy, black]);
    let show = drop_a_ball(&mut world, BALL, 7.056, at(0., DEEP + start, 0.), sphere);
    let first = show(&world);
    let mut scene = Scene::new(
        world,
        "Watch the equator of the 30 cm ball. The ring marks its measured crest of 55 mm at 1.60 s. The real ball settles within 6 s. This one keeps swinging.",
        6.,
        view(at(0., DEEP + 0.05, 0.), 1.4, -FRAC_PI_2, 0.1),
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            seen.bodies = show(world);
            seen.graph.record(
                [seen.time, height(&seen.bodies) - DEEP],
                0.015,
                seen.time >= 6. - 1e-6,
            );
        },
    )
    .cite("Kramer et al. 2021")
    .x_bounds(Some(0.), Some(6.))
    .y_bounds(Some(-0.18), Some(0.18))
    .meadow(Meadow::around(corners, 0.));
    scene.play.seen.bodies = first;
    scene.play.seen.outlines = vec![ring([0., DEEP + crest, 0.], BALL + 0.03)];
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
    print.press_pad(0, at(-0.3, 0., 0.), 0.);
    print.wait(0.5);
    let mut print = print.carve(prints::ridges(SPACING));
    print.press_pad(1, at(0.3, 0., 0.), 0.);
    print.wait(0.5);
    let world = print.world;
    let bare = prints::rise(&world, 0.3, SPACING);
    let middle = Location::ZERO;
    let surface = world.sample(middle).height;
    let side = |i: i32| (f64::from(i) + 0.5) * CELL;
    let cells = move || (-5..5).flat_map(move |i| (-5..5).map(move |k| at(side(i), 0., side(k))));
    let measured_curve: Vec<[f64; 2]> = [
        [117., 28.],
        [161., 24.],
        [189., 21.5],
        [215., 19.5],
        [255., 19.5],
    ]
    .map(|p| [p[0], p[1] / 77.])
    .to_vec();
    // The compressed bed stays put. Keep its datum on the cut face
    // instead of lifting a copy of the ridge with the new surface.
    let packed = world.sample(at(-0.3, 0., 0.)).height;
    let datum = [-1., 1.].map(|sign| {
        let z = sign * 5.5 * CELL;
        vec![
            at(-0.55, 0., z),
            at(-0.55, packed, z),
            at(0.55, packed, z),
            at(0.55, 0., z),
        ]
    });
    let graph = Graph {
        axes: ["millimetres of new snow", "share of the ridge left to see"],
        measured: vec![measured_curve],
        ours: vec![[0., 1.]],
    };
    let mut last_sampled = 0.;
    let mut scene = Scene::new(
        world,
        "The amber frames mark the packed soil. Snow builds on the print and ridge, then is dug away. Each stripe on the stake is 5 cm.",
        LASTS,
        view(at(0.05, surface + 0.10, 0.), 1.68, -0.36, 0.72),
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
            let track = world.sample(at(-0.3, 0., 0.));
            seen.gauges = Some([
                (100. * (track.height - track.snow), "cm soil"),
                (100. * track.snow, "cm snow"),
            ]);
            if falls > 0. && (seen.time - last_sampled >= 0.1 || seen.time >= ends) {
                last_sampled = seen.time;
                let left = prints::rise(world, 0.3, SPACING) / bare;
                seen.graph.ours.push([1e3 * fallen(seen.time), left]);
            }
        },
    )
    .cite("Filhol & Sturm 2019")
    .x_bounds(Some(0.), Some(260.))
    .y_bounds(Some(0.), Some(1.05))
    .meadow(Meadow::around(corners, 0.).winter());
    // Graduated 5 cm snow-depth stake beside the print so snowfall and excavation read clearly.
    let mut stake = mesh::Shape::default();
    let dark = mesh::look([0.07, 0.08, 0.09], 0.72, 0.);
    let pale = mesh::look([0.86, 0.84, 0.78], 0.72, 0.);
    for band in 0..8 {
        let look = if band % 2 == 0 { dark } else { pale };
        let y = f64::from(band) * 0.05 + 0.025;
        stake.block(
            DVec3::new(0., y, 0.),
            DVec3::new(0.018, 0.025, 0.018),
            0.002,
            look,
        );
    }
    scene.play.seen.bodies = vec![Body {
        form: skin(&stake, 1.),
        at: at(-0.51, surface, 0.48),
        turn: FLAT,
    }];
    scene.play.seen.outlines = datum.into();
    scene
}

/// The cloud of `dust/puff-in-wind`, followed through three stations.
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
    // Stations measured in ten experiments. The simulated puff chooses
    // when to cross them, including the effects of drag and settling.
    const STATIONS: [[f64; 2]; 3] = [[100., 4.2], [200., 8.9], [300., 13.8]];
    let graph = Graph {
        axes: ["metres downwind", "crosswind deviation, m"],
        measured: vec![STATIONS.to_vec()],
        ours: vec![],
    };
    let bars = |z: f64| {
        STATIONS
            .into_iter()
            .filter(|[station, _]| (station - z).abs() < 48.)
            .map(|[station, sigma]| {
                vec![
                    at(-sigma, 0., station),
                    at(-sigma, 2., station),
                    at(sigma, 2., station),
                    at(sigma, 0., station),
                ]
            })
            .collect()
    };
    let mut previous = [0., 0.];
    let mut next = 0;
    Scene::new(
        world,
        "A puff spreads in the wind. At 100, 200 and 300 m the bars reach one measured standard deviation either side of the centre.",
        80.,
        view(at(0., 2., 0.), 13., 0.9, 0.12),
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            let Some(cloud) = world.particles().first() else { return; };
            let [x, _, z] = cloud.position.relative_to(Location::ZERO);
            let way = x.hypot(z);
            let sample = [way, f64::from(cloud.scatter)];
            seen.view.middle = cloud.position;
            seen.view.range = 13. + 2. * sample[1];
            seen.outlines = bars(z);
            while let Some(&[station, _]) = STATIONS.get(next)
                && way >= station
            {
                let sigma = along(&[previous, sample], station);
                seen.graph.ours.push([station, sigma]);
                next += 1;
            }
            if next == STATIONS.len() {
                seen.lasts = seen.time;
            } else {
                seen.graph.record(sample, 0.6, false);
            }
            previous = sample;
        },
    )
    .cite("Smith & Hay 1961 (spores, 10 runs)")
    .x_bounds(Some(0.), Some(300.))
    .y_bounds(Some(0.), Some(16.))
    .meadow(Meadow::around(corners, 0.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sand_impact_starts_at_rest_five_metres_up() {
        for hz in [30., 60., 144.] {
            let Scene {
                mut world,
                mut play,
            } = ball_into_sand();
            let bottom = |play: &crate::scenes::scene::Play| height(&play.seen.bodies) - 0.45;
            assert!((bottom(&play) - 5.).abs() < 1e-6);
            let dt = 1. / hz;
            while play.seen.time < 0.9 - 1e-6 {
                play.step(&mut world, dt);
                let free = 5. - 0.5 * 9.81 * play.seen.time.powi(2);
                assert!((bottom(&play) - free).abs() < 0.05);
            }
            while play.step(&mut world, dt) {}
            let depth = -bottom(&play);
            assert!((depth - 0.35).abs() < 0.05, "{hz} Hz: {depth}");
        }
    }

    #[test]
    fn every_live_soil_bin_drives_with_force_and_torque() {
        use oxel_vehicle::rigid::Drive;
        for (begin, expected) in [
            (wheel_in_sand as fn() -> Scene, Slip::Nominal(0.6)),
            (wheel_in_snow, Slip::Nominal(0.)),
            (wheel_in_mud, Slip::Loaded(0.2)),
            (crate::scenes::thaw::from_snow_to_mud, Slip::Nominal(0.2)),
        ] {
            for rate in [30., 60., 144.] {
                let Scene {
                    mut world,
                    mut play,
                } = begin();
                let dt = 1. / rate;
                play.step(&mut world, dt);
                let drive = world.carriage().unwrap();
                assert!(
                    matches!((drive.travel, drive.spin), (Drive::Free(_), Drive::Free(_))),
                    "{drive:?}"
                );
                let v = world.pose().velocity[2];
                assert!(v > 0. && v < 0.6, "velocity jumped to {v} in {dt} s");
                // Assess the speed and slip over the measured strip.
                // Contact forces can fluctuate from one lug to the next.
                let (mut axle, mut tread, mut seconds) = (0., 0., 0.);
                while play.step(&mut world, dt) {
                    let pose = world.pose();
                    let w = pose.wheels[0];
                    let z = w.position.relative_to(Location::ZERO)[2];
                    if z >= 2.4 {
                        break;
                    }
                    if z >= 0.8 {
                        let radius = match expected {
                            Slip::Nominal(_) => w.radius,
                            Slip::Loaded(_) => w.radius - w.compression,
                        };
                        axle += pose.velocity[2] * dt;
                        tread += w.omega * radius * dt;
                        seconds += dt;
                    }
                }
                let target = match expected {
                    Slip::Nominal(target) | Slip::Loaded(target) => target,
                };
                let v = axle / seconds;
                let slip = 1. - axle / tread;
                assert!(
                    (v - 1.).abs() < 0.02 && (slip - target).abs() < 0.03,
                    "{} at {rate} Hz: speed {v} m/s, slip {slip}",
                    play.seen.cite
                );
            }
        }
    }

    #[test]
    fn the_clay_bin_reads_the_loaded_tyre_and_sand_the_deepest_rut() {
        let Scene {
            mut world,
            mut play,
        } = wheel_in_mud();
        let level = world.sample(at(0.9, 0., 2.)).height;
        while play.step(&mut world, 1. / 60.) {}
        let w = world.pose().wheels[0];
        let [_, y, z] = w.position.relative_to(Location::ZERO);
        let expected = level + w.radius - w.compression - y;
        let [along, got] = *play.seen.graph.ours.last().unwrap();
        assert!(
            (along - z).abs() < 1e-6 && (got - expected).abs() < 1e-6,
            "loaded tyre {expected} m at {z} m, plotted {got} m at {along} m"
        );
        let Scene {
            mut world,
            mut play,
        } = wheel_in_sand();
        while play.step(&mut world, 1. / 60.) {}
        let reference = &play.seen.graph.measured[0];
        assert!(
            (reference[0][1] - 0.039 * 2. * RADIUS / 0.785).abs() < 1e-6,
            "independent 60% slip test: {reference:?}"
        );
        let pitch = crate::scenes::soil_bin::PITCH;
        let cross = |z| {
            (-5..5)
                .map(|k| {
                    let x = (f64::from(k) + 0.5) * pitch;
                    level - world.sample(at(x, 0., z)).height
                })
                .fold(f64::NEG_INFINITY, f64::max)
        };
        for &[z, depth] in &play.seen.graph.ours {
            assert!(
                (depth - cross(z)).abs() < 1e-6,
                "transverse cut at {z} m: {depth}, deepest {}",
                cross(z)
            );
        }
    }

    #[test]
    fn loam_compares_depth_at_the_applied_pressure() {
        let Scene {
            mut world,
            mut play,
        } = plate_on_loam();
        let level = world.sample(Location::ZERO).height;
        while play.step(&mut world, 1. / 60.) {}
        let graph = &play.seen.graph;
        let [load, depth] = *graph.ours.last().unwrap();
        assert_eq!(load, 436.);
        assert!((depth - level + world.sample(Location::ZERO).height).abs() < 1e-8);
        assert_eq!(graph.reference_at(load), Some(0.104));
    }

    #[test]
    fn the_heave_ball_marks_the_equator_between_the_two_shells() {
        let Scene { play, .. } = ball_into_water();
        let Form::Skin(skin) = &play.seen.bodies[0].form else {
            panic!("the upper and lower shells need distinct finishes");
        };
        let mut rim = [0; 2];
        for face in skin.0.indices.as_chunks::<3>().0 {
            let points = [0, 1, 2].map(|k| &skin.0.corners[face[k] as usize]);
            let top = points.iter().map(|c| c.at[1]).sum::<f32>() > 0.;
            for p in points {
                if top {
                    assert!(p.at[1] >= -1e-7 && p.rough >= 0.6 && p.metal == 0.);
                    assert!(p.colour.iter().all(|&channel| channel < 0.05));
                } else {
                    assert!(p.at[1] <= 1e-7 && p.metal == 1.);
                    assert!(p.colour.iter().all(|&channel| channel > 0.5));
                }
                if p.at[1].abs() < 1e-7 {
                    assert!((p.at[0].hypot(p.at[2]) - 0.15).abs() < 1e-6);
                    rim[usize::from(top)] += 1;
                }
            }
        }
        assert!(rim.iter().all(|&count| count > 0));
    }

    #[test]
    fn the_second_crest_ring_clears_the_equator_at_rest() {
        let Scene { play, .. } = ball_into_water();
        let view = &play.seen.view;
        let rest = at(0., 0.9, 0.);
        let [x, rise, z] = play.seen.outlines[0][0].relative_to(rest);
        let height = view.middle.relative_to(rest)[1] + view.range * view.pitch.sin();
        let distance = view.range * view.pitch.cos();
        // Look down to the near side of the ring and the far side of the
        // equator. The entire reference should appear above the resting band.
        let ring = (height - rise) / (distance - x.hypot(z));
        let equator = height / (distance + 0.15);
        assert!(ring < equator, "ring {ring}, equator {equator}");
    }

    #[test]
    fn the_ball_shows_the_measured_decay_all_the_way_to_rest() {
        let Scene { world, play } = ball_into_water();
        let reference = &play.seen.graph.measured[0];
        assert!(reference.len() >= 151);
        // Raw run 1, H0 = 0.5 D. A second crest by itself conceals later reflections.
        for [time, expected] in [
            [0., 0.149368],
            [1.6, 0.0549985],
            [4., 0.0053942],
            [6., -0.0001511],
        ] {
            assert!((along(reference, time) - expected).abs() < 1e-6, "{time} s");
        }
        // The reference basin extends to 6.5 m and 4.22 m either side of the sphere.
        for [x, z] in [[6.3, 0.], [0., 4.]] {
            let sample = world.sample(at(x, 0., z));
            assert!((sample.liquid - 0.9).abs() < 1e-6, "{x}, {z}");
        }
    }

    fn tread_heights(world: &Domain) -> Vec<f32> {
        let mut texels = vec![oxel_ground::Texel::default(); 256 * 256];
        let mut heights = Vec::new();
        for tile in [[-1, -1], [-1, 0], [0, -1], [0, 0]] {
            assert!(world.imprints().read(tile, &mut texels));
            heights.extend(texels.iter().map(|v| v.height()));
        }
        heights
    }

    #[test]
    fn the_tyre_and_carved_pad_leave_distinct_prints() {
        let Scene { world, .. } = print_under_snow();
        // A line down a continuous rib can miss every groove.
        let tyre = (-6..=6)
            .map(|i| prints::rise(&world, -0.3 + f64::from(i) * 0.018, 0.249))
            .fold(0., f64::max);
        assert!(tyre > 0.001, "tyre relief {tyre} m");
        // The second tool has a 20 mm central groove, with flat land
        // 80 mm either side. The pressed ridge keeps over half its height.
        let [left, top, right] = [-0.08, 0., 0.08].map(|z| world.imprints().relief(at(0.3, 0., z)));
        assert!(
            top - left.max(right) > 0.010,
            "carved pad profile in metres: {left}, {top}, {right}"
        );
    }

    /// A track cut into old snow is itself a packed snow surface. In
    /// still air, adding the same depth everywhere preserves that profile.
    #[test]
    fn fresh_snow_preserves_a_track_pressed_into_old_snow() {
        let mut bed = Print::new(|_: [f64; 2]| Column {
            snow_depth: 0.25,
            snow_density: 150.,
            snow_grain_mm: 0.3,
            ..Column::default()
        });
        bed.press(0.);
        let profile = |world: &Domain| {
            (-4..=4)
                .map(|k| world.sample(at(f64::from(k) * CELL, 0., 0.)).height)
                .collect::<Vec<_>>()
        };
        let first = profile(&bed.world);
        assert!(first[4] < first[0] - 0.01, "no rut in {first:?}");
        let tread = tread_heights(&bed.world);
        assert!(tread.iter().any(|&y| y.abs() > 0.001));
        let mut last = 0.;
        for depth in [0.05, 0.10, 0.20] {
            bed.pour(depth - last, Material::Snow);
            last = depth;
            let now = profile(&bed.world);
            for (a, b) in first.iter().zip(&now) {
                assert!(
                    (b - depth - a).abs() < 0.001,
                    "floor {first:?}, after {depth} m: {now:?}"
                );
            }
            assert!(
                tread_heights(&bed.world) == tread,
                "buried tread changed under {depth} m"
            );
        }
    }

    #[test]
    fn snowfall_leaves_the_packed_floor_and_buried_tread_in_place() {
        let Scene {
            mut world,
            mut play,
        } = print_under_snow();
        let bed = |world: &Domain| {
            (-5..5)
                .flat_map(|x| (-5..5).map(move |z| world.physics_cell([x, z]).layer.height()))
                .collect::<Vec<_>>()
        };
        let first = bed(&world);
        let datum = play.seen.outlines.clone();
        let packed = world.sample(at(-0.3, 0., 0.)).height;
        for frame in &datum {
            let ys: Vec<_> = frame
                .iter()
                .map(|p| p.relative_to(Location::ZERO)[1])
                .collect();
            assert_eq!(
                ys,
                [0., packed, packed, 0.],
                "datum needs two feet on the apron"
            );
        }
        let tread = tread_heights(&world);
        assert!(tread.iter().any(|&y| y.abs() > 0.001));
        assert!(first.iter().any(|&y| y < 0.297));
        for depth in [0.05, 0.10, 0.20, 0.] {
            let until = if depth > 0. {
                1. + depth * 6. / 0.255
            } else {
                play.seen.lasts
            };
            while play.seen.time < until - 1e-9 {
                let dt = (until - play.seen.time).min(1. / 60.);
                assert!(play.step(&mut world, dt));
            }
            let worst = first
                .iter()
                .zip(bed(&world))
                .map(|(a, b)| (a - b).abs())
                .fold(0., f64::max);
            assert!(worst < 1e-5, "soil moved {worst} m under {depth} m");
            assert_eq!(play.seen.outlines, datum, "the soil datum moved");
            assert!(
                tread_heights(&world) == tread,
                "tread changed under {depth} m"
            );
            for x in [-0.3, 0., 0.3] {
                let now = world.sample(at(x, 0., 0.)).snow;
                assert!(
                    (now - depth).abs() < 0.0005,
                    "{now} m instead of {depth} at x = {x}"
                );
            }
            let apron = world.physics_cell([5, 0]).env.snow_depth;
            assert!(apron < 1e-6, "{apron} m of snow spilled outside the box");
        }
    }

    /// Two pads print there, and the second once printed what the first had.
    #[test]
    fn the_ridge_sinks_into_the_snow_as_in_its_rig_and_comes_back() {
        let Scene {
            mut world,
            mut play,
        } = print_under_snow();
        let bare = prints::rise(&world, 0.3, 0.249);
        while play.step(&mut world, 1. / 60.) {}
        let [snow, left] = *play.seen.graph.ours.last().unwrap();
        // Same reading and 5 mm uncertainty on a 77 mm ridge as the
        // independent 249 mm row of prints/ridges-under-snowfall.
        assert!(
            (snow - 255.).abs() < 1e-6 && (left - 19.5 / 77.).abs() < 5. / 77.,
            "{left} under {snow} mm"
        );
        assert!(
            prints::rise(&world, 0.3, 0.249) > 0.97 * bare,
            "the ridge did not come back"
        );
    }
}
