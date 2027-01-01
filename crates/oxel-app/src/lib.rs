//! Runner for Oxel games: shared command line, headless and windowed modes.
//!
//! A game's `main` is one call: `oxel_app::run::<MyGame>(&Client::new(name, version, assets).bindings(BINDINGS))`.

mod boot;
mod cli;
#[cfg(feature = "audio-device")]
mod device;
mod headless;
mod pause;
mod profile;
pub mod saves;
mod session;
pub mod settings;
#[cfg(feature = "audio")]
mod sound;
pub mod terrain;
mod window;

use std::process::ExitCode;

use anyhow::Context;
/// Clap is re-exported so games can extend the shared command without another dependency.
pub use clap;
use clap::{CommandFactory, FromArgMatches};
use oxel_asset::AssetSet;
use oxel_core::{Action, Game, InputScript};
use oxel_input::{bindings, router};
pub use oxel_ui::{UiDrawList, menu, ui};

pub use bindings::{Input, InputState, KeyCode, MouseButton, RELEASE_KEY};
pub use cli::{Cli, Command, HeadlessArgs, PlayArgs, ReplayArgs, Resolution};
pub use oxel_input::window::{Due, MAX_TICKS_PER_FRAME};
/// The fixed tick rate of the simulation.
pub type Clock = oxel_input::window::Clock<{ oxel_core::TICK_HZ }>;
pub use menu::{
    DeltaKind, IconGridLayout, IconLayer, IconSlotView, ItemTooltip, ProgressRow, TabItem,
    TooltipDelta, TooltipSocket, UiTheme, WindowConfig, WindowFrame,
};
#[cfg(feature = "audio")]
pub use oxel_audio;
pub use oxel_render::terrain::OceanDomain;
pub use oxel_render::{
    Look, LookFog, PortraitAttachment, PortraitSubject, TERRAIN_MATERIALS, TERRAIN_SURFACES,
    Terrain, TerrainField, TerrainSamples, Tonemap, srgb_rgb, srgb_rgba,
};
pub use profile::Profile;
pub use session::Session;
pub use ui::{DebugStats, GridLayout, SlotEvent, SlotRef, SlotView, UiContext, UiEvent, UiState};

/// Signature for client-provided immediate-mode UI rendering callbacks.
pub type UiFn = fn(&UiState<'_>, &mut UiContext, &mut UiDrawList);
#[cfg(feature = "audio")]
pub use sound::Sounder;
#[cfg(feature = "generated-terrain")]
pub use terrain::WorldField;
pub use terrain::{TerrainEnv, TerrainFn};

/// What the runner needs beyond the simulation. Kept out of the game's
/// library, so the simulation never depends on rendering or windowing.
#[derive(Clone)]
pub struct Client<A: Action + 'static> {
    /// Optional starting scene, also attached to recordings.
    pub scene: Option<String>,
    /// Binary name, for the command line, the window title and messages.
    pub name: &'static str,
    /// Version, for `--version`.
    pub version: &'static str,
    /// Meshes and textures for the renderer.
    pub assets: fn() -> AssetSet,
    /// How the renderer draws the game: exposure, tone map, shadows, fog.
    pub look: Look,
    /// Which inputs hold which actions in `play`. The runner keeps [`RELEASE_KEY`] for
    /// itself unless `Game::wants_escape` claims it for one of the game's screens.
    pub bindings: Vec<(Input, A)>,
    /// Optional immediate-mode UI rendering callback.
    pub ui: Option<UiFn>,
    /// Visual theme applied to menu windows and built-in pause/save menus.
    pub ui_theme: UiTheme,
    #[cfg(feature = "audio")]
    /// The sound bank the snapshots' [`oxel_core::SoundEvent`]s index.
    pub sounds: fn() -> Result<oxel_audio::SoundBank, oxel_audio::AudioError>,
    /// The game's terrain, if it has one: the runner calls it
    /// once before the simulation starts and draws what it returns.
    pub terrain: Option<TerrainFn>,
    /// Minutes of play between autosaves in `play` ([`saves::AUTOSAVE_MINUTES`]
    /// by default); 0 turns them off.
    pub autosave_minutes: u32,
    /// The canvas at 1x (384x216 by default). The pause menu scales it by 1x,
    /// 1.5x or 2x, and `play` remembers the choice.
    pub canvas: Resolution,
    /// The canvas scale `play` starts at until the player picks one, in halves
    /// of [`Client::canvas`]: 2 (1x) by default, 4 for 2x.
    pub canvas_halves: u32,
}

