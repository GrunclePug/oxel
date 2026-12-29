//! The windowed loop without the window: real time in, ticks out, input recorded or replayed.

use std::time::Duration;

use anyhow::Context;
#[cfg(feature = "audio")]
use oxel_audio::{NullOutput, Output, SoundBank};
use oxel_core::{Game, InputFrame, InputScript, MAX_TICKS, SimRunner, check_actions};

use crate::bindings::{Input, InputState};
use crate::clock::Clock;
#[cfg(feature = "audio")]
use crate::sound::Sounder;

enum Source<A: oxel_core::Action> {
    Live {
        input: InputState<A>,
        frames: Option<Vec<InputFrame<A>>>,
        remaining: Option<u64>,
    },
    Replay {
        frames: Vec<InputFrame<A>>,
    },
}

/// A game running against real time, as `play` and `replay` run it.
///
/// Live sessions can record input up to the script length limit. Replaying
/// a script uses its saved frames and stops at the last tick.
pub struct Session<G: Game> {
    runner: SimRunner<G>,
    seed: u64,
    scene: Option<String>,
    clock: Clock,
    source: Source<G::Action>,
    failed: bool,
    #[cfg(feature = "audio")]
    audio: Sounder<Box<dyn Output + Send>>,
    /// Paces the sound of a paused game.
    #[cfg(feature = "audio")]
    idle: Clock,
    /// Sounds of a paused game that wait for the next block.
    #[cfg(feature = "audio")]
    waiting: Vec<oxel_core::SoundEvent>,
}

#[cfg(feature = "audio")]
/// Constructing a session never opens a device.
fn silent() -> Sounder<Box<dyn Output + Send>> {
    Sounder::new(SoundBank::default(), Box::new(NullOutput::default()))
}

impl<G: Game> Session<G> {
    /// Starts a live session with `seed`, reading input through `bindings`.
    /// An explicit limit counts ticks played in this session across loads.
    /// Recording stops after [`MAX_TICKS`] even if play continues.
    ///
    /// # Errors
    ///
    /// Returns invalid action indices and the game's start-up errors.
    pub fn live(
        seed: u64,
        bindings: &[(Input, G::Action)],
        limit: Option<u64>,
    ) -> anyhow::Result<Self> {
        Self::live_in_scene(seed, bindings, limit, None, true)
    }

    pub(crate) fn live_in_scene(
        seed: u64,
        bindings: &[(Input, G::Action)],
        limit: Option<u64>,
        scene: Option<String>,
        record: bool,
    ) -> anyhow::Result<Self> {
        check_actions::<G::Action>()?;
        anyhow::ensure!(bindings.len() <= 64, "at most 64 bindings");
        Ok(Self {
            runner: SimRunner::new_in_scene(seed, scene.as_deref()).context("start game")?,
            seed,
            scene,
            clock: Clock::default(),
            source: Source::Live {
                input: InputState::new(bindings),
                frames: record.then(Vec::new),
                remaining: limit,
            },
            failed: false,
            #[cfg(feature = "audio")]
            audio: silent(),
            #[cfg(feature = "audio")]
            idle: Clock::default(),
            #[cfg(feature = "audio")]
            waiting: Vec::new(),
        })
    }

    /// Starts replaying `script` with its seed. It finishes at the script's end.
    ///
    /// # Errors
    ///
    /// Returns script compile errors and the game's start-up errors.
    pub fn replay(script: &InputScript<G::Action>) -> anyhow::Result<Self> {
        Self::replay_in_scene(script, None)
    }

    pub(crate) fn replay_in_scene(
        script: &InputScript<G::Action>,
        scene: Option<&str>,
    ) -> anyhow::Result<Self> {
        let frames = script.compile().context("compile script")?;
        Ok(Self {
            runner: SimRunner::new_in_scene(script.seed, scene).context("start game")?,
            seed: script.seed,
            scene: script.scene.clone(),
            clock: Clock::default(),
            source: Source::Replay { frames },
            failed: false,
            #[cfg(feature = "audio")]
            audio: silent(),
            #[cfg(feature = "audio")]
            idle: Clock::default(),
            #[cfg(feature = "audio")]
            waiting: Vec::new(),
        })
    }

    #[cfg(feature = "audio")]
    /// Mixes the snapshots' sound events silently.
    pub fn set_sounds(&mut self, bank: SoundBank) {
        self.set_output(bank, NullOutput::default());
    }

    #[cfg(feature = "audio")]
    /// Sends the mixed sound of future ticks to a game-supplied output.
    pub fn set_output(&mut self, bank: SoundBank, output: impl Output + Send + 'static) {
        self.audio = Sounder::new(bank, Box::new(output));
    }

    #[cfg(feature = "audio")]
    /// Sets the gain of one bus, or of everything for `None`, from 0 up. It
    /// lasts until the output changes.
    pub fn set_volume(&mut self, bus: Option<oxel_audio::Bus>, gain: f32) {
        self.audio.set_volume(bus, gain);
    }

