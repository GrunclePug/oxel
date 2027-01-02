//! A dam of sand in a flume that the water behind it runs over, and a raft that
//! goes with the water. The dams of Schmocker 2011 were 20 cm high and lost half
//! of that within 20 s.
use crate::scenes::{
    scene::{Body, Graph, Meadow, Scene, Stand, View},
    skin,
};
use glam::{DQuat, DVec3};
use oxel_bodies::bolts::mesh;
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_ground::{Brush, CELL, Column, Domain, Geology, Location, Tool, systems::Slot};
use std::f64::consts::FRAC_PI_2;

pub const G: f64 = 9.81;
/// Cells across the flume, m. Along it: the wall behind the inflow, the edge of the
/// pit that takes all water, and its far wall.
pub const ACROSS: f64 = 10. * CELL;
pub const ALONG: [f64; 3] = [-60. * CELL, 60. * CELL, 120. * CELL];
/// The dam: height, half of its crest, run over rise of its faces as his.
pub const HIGH: f64 = 8. * CELL;
pub const CREST: f64 = 2.5 * CELL;
pub const FACE: f64 = 2.;
pub const PIT: f64 = 4.;
/// The pool before the tap opens, and the critical depth of what the tap gives.
pub const STILL: f64 = 0.8 * HIGH;
pub const CRITICAL: f64 = 0.25 * HIGH;
/// His test 52: 20 cm of sand of 2 mm, a critical depth of 0.27 of that. Seconds
/// since the water ran over, and height of the crest over the first. Figure 5.16.
pub const HIS: [[f64; 2]; 7] = [
    [0., 1.],
    [5., 0.927],
    [10., 0.693],
    [15., 0.566],
    [20., 0.498],
    [25., 0.449],
    [50., 0.341],
];
pub const HIS_HIGH: f64 = 0.205;
/// The height that his dam would have if it were as large as this one. What runs
/// under its own weight takes the root of the size longer.
pub fn his(seconds: f64) -> f64 {
    let t = seconds / (HIGH / HIS_HIGH).sqrt();
    let k = HIS
        .iter()
        .position(|p| p[0] >= t)
        .unwrap_or(HIS.len() - 1)
        .max(1);
    let ([a, x], [b, y]) = (HIS[k - 1], HIS[k]);
    HIGH * (x + (y - x) * ((t - a) / (b - a)).clamp(0., 1.))
}
pub fn ground([_, z]: [f64; 2]) -> Column {
    let rock = Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    if z > ALONG[1] {
        return Column {
            height: -PIT,
            ..rock
        };
    }
    let sand = (HIGH - (z.abs() - CREST).max(0.) / FACE).max(0.);
    let water = (z < 0. && STILL > sand).then_some(STILL);
    Column {
        height: sand,
        soil: [0., sand, 0., 0.],
        moisture: 0.2,
        water_level: water,
        ..rock
    }
}
pub struct Flume {
    pub bodies: Bodies,
    pub raft: Slot,
}
impl Flume {
    pub fn new(ground: impl Geology + 'static) -> (Domain, Self) {
        flume_with_rims(ground, [[true; 2]; 2])
    }
    pub fn raft(&self, world: &Domain) -> [f64; 3] {
        self.bodies
            .pose(world, self.raft)
            .expect("a raft")
            .at
            .relative_to(Location::ZERO)
    }
}
fn flume_with_rims(ground: impl Geology + 'static, rims: [[bool; 2]; 2]) -> (Domain, Flume) {
    let half = 0.5 * ACROSS;
    let corners = [[-half, ALONG[0]], [half, ALONG[2]]];
    // The rims are higher than the water, for the walls of a box only stop that.
    let tank = Stand::new(ground, corners, -PIT).rims(2., rims);
    let mut world = Domain::new_box(tank, corners);
    let bodies = Bodies::join(&mut world);
    let raft = Solid::new(Shape::cuboid(RAFT), 500.);
    let raft = bodies.add(&mut world, raft, Pose::at(Location::new(0., STILL, -4.5)));
    (world, Flume { bodies, raft })
}
pub const RAFT: [f64; 3] = [0.3, 0.05, 0.4];
/// Water at the far end of the pool, m³/s.
pub fn tap(world: &mut Domain, flow: f64, dt: f64) {
    let at = Location::new(0., 0., ALONG[0] + 0.7);
    // Of a strength of one, 0.6708 m³/s arrive.
    let brush = Brush {
        tool: Tool::PourWater,
        radius: 0.6,
        strength: flow / 0.6708,
        ..Brush::default()
    };
    world.brush(at, brush, dt);
}
/// Heights of the sand and of the water on it, m.
pub fn level(world: &Domain, z: f64) -> [f64; 2] {
    let s = world.sample(Location::new(0.5 * CELL, 0., z));
    [s.height, s.height + s.liquid]
}
/// Position along the flume and height of the retreating crest, m.
pub fn crest_section(world: &Domain) -> (f64, f64) {
    (-60..60)
        .map(|i| (f64::from(i) + 0.5) * CELL)
        .map(|z| (z, level(world, z)[0]))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .expect("a flume")
}
/// The highest of the sand along the flume.
pub fn crest(world: &Domain) -> f64 {
    crest_section(world).1
}
pub fn flow() -> f64 {
    (G * CRITICAL.powi(3)).sqrt() * ACROSS
}
/// The tap runs into the pool until the water goes over the dam.
pub fn overtopped() -> Scene {
    const COMPARE: f64 = 32.;
    // Camera sits on the +X side (yaw = -1.05, 3/4 sunlit by the 165 deg sun), so leave out the +X rim.
    let (world, flume) = flume_with_rims(ground, [[true, true], [false, true]]);
    let mut log = mesh::Shape::default();
    log.lathe(
        &[
            (0., -RAFT[2]),
            (0.055, -RAFT[2]),
            (0.055, RAFT[2]),
            (0., RAFT[2]),
        ],
        16,
        mesh::look([0.33, 0.2, 0.09], 0.8, 0.),
    );
    let mut raft_shape = mesh::Shape::default();
    let along = DQuat::from_rotation_x(FRAC_PI_2);
    for i in -2..=2 {
        raft_shape.add(&log, DVec3::new(0.115 * f64::from(i), 0., 0.), along);
    }
    let raft_skin = skin(&raft_shape, 1.);
    let show = move |world: &Domain| {
        let Pose { at, turn } = flume.bodies.pose(world, flume.raft).expect("a raft");
        vec![Body {
            form: raft_skin.clone(),
            at,
            turn,
        }]
    };
    let first = show(&world);
    let mut measured: Vec<[f64; 2]> = HIS
        .iter()
        .map(|[t, _]| t * (HIGH / HIS_HIGH).sqrt())
        .filter(|t| *t < COMPARE)
        .map(|t| [t, his(t)])
        .collect();
    measured.push([COMPARE, his(COMPARE)]);
    let graph = Graph {
        axes: ["seconds since it ran over", "metres of dam"],
        measured: vec![measured],
        ours: vec![],
    };
    let crest_bar = |z: f64, height: f64| {
        let half = 0.5 * ACROSS - 0.02;
        vec![
            Location::new(-half, height, z),
            Location::new(half, height, z),
        ]
    };
    let mut over = None;
    let mut scene = Scene::new(
        world,
        "Time starts at overflow. The bar marks the scaled flume height over the retreating crest. A negative gap means the sand eroded too fast.",
        COMPARE,
        View {
            middle: Location::new(0., 0.55, 0.3),
            range: 6.8,
            yaw: -1.05,
            pitch: 0.36,
        },
        graph,
        move |world, seen, dt| {
            tap(world, flow(), dt);
            world.step_empty(dt, Location::ZERO);
            seen.bodies = show(world);
            if over.is_none()
                && world
                    .sample(Location::new(0.5 * CELL, 0., CREST + 0.3))
                    .liquid
                    > 0.01
            {
                over = Some(seen.time);
                seen.lasts = seen.time + COMPARE;
            }
            let (z, height) = crest_section(world);
            let since = over.map_or(0., |t| (seen.time - t).min(COMPARE));
            seen.outlines = vec![crest_bar(z, his(since))];
            if over.is_some() {
                seen.graph.record([since, height], 0.1, since >= COMPARE - 1e-6);
            }
        },
    )
    .cite("Schmocker 2011, test 52 (5.49×)")
    .legend("scaled flume", "crest")
    .x_bounds(Some(0.), Some(COMPARE))
    .y_bounds(Some(0.), Some(1.2))
    .meadow(Meadow::around(
        [[-0.5 * ACROSS, ALONG[0]], [0.5 * ACROSS, ALONG[2]]],
        -PIT,
    ));
    scene.play.seen.bodies = first;
    scene.play.seen.outlines = vec![crest_bar(crest_section(&scene.world).0, his(0.))];
    scene
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_breach_rate_depends_on_the_flow_and_not_the_frame_clock() {
        let at_rate = |hz: f64| {
            let Scene {
                mut world,
                mut play,
            } = overtopped();
            while play.step(&mut world, 1. / hz) {}
            [10., 20., 32.].map(|seconds| {
                play.seen
                    .graph
                    .ours
                    .iter()
                    .min_by(|a, b| (a[0] - seconds).abs().total_cmp(&(b[0] - seconds).abs()))
                    .unwrap()[1]
            })
        };
        let heights = [30., 60., 144.].map(at_rate);
        println!("crest at 10, 20, 32 s, at 30, 60, 144 Hz: {heights:.5?}");
        for i in 0..3 {
            let h = heights.map(|row| row[i]);
            let range = h.into_iter().fold(f64::NEG_INFINITY, f64::max)
                - h.into_iter().fold(f64::INFINITY, f64::min);
            // Less than half a cell of uncertainty along either 1:2 face.
            assert!(range < 0.5 * CELL / FACE, "spread {range} m in {h:?}");
        }
    }

    #[test]
    fn dam_comparison_starts_at_overflow_and_follows_the_crest() {
        let Scene {
            mut world,
            mut play,
        } = overtopped();
        while play.step(&mut world, 1. / 60.) {}
        let graph = &play.seen.graph;
        let [time, y] = *graph.ours.last().unwrap();
        assert_eq!(graph.ours.first().unwrap()[0], 0.);
        assert!(
            (time - graph.measured[0].last().unwrap()[0]).abs() < 1e-6,
            "{time}"
        );
        let (z, actual) = crest_section(&world);
        assert_eq!(y, actual);
        for p in &play.seen.outlines[0] {
            let [_, height, along] = p.relative_to(Location::ZERO);
            assert!((along - z).abs() < 1e-6 && (height - his(time)).abs() < 1e-6);
        }
    }
}
