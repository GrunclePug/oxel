//! Waves on a beach in the ground itself, with its tiles and its bodies: the tank of
//! Ting and Kirby 1994, 2.8 times as large, so that its 14 cm cells match the 5 cm
//! spacing of the laboratory tank. Their beach was smooth. On sand, where the bed
//! takes more from them, waves stand highest 1.4 m of theirs further up.
use crate::{
    scene::{Body, Graph, Meadow, Scene, Stand, View},
    skin,
};
use glam::DVec3;
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_bolts::mesh;
use oxel_ground::{CELL, Column, Domain, Location, systems::Slot};
use oxel_hydro::flow::Place;
use oxel_sea::{
    airy::Cnoidal,
    rim::{self, Rim},
};
use std::f64::consts::TAU;

/// Metres here for one of theirs. Time goes with its root.
pub const SCALE: f64 = CELL / 0.05;
pub const DEEP: f64 = 0.4 * SCALE;
pub const SLOPE: f64 = 1. / 35.;
pub const HIGH: f64 = 0.125 * SCALE;
pub const SIDE: i128 = 16;
/// Tiles across, and cells along Z where the slope begins and where the tank ends.
pub const WIDE: i128 = 2;
pub const FOOT: i128 = 128;
pub const LONG: i128 = 33 * SIDE;
pub fn period() -> f64 {
    2. * SCALE.sqrt()
}
pub fn bed(along: f64) -> f64 {
    ((along - FOOT as f64 * CELL).max(0.)) * SLOPE - DEEP
}
/// The waves run along +Z.
pub fn beach(sand: bool) -> Domain {
    beach_with_rims(sand, [[true; 2]; 2], 2.)
}
fn beach_with_rims(sand: bool, rims: [[bool; 2]; 2], ramp_periods: f64) -> Domain {
    let half = 0.5 * (WIDE * SIDE) as f64 * CELL;
    let corners = [[-half, 0.], [half, LONG as f64 * CELL]];
    let (asphalt, sand) = if sand { (0., 0.4) } else { (1., 0.) };
    let ground = move |[_, z]: [f64; 2]| Column {
        height: bed(z),
        asphalt,
        soil: [0., sand, 0., 0.],
        water_level: Some(0.),
        moisture: 0.3,
        ..Column::default()
    };
    let mut world = Domain::new_box(
        Stand::new(ground, corners, -DEEP - 0.6).rims(0.45, rims),
        corners,
    );
    // The band where the tank meets its sea, one wave long.
    let wave = Cnoidal::new(DEEP, HIGH, period());
    let band = [wave.length, 4. * TAU / period()];
    let (mut rim, mut at) = (Rim::default(), vec![]);
    for key in (0..(wave.length / (16. * CELL)).ceil() as i128)
        .flat_map(|z| (-WIDE / 2..WIDE / 2).map(move |x| [x, z]))
    {
        let along = move |i: usize| ((key[1] * SIDE + (i as i128 / SIDE)) as f64 + 0.5) * CELL;
        let strong = |i: usize| rim::strength(along(i), CELL, band);
        let cells = (0..(SIDE * SIDE) as usize)
            .map(|i| (i, strong(i)))
            .filter(|c| c.1 > 0.);
        at.extend(cells.clone().map(|c| along(c.0)));
        rim.lead(Place { level: 0, key }, cells);
    }
    world.open_to_sea(move |water, dt| {
        let time = water.now().seconds();
        let rises = (time / (ramp_periods * period())).min(1.);
        let outside = rim.meet(water, CELL, dt, |i| {
            let [level, speed] = wave.at(at[i], time);
            [rises * level, 0., rises * speed]
        });
        -outside.water
    });
    world
}
/// Level and depth beside the crate at the face `i` cells from the sea.
/// All four gauges fall on faces. Sample there each tick, before taking
/// extremes, since a crest reaches the two cell centres at different times.
pub fn level(world: &Domain, i: i128) -> [f64; 2] {
    let s = world.sample(Location::new(-1.9, 0., i as f64 * CELL));
    [s.height + s.liquid, s.liquid]
}
/// Highest and lowest level by cell.
pub struct Ends(pub Vec<[f64; 2]>);
impl Default for Ends {
    fn default() -> Self {
        Self::new()
    }
}
impl Ends {
    pub fn new() -> Self {
        Self(vec![[f64::MIN, f64::MAX]; LONG as usize])
    }
    pub fn see(&mut self, world: &Domain) {
        for (i, [top, low]) in self.0.iter_mut().enumerate() {
            let [now, _] = level(world, i as i128);
            (*top, *low) = (top.max(now), low.min(now));
        }
    }
    /// From trough to crest.
    pub fn high(&self, i: usize) -> f64 {
        self.0[i][0] - self.0[i][1]
    }
}
/// Metres from the foot of the slope to the datum of the gauges.
const DATUM: f64 = 0.7;
/// Nearest face at `x` metres in the laboratory tank. Truncating 8.7 / 0.05
/// puts the 8 m gauge one cell too early.
pub fn cell(x: f64) -> usize {
    FOOT as usize + ((x + DATUM) / 0.05).round() as usize
}
/// Distance of that face from the datum, in laboratory metres.
pub fn station(i: usize) -> f64 {
    (i as f64 - FOOT as f64) * 0.05 - DATUM
}
/// Where they measured, and how high the waves stood there, m of theirs.
pub const GAUGES: [[f64; 2]; 4] = [[8., 0.094], [9., 0.0757], [10., 0.0572], [11., 0.0395]];
pub const CRATE: [f64; 3] = [0.4, 0.3, 0.4];
pub const DENSE: f64 = 400.;
pub fn freight(world: &mut Domain) -> (Bodies, Slot) {
    let bodies = Bodies::join(world);
    let at = Location::new(0., 0.05, cell(4.) as f64 * CELL);
    let load = bodies.add(world, Solid::new(Shape::cuboid(CRATE), DENSE), Pose::at(at));
    (bodies, load)
}
/// The same for someone who watches.
pub fn surf() -> Scene {
    // Camera sits on the +X side (yaw = -1.3), so leave out the +X rim.
    // Short ramp gets full waves to the gauges sooner without slowing startup.
    let mut world = beach_with_rims(true, [[true, true], [false, true]], 0.5);
    let (bodies, load) = freight(&mut world);
    let mut crate_shape = mesh::Shape::default();
    crate_shape.block(
        DVec3::ZERO,
        DVec3::from_array(CRATE),
        0.03,
        mesh::look([0.46, 0.29, 0.14], 0.78, 0.),
    );
    let crate_skin = skin(&crate_shape, 1.);
    let show = move |world: &Domain| {
        let Pose { at, turn } = bodies.pose(world, load).expect("a crate");
        vec![Body {
            form: crate_skin.clone(),
            at,
            turn,
        }]
    };
    let first = show(&world);
    let along = |x: f64| x * SCALE;
    let graph = Graph {
        axes: ["metres up the beach", "metres from trough to crest"],
        measured: vec![GAUGES.map(|m| m.map(along)).to_vec()],
        ours: vec![],
    };
    let side = 0.5 * (WIDE * SIDE) as f64 * CELL - 0.05;
    let gauge_frames = move |lows: &[f64; 4]| {
        GAUGES
            .iter()
            .zip(lows)
            .map(|(&[x, high], &low)| {
                let z = cell(x) as f64 * CELL;
                let corner = |a: f64, h: f64| Location::new(a * side, low + h, z);
                vec![
                    corner(-1., 0.),
                    corner(-1., high * SCALE),
                    corner(1., high * SCALE),
                    corner(1., 0.),
                ]
            })
            .collect::<Vec<_>>()
    };
    let first_outlines = gauge_frames(&[0.; 4]);
    let mut ends = Ends::new();
    let mut wave = 0.;
    let mut last_live = 0.;
    let sample_curve = move |e: &Ends| -> Vec<[f64; 2]> {
        (cell(0.)..cell(13.))
            .step_by(4)
            .map(|i| [along(station(i)), e.high(i)])
            .collect()
    };
    let mut scene = Scene::new(
        world,
        "Waves roll down the tank and break on sand, carrying a crate along; the first crests reach the frames after ~15 s. Frames show smooth-beach heights.",
        120.,
        View {
            middle: Location::new(0., 0.1, cell(7.5) as f64 * CELL),
            range: 20.,
            yaw: -1.3,
            pitch: 0.38,
        },
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            seen.bodies = show(world);
            ends.see(world);
            if (seen.time / period()).floor() > wave {
                wave += 1.;
                let last = std::mem::take(&mut ends);
                seen.graph.ours = sample_curve(&last);
                let lows = GAUGES.map(|[x, _]| last.0[cell(x)][1]);
                seen.outlines = gauge_frames(&lows);
                last_live = seen.time;
            } else if wave < 5. && seen.time - last_live >= 0.5 {
                // Show the incoming wave front advancing during early periods.
                last_live = seen.time;
                seen.graph.ours = sample_curve(&ends);
            }
        },
    )
    .cite("Ting & Kirby 1994 (2.81× Froude)")
    .x_bounds(Some(0.), Some(36.5))
    .y_bounds(Some(0.), Some(0.45))
    .meadow(Meadow::around(
        [
            [-0.5 * (WIDE * SIDE) as f64 * CELL, 0.],
            [0.5 * (WIDE * SIDE) as f64 * CELL, LONG as f64 * CELL],
        ],
        -DEEP - 0.6,
    ));
    scene.play.seen.bodies = first;
    scene.play.seen.outlines = first_outlines;
    scene
}

#[test]
fn the_frames_and_the_gauges_agree_on_distance() {
    for [x, _] in GAUGES {
        let z = cell(x) as f64 * CELL;
        let start = FOOT as f64 * CELL;
        assert!(((z - start) / SCALE - 0.7 - x).abs() < 1e-12);
        assert!((station(cell(x)) - x).abs() < 1e-12);
    }
}
