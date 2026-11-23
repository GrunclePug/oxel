//! The windowed loop without the window: real time in, ticks out, input recorded or replayed.

use std::time::Duration;

use anyhow::Context;
use oxel_audio::{NullOutput, SoundBank};
use oxel_core::{Game, InputFrame, InputScript, MAX_TICKS, SimRunner, check_actions};

use crate::bindings::{Input, InputState};
use crate::clock::Clock;
use crate::sound::Sounder;

enum Source<A: oxel_core::Action> {
    Live {
        input: InputState<A>,
        frames: Vec<InputFrame<A>>,
    },
    Replay {
        frames: Vec<InputFrame<A>>,
    },
}

/// A game running against real time, as `play` and `replay` run it.
///
/// Live sessions turn input events into frames and keep every frame, so the
/// session can be written out as a recording that replays exactly. Replay
/// sessions take their frames from a script instead.
pub struct Session<G: Game> {
    runner: SimRunner<G>,
    seed: u64,
    scene: Option<String>,
    clock: Clock,
    source: Source<G::Action>,
    limit: u64,
    failed: bool,
    loaded: bool,
    audio: Sounder<NullOutput>,
}

/// Audio for windowed runs: no sound device backend yet, so the null output (SPEC 5.21).
fn silent() -> Sounder<NullOutput> {
    Sounder::new(SoundBank::default(), NullOutput::default())
}

impl<G: Game> Session<G> {
    /// Starts a live session with `seed`, reading input through `bindings`.
    /// It finishes after `limit` ticks, and never runs past [`MAX_TICKS`], the
    /// longest recording a script can hold.
    ///
    /// # Errors
    ///
    /// Returns invalid action indices and the game's start-up errors.
    pub fn live(
        seed: u64,
        bindings: &'static [(Input, G::Action)],
        limit: Option<u64>,
    ) -> anyhow::Result<Self> {
        check_actions::<G::Action>()?;
        Ok(Self {
            runner: SimRunner::new(seed).context("start game")?,
            seed,
            scene: None,
            clock: Clock::default(),
            source: Source::Live {
                input: InputState::new(bindings),
                frames: Vec::new(),
            },
            limit: limit.unwrap_or(MAX_TICKS).min(MAX_TICKS),
            failed: false,
            loaded: false,
            audio: silent(),
        })
    }

    /// Starts replaying `script` with its seed. It finishes at the script's end.
    ///
    /// # Errors
    ///
    /// Returns script compile errors and the game's start-up errors.
    pub fn replay(script: &InputScript<G::Action>) -> anyhow::Result<Self> {
        let frames = script.compile().context("compile script")?;
        Ok(Self {
            runner: SimRunner::new(script.seed).context("start game")?,
            seed: script.seed,
            scene: script.scene.clone(),
            clock: Clock::default(),
            source: Source::Replay { frames },
            limit: script.ticks,
            failed: false,
            loaded: false,
            audio: silent(),
        })
    }

    /// Plays the snapshots' sound events from `bank` (silently, until there
    /// is a sound device backend).
    pub fn set_sounds(&mut self, bank: SoundBank) {
        self.audio = Sounder::new(bank, NullOutput::default());
    }

    /// Passes an input going down or up to a live session.
    pub fn input(&mut self, input: Input, down: bool) {
        if let Source::Live { input: state, .. } = &mut self.source {
            state.input(input, down);
        }
    }

    /// Passes wheel notches to a live session (see [`crate::InputState::wheel`]).
    pub fn wheel(&mut self, up: bool, count: u32) {
        if let Source::Live { input, .. } = &mut self.source {
            input.wheel(up, count);
        }
    }

    /// Queues a game screen's command in a live session (see [`oxel_core::Command`]).
    pub fn command(&mut self, command: oxel_core::Command) {
        if let Source::Live { input, .. } = &mut self.source {
            input.command(command);
        }
    }

    /// Passes raw pointer motion to a live session.
    pub fn motion(&mut self, dx: f64, dy: f64) {
        if let Source::Live { input, .. } = &mut self.source {
            input.motion(dx, dy);
        }
    }

    /// Releases every held input of a live session.
    pub fn release_all(&mut self) {
        if let Source::Live { input, .. } = &mut self.source {
            input.release_all();
        }
    }

