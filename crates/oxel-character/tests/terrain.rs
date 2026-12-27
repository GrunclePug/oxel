//! Terrain streamed into physics: a scripted run over the
//! trek test world, across chunk boundaries on its slopes, into its valley
//! lake and back out, with chunks loaded on demand, heightfield
//! colliders and water bodies following them, and dumps that replay
//! exactly whatever the loader's timing.

use std::error::Error;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use oxel_character::{Gaits, Stride, Stroke, Swimmer, Swims, Walker, WaterMode};
use oxel_core::{ChunkCoord, ChunkSource, ChunkView};
use oxel_core::glam::{DVec2, DVec3};
use oxel_core::{
    Action, Dump, DumpError, EntityKey, Game, InputFrame, InputScript, Sim, SimRunner, Snapshot,
    libm,
};
use oxel_terrain::stream::water;
use oxel_terrain::{
    COLLISION_RADIUS, Recipe, TerrainChunk, TerrainSource, World, required_around,
};
use oxel_physics::{Capsule, Heightfield, HitFilter, Physics};
use oxel_water::Water;
use serde::{Deserialize, Serialize};

const TREK: &str = include_str!("../../oxel-landscape/recipes/trek.ron");

fn world() -> &'static Arc<World> {
    static W: OnceLock<Arc<World>> = OnceLock::new();
    W.get_or_init(|| Arc::new(World::generate(&Recipe::parse(TREK).expect("parses"), 4)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Act {
    Go,
}

impl Action for Act {
    const ALL: &'static [Self] = &[Act::Go];
    fn index(self) -> u32 {
        self as u32
    }
}

const BODY: Capsule = Capsule {
    radius: 0.3,
    height: 1.8,
};

/// The run, on the trek world: zigzagging down the slopes east of the
/// valley lake over chunk boundaries (x = 640 and 704, z = 128 and 192),
/// into the lake (level 84.3 m, 22 m deep) to swim, and back out up the
/// slope to a shelf above the shore. (The start's slope is locally steeper
/// than 45 degrees: she walks down it but can't climb back.)
const ROUTE: [(f64, f64); 8] = [
    (680.0, 150.0),
    (720.0, 200.0),
    (660.0, 230.0),
    (600.0, 200.0),
    (540.0, 200.0),
    (650.0, 160.0),
    (690.0, 150.0),
    (712.0, 196.0),
];
const START: (f64, f64) = (730.0, 110.0);

/// The source both runs use, with a load delay that varies by chunk in the
/// slow run, so chunks arrive at different times.
struct Timed {
    terrain: TerrainSource,
    slow: bool,
}

impl ChunkSource<TerrainChunk> for Timed {
    fn load(&mut self, c: ChunkCoord) -> Result<TerrainChunk, Box<dyn Error + Send + Sync>> {
        if self.slow {
            let ms = (c.ijh()[0] * 7 + c.ijh()[1] * 3).rem_euclid(5);
            std::thread::sleep(Duration::from_millis(u64::try_from(ms).expect("0 to 4")));
        }
        self.terrain.load(c)
    }
}

static SLOW: AtomicBool = AtomicBool::new(false);

fn slow() -> bool {
    SLOW.load(Ordering::SeqCst)
}

struct Trek {
    physics: Physics,
    water: Water,
    next: usize,
}

fn feet_of(sim: &Sim) -> DVec3 {
    let mut q = sim.world.query::<&Swimmer>();
    q.iter()
        .next()
        .map(|s| s.walker.body.feet)
        .expect("one swimmer")
}

impl Trek {
    /// Matches the colliders and water to the chunks required around `feet`.
    fn follow(&mut self, view: &ChunkView<'_, TerrainChunk>, feet: DVec3) -> anyhow::Result<()> {
        let coords = required_around(&[feet], COLLISION_RADIUS);
        self.physics.follow(feet);
        self.physics.sync_terrain(coords.iter().filter_map(|&c| {
            view.get(c).map(|t| {
                (
                    c,
                    Heightfield {
                        side: t.chunk.side,
                        heights: &t.chunk.heights,
                    },
                )
            })
        }))?;
        self.water = water(view, &coords);
        Ok(())
    }
}

fn start_feet() -> DVec3 {
    DVec3::new(START.0, world().height_at(START.0, START.1) + 0.05, START.1)
}

impl Game for Trek {
    type Action = Act;
    type Chunk = TerrainChunk;

    fn chunk_source() -> Box<dyn ChunkSource<TerrainChunk>> {
        Box::new(Timed {
            terrain: TerrainSource::new(Arc::clone(world())),
            slow: slow(),
        })
    }

    fn start_chunks() -> Vec<ChunkCoord> {
        required_around(&[start_feet()], COLLISION_RADIUS)
    }

    fn new(sim: &mut Sim, view: &ChunkView<'_, TerrainChunk>) -> anyhow::Result<Self> {
        let walker = Walker::new(BODY, start_feet(), 0.0, 0.0, 100.0);
        sim.spawn((Swimmer::new(walker, &Swims::default()),));
        let mut trek = Self {
            physics: Physics::with_floating_origin(),
            water: Water::new(),
            next: 0,
        };
        trek.follow(view, start_feet())?;
        Ok(trek)
    }

    fn required_chunks(&self, sim: &Sim, out: &mut Vec<ChunkCoord>) {
        out.extend(required_around(&[feet_of(sim)], COLLISION_RADIUS));
    }

    fn tick(
        &mut self,
        sim: &mut Sim,
        view: &ChunkView<'_, TerrainChunk>,
        input: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        self.follow(view, feet_of(sim))?;
        for (_, swimmer) in sim.world.query_mut::<(&EntityKey, &mut Swimmer)>() {
            let feet = swimmer.walker.body.feet;
            let flat = DVec2::new(feet.x, feet.z);
            if let Some(&(x, z)) = ROUTE.get(self.next)
                && flat.distance(DVec2::new(x, z)) < 2.0
            {
                self.next += 1;
            }
            let mut stride = Stride::default();
            if let Some(&(x, z)) = ROUTE.get(self.next) {
                let d = DVec2::new(x, z) - flat;
                let turn = libm::atan2(-d.x, -d.y) - swimmer.walker.rig.yaw();
                stride.look = [libm::atan2(libm::sin(turn), libm::cos(turn)), 0.0];
                stride.forward = input.held(Act::Go);
            }
            let stroke = Stroke {
                stride,
                ascend: false,
                descend: false,
                dive: false,
            };
            swimmer.step(
                &mut self.physics,
                &self.water,
                &stroke,
                &Gaits::default(),
                &Swims::default(),
                0.2,
            );
        }
        self.physics.step();
        Ok(())
    }

    fn extract(&self, _: &Sim, _: &mut Snapshot) {}

    fn dump(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        out.resource("next", &self.next)?;
        let colliders = oxel_core::scene::dump_positions(self.physics.terrain_chunks());
        out.resource("terrain", &colliders)?;
        out.resource("water_bodies", &self.water.bodies.len())?;
        out.component::<Swimmer>(sim, "Swimmer")
    }
}

const TICKS: u32 = 14400;

/// What a run did, tick by tick.
struct Run {
    dumps: Vec<String>,
    feet: Vec<DVec3>,
    modes: Vec<WaterMode>,
    grounded: Vec<bool>,
    surfaces: Vec<Option<f64>>,
    /// The terrain collider's height and normal under her feet.
    collider: Vec<Option<(f64, DVec3)>>,
    next: usize,
}

fn play(slow_loads: bool) -> Run {
    SLOW.store(slow_loads, Ordering::SeqCst);
    let script = format!(
        "InputScript(seed: 5, ticks: {TICKS}, segments: [(from: 0, to: {}, hold: [Go])])",
        TICKS - 1
    );
    let script: InputScript<Act> = InputScript::parse(&script).expect("script parses");
    let frames = script.compile().expect("compiles");
    let mut runner = SimRunner::<Trek>::new(script.seed).expect("trek builds");
    let mut run = Run {
        dumps: Vec::new(),
        feet: Vec::new(),
        modes: Vec::new(),
        grounded: Vec::new(),
        surfaces: Vec::new(),
        collider: Vec::new(),
        next: 0,
    };
    for (i, frame) in frames.iter().enumerate() {
        if slow_loads && i % 7 == 0 {
            // Render-side wants arrive in their own order and are evicted
            // again: the simulation must not see them.
            let far: Vec<ChunkCoord> = (0..3)
                .map(|k| oxel_core::scene::address(20 - k, 0, -5 + k))
                .collect();
            runner.chunks_mut().want(&far).expect("wants");
        }
        runner.step(frame).expect("trek ticks");
        // Drop what the tick no longer requires, as a renderer would.
        runner.chunks_mut().evict(&[]);
        run.dumps.push(runner.dump().expect("trek dumps"));
        let mut q = runner.sim.world.query::<&Swimmer>();
        let s = q.iter().next().expect("one swimmer");
        let feet = s.walker.body.feet;
        run.feet.push(feet);
        run.modes.push(s.mode);
        run.grounded.push(s.walker.body.grounded);
        drop(q);
        run.surfaces.push(
            runner
                .game
                .water
                .at(feet + DVec3::Y * 0.01)
                .map(|w| w.surface),
        );
        // The collider's surface under her: the chunk heightfield's triangles.
        let only_world = HitFilter {
            world: true,
            characters: false,
            exclude: None,
        };
        let down = runner
            .game
            .physics
            .ray_cast(feet + DVec3::Y * 5.0, -DVec3::Y, 50.0, only_world);
        run.collider.push(down.map(|h| (h.point.y, h.normal)));
    }
    run.next = runner.game.next;
    run
}

fn runs() -> &'static (Run, Run) {
    static R: OnceLock<(Run, Run)> = OnceLock::new();
    R.get_or_init(|| (play(false), play(true)))
}

#[test]
fn the_run_replays_identically_whatever_the_load_timing() {
    let (a, b) = runs();
    assert_eq!(a.dumps.len(), b.dumps.len());
    for (i, (x, y)) in a.dumps.iter().zip(&b.dumps).enumerate() {
        assert_eq!(x, y, "dumps differ at tick {}", i + 1);
    }
}

#[test]
fn the_walker_stays_on_the_ground_across_chunk_boundaries() {
    let (a, _) = runs();
    let w = world();
    assert_eq!(
        a.next,
        ROUTE.len(),
        "the route wasn't finished: stopped at {:?}",
        a.feet.last()
    );
    let mut crossings = 0;
    let mut worst: f64 = 0.0;
    let mut steepest: f64 = 0.0;
    let mut worst_generator: f64 = 0.0;
    for (i, &feet) in a.feet.iter().enumerate() {
        let tick = i + 1;
        // The collider is the chunk's samples triangulated; the generator's
        // height is bilinear between its cells, so the two differ a little.
        let (ground, normal) =
            a.collider[i].unwrap_or_else(|| panic!("tick {tick}: no ground under {feet}"));
        // On a slope the capsule's round bottom touches the ground uphill of
        // its centre, so its lowest point stands r (1 / cos - 1) above the
        // ground under it.
        let rest = BODY.radius * (1.0 / normal.y - 1.0);
        let generated = w.height_at(feet.x, feet.z);
        // Never under the ground, swimming or not.
        assert!(
            feet.y > ground - 0.01,
            "tick {tick}: feet {feet} under the collider {ground}"
        );
        let on_land = matches!(a.modes[i], WaterMode::Walking | WaterMode::Wading);
        if on_land {
            assert!(a.grounded[i], "tick {tick}: in the air at {feet}");
            let off = feet.y - ground - rest;
            worst = worst.max(off.abs());
            assert!(
                off.abs() < 0.1,
                "tick {tick}: feet {feet} are {off} m off resting on the collider"
            );
            // Looser: bilinear and triangulated surfaces part on curved ground.
            let off = feet.y - generated;
            worst_generator = worst_generator.max(off.abs());
            assert!(
                off.abs() < 0.3,
                "tick {tick}: feet {feet} are {off} m off the generated height"
            );
        }
        if i > 0 {
            let (p, q) = (a.feet[i - 1], feet);
            let (cp, cq) = (
                oxel_core::scene::containing(p),
                oxel_core::scene::containing(q),
            );
            if on_land && (cp.map(ChunkCoord::surface) != cq.map(ChunkCoord::surface)) {
                crossings += 1;
                let grade = (q.y - p.y).abs() / DVec2::new(q.x - p.x, q.z - p.z).length();
                steepest = steepest.max(grade);
            }
        }
    }
    println!(
        "{crossings} chunk boundaries crossed on land, worst height off the collider {worst:.4} m, \
         off the generator {worst_generator:.4} m, steepest crossing grade {steepest:.2}"
    );
    assert!(crossings >= 6, "{crossings}");
}

#[test]
fn walking_into_the_valley_lake_swims_at_its_level() {
    let (a, _) = runs();
    let w = world();
    let level = w
        .lakes
        .iter()
        .map(|l| f64::from(l.level))
        .find(|&l| l < 100.0)
        .expect("the valley lake");
    let first = a
        .modes
        .iter()
        .position(|&m| m == WaterMode::Swimming)
        .expect("she swims");
    assert_eq!(a.surfaces[first], Some(level), "tick {}", first + 1);
    // Afloat a second later: feet at the float depth below the lake's surface.
    let settled = first + 60;
    assert_eq!(a.modes[settled], WaterMode::Swimming);
    let depth = level - a.feet[settled].y;
    assert!((depth - Swims::default().float).abs() < 0.1, "{depth}");
    // And out again: the run ends walking, dry, on the flank.
    assert_eq!(*a.modes.last().expect("ticks"), WaterMode::Walking);
    println!("swimming from tick {} at the lake level {level}", first + 1);
}

/// Measure release performance on the 16 km island.
/// `cargo test --release -p oxel-character --features swim --test terrain -- --ignored --nocapture`.
#[test]
#[ignore = "a release-mode measurement"]
#[expect(
    clippy::disallowed_methods,
    reason = "a timing measurement, not simulation"
)]
fn isle_chunk_and_collider_timings() {
    use std::time::Instant;
    let recipe =
        Recipe::parse(include_str!("../../oxel-landscape/recipes/isle.ron")).expect("parses");
    let t = Instant::now();
    let world = World::generate(&recipe, oxel_terrain::default_threads());
    println!("isle generated in {:.2} s", t.elapsed().as_secs_f64());
    // A 16 x 16 block over the interior plain and the range, and one around
    // the big lake's outlet at (-264, 4120), down to the coast.
    let coords: Vec<(i32, i32)> = (-8..8)
        .flat_map(|z| (-8..8).map(move |x| (x, z)))
        .chain((52..68).flat_map(|z| (-12..4).map(move |x| (x, z))))
        .collect();
    let mut build = Vec::new();
    let mut collide = Vec::new();
    let mut pools = 0;
    let mut physics = Physics::new();
    for &(x, z) in &coords {
        let t = Instant::now();
        let chunk = TerrainChunk::build(&world, x, z);
        build.push(t.elapsed().as_secs_f64() * 1e3);
        pools += chunk.pools.len();
        let field = Heightfield {
            side: chunk.chunk.side,
            heights: &chunk.chunk.heights,
        };
        let t = Instant::now();
        physics
            .add_terrain(oxel_core::scene::address(x, 0, z), field)
            .expect("valid");
        collide.push(t.elapsed().as_secs_f64() * 1e3);
    }
    let t = Instant::now();
    physics.step();
    let first_step = t.elapsed().as_secs_f64() * 1e3;
    for (name, v) in [
        ("TerrainChunk::build", &mut build),
        ("Physics::add_terrain", &mut collide),
    ] {
        v.sort_by(f64::total_cmp);
        println!(
            "{name}: {} chunks, median {:.3} ms, min {:.3}, max {:.3}",
            v.len(),
            v[v.len() / 2],
            v[0],
            v[v.len() - 1]
        );
    }
    println!(
        "{pools} pools; first physics step over {} new colliders {first_step:.2} ms",
        coords.len()
    );
}

