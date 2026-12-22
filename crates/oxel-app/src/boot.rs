//! Starting a windowed run: the game's terrain is built on its own thread
//! while the window keeps drawing, and the session starts once it is ready.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use anyhow::{Context, anyhow};
use oxel_core::Game;
use oxel_render::Terrain;

use crate::session::Session;
use crate::terrain::{TerrainEnv, TerrainFn};

/// Starts the session once the terrain is ready.
pub(crate) type Start<'a, G> = Box<dyn FnOnce() -> anyhow::Result<Session<G>> + 'a>;

/// The terrain hook running on its own thread.
struct Pending {
    rx: Receiver<anyhow::Result<Terrain>>,
}

impl Pending {
    /// Runs `hook` on a new thread. The thread ends when the hook returns;
    /// if the run ends first, the process exit ends it.
    fn start(hook: TerrainFn, env: TerrainEnv) -> anyhow::Result<Self> {
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("terrain".into())
            .spawn(move || {
                // The receiver is gone only when the window closed first.
                let _ = tx.send(hook(&env));
            })
            .context("start the terrain thread")?;
        Ok(Self { rx })
    }

    /// The hook's result once it has returned; never blocks.
    fn poll(&self) -> Option<anyhow::Result<Terrain>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err(anyhow!("the terrain thread stopped without a world")))
            }
        }
    }
}

/// Where a frame finds the run.
pub(crate) enum Poll {
    /// The terrain is still being built: draw a loading frame.
    Waiting,
    /// The terrain is ready and the session has just started: give the
    /// terrain to the renderer and restart the frame clock.
    Started(Terrain),
    /// The session is running.
    Running,
}

/// A windowed run's session, started at once for a game without terrain,
/// or once its terrain hook returns.
pub(crate) struct Boot<'a, G: Game> {
    session: Option<Session<G>>,
    start: Option<Start<'a, G>>,
    pending: Option<Pending>,
    /// Frames drawn while waiting.
    pub waited: u64,
}

impl<'a, G: Game> Boot<'a, G> {
    /// Starts the session now without `terrain`; with it, runs the hook
    /// on its own thread with `env` and keeps `start` for when it returns.
    ///
    /// # Errors
    ///
    /// The session's start-up errors, without terrain; with it, a thread
    /// that can't be started.
    pub fn new(
        terrain: Option<TerrainFn>,
        env: impl FnOnce() -> TerrainEnv,
        start: Start<'a, G>,
    ) -> anyhow::Result<Self> {
        match terrain {
            None => Ok(Self {
                session: Some(start()?),
                start: None,
                pending: None,
                waited: 0,
            }),
            Some(hook) => Ok(Self {
                session: None,
                start: Some(start),
                pending: Some(Pending::start(hook, env())?),
                waited: 0,
            }),
        }
    }

    /// Called once a frame; never blocks on the terrain.
    ///
    /// # Errors
    ///
    /// The hook's error, and the session's start-up errors.
    pub fn poll(&mut self) -> anyhow::Result<Poll> {
        let Some(pending) = &self.pending else {
            return Ok(Poll::Running);
        };
        let Some(result) = pending.poll() else {
            self.waited += 1;
            return Ok(Poll::Waiting);
        };
        self.pending = None;
        let terrain = result.context("build the terrain")?;
        let start = self
            .start
            .take()
            .expect("a pending terrain keeps the session's start");
        self.session = Some(start()?);
        Ok(Poll::Started(terrain))
    }

    /// The session, once started.
    pub fn session(&self) -> Option<&Session<G>> {
        self.session.as_ref()
    }

    /// The session, once started.
    pub fn session_mut(&mut self) -> Option<&mut Session<G>> {
        self.session.as_mut()
    }

