//! Resident simulation water crosses the same render boundary in live,
//! replay and restored sessions, without a window.
use std::sync::Arc;
use std::time::Duration;

use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::save::{self, GameState, SaveKind};
use oxel_core::{
    Action, ChunkCoord, ChunkSource, ChunkView, Dump, DumpError, EntityKey, Game, InputFrame,
    InputScript, Instance, InstanceFlags, Sim, SimRunner, Snapshot,
};
use oxel_render::{AdapterChoice, Gpu, RenderConfig, RenderState, Renderer};
use oxel_water::{River, Water, WaterBody, WaterLook, WaterScene};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Act {
    Go,
}
impl Action for Act {
    const ALL: &'static [Self] = &[Self::Go];
    fn index(self) -> u32 {
        0
    }
}

struct Source;
impl ChunkSource<Water> for Source {
    fn load(&mut self, c: ChunkCoord) -> Result<Water, Box<dyn std::error::Error + Send + Sync>> {
        Ok(if c.ijh()[0] == 1 {
            Water {
                bodies: vec![WaterBody::River(River::straight(
                    DVec3::new(0.0, 0.3, 15.0),
                    DVec3::new(0.0, -0.3, -20.0),
                    2.0,
                    1.5,
                ))],
            }
        } else {
            Water::new()
        })
    }
}

struct World {
    water: Arc<WaterScene>,
}
impl World {
    fn coord(tick: u64) -> ChunkCoord {
        oxel_core::scene::address(if (1..4).contains(&tick) { 1 } else { 0 }, 0, 0)
    }
    fn resident(chunks: &ChunkView<'_, Water>, tick: u64) -> Self {
        Self {
            water: Arc::new(WaterScene {
                water: chunks
                    .get(Self::coord(tick))
                    .expect("required chunk")
                    .clone(),
                looks: vec![WaterLook {
                    scatter: [0.06, 0.025, 0.008],
                    ..Default::default()
                }],
            }),
        }
    }
}
impl Game for World {
    type Action = Act;
    type Chunk = Water;
    const SAVES: Option<SaveKind> = Some(SaveKind {
        game: "water-test",
        version: 1,
    });
    fn chunk_source() -> Box<dyn ChunkSource<Water>> {
        Box::new(Source)
    }
    fn start_chunks() -> Vec<ChunkCoord> {
        vec![Self::coord(0)]
    }
    fn new(_: &mut Sim, chunks: &ChunkView<'_, Water>) -> anyhow::Result<Self> {
        Ok(Self::resident(chunks, 0))
    }
    fn required_chunks(&self, sim: &Sim, out: &mut Vec<ChunkCoord>) {
        // Keep both the current and next tick available, including for load.
        out.extend([Self::coord(sim.tick.0), Self::coord(sim.tick.0 + 1)]);
        out.sort();
        out.dedup();
    }
    fn tick(
        &mut self,
        sim: &mut Sim,
        chunks: &ChunkView<'_, Water>,
        _: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        *self = Self::resident(chunks, sim.tick.0 + 1);
        Ok(())
    }
    fn extract(&self, _: &Sim, out: &mut Snapshot) {
        out.water = Some(self.water.clone());
        out.camera.pos = DVec3::new(0.0, 2.0, 7.0);
        out.camera.pitch = -0.4;
        out.instances.push(Instance {
            key: EntityKey(1),
            model: ModelId(0),
            pos: DVec3::new(0.0, -2.1, 0.0),
            rot: DQuat::IDENTITY,
            scale: 1.0,
            flags: InstanceFlags::STATIC,
            fade: 0,
            skinned: None,
        });
    }
    fn dump(&self, _: &Sim, _: &mut Dump) -> Result<(), DumpError> {
        Ok(())
    }
    fn load(sim: &mut Sim, chunks: &ChunkView<'_, Water>, _: &GameState) -> anyhow::Result<Self> {
        Ok(Self::resident(chunks, sim.tick.0))
    }
}