/// Heights of a synthetic 2 x 2 chunk block, as a function of the position
/// within the block only: a slope with ridges, so the walk climbs and turns.
fn synthetic(cx: i32, cz: i32, side: usize) -> Vec<f32> {
    let step = 64.0 / f64::from(u32::try_from(side - 1).expect("small side"));
    let mut h = Vec::with_capacity(side * side);
    for row in 0..side {
        for col in 0..side {
            let x = f64::from(cx * 64) + step * f64::from(u32::try_from(col).expect("small"));
            let z = f64::from(cz * 64) + step * f64::from(u32::try_from(row).expect("small"));
            let y = 0.2 * x + 0.1 * z + 1.5 * libm::sin(x * 0.11) * libm::cos(z * 0.07);
            #[expect(clippy::cast_possible_truncation, reason = "heights are stored as f32")]
            h.push(y as f32);
        }
    }
    h
}

/// Walks one walker over the 2 x 2 block whose first chunk is `(base, base)`
/// and returns its feet relative to where it started, tick by tick; in a
/// floating-origin world when `floating`, else in a plain one at the realm
/// origin.
fn walk_from(base: i32, floating: bool) -> Vec<DVec3> {
    const SIDE: usize = 65;
    let origin = oxel_core::scene::origin(oxel_core::scene::address(base, 0, base));
    let ly = f64::from(synthetic(0, 0, SIDE)[24 * SIDE + 20]) + 0.05;
    let start = DVec3::new(origin.x + 20.0, ly, origin.z + 24.0);
    let mut physics = if floating {
        let mut p = Physics::with_floating_origin();
        // Far out, the physics origin moves to her chunk's corner.
        assert_eq!(p.follow(start), base != 0);
        p
    } else {
        Physics::new()
    };
    let fields: Vec<(ChunkCoord, Vec<f32>)> = [(0, 0), (1, 0), (0, 1), (1, 1)]
        .into_iter()
        .map(|(dx, dz)| {
            (
                oxel_core::scene::address(base + dx, 0, base + dz),
                synthetic(dx, dz, SIDE),
            )
        })
        .collect();
    physics
        .sync_terrain(fields.iter().map(|(c, h)| {
            (
                *c,
                Heightfield {
                    side: SIDE,
                    heights: h,
                },
            )
        }))
        .expect("valid heightfields");
    let mut walker = Walker::new(BODY, start, -2.2, 0.0, 100.0);
    let mut out = Vec::new();
    for tick in 0..900u32 {
        let stride = Stride {
            forward: true,
            look: [if tick % 300 < 150 { 0.004 } else { -0.003 }, 0.0],
            sprint_held: tick > 450,
            ..Stride::default()
        };
        walker.step(&mut physics, &stride, &Gaits::default(), 0.2);
        physics.step();
        out.push(walker.body.feet - start);
    }
    out
}