    /// Adds `elapsed` real time and runs the ticks it makes due. Returns the
    /// interpolation alpha for rendering: 1 once the session has finished.
    ///
    /// # Errors
    ///
    /// Returns the game's tick errors. A live session has recorded the failing
    /// tick's input, so its recording reproduces the error. After an error the
    /// session is finished: later calls run nothing.
    pub fn advance(&mut self, elapsed: Duration) -> anyhow::Result<f64> {
        let due = self.clock.advance(elapsed);
        for _ in 0..due.ticks {
            if self.finished() {
                break;
            }
            let t = self.runner.sim.tick.0;
            let frame = match &mut self.source {
                Source::Live { input, frames } => {
                    let frame = input.frame();
                    frames.push(frame);
                    frame
                }
                Source::Replay { frames } => {
                    let i = usize::try_from(t).context("tick index")?;
                    frames.get(i).copied().unwrap_or_default()
                }
            };
            if let Err(e) = self.runner.step(&frame) {
                // The world may be half-updated, and the tick counter didn't move:
                // stepping again would record a second frame for the same tick.
                self.failed = true;
                return Err(e.context(format!("tick {t}")));
            }
            // Audio reads the snapshot and renders the tick's frames; nothing
            // flows back into the simulation.
            self.audio.tick(self.runner.curr());
        }
        Ok(if self.finished() { 1.0 } else { due.alpha })
    }

    /// Whether the session has run all its ticks, or stopped on an error.
    pub fn finished(&self) -> bool {
        self.failed || self.runner.sim.tick.0 >= self.limit
    }

    /// Ticks run so far.
    pub fn ticks(&self) -> u64 {
        self.runner.sim.tick.0
    }

    /// The game and its snapshots.
    pub fn runner(&self) -> &SimRunner<G> {
        &self.runner
    }

    /// The seed the session runs with.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// A live session's input so far, as a script that replays it. `None`
    /// for replays, and for a session that has loaded a save: its ticks no
    /// longer follow from the seed.
    pub fn recording(&self) -> Option<InputScript<G::Action>> {
        match &self.source {
            Source::Live { .. } if self.loaded => None,
            Source::Live { frames, .. } => {
                let mut script = InputScript::record(self.seed, frames);
                script.scene = self.scene.clone();
                Some(script)
            }
            Source::Replay { .. } => None,
        }
    }

    /// The places [`Game::go_to`] can jump to.
    pub fn places(&self) -> Vec<String> {
        self.runner.game.places()
    }

    /// Jumps to place `index` (see [`Game::go_to`]). Like a load, a jump
    /// ends the recording: the ticks after it no longer follow from input.
    ///
    /// # Errors
    ///
    /// Returns the game's error; the session is then unchanged.
    pub fn go_to(&mut self, index: usize) -> anyhow::Result<()> {
        let runner = &mut self.runner;
        runner.game.go_to(&mut runner.sim, index)?;
        self.loaded = true;
        self.release_all();
        // One still tick at once, so the camera, collision, water and snapshot
        // all stand at the new place before anything draws or saves it; then a
        // cut, so the first frame doesn't sweep across the world.
        let runner = &mut self.runner;
        runner.step(&oxel_core::InputFrame::default())?;
        runner.cut();
        Ok(())
    }

    /// The settings [`Game::choose`] can change.
    pub fn choices(&self) -> Vec<oxel_core::Choice> {
        self.runner.game.choices(&self.runner.sim)
    }

    /// Sets an option of one of the game's choices. Like a jump, it ends the
    /// recording, and runs one still tick so the change is drawn at once.
    ///
    /// # Errors
    ///
    /// Returns the game's error; the session is then unchanged.
    pub fn choose(&mut self, choice: usize, option: usize) -> anyhow::Result<()> {
        let runner = &mut self.runner;
        runner.game.choose(&mut runner.sim, choice, option)?;
        self.loaded = true;
        self.release_all();
        let runner = &mut self.runner;
        runner.step(&oxel_core::InputFrame::default())?;
        runner.cut();
        Ok(())
    }

    /// Sets the scene identity attached to live recordings.
    pub fn set_scene(&mut self, scene: Option<String>) {
        self.scene = scene;
    }

    /// The current tick as save text (SPEC 5.20), with the renderer's
    /// frame-to-frame state (SPEC 8.8) and list metadata when given.
    ///
    /// # Errors
    ///
    /// Returns the game's save errors.
    pub fn save(
        &self,
        render: Option<&str>,
        meta: Option<&oxel_core::save::SaveMeta>,
    ) -> anyhow::Result<String> {
        let mut text = self.runner.save()?;
        if let Some(render) = render {
            text = oxel_core::save::with_render(&text, render)?;
        }
        if let Some(meta) = meta {
            text = oxel_core::save::with_meta(&text, meta)?;
        }
        Ok(text)
    }

    /// Replaces the running game with the save `text`, continuing from its
    /// tick exactly as the saving run did: time not yet run is dropped and
    /// held input is let go, so nothing from before the load leaks into the
    /// ticks after it. Returns the save's render section for
    /// [`oxel_render::Renderer::resume`]. On error the session is unchanged.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`SimRunner::load`].
    pub fn load(&mut self, text: &str) -> anyhow::Result<Option<String>> {
        let runner = SimRunner::<G>::load(text)?;
        let render = oxel_core::save::render_of(text)?;
        self.runner = runner;
        self.clock = Clock::default();
        self.failed = false;
        self.loaded = true;
        self.release_all();
        Ok(render)
    }
}