#[cfg(feature = "audio")]
/// An empty sound bank: the default for [`Client::sounds`].
pub fn no_sounds() -> Result<oxel_audio::SoundBank, oxel_audio::AudioError> {
    Ok(oxel_audio::SoundBank::default())
}

impl<A: Action + 'static> Client<A> {
    /// A client with only the fields that have no sensible default. Every other
    /// option starts at its default: [`Look::default`], no bindings beyond the
    /// runner's, an empty sound bank, no UI, no terrain and
    /// [`saves::AUTOSAVE_MINUTES`].
    /// Set the rest with the chained setters. Every option added later comes
    /// with a default, so games naming only what they use keep compiling.
    pub fn new(name: &'static str, version: &'static str, assets: fn() -> AssetSet) -> Self {
        Self {
            scene: None,
            name,
            version,
            assets,
            look: Look::default(),
            bindings: Vec::new(),
            ui: None,
            ui_theme: UiTheme::default(),
            #[cfg(feature = "audio")]
            sounds: no_sounds,
            terrain: None,
            autosave_minutes: saves::AUTOSAVE_MINUTES,
            canvas: Resolution {
                width: 384,
                height: 216,
            },
            canvas_halves: 2,
        }
    }

    /// Sets the 1x canvas and the scale `play` starts at, in halves (4 is 2x).
    #[must_use]
    pub fn canvas(mut self, base: Resolution, halves: u32) -> Self {
        self.canvas = base;
        self.canvas_halves = halves;
        self
    }

    /// Sets the terrain hook.
    #[must_use]
    pub fn terrain(mut self, terrain: TerrainFn) -> Self {
        self.terrain = Some(terrain);
        self
    }

    /// Selects the starting scene and checks that replays belong to it.
    #[must_use]
    pub fn scene(mut self, scene: impl Into<String>) -> Self {
        self.scene = Some(scene.into());
        self
    }

    /// Sets how the renderer draws the game.
    #[must_use]
    pub fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    /// Sets which inputs hold which actions in `play`.
    #[must_use]
    pub fn bindings(mut self, bindings: &[(Input, A)]) -> Self {
        self.bindings = bindings.to_vec();
        self
    }

    /// Sets the UI callback.
    #[must_use]
    pub fn ui(mut self, ui: UiFn) -> Self {
        self.ui = Some(ui);
        self
    }

    /// Sets the visual theme used by menu windows and built-in menus.
    #[must_use]
    pub fn ui_theme(mut self, theme: UiTheme) -> Self {
        self.ui_theme = theme;
        self
    }

    #[cfg(feature = "audio")]
    /// Sets the sound bank.
    #[must_use]
    pub fn sounds(
        mut self,
        sounds: fn() -> Result<oxel_audio::SoundBank, oxel_audio::AudioError>,
    ) -> Self {
        self.sounds = sounds;
        self
    }

    /// Sets the minutes of play between autosaves; 0 turns them off.
    #[must_use]
    pub fn autosave_minutes(mut self, minutes: u32) -> Self {
        self.autosave_minutes = minutes;
        self
    }
}

/// Parses the command line and runs the game. Errors are printed to stderr.
pub fn run<G: Game>(client: &Client<G::Action>) -> ExitCode {
    run_with::<G>(client, std::env::args_os())
}

/// Runs the game with `args` as its command line (the binary's name
/// first), for a binary that picks among several games by an argument of
/// its own and passes the rest on. Errors are printed to stderr.
pub fn run_with<G: Game>(
    client: &Client<G::Action>,
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> ExitCode {
    let matches = Cli::command()
        .name(client.name)
        .version(client.version)
        .get_matches_from(args);
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(e) => e.exit(),
    };
    run_cli::<G>(cli, client)
}

