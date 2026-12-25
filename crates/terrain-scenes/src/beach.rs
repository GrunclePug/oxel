//! Waves on a beach in the ground itself, with its tiles and its bodies: the tank of
//! Ting and Kirby 1994, 2.8 times as large, so that its 14 cm cells match the 5 cm
//! spacing of the laboratory tank. Their beach was smooth. On sand, where the bed
//! takes more from them, waves stand highest 1.4 m of theirs further up.
use crate::scene::{Body, Form, Graph, Scene, Stand, View};
use std::f64::consts::TAU;
use terrain::{CELL, Column, Domain, Location, systems::Slot};
use terrain_bodies::{Bodies, Pose, Shape, Solid};
use terrain_hydro::flow::Place;
use terrain_sea::{
    airy::Cnoidal,
    rim::{self, Rim},
};

/// Metres here for one of theirs. Time goes with its root.
pub const SCALE: f64 = CELL / 0.05;
pub const DEEP: f64 = 0.4 * SCALE;
pub const SLOPE: f64 = 1. / 35.;
pub const HIGH: f64 = 0.125 * SCALE;
pub const SIDE: i128 = 16;
/// Tiles across, and cells along X where the slope begins and where the tank ends.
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
        Stand::new(ground, corners, -DEEP - 0.6).rims(0.45, [[true; 2]; 2]),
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
        let rises = (time / (2. * period())).min(1.);
        let outside = rim.meet(water, CELL, dt, |i| {
            let [level, speed] = wave.at(at[i], time);
            [rises * level, 0., rises * speed]
        });
        -outside.water
    });
    world
}
/// Level of the water and depth of it `i` cells from the sea, beside the crate.
pub fn level(world: &Domain, i: i128) -> [f64; 2] {
    let s = world.sample(Location::new(-1.9, 0., (i as f64 + 0.5) * CELL));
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
/// The cell at `x` metres of theirs, which they count from 0.7 m behind the foot.
pub fn cell(x: f64) -> usize {
    FOOT as usize + ((x + 0.7) / 0.05) as usize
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
    let mut world = beach(true);
    let (bodies, load) = freight(&mut world);
    let show = move |world: &Domain| {
        let Pose { at, turn } = bodies.pose(world, load).expect("a crate");
        vec![Body {
            form: Form::Block { half: CRATE },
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
    let (mut ends, mut last) = (Ends::new(), Ends::new());
    let mut wave = 0.;
    let mut scene = Scene::new(
        world,
        "Waves break on a beach of sand and take a crate along. The frames are as high as the waves were on the smooth beach of a tank.",
        120.,
        View {
            middle: Location::new(0., 0., cell(8.) as f64 * CELL),
            range: 17.,
            yaw: -1.2,
            pitch: 0.45,
        },
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            seen.bodies = show(world);
            ends.see(world);
            if (seen.time / period()).floor() > wave {
                wave += 1.;
                last = std::mem::take(&mut ends);
                seen.graph.ours = (cell(0.)..cell(13.))
                    .step_by(4)
                    .map(|i| [along((i as f64 - cell(0.) as f64) * 0.05), last.high(i)])
                    .collect();
            }
            if wave > 0. {
                let frame = |[x, high]: [f64; 2]| {
                    let (low, z) = (last.0[cell(x)][1], (cell(x) as f64 + 0.5) * CELL);
                    let side = 0.5 * (WIDE * SIDE) as f64 * CELL - 0.05;
                    let corner = |a: f64, h: f64| Location::new(a * side, low + h, z);
                    vec![
                        corner(-1., 0.),
                        corner(-1., high * SCALE),
                        corner(1., high * SCALE),
                        corner(1., 0.),
                    ]
                };
                seen.outlines = GAUGES.map(frame).to_vec();
            }
        },
    );
    scene.play.seen.bodies = first;
    scene
}
