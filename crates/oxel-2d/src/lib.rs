//! Draws and runs 2D pixel-art games on Oxel.
//!
//! A game keeps its rules in [`oxel_core::Game`], like any other Oxel game, and
//! adds a [`Scene`] that draws it. Its `main` is one call:
//! `oxel_2d::run::<MyScene>(&Client::new(name, version, SHEET, tiles).bindings(BINDINGS))`.
//!
//! Art is text: a [`Sheet`] holds the palette, the sprites and how each kind
//! of ground looks. The renderer packs it into one atlas and draws it at whole
//! multiples of its size. A [`Canvas`] draws the interface the same way.
//!
//! Escape pauses the game. A scene can draw a menu of its own there, whose
//! [`Shell`] changes keys, sound and the window. Games that save go on with the
//! last world.

mod art;
mod canvas;
mod cli;
mod frame;
mod headless;
mod menu;
mod options;
mod painter;
mod play;
mod scene;
mod worlds;

pub use art::{Art, ArtError, Sheet, SpriteId, TileLook};
pub use canvas::Canvas;
pub use cli::{Cli, Command, HeadlessArgs, PlayArgs, ReplayArgs, Size};
pub use frame::{Frame, Sprite, View, WALL};
pub use menu::{Saved, Shell};
pub use options::Options;
pub use oxel_app::Session;
pub use oxel_input::bindings::{Input, KeyCode, MouseButton};
pub use oxel_tiles::glam;
pub use oxel_ui::{UiContext, UiDrawList, srgb_rgb, srgb_rgba};
pub use painter::Painter;
pub use scene::{ActionOf, Client, Hud, Keys, Pointer, Scene};

use anyhow::Context as _;
use clap::{CommandFactory, FromArgMatches};
use oxel_core::{Game, InputScript};
use std::path::Path;
use std::process::ExitCode;

use worlds::World;

/// Parses the command line and runs the game. Errors go to stderr.
pub fn run<S: Scene>(client: &Client<ActionOf<S>>) -> ExitCode {
    let matches = Cli::command()
        .name(client.name)
        .version(client.version)
        .about(client.about)
        .get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(e) => e.exit(),
    };
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"))
        .try_init();
    match run_cli::<S>(cli, client) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}: {e:#}", client.name);
            ExitCode::FAILURE
        }
    }
}

fn run_cli<S: Scene>(cli: Cli, client: &Client<ActionOf<S>>) -> anyhow::Result<()> {
    match cli.command.unwrap_or_default() {
        Command::Play(args) => {
            // A recording must start where a replay can, and a limited run is a test.
            let alone = args.record.is_some() || args.dump.is_some() || args.ticks.is_some();
            let (session, world) = if alone || S::Game::SAVES.is_none() {
                let seed = args.seed.unwrap_or(0);
                (Session::live(seed, &client.bindings, args.ticks)?, None)
            } else {
                let (seed, text, mut world) = World::find(client.name, args.seed, args.new)?;
                let mut session = Session::live(seed, &client.bindings, None)?;
                if let Some(text) = text {
                    session
                        .load(&text)
                        .with_context(|| format!("load world {seed} (--new starts another)"))?;
                    world.loaded(session.ticks());
                }
                (session, Some(world))
            };
            let (result, session) =
                play::run::<S>(session, client, &args.adapter, args.zoom, world);
            // Written even after an error, since it reproduces the error.
            if let (Some(path), Some(script)) = (&args.record, session.recording()) {
                write(path, &script.to_ron())?;
            }
            result?;
            dump(&session, args.dump.as_deref())
        }
        Command::Replay(args) => {
            let session = Session::<S::Game>::replay(&script::<S>(&args.script)?)?;
            let (result, session) = play::run::<S>(session, client, &args.adapter, args.zoom, None);
            result?;
            dump(&session, args.dump.as_deref())
        }
        Command::Headless(args) => {
            headless::run::<S>(&args, &script::<S>(&args.script)?, client).map(|_| ())
        }
    }
}

fn script<S: Scene>(path: &Path) -> anyhow::Result<InputScript<ActionOf<S>>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    InputScript::parse(&text).with_context(|| format!("parse {}", path.display()))
}

fn write(path: &Path, text: &str) -> anyhow::Result<()> {
    oxel_core::save::write_atomic(path, text).with_context(|| format!("write {}", path.display()))
}

fn dump<G: Game>(session: &Session<G>, path: Option<&Path>) -> anyhow::Result<()> {
    match path {
        Some(path) => write(path, &session.runner().dump()?),
        None => Ok(()),
    }
}