    /// The session, if it started.
    pub fn into_session(self) -> Option<Session<G>> {
        self.session
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    use oxel_asset::MaterialId;
    use oxel_core::{
        Action, ChunkCoord, ChunkSource, ChunkView, Dump, DumpError, InputFrame, InputScript,
        NoChunks, Sim, Snapshot,
    };
    use oxel_render::{TERRAIN_MATERIALS, TerrainField, TerrainSamples};
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
    enum Act {
        Go,
    }

    impl Action for Act {
        const ALL: &'static [Self] = &[Act::Go];
        fn index(self) -> u32 {
            0
        }
    }

    /// Counts held ticks.
    struct Counter(u64);

    impl Game for Counter {
        type Action = Act;
        type Chunk = ();
        fn chunk_source() -> Box<dyn ChunkSource<()>> {
            Box::new(NoChunks)
        }
        fn start_chunks() -> Vec<ChunkCoord> {
            Vec::new()
        }
        fn new(_: &mut Sim, _: &ChunkView<'_, ()>) -> anyhow::Result<Self> {
            Ok(Self(0))
        }
        fn required_chunks(&self, _: &Sim, _: &mut Vec<ChunkCoord>) {}
        fn tick(
            &mut self,
            _: &mut Sim,
            _: &ChunkView<'_, ()>,
            input: &InputFrame<Act>,
        ) -> anyhow::Result<()> {
            self.0 += u64::from(input.held(Act::Go));
            Ok(())
        }
        fn extract(&self, _: &Sim, out: &mut Snapshot) {
            out.camera.pos.y = 3.0;
            out.camera.pitch = -0.35;
            out.environment.ambient = [0.7; 3];
        }
        fn dump(&self, _: &Sim, out: &mut Dump) -> Result<(), DumpError> {
            out.resource("held", &self.0)
        }
    }

    struct Flat;

    impl TerrainField for Flat {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            ([-64.0; 2], [64.0; 2])
        }
        fn sea_level(&self) -> Option<f64> {
            None
        }
        fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
            None
        }
        fn sea_look(&self) -> oxel_water::WaterLook {
            Default::default()
        }
        fn water_geometry(&self) -> Option<oxel_water::WaterScene> {
            None
        }
        fn sample(&self, _: [f64; 2], _: f64, side: usize) -> TerrainSamples {
            let n = side * side;
            let mut w = [0; TERRAIN_MATERIALS];
            w[0] = 255;
            TerrainSamples {
                side,
                heights: vec![0.0; n],
                normals: vec![[0.0, 1.0, 0.0]; n],
                weights: vec![w; n],
                water: vec![f32::NAN; n],
            }
        }
    }

    /// Held shut until the test opens it, as a slow generation would be.
    static GATE: AtomicBool = AtomicBool::new(false);
    static CALLS: AtomicU32 = AtomicU32::new(0);

    fn slow_hook(env: &TerrainEnv) -> anyhow::Result<Terrain> {
        CALLS.fetch_add(1, Ordering::SeqCst);
        assert_eq!(env.threads, 3);
        while !GATE.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(flat())
    }

    fn flat() -> Terrain {
        Terrain {
            field: Arc::new(Flat),
            materials: [MaterialId(0); TERRAIN_MATERIALS],
            view_distance: 100.0,
        }
    }

    #[test]
    fn headless_renders_a_game_supplied_field() {
        use oxel_asset::mesh::{FLAG_PBR, Surface};
        use oxel_asset::{AssetSet, MATERIAL_DENSITY, MaterialData, MaterialMaps};

        // Let the test harness capture logs before the CLI installs its stderr logger.
        let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"))
            .is_test(true)
            .try_init();
        let client = crate::Client::new("flat", env!("CARGO_PKG_VERSION"), || {
            let mut assets = AssetSet::default();
            assets
                .maps
                .push(MaterialMaps::filled("grass", [70, 175, 60], 200, 0));
            assets.materials.push(MaterialData {
                surface: Surface {
                    flags: FLAG_PBR,
                    ..Surface::textured(0, MATERIAL_DENSITY)
                },
                color: [0.2, 0.7, 0.2],
            });
            assets
        })
        .terrain(|_| Ok(flat()));
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("flat.input.ron");
        std::fs::write(&script, "InputScript(seed: 0, ticks: 1, segments: [])").unwrap();
        let args = [
            "flat".into(),
            "headless".into(),
            "--script".into(),
            script.into_os_string(),
            "--adapter".into(),
            "software".into(),
            "--shots".into(),
            "1".into(),
            "--out".into(),
            dir.path().into(),
        ];
        assert_eq!(
            crate::run_with::<Counter>(&client, args),
            std::process::ExitCode::SUCCESS
        );
        let shot = oxel_render::Image::read_png(&dir.path().join("shot-000001.png")).unwrap();
        let [r, g, b, _] = shot.get(shot.width / 2, shot.height * 3 / 4);
        assert!(g > r && g > b, "expected grass, got {r} {g} {b}");
    }

    fn failing_hook(_: &TerrainEnv) -> anyhow::Result<Terrain> {
        anyhow::bail!("no such recipe")
    }

    fn env() -> TerrainEnv {
        TerrainEnv {
            cache: None,
            threads: 3,
        }
    }

    const TICK: Duration = Duration::from_nanos(16_666_667);

    #[expect(
        clippy::disallowed_methods,
        reason = "measures how long a frame's poll takes; nothing simulated reads it"
    )]
    fn now() -> Instant {
        Instant::now()
    }

    /// The event loop's frames keep coming while the hook runs: every poll
    /// returns at once, nothing ticks, and the session starts with the
    /// terrain when the hook returns; then it replays to the same dump as
    /// a session that never waited.
    #[test]
    fn frames_keep_coming_while_the_terrain_builds() {
        let script: InputScript<Act> = InputScript::parse(
            "InputScript(seed: 4, ticks: 30, segments: [(from: 5, to: 19, hold: [Go])])",
        )
        .expect("script");
        let started = std::cell::Cell::new(false);
        let start: Start<'_, Counter> = Box::new(|| {
            started.set(true);
            Session::replay(&script)
        });
        let mut boot = Boot::new(Some(slow_hook), env, start).expect("boot");
        let mut slowest = Duration::ZERO;
        for _ in 0..200 {
            let t = now();
            assert!(matches!(boot.poll().expect("poll"), Poll::Waiting));
            slowest = slowest.max(now() - t);
            assert!(boot.session().is_none() && !started.get());
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(boot.waited, 200);
        assert_eq!(CALLS.load(Ordering::SeqCst), 1, "the hook runs once");
        println!("200 frames while the terrain built; slowest poll {slowest:?}");
        assert!(slowest < Duration::from_millis(20), "{slowest:?}");

        GATE.store(true, Ordering::SeqCst);
        let deadline = now() + Duration::from_secs(10);
        let terrain = loop {
            match boot.poll().expect("poll") {
                Poll::Waiting => assert!(now() < deadline, "the hook never returned"),
                Poll::Started(t) => break t,
                Poll::Running => panic!("running before the terrain arrived"),
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(terrain.view_distance, 100.0);
        assert!(started.get());
        assert!(matches!(boot.poll().expect("poll"), Poll::Running));
        let session = boot.session_mut().expect("started");
        while !session.finished() {
            session.advance(TICK * 3).expect("ticks");
        }
        let waited = session.runner().dump().expect("dump");
        let mut direct = Session::<Counter>::replay(&script).expect("replay");
        while !direct.finished() {
            direct.advance(TICK).expect("ticks");
        }
        assert_eq!(waited, direct.runner().dump().expect("dump"));
        assert!(waited.contains("\"held\": 15"), "{waited}");
    }

    #[test]
    fn without_terrain_the_session_starts_at_once() {
        let start: Start<'_, Counter> = Box::new(|| Session::live(1, &[], Some(3)));
        let mut boot = Boot::new(None, || panic!("no env without terrain"), start).expect("boot");
        assert!(boot.session().is_some());
        assert!(matches!(boot.poll().expect("poll"), Poll::Running));
        assert_eq!(boot.waited, 0);
    }

    #[test]
    fn a_failing_hook_fails_the_run_without_starting() {
        let start: Start<'_, Counter> = Box::new(|| panic!("must not start"));
        let mut boot = Boot::new(Some(failing_hook), env, start).expect("boot");
        let deadline = now() + Duration::from_secs(10);
        let err = loop {
            match boot.poll() {
                Ok(Poll::Waiting) => assert!(now() < deadline),
                Ok(_) => panic!("started"),
                Err(e) => break e,
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        assert!(format!("{err:#}").contains("no such recipe"), "{err:#}");
        assert!(boot.into_session().is_none());
    }
}