/// Runs an already parsed command, allowing games to add their own CLI options.
/// Games should configure their parser with the client's name and version.
/// Errors are printed as `<name>: <error>` and return a failure exit code.
pub fn run_cli<G: Game>(cli: Cli, client: &Client<G::Action>) -> ExitCode {
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"))
        .try_init();
    let result = match cli.command {
        Command::Play(args) => play::<G>(&args, client),
        Command::Replay(args) => replay::<G>(&args, client),
        Command::Headless(args) => headless::run::<G>(&args, client),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}: {e:#}", client.name);
            ExitCode::FAILURE
        }
    }
}

#[cfg(feature = "audio")]
fn window_audio<G: Game>(session: &mut Session<G>, bank: oxel_audio::SoundBank) {
    if bank.is_empty() {
        return;
    }
    #[cfg(feature = "audio-device")]
    match device::DeviceOutput::open() {
        Ok(output) => return session.set_output(bank, output),
        Err(e) => log::warn!("audio unavailable, continuing silently: {e:#}"),
    }
    session.set_sounds(bank);
}

fn play<G: Game>(args: &PlayArgs, client: &Client<G::Action>) -> anyhow::Result<()> {
    let mut configured;
    let client = if let Some(path) = &args.bindings {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("read bindings {}", path.display()))?;
        let changes =
            ron::from_str(&text).with_context(|| format!("parse bindings {}", path.display()))?;
        configured = client.clone();
        configured.bindings = bindings::rebound(&client.bindings, &changes)
            .with_context(|| format!("apply bindings {}", path.display()))?;
        &configured
    } else {
        client
    };
    #[cfg(feature = "audio")]
    let bank = (client.sounds)().context("build the sound bank")?;
    let (seed, ticks, record) = (args.seed, args.ticks, args.record.is_some());
    let start: boot::Start<'_, G> = Box::new(move || {
        let session = Session::<G>::live_in_scene(
            seed,
            &client.bindings,
            ticks,
            client.scene.clone(),
            record,
        )?;
        #[cfg(feature = "audio")]
        let session = {
            let mut session = session;
            window_audio(&mut session, bank);
            session
        };
        Ok(session)
    });
    // An explicit --res wins, then the player's saved choice, then the game's default.
    let settings_path = settings::settings_path(client.name);
    let saved = match &settings_path {
        Ok(path) => settings::Settings::read(path).unwrap_or_else(|e| {
            log::warn!("{e:#}; using default settings");
            settings::Settings::default()
        }),
        Err(_) => settings::Settings::default(),
    };
    let halves = saved
        .scale_halves
        .filter(|h| settings::SCALES.contains(h))
        .unwrap_or(client.canvas_halves);
    let options = window::Options {
        res: args
            .res
            .unwrap_or_else(|| settings::scaled(client.canvas, halves)),
        adapter: &args.adapter,
        tier: args.tier,
        water_debug: args.water_debug,
        live: true,
        settings: settings_path.ok(),
    };
    let mut profile = args.profile.as_ref().map(|_| Profile::default());
    let (result, session) = window::run(start, client, &options, profile.as_mut());
    let Some(session) = session else {
        return result.and_then(|()| not_started(args.dump.as_deref()));
    };
    // Written even when the run failed, since it reproduces the failure; but not
    // when no tick ran, so a run that never started keeps an earlier recording.
    let written = match (&args.record, session.recording()) {
        (Some(path), Some(recording)) if recording.ticks > 0 => {
            oxel_core::save::write_atomic(path, &recording.to_ron())
                .with_context(|| format!("record to {}", path.display()))
        }
        (Some(path), None) => {
            log::warn!(
                "not recording to {}: the full run can no longer replay from its seed",
                path.display()
            );
            Ok(())
        }
        _ => Ok(()),
    };
    match (result, written) {
        (Err(run), Err(write)) => {
            log::error!("{write:#}");
            return Err(run);
        }
        (Err(run), Ok(())) => return Err(run),
        (Ok(()), Err(write)) => return Err(write),
        (Ok(()), Ok(())) => {}
    }
    if let (Some(path), Some(p)) = (&args.profile, &profile) {
        write_profile(path, p, client, "play", &session)?;
    }
    finish(&session, args.dump.as_deref())
}

