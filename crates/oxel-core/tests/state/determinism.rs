//! Determinism: a scripted toy game gives identical dumps on every run, whatever
//! the chunk load latency, and matches the committed golden dump.
//! Run with `OXEL_BLESS=1` (`make golden`) to rewrite the golden.

use std::error::Error;
use std::path::Path;
use std::time::Duration;

use oxel_asset::ModelId;
use oxel_chunks::{Address, CubeSource, View};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    Action, Dump, DumpError, EntityKey, Game, InputFrame, InputScript, Instance, InstanceFlags,
    Rng, Sim, SimRunner, Snapshot, Tick, libm,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Act {
    Forward,
    Back,
    Left,
    Right,
    Spawn,
}

impl Action for Act {
    const ALL: &'static [Self] = &[Act::Forward, Act::Back, Act::Left, Act::Right, Act::Spawn];
    fn index(self) -> u32 {
        self as u32
    }
}

#[derive(Serialize)]
struct Pos(DVec3);

#[derive(Serialize)]
struct Player {
    yaw: f64,
}

#[derive(Serialize)]
struct Wander {
    rng: Rng,
    heading: f64,
}

/// Each chunk holds a number derived from its coordinates. With `slow`, each
/// load sleeps 0 to 4 ms, varying from load to load and run to run.
struct Numbers {
    slow: bool,
    jitter: u64,
}

impl CubeSource<u64> for Numbers {
    fn load(&mut self, c: Address) -> Result<u64, Box<dyn Error + Send + Sync>> {
        if self.slow {
            // The address of a fresh allocation differs between runs.
            let noise = Box::new(0u8);
            let addr = std::ptr::from_ref::<u8>(&noise).addr() as u64;
            self.jitter = self.jitter.wrapping_mul(31) ^ (addr >> 4);
            std::thread::sleep(Duration::from_millis(self.jitter % 5));
        }
        let mix = |v: i32| u64::from(v.unsigned_abs()) * 2 + u64::from(v < 0);
        let [x, y, z] = oxel_core::scene::indices(c).expect("valid scene address");
        Ok(mix(x) * 1_000_003 + mix(y) * 1009 + mix(z))
    }
}

/// The toy game. `SLOW` makes chunk loads slow and irregular.
struct Toy<const SLOW: bool> {
    score: u64,
}

fn spawn_wanderer(sim: &mut Sim, at: DVec3) {
    let stream = sim.next_key().0;
    let rng = sim.rng.fork(stream);
    sim.spawn((Pos(at), Wander { rng, heading: 0.0 }));
}

fn player_pos(sim: &Sim) -> DVec3 {
    sim.world
        .query::<(&Pos, &Player)>()
        .iter()
        .map(|(p, _)| p.0)
        .next()
        .unwrap_or(DVec3::ZERO)
}

#[test]
fn stepping_retires_chunks_left_behind() {
    let mut runner = SimRunner::<Toy<false>>::new(1).unwrap();
    let start = oxel_core::scene::address(0, 0, 0);
    for (pos, _) in runner.sim.world.query_mut::<(&mut Pos, &Player)>() {
        pos.0.x = 640.0;
    }
    runner.step(&InputFrame::default()).unwrap();
    assert!(runner.chunks_mut().get_any(start).is_none());
    assert!(
        runner
            .chunks_mut()
            .get(oxel_core::scene::address(10, 0, 0))
            .is_some()
    );
}

impl<const SLOW: bool> Game for Toy<SLOW> {
    #[cfg(feature = "weather")]
    const WEATHER: bool = true;
    type Action = Act;
    type Chunk = u64;

    fn chunk_source() -> Box<dyn CubeSource<u64>> {
        Box::new(Numbers {
            slow: SLOW,
            jitter: 7,
        })
    }

    fn start_chunks() -> Vec<Address> {
        vec![oxel_core::scene::address(0, 0, 0)]
    }

    fn new(sim: &mut Sim, chunks: &View<'_, u64>) -> anyhow::Result<Self> {
        sim.spawn((Pos(DVec3::new(60.0, 0.0, 0.0)), Player { yaw: 0.0 }));
        for i in 0..5 {
            spawn_wanderer(sim, DVec3::new(f64::from(i), 0.0, -3.0));
        }
        let score = chunks
            .get(oxel_core::scene::address(0, 0, 0))
            .copied()
            .ok_or_else(|| anyhow::anyhow!("start chunk missing"))?;
        Ok(Self { score })
    }

    fn required_chunks(&self, sim: &Sim, out: &mut Vec<Address>) {
        let here =
            oxel_core::scene::containing(player_pos(sim)).expect("toy stays near the origin");
        out.push(here);
        // A neighbour too, so several loads are in flight at once.
        out.push(
            here.neighbour(oxel_chunks::Side::East)
                .expect("inside chart")
                .address,
        );
    }