    /// Changes a live session's bindings without changing recorded frames.
    ///
    /// # Errors
    ///
    /// Returns an error during replay or if [`InputState::rebind`] rejects the bindings.
    pub fn rebind(
        &mut self,
        changes: &std::collections::BTreeMap<G::Action, Vec<Input>>,
    ) -> anyhow::Result<()> {
        let Source::Live { input, .. } = &mut self.source else {
            anyhow::bail!("cannot rebind during replay");
        };
        input.rebind(changes)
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
                Source::Live { input, frames, .. } => {
                    let frame = input.frame();
                    if let Some(history) = frames {
                        if history.len() as u64 == MAX_TICKS {
                            log::warn!("recording exceeded {MAX_TICKS} ticks, discarding it");
                            *frames = None;
                        } else {
                            history.push(frame);
                        }
                    }
                    frame
                }
                Source::Replay { frames } => {
                    let i = usize::try_from(t).context("tick index")?;
                    frames.get(i).copied().unwrap_or_default()
                }
            };
            if let Err(e) = self.step(&frame) {
                // The world may be half-updated, and the tick counter didn't move:
                // stepping again would record a second frame for the same tick.
                return Err(e.context(format!("tick {t}")));
            }
            // Audio reads the snapshot and renders the tick's frames; nothing
            // flows back into the simulation.
            #[cfg(feature = "audio")]
            self.audio.tick(self.runner.curr());
        }
        Ok(if self.finished() { 1.0 } else { due.alpha })
    }

    #[cfg(feature = "audio")]
    /// Passes `elapsed` real time without running a tick, for a paused game
    /// whose menu makes sounds. Loops stop until the game goes on.
    pub fn idle(
        &mut self,
        elapsed: Duration,
        sounds: impl IntoIterator<Item = oxel_core::SoundEvent>,
    ) {
        self.waiting.extend(sounds);
        for _ in 0..self.idle.advance(elapsed).ticks {
            let still = oxel_core::Snapshot {
                camera: self.runner.curr().camera,
                sounds: std::mem::take(&mut self.waiting),
                ..oxel_core::Snapshot::default()
            };
            self.audio.tick(&still);
        }
    }

    fn step(&mut self, frame: &InputFrame<G::Action>) -> anyhow::Result<()> {
        if let Err(error) = self.runner.step(frame) {
            self.failed = true;
            return Err(error);
        }
        if let Source::Live {
            remaining: Some(left),
            ..
        } = &mut self.source
        {
            *left = left.saturating_sub(1);
        }
        Ok(())
    }

    /// Whether the session has run all its ticks, or stopped on an error.
    pub fn finished(&self) -> bool {
        self.failed
            || match &self.source {
                Source::Live { remaining, .. } => *remaining == Some(0),
                Source::Replay { frames } => self.ticks() >= frames.len() as u64,
            }
    }

    /// Ticks run so far.
    pub fn ticks(&self) -> u64 {
        self.runner.sim.tick.0
    }

    /// The game and its snapshots.
    pub fn runner(&self) -> &SimRunner<G> {
        &self.runner
    }

    /// Whether a player's input drives it, and not a script.
    pub fn is_live(&self) -> bool {
        matches!(self.source, Source::Live { .. })
    }

    /// The seed the session runs with.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// A replayable history, if recording is enabled, still fits in a
    /// script and hasn't been invalidated by a load or a menu action.
    pub fn recording(&self) -> Option<InputScript<G::Action>> {
        let Source::Live {
            frames: Some(frames),
            ..
        } = &self.source
        else {
            return None;
        };
        let mut script = InputScript::record(self.seed, frames);
        script.scene = self.scene.clone();
        Some(script)
    }

    fn reset_input(&mut self) {
        if let Source::Live { input, frames, .. } = &mut self.source {
            *frames = None;
            input.reset();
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
    /// Rejected actions leave the session unchanged. If the following tick
    /// fails, the session stops and returns the simulation error.
    pub fn go_to(&mut self, index: usize) -> anyhow::Result<()> {
        let runner = &mut self.runner;
        runner.game.go_to(&mut runner.sim, index)?;
        self.reset_input();
        // One still tick at once, so the camera, collision, water and snapshot
        // all stand at the new place before anything draws or saves it; then a
        // cut, so the first frame doesn't sweep across the world.
        self.step(&InputFrame::default())?;
        self.runner.cut();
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
    /// Rejected actions leave the session unchanged. If the following tick
    /// fails, the session stops and returns the simulation error.
    pub fn choose(&mut self, choice: usize, option: usize) -> anyhow::Result<()> {
        let runner = &mut self.runner;
        runner.game.choose(&mut runner.sim, choice, option)?;
        self.reset_input();
        self.step(&InputFrame::default())?;
        self.runner.cut();
        Ok(())
    }

    /// Labels live recordings. This does not change the starting world of
    /// the live session or of [`Self::replay`].
    pub fn set_scene(&mut self, scene: Option<String>) {
        self.scene = scene;
    }

    /// The current tick as save text, with the renderer's
    /// frame-to-frame state and list metadata when given.
    ///
    /// # Errors
    ///
    /// Returns the game's save errors.
    pub fn save(
        &self,
        render: Option<&str>,
        meta: Option<&oxel_core::save::SaveMeta>,
    ) -> anyhow::Result<String> {
        Ok(self.runner.save_with(render, meta)?)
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
        let (runner, render) = SimRunner::<G>::load_with_render(text)?;
        self.seed = runner.sim.seed();
        self.runner = runner;
        self.clock = Clock::default();
        self.failed = false;
        self.reset_input();
        Ok(render)
    }
}

#[cfg(test)]
mod tests {
    use oxel_chunks::{Address, CubeSource, Empty, View};
    use oxel_core::{Action, Dump, DumpError, Sim, Snapshot};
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
        fn chunk_source() -> Box<dyn CubeSource<()>> {
            Box::new(Empty)
        }
        fn start_chunks() -> Vec<Address> {
            Vec::new()
        }
        fn new(_: &mut Sim, _: &View<'_, ()>) -> anyhow::Result<Self> {
            Ok(Self { held: 0 })
        }
        fn new_in_scene(_: &mut Sim, _: &View<'_, ()>, scene: &str) -> anyhow::Result<Self> {
            Ok(Self {
                held: scene.parse()?,
            })
        }
        fn required_chunks(&self, _: &Sim, _: &mut Vec<Address>) {}
        fn tick(
            &mut self,
            _: &mut Sim,
            _: &View<'_, ()>,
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
        fn go_to(&mut self, _: &mut Sim, index: usize) -> anyhow::Result<()> {
            anyhow::ensure!(index == 0, "missing place");
            self.held = 3;
            Ok(())
        }
        fn dump(&self, _: &Sim, out: &mut Dump) -> Result<(), DumpError> {
            out.resource("held", &self.held)
        }
    }

    const BINDINGS: &[(Input, Act)] = &[(Input::Key(KeyCode::Space), Act::Go)];
    const TICK: Duration = Duration::from_nanos(16_666_667);

    #[test]
    fn live_and_replay_start_in_the_same_scene() {
        let mut live =
            Session::<Counter>::live_in_scene(1, BINDINGS, None, Some("2".into()), true).unwrap();
        assert_eq!(live.runner.game.held, 2);
        live.advance(TICK).unwrap();
        let script = live.recording().unwrap();
        let replay = Session::<Counter>::replay_in_scene(&script, Some("2")).unwrap();
        assert_eq!(replay.runner.game.held, 2);
    }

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
    fn rejected_jumps_leave_play_running_but_a_failed_tick_stops_it() {
        let mut session = Session::<Counter>::live(1, BINDINGS, None).unwrap();
        assert_eq!(session.go_to(1).unwrap_err().to_string(), "missing place");
        assert!(!session.finished());
        assert_eq!(session.go_to(0).unwrap_err().to_string(), "broken");
        assert!(session.finished());
        assert!(session.recording().is_none());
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
        let replay = Session::<Counter>::replay(&s.recording().unwrap()).unwrap();
        assert_eq!(
            replay.runner.game.held, 0,
            "the recording label is metadata"
        );
        let mut unlimited = Session::<Counter>::live(1, BINDINGS, None).expect("start");
        unlimited.runner.sim.tick.0 = MAX_TICKS;
        unlimited.advance(TICK).unwrap();
        assert_eq!(unlimited.ticks(), MAX_TICKS + 1);
        assert!(!unlimited.finished());
    }

    #[cfg(feature = "audio")]
    #[test]
    fn sessions_start_silent_even_with_device_support() {
        fn check_send<T: Send>() {}
        check_send::<Session<Counter>>();
        let mut s = Session::<Counter>::live(1, BINDINGS, Some(5)).expect("start");
        s.advance(TICK * 5).expect("ticks");
        assert_eq!(oxel_audio::Output::name(s.audio.output()), "null");
        s.set_output(SoundBank::default(), oxel_audio::MemoryOutput::default());
        assert_eq!(s.audio.output().name(), "memory");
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
        fn chunk_source() -> Box<dyn CubeSource<()>> {
            Box::new(Empty)
        }
        fn start_chunks() -> Vec<Address> {
            Vec::new()
        }
        fn new(_: &mut Sim, _: &View<'_, ()>) -> anyhow::Result<Self> {
            Ok(Self)
        }
        fn required_chunks(&self, _: &Sim, _: &mut Vec<Address>) {}
        fn tick(
            &mut self,
            _: &mut Sim,
            _: &View<'_, ()>,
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