#[cfg(test)]
mod tests {
    use oxel_core::{
        Action, ChunkCoord, ChunkSource, ChunkView, Dump, DumpError, NoChunks, Sim, Snapshot,
    };
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::KeyCode;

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

    /// Counts held ticks, and fails on the tick after the third one.
    struct Counter {
        held: u64,
    }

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
            Ok(Self { held: 0 })
        }
        fn required_chunks(&self, _: &Sim, _: &mut Vec<ChunkCoord>) {}
        fn tick(
            &mut self,
            _: &mut Sim,
            _: &ChunkView<'_, ()>,
            input: &InputFrame<Act>,
        ) -> anyhow::Result<()> {
            if self.held == 3 {
                anyhow::bail!("broken");
            }
            if input.held(Act::Go) {
                self.held += 1;
            }
            Ok(())
        }
        fn extract(&self, _: &Sim, _: &mut Snapshot) {}
        fn dump(&self, _: &Sim, out: &mut Dump) -> Result<(), DumpError> {
            out.resource("held", &self.held)
        }
    }

    const BINDINGS: &[(Input, Act)] = &[(Input::Key(KeyCode::Space), Act::Go)];
    const TICK: Duration = Duration::from_nanos(16_666_667);

    #[test]
    fn a_failed_tick_is_recorded_once_and_stops_the_session() {
        let mut s = Session::<Counter>::live(1, BINDINGS, None).expect("start");
        s.input(Input::Key(KeyCode::Space), true);
        let err = s.advance(TICK * 10).expect_err("fails on the fourth tick");
        assert!(format!("{err:#}").contains("tick 3: broken"), "{err:#}");
        assert!(s.finished());
        assert_eq!(s.ticks(), 3);
        // A redraw queued before the window closed runs nothing.
        assert_eq!(s.advance(TICK * 10).expect("no-op"), 1.0);
        let recording = s.recording().expect("live");
        assert_eq!(
            recording.ticks, 4,
            "the failing tick's input is recorded once"
        );
        let mut replay = Session::<Counter>::replay(&recording).expect("replay");
        let err = replay.advance(TICK * 4).expect_err("replays the failure");
        assert!(format!("{err:#}").contains("tick 3"), "{err:#}");
    }

    #[test]
    fn live_sessions_stop_at_their_limit() {
        let mut s = Session::<Counter>::live(1, BINDINGS, Some(2)).expect("start");
        s.set_scene(Some("island".to_owned()));
        assert_eq!(
            s.recording().expect("live recording").scene.as_deref(),
            Some("island")
        );
        assert_eq!(s.advance(TICK * 4).expect("ticks"), 1.0);
        assert_eq!(s.ticks(), 2);
        assert!(s.finished());
        let unlimited = Session::<Counter>::live(1, BINDINGS, None).expect("start");
        assert_eq!(unlimited.limit, MAX_TICKS);
    }

    #[test]
    fn windowed_audio_is_the_null_output() {
        let mut s = Session::<Counter>::live(1, BINDINGS, Some(5)).expect("start");
        assert!(!s.audio.output().logged(), "nothing logged before a tick");
        s.advance(TICK * 5).expect("ticks");
        assert_eq!(oxel_audio::Output::name(s.audio.output()), "null");
        assert!(s.audio.output().logged(), "said once that play is silent");
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
    enum Bad {
        High,
    }

    impl Action for Bad {
        const ALL: &'static [Self] = &[Bad::High];
        fn index(self) -> u32 {
            64
        }
    }

    struct BadGame;

    impl Game for BadGame {
        type Action = Bad;
        type Chunk = ();
        fn chunk_source() -> Box<dyn ChunkSource<()>> {
            Box::new(NoChunks)
        }
        fn start_chunks() -> Vec<ChunkCoord> {
            Vec::new()
        }
        fn new(_: &mut Sim, _: &ChunkView<'_, ()>) -> anyhow::Result<Self> {
            Ok(Self)
        }
        fn required_chunks(&self, _: &Sim, _: &mut Vec<ChunkCoord>) {}
        fn tick(
            &mut self,
            _: &mut Sim,
            _: &ChunkView<'_, ()>,
            _: &InputFrame<Bad>,
        ) -> anyhow::Result<()> {
            Ok(())
        }
        fn extract(&self, _: &Sim, _: &mut Snapshot) {}
        fn dump(&self, _: &Sim, _: &mut Dump) -> Result<(), DumpError> {
            Ok(())
        }
    }

    #[test]
    fn live_sessions_reject_bad_action_indices() {
        let err = Session::<BadGame>::live(1, &[], None)
            .err()
            .expect("index 64 is rejected");
        assert!(err.to_string().contains("below 64"), "{err}");
    }
}