#[test]
fn streamed_water_replay_and_save_resume_are_exact() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = AssetSet::from_meshes(
        vec![MeshData::cuboid([40.0, 0.2, 40.0], [0.48, 0.42, 0.28])],
        vec![],
    );
    let create = || Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    let mut renderer = create();
    let mut replay_renderer = create();
    let script = InputScript::<Act>::parse("InputScript(seed: 0, ticks: 6, segments: [])").unwrap();
    let mut replay = oxel_app::Session::<World>::replay(&script).unwrap();
    let mut runner = SimRunner::<World>::new(0).unwrap();
    let mut restored: Option<(SimRunner<World>, Renderer)> = None;
    let dir = tempfile::tempdir().unwrap();
    for tick in 0..=6 {
        if tick > 0 {
            runner.step(&InputFrame::default()).unwrap();
            replay.advance(Duration::from_secs_f64(1.0 / 60.0)).unwrap();
        }
        renderer.render(&gpu, runner.prev(), runner.curr(), 1.0);
        let expected = &runner.game.water.water;
        assert_eq!(
            renderer.water_bodies(),
            expected,
            "all body fields at tick {tick}"
        );
        assert_eq!(expected.bodies.len(), usize::from((1..4).contains(&tick)));
        let image = renderer.capture_canvas(&gpu).unwrap();
        replay_renderer.render(&gpu, replay.runner().prev(), replay.runner().curr(), 1.0);
        assert_eq!(
            image,
            replay_renderer.capture_canvas(&gpu).unwrap(),
            "replay {tick}"
        );
        if tick == 2 {
            let state = renderer.state().to_ron().unwrap();
            let text = save::with_render(&runner.save().unwrap(), &state).unwrap();
            let loaded = SimRunner::<World>::load(&text).unwrap();
            let mut r = create();
            r.resume(
                &RenderState::from_ron(&save::render_of(&text).unwrap().unwrap())
                    .unwrap()
                    .unwrap(),
            );
            restored = Some((loaded, r));
        }
        if let Some((loaded, r)) = &mut restored {
            if tick > 2 {
                loaded.step(&InputFrame::default()).unwrap();
            }
            r.render(&gpu, loaded.prev(), loaded.curr(), 1.0);
            assert_eq!(r.water_bodies(), expected);
            let a = dir.path().join("straight.png");
            let b = dir.path().join("loaded.png");
            image.write_png(&a).unwrap();
            r.capture_canvas(&gpu).unwrap().write_png(&b).unwrap();
            assert_eq!(
                std::fs::read(a).unwrap(),
                std::fs::read(b).unwrap(),
                "PNG bytes at {tick}"
            );
        }
    }
    let mut snapshot = runner.curr().clone();
    snapshot.clear();
    assert!(snapshot.water.is_none());
}

#[test]
fn headless_runner_saves_and_loads_beside_a_river() {
    // Keep the CLI's diagnostics with the test that emitted them.
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"))
        .is_test(true)
        .try_init();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("water.input.ron");
    std::fs::write(&script, "InputScript(seed: 0, ticks: 5, segments: [])").unwrap();
    let save = dir.path().join("river.save.ron");
    let assets = || {
        AssetSet::from_meshes(
            vec![MeshData::cuboid([40.0, 0.2, 40.0], [0.48, 0.42, 0.28])],
            vec![],
        )
    };
    let client = oxel_app::Client::new("water-test", "0.1.0", assets);
    for (name, extra) in [
        (
            "straight",
            vec![
                "--save-at".into(),
                "2".into(),
                save.clone().into_os_string(),
            ],
        ),
        (
            "loaded",
            vec!["--load".into(), save.clone().into_os_string()],
        ),
    ] {
        let out = dir.path().join(name);
        let mut args: Vec<std::ffi::OsString> = vec![
            "water-test".into(),
            "headless".into(),
            "--script".into(),
            script.clone().into_os_string(),
            "--adapter".into(),
            "software".into(),
            "--shots".into(),
            "2,3,4,5".into(),
            "--out".into(),
            out.into_os_string(),
        ];
        args.extend(extra);
        assert_eq!(
            oxel_app::run_with::<World>(&client, args),
            std::process::ExitCode::SUCCESS
        );
    }
    for tick in 2..=5 {
        let shot = format!("shot-{tick:06}.png");
        assert_eq!(
            std::fs::read(dir.path().join("straight").join(&shot)).unwrap(),
            std::fs::read(dir.path().join("loaded").join(&shot)).unwrap(),
            "tick {tick}"
        );
    }
    assert_ne!(
        std::fs::read(dir.path().join("straight/shot-000003.png")).unwrap(),
        std::fs::read(dir.path().join("straight/shot-000004.png")).unwrap(),
        "river is visible before residency removes it"
    );
}
