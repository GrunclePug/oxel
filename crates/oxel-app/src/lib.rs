//! Runner for Oxel games: shared command line, headless and windowed modes.
//!
//! A game's `main` is one call: `oxel_app::run::<MyGame>(&Client::new(name, version, assets).bindings(BINDINGS))`.

mod bindings;
mod cli;
mod clock;
mod headless;
mod profile;
mod router;
pub mod saves;
mod session;
mod sound;
pub mod terrain;
pub mod ui;
mod window;

use std::process::ExitCode;

use anyhow::Context;
use clap::{CommandFactory, FromArgMatches};
use oxel_asset::AssetSet;
use oxel_core::{Action, Game, InputScript};
pub use oxel_render::UiDrawList;

pub use bindings::{Input, InputState, KeyCode, MouseButton, RELEASE_KEY};
pub use cli::{Cli, Command, HeadlessArgs, PlayArgs, ReplayArgs, Resolution};
pub use clock::{Clock, Due, MAX_TICKS_PER_FRAME};
pub use oxel_audio;
pub use oxel_render::{
    Look, LookFog, TERRAIN_SURFACES, Terrain, TerrainField, TerrainSamples, Tonemap,
};
pub use profile::Profile;
pub use session::Session;
pub use ui::{DebugStats, UiContext, UiEvent, UiState};

/// Signature for client-provided immediate-mode UI rendering callbacks.
pub type UiFn = fn(&UiState<'_>, &mut UiContext, &mut UiDrawList);
pub use sound::Sounder;
pub use terrain::WorldField;

/// What the runner needs beyond the simulation. Kept out of the game's
/// library, so the simulation never depends on rendering or windowing.
pub struct Client<A: Action + 'static> {
    /// Binary name, for the command line, the window title and messages.
    pub name: &'static str,
    /// Version, for `--version`.
    pub version: &'static str,
    /// Meshes and textures for the renderer.
    pub assets: fn() -> AssetSet,
    /// How the renderer draws the game: exposure, tone map, shadows, fog.
    pub look: Look,
    /// Which inputs hold which actions in `play`. [`RELEASE_KEY`] is the runner's own.
    pub bindings: &'static [(Input, A)],
    /// Optional immediate-mode UI rendering callback.
    pub ui: Option<UiFn>,
    /// The sound bank the snapshots' [`oxel_core::SoundEvent`]s index (SPEC 5.21).
    pub sounds: fn() -> Result<oxel_audio::SoundBank, oxel_audio::AudioError>,
    /// Minutes of play between autosaves in `play` ([`saves::AUTOSAVE_MINUTES`]
    /// by default); 0 turns them off.
    pub autosave_minutes: u32,
}

/// An empty sound bank: the default for [`Client::sounds`].
pub fn no_sounds() -> Result<oxel_audio::SoundBank, oxel_audio::AudioError> {
    Ok(oxel_audio::SoundBank::default())
}

impl<A: Action + 'static> Client<A> {
    /// A client with only the fields that have no sensible default. Every other
    /// option starts at its default: [`Look::default`], no bindings beyond the
    /// runner's, an empty sound bank, no UI and [`saves::AUTOSAVE_MINUTES`].
    /// Set the rest with the chained setters. Every option added later comes
    /// with a default, so games naming only what they use keep compiling.
    pub fn new(name: &'static str, version: &'static str, assets: fn() -> AssetSet) -> Self {
        Self {
            name,
            version,
            assets,
            look: Look::default(),
            bindings: &[],
            ui: None,
            sounds: no_sounds,
            autosave_minutes: saves::AUTOSAVE_MINUTES,
        }
    }

    /// Sets how the renderer draws the game.
    #[must_use]
    pub fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    /// Sets which inputs hold which actions in `play`.
    #[must_use]
    pub fn bindings(mut self, bindings: &'static [(Input, A)]) -> Self {
        self.bindings = bindings;
        self
    }

    /// Sets the UI callback.
    #[must_use]
    pub fn ui(mut self, ui: UiFn) -> Self {
        self.ui = Some(ui);
        self
    }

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
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let matches = Cli::command()
        .name(client.name)
        .version(client.version)
        .get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(e) => e.exit(),
    };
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

fn play<G: Game>(args: &PlayArgs, client: &Client<G::Action>) -> anyhow::Result<()> {
    let mut session = Session::<G>::live(args.seed, client.bindings, args.ticks)?;
    session.set_sounds((client.sounds)().context("build the sound bank")?);
    let options = window::Options {
        res: args.res,
        adapter: &args.adapter,
        live: true,
    };
    let mut profile = args.profile.as_ref().map(|_| Profile::default());
    let result = window::run(&mut session, client, &options, profile.as_mut());
    // Written even when the run failed, since it reproduces the failure; but not
    // when no tick ran, so a run that never started keeps an earlier recording.
    let written = match (&args.record, session.recording()) {
        (Some(path), Some(recording)) if recording.ticks > 0 => {
            window::write_atomic(path, &recording.to_ron())
                .with_context(|| format!("record to {}", path.display()))
        }
        (Some(path), None) => {
            log::warn!(
                "not recording to {}: a save was loaded, so the run no longer replays from its seed",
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
    let mut session =
        Session::<G>::replay(&script).with_context(|| format!("replay {}", args.file.display()))?;
    session.set_sounds((client.sounds)().context("build the sound bank")?);
    let options = window::Options {
        res: args.res,
        adapter: &args.adapter,
        live: false,
    };
    let mut profile = args.profile.as_ref().map(|_| Profile::default());
    window::run(&mut session, client, &options, profile.as_mut())?;
    if let (Some(path), Some(p)) = (&args.profile, &profile) {
        write_profile(path, p, client, "replay", &session)?;
    }
    finish(&session, args.dump.as_deref())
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
    window::write_atomic(path, &profile.report(&header))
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
        window::write_atomic(path, &text)?;
    }
    Ok(())
}
