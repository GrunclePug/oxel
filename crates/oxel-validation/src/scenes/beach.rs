//! Ting and Kirby's 1994 flume at 2.8125 times the laboratory scale.
//! A 14 cm cell here represents 5 cm there. The hall puts a smooth,
//! instrumented lane beside a separate sand lane with a floating crate.
use crate::scenes::{
    scene::{Body, Graph, Meadow, Scene, Stand, View},
    skin,
};
use glam::DVec3;
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_bodies::bolts::mesh;
use oxel_ground::{CELL, Column, Domain, Location, systems::Slot};
use oxel_hydro::flow::Place;
use oxel_hydro::sea::{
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
    beach_with_rims(
        if sand { Floor::Sand } else { Floor::Smooth },
        [[true; 2]; 2],
        2.,
    )
}

// In the hall the smooth flume is twelve cells (0.60 m in the lab)
// across. Keep its gauges clear of the floating crate and mobile sand.
const WALL: [f64; 2] = [-4. * CELL, -2. * CELL];
const CENTRE: f64 = -10. * CELL;
#[derive(Clone, Copy)]
enum Floor {
    Smooth,
    Sand,
    Both,
}
impl Floor {
    fn wall(self, x: f64) -> bool {
        matches!(self, Self::Both) && (WALL[0]..WALL[1]).contains(&x)
    }
}
fn beach_with_rims(floor: Floor, rims: [[bool; 2]; 2], ramp_periods: f64) -> Domain {
    let half = 0.5 * (WIDE * SIDE) as f64 * CELL;
    let corners = [[-half, 0.], [half, LONG as f64 * CELL]];
    let ground = move |[x, z]: [f64; 2]| {
        if floor.wall(x) {
            return Column {
                height: 0.45_f64.max(bed(z)),
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            };
        }
        let sand = match floor {
            Floor::Smooth => false,
            Floor::Sand => true,
            Floor::Both => x >= WALL[1],
        };
        Column {
            height: bed(z),
            asphalt: if sand { 0. } else { 1. },
            soil: [0., if sand { 0.4 } else { 0. }, 0., 0.],
            water_level: Some(0.),
            moisture: 0.3,
            ..Column::default()
        }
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
            .filter(|&i| !floor.wall(((key[0] * SIDE + i as i128 % SIDE) as f64 + 0.5) * CELL))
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
    crate_at(world, 0.)
}
fn crate_at(world: &mut Domain, x: f64) -> (Bodies, Slot) {
    let bodies = Bodies::join(world);
    let at = Location::new(x, 0.05, cell(4.) as f64 * CELL);
    let load = bodies.add(world, Solid::new(Shape::cuboid(CRATE), DENSE), Pose::at(at));
    (bodies, load)
}
// From 0 to just under 13 m in the experiment, every 20 cm.
// All four gauges are included. Only the plotted faces need a sample.
const STRIDE: usize = 4;
const POINTS: usize = 65;
type Section = [f64; POINTS];
fn face(j: usize) -> usize {
    cell(0.) + j * STRIDE
}
fn section(world: &Domain) -> Section {
    std::array::from_fn(|j| {
        let at = Location::new(CENTRE, 0., face(j) as f64 * CELL);
        let s = world.sample(at);
        s.height + s.liquid
    })
}

/// Ting & Kirby 1994, figs. 3 and 4. Take the wave height from the
/// phase-averaged surface. Averaging individual heights would retain
/// peaks that reach a gauge at a different phase in every wave.
struct Meter {
    previous: Section,
    phases: Vec<Section>,
    samples: usize,
}
impl Meter {
    // Their wave gauge took 100 readings a second over a 2 s wave.
    const PHASES: usize = 200;
    // Allow the leading wave to reach the end of the slope. Show each
    // complete period separately during the initial run up the beach.
    const ARRIVAL: usize = 6;

    fn new(previous: Section) -> Self {
        Self {
            previous,
            phases: vec![[0.; POINTS]; Self::PHASES],
            samples: 0,
        }
    }

    fn see(&mut self, now: Section, time: f64, dt: f64) -> Option<[Section; 2]> {
        let mut profile = None;
        let spacing = period() / Self::PHASES as f64;
        while (self.samples + 1) as f64 * spacing <= time {
            // Interpolate to the gauge clock, independently of the game clock.
            let at = (self.samples + 1) as f64 * spacing;
            let f = (1. - (time - at) / dt).clamp(0., 1.);
            let waves = (self.samples / Self::PHASES).saturating_sub(Self::ARRIVAL) + 1;
            let phase = &mut self.phases[self.samples % Self::PHASES];
            for j in 0..POINTS {
                let y = self.previous[j] + f * (now[j] - self.previous[j]);
                phase[j] += (y - phase[j]) / waves as f64;
            }
            self.samples += 1;
            if self.samples.is_multiple_of(Self::PHASES) {
                // The first sample of the next wave may fall in this
                // very same step. Publish the complete wave before it.
                let [mut low, mut high] = [self.phases[0]; 2];
                for phase in &self.phases[1..] {
                    for j in 0..POINTS {
                        low[j] = low[j].min(phase[j]);
                        high[j] = high[j].max(phase[j]);
                    }
                }
                profile = Some([low, high]);
            }
        }
        self.previous = now;
        profile
    }
}

#[test]
fn the_wave_gauge_averages_by_phase_before_it_reads_the_crest() {
    for hz in [30., 60., 144.] {
        let dt = 1. / hz;
        let mut meter = Meter::new([0.; POINTS]);
        let mut t = 0.;
        let mut heights = vec![];
        while t < (Meter::ARRIVAL + 2) as f64 * period() {
            t += dt;
            // The seventh and eighth waves have equal heights but opposite phases.
            let y = if t < (Meter::ARRIVAL + 1) as f64 * period() {
                1.
            } else {
                -1.
            } * (t * TAU / period()).sin();
            if let Some([lo, hi]) = meter.see([y; POINTS], t, dt) {
                heights.push(hi[0] - lo[0]);
            }
        }
        assert_eq!(heights.len(), Meter::ARRIVAL + 2);
        assert!((heights[Meter::ARRIVAL] - 2.).abs() < 0.002);
        assert!(heights[Meter::ARRIVAL + 1] < 0.018, "{hz} Hz, {heights:?}");
    }
}

/// The same for someone who watches.
pub fn surf() -> Scene {
    // Camera sits on the +X side (yaw = -1.3), so leave out the +X rim.
    // Short ramp gets full waves to the gauges sooner without slowing startup.
    let mut world = beach_with_rims(Floor::Both, [[true, true], [false, true]], 0.5);
    let (bodies, load) = crate_at(&mut world, 7. * CELL);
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
    let side = CENTRE.abs() + WALL[0] - 0.5 * CELL;
    let gauge_frames = move |lows: &[f64; 4]| {
        GAUGES
            .iter()
            .zip(lows)
            .map(|(&[x, high], &low)| {
                let z = cell(x) as f64 * CELL;
                let corner = |a: f64, h: f64| Location::new(CENTRE + a * side, low + h, z);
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
    let mut meter = Meter::new(section(&world));
    let mut scene = Scene::new(
        world,
        "The frames compare waves in the smooth lane. After six waves, average by phase. The crate rides in a separate lane over sand.",
        120.,
        View {
            middle: Location::new(0., 0.1, cell(7.5) as f64 * CELL),
            range: 20.,
            yaw: -1.3,
            pitch: 0.55,
        },
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            seen.bodies = show(world);
            if let Some([low, high]) = meter.see(section(world), seen.time, dt) {
                let height = |j: usize| high[j] - low[j];
                seen.graph.ours = (0..POINTS)
                    .map(|j| [along(station(face(j))), height(j)])
                    .collect();
                let index = |x| (cell(x) - cell(0.)) / STRIDE;
                let (station, gap) = GAUGES
                    .into_iter()
                    .map(|[x, measured]| (along(x), (height(index(x)) - along(measured)).abs()))
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .expect("four gauges");
                seen.gauges = Some([(station, "m"), (gap * 1000., "mm max gap")]);
                seen.outlines = gauge_frames(&GAUGES.map(|[x, _]| low[index(x)]));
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

#[test]
fn the_beach_gauges_have_a_smooth_flume_of_their_own() {
    let Scene {
        mut world,
        mut play,
    } = surf();
    let z = cell(8.) as f64 * CELL;
    let across =
        |world: &Domain, i: i32| world.sample(Location::new((f64::from(i) + 0.5) * CELL, 0., z));
    let smooth = (-16..16)
        .filter(|i| across(&world, *i).asphalt > 0.9)
        .count();
    assert!(
        (smooth as f64 * CELL / SCALE - 0.60).abs() < 1e-9,
        "the measured section needs 0.60 m of smooth floor, found {smooth} cells"
    );
    assert!(across(&world, 7).soil[1] > 0.39);
    let divider = [-4, -3];
    assert!(
        divider
            .into_iter()
            .all(|i| across(&world, i).height >= 0.44)
    );
    let seen = &play.seen;
    assert!(seen.bodies[0].at.relative_to(Location::ZERO)[0] > 0.);
    for frame in &seen.outlines {
        let a = frame[0].relative_to(Location::ZERO)[0];
        let b = frame[3].relative_to(Location::ZERO)[0];
        assert!(a < b && b <= -4. * CELL && a >= -16. * CELL);
    }
    while play.seen.time < 7. * period() {
        play.step(&mut world, 1. / 60.);
    }
    for j in [20, 100, cell(8.), cell(11.)] {
        for i in divider {
            let here = world.sample(Location::new(
                (f64::from(i) + 0.5) * CELL,
                0.,
                j as f64 * CELL,
            ));
            assert!(
                here.liquid < 1e-6,
                "water over the partition at {i}, {j}: {}",
                here.liquid
            );
        }
    }
}