    fn tick(
        &mut self,
        sim: &mut Sim,
        chunks: &View<'_, u64>,
        input: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        for (pos, player) in sim.world.query_mut::<(&mut Pos, &mut Player)>() {
            player.yaw += f64::from(input.look[0]) * 0.01;
            let forward = DVec3::new(-libm::sin(player.yaw), 0.0, -libm::cos(player.yaw));
            let right = DVec3::new(libm::cos(player.yaw), 0.0, -libm::sin(player.yaw));
            let mut step = DVec3::ZERO;
            if input.held(Act::Forward) {
                step += forward;
            }
            if input.held(Act::Back) {
                step -= forward;
            }
            if input.held(Act::Right) {
                step += right;
            }
            if input.held(Act::Left) {
                step -= right;
            }
            pos.0 += step * 0.1;
        }
        // The chunk the player stood in when this tick's requirements were taken.
        let here =
            oxel_core::scene::containing(player_pos(sim)).expect("toy stays near the origin");
        self.score += chunks.get(here).copied().unwrap_or(0) % 97;

        for (pos, w) in sim.world.query_mut::<(&mut Pos, &mut Wander)>() {
            w.heading += w.rng.range_f64(-0.3, 0.3);
            pos.0 += DVec3::new(libm::cos(w.heading), 0.0, libm::sin(w.heading)) * 0.05;
        }
        if input.pressed(Act::Spawn) {
            spawn_wanderer(sim, player_pos(sim));
        }
        if sim.tick.0 % 90 == 89 {
            let oldest = sim
                .world
                .query::<(&EntityKey, &Wander)>()
                .iter()
                .map(|(k, _)| *k)
                .min();
            if let Some(key) = oldest {
                sim.despawn(key);
            }
        }
        Ok(())
    }

    fn extract(&self, sim: &Sim, out: &mut Snapshot) {
        for (key, pos, player) in sim
            .world
            .query::<(&EntityKey, &Pos, Option<&Player>)>()
            .iter()
        {
            match player {
                Some(p) => {
                    out.camera.pos = pos.0 + DVec3::Y * 1.6;
                    out.camera.yaw = p.yaw;
                }
                None => out.instances.push(Instance {
                    key: *key,
                    model: ModelId(0),
                    pos: pos.0,
                    rot: DQuat::IDENTITY,
                    scale: 1.0,
                    flags: InstanceFlags::CASTS_SHADOW,
                    fade: 0,
                    skinned: None,
                }),
            }
        }
        out.instances.sort_by_key(|i| i.key);
    }

    fn dump(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        out.resource("score", &self.score)?;
        out.component::<Pos>(sim, "Pos")?;
        out.component::<Player>(sim, "Player")?;
        out.component::<Wander>(sim, "Wander")
    }
}

type Run = (Vec<String>, Vec<Snapshot>);

/// Runs the toy script, returning dumps at `at` ticks and every snapshot.
fn run<G: Game<Action = Act>>(frames: &[InputFrame<Act>], seed: u64, at: &[u64]) -> Run {
    let mut runner = SimRunner::<G>::new(seed).expect("toy builds");
    let mut dumps = Vec::new();
    let mut snapshots = vec![runner.curr().clone()];
    for frame in frames {
        runner.step(frame).expect("toy ticks");
        assert_eq!(runner.prev(), snapshots.last().expect("starts with tick 0"));
        assert_eq!(runner.curr().tick, Tick(runner.prev().tick.0 + 1));
        snapshots.push(runner.curr().clone());
        if at.contains(&runner.sim.tick.0) {
            dumps.push(runner.dump().expect("toy dumps"));
        }
    }
    (dumps, snapshots)
}

fn script() -> InputScript<Act> {
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scripts/toy.input.ron"),
    )
    .expect("read toy script");
    InputScript::parse(&text).expect("toy script parses")
}

#[test]
fn runs_are_identical() {
    let script = script();
    let frames = script.compile().expect("compiles");
    let a = run::<Toy<false>>(&frames, script.seed, &[100, 300, 600]);
    let b = run::<Toy<false>>(&frames, script.seed, &[100, 300, 600]);
    assert_eq!(a.0.len(), 3);
    assert_eq!(a, b);
    let other_seed = run::<Toy<false>>(&frames, script.seed + 1, &[600]);
    assert_ne!(other_seed.0[0], a.0[2], "the seed must matter");
}

#[test]
fn load_latency_does_not_change_results() {
    let script = script();
    let frames = script.compile().expect("compiles");
    let fast = run::<Toy<false>>(&frames, script.seed, &[200, 600]);
    let slow = run::<Toy<true>>(&frames, script.seed, &[200, 600]);
    assert_eq!(fast, slow);
}

#[cfg(feature = "weather")]
#[test]
fn matches_golden_dump() {
    let script = script();
    let frames = script.compile().expect("compiles");
    let (dumps, _) = run::<Toy<false>>(&frames, script.seed, &[600]);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/toy-600.ron");
    if std::env::var_os("OXEL_BLESS").is_some() {
        std::fs::write(&path, &dumps[0]).expect("write golden");
        return;
    }
    let want =
        std::fs::read_to_string(&path).expect("golden exists; run `make golden` to create it");
    assert!(
        dumps[0] == want,
        "dump differs from {}:\n{}",
        path.display(),
        first_difference(&want, &dumps[0])
    );
}

#[cfg(feature = "weather")]
fn first_difference(want: &str, got: &str) -> String {
    for (n, (w, g)) in want.lines().zip(got.lines()).enumerate() {
        if w != g {
            return format!("line {}:\n  want: {w}\n   got: {g}", n + 1);
        }
    }
    format!(
        "length differs: want {} lines, got {}",
        want.lines().count(),
        got.lines().count()
    )
}