fn replay<G: Game>(args: &ReplayArgs, client: &Client<G::Action>) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(&args.file)
        .with_context(|| format!("read {}", args.file.display()))?;
    let script = InputScript::<G::Action>::parse(&text)
        .with_context(|| format!("parse {}", args.file.display()))?;
    check_scene(script.scene.as_deref(), client.scene.as_deref())?;
    #[cfg(feature = "audio")]
    let bank = (client.sounds)().context("build the sound bank")?;
    let file = &args.file;
    let start: boot::Start<'_, G> = Box::new(move || {
        // Older recordings may lack a label. Always start the selected scene.
        let session = Session::<G>::replay_in_scene(&script, client.scene.as_deref())
            .with_context(|| format!("replay {}", file.display()))?;
        #[cfg(feature = "audio")]
        let session = {
            let mut session = session;
            window_audio(&mut session, bank);
            session
        };
        Ok(session)
    });
    let options = window::Options {
        res: args.res,
        adapter: &args.adapter,
        tier: args.tier,
        water_debug: args.water_debug,
        live: false,
        settings: None,
    };
    let mut profile = args.profile.as_ref().map(|_| Profile::default());
    let (result, session) = window::run(start, client, &options, profile.as_mut());
    result?;
    let Some(session) = session else {
        return not_started(args.dump.as_deref());
    };
    if let (Some(path), Some(p)) = (&args.profile, &profile) {
        write_profile(path, p, client, "replay", &session)?;
    }
    finish(&session, args.dump.as_deref())
}

fn check_scene(recorded: Option<&str>, current: Option<&str>) -> anyhow::Result<()> {
    if let Some(scene) = recorded {
        anyhow::ensure!(
            Some(scene) == current,
            "recording is for scene {scene:?}, but this run is scene {}",
            current.map_or_else(|| "none".to_owned(), |s| format!("{s:?}"))
        );
    }
    Ok(())
}

/// The window closed while the terrain was still being built: nothing ran.
fn not_started(dump: Option<&std::path::Path>) -> anyhow::Result<()> {
    match dump {
        Some(path) => anyhow::bail!(
            "the window closed before the game started; no dump written to {}",
            path.display()
        ),
        None => {
            log::info!("the window closed before the game started");
            Ok(())
        }
    }
}

fn write_profile<G: Game>(
    path: &std::path::Path,
    profile: &Profile,
    client: &Client<G::Action>,
    mode: &str,
    session: &Session<G>,
) -> anyhow::Result<()> {
    let header = format!(
        "{} {} {mode}, {} ticks",
        client.name,
        client.version,
        session.ticks()
    );
    oxel_core::save::write_atomic(path, &profile.report(&header))?;
    Ok(())
}

/// Writes the final dump, if asked, and says where the run ended.
fn finish<G: Game>(session: &Session<G>, dump: Option<&std::path::Path>) -> anyhow::Result<()> {
    let tick = session.runner().sim.tick.0;
    log::info!("stopped at tick {tick}");
    if let Some(path) = dump {
        let text = session
            .runner()
            .dump()
            .with_context(|| format!("dump at tick {tick}"))?;
        oxel_core::save::write_atomic(path, &text)?;
    }
    Ok(())
}

#[cfg(test)]
mod scene_tests {
    #[test]
    fn scene_compatibility() {
        for current in [None, Some("gallery"), Some("island")] {
            assert!(super::check_scene(None, current).is_ok());
        }
        assert!(super::check_scene(Some("island"), Some("island")).is_ok());
        for current in [None, Some("gallery")] {
            let err = super::check_scene(Some("island"), current)
                .expect_err("mismatch")
                .to_string();
            assert!(
                err.contains("island") && err.contains(current.unwrap_or("none")),
                "{err}"
            );
        }
    }
}