#[test]
fn far_from_the_origin_the_walk_moves_the_same() {
    // Chunk 187 starts at 11968 m: the walk runs at about (12000, h, 12000).
    let (near, far) = (walk_from(0, true), walk_from(187, true));
    let mut worst: f64 = 0.0;
    for (i, (a, b)) in near.iter().zip(&far).enumerate() {
        let d = (*a - *b).abs().max_element();
        worst = worst.max(d);
        assert!(d < 1e-9, "tick {}: near {a}, far {b}", i + 1);
    }
    let last = *near.last().expect("ticks");
    // She went somewhere, over the chunk seams and up the slope.
    assert!(DVec2::new(last.x, last.z).length() > 60.0, "{last}");
    assert!(last.y.abs() > 5.0, "{last}");
    // Without the floating origin rapier's rounding at 12 km shows: the test
    // can tell the difference.
    let (plain_near, plain_far) = (walk_from(0, false), walk_from(187, false));
    let plain = plain_near
        .iter()
        .zip(&plain_far)
        .map(|(a, b)| (*a - *b).abs().max_element())
        .fold(0.0, f64::max);
    assert!(plain > 1e-9, "{plain}");
    println!(
        "walked {last:.3}; largest difference far from the origin {worst:e} m, \
         {plain:e} m without the floating origin"
    );
}
