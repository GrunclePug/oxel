//! Draws and runs 2D pixel-art games on Oxel.
//!
//! A game keeps its rules in [`oxel_core::Game`], like any other Oxel game, and
//! adds a [`Scene`] that draws it. Its `main` is one call:
//! `oxel_2d::run::<MyScene>(&Client::new(name, version, SHEET, tiles).bindings(BINDINGS))`.
//!
//! Art is text: a [`Sheet`] holds the palette, the sprites and how each kind
//! of ground looks. The renderer packs it into one atlas and draws it at whole
//! multiples of its size. A [`Canvas`] draws the interface the same way.

mod art;
mod canvas;
mod cli;
mod frame;
mod headless;
mod painter;
mod play;
mod scene;

pub use art::{Art, ArtError, Sheet, SpriteId, TileLook};
pub use canvas::Canvas;
pub use cli::{Cli, Command, HeadlessArgs, PlayArgs, ReplayArgs, Size};
pub use frame::{Frame, Sprite, View};
pub use oxel_app::Session;
pub use oxel_input::bindings::{Input, KeyCode, MouseButton};
pub use oxel_tiles::glam;
pub use oxel_ui::{UiContext, UiDrawList, srgb_rgb, srgb_rgba};
pub use painter::Painter;
pub use scene::{Client, Hud, Pointer, Scene};

use anyhow::Context as _;
use clap::{CommandFactory, FromArgMatches};
use oxel_core::{Game, InputScript};
use std::path::Path;
use std::process::ExitCode;

type Act<S> = <<S as Scene>::Game as Game>::Action;

/// Parses the command line and runs the game. Errors go to stderr.
pub fn run<S: Scene>(client: &Client<Act<S>>) -> ExitCode {
    let matches = Cli::command()
        .name(client.name)
        .version(client.version)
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

fn run_cli<S: Scene>(cli: Cli, client: &Client<Act<S>>) -> anyhow::Result<()> {
    match cli.command.unwrap_or_default() {
        Command::Play(args) => {
            let session = Session::<S::Game>::live(args.seed, &client.bindings, args.ticks)?;
            let (result, session) = play::run::<S>(session, client, &args.adapter, args.zoom);
            // Written even after an error, since it reproduces the error.
            if let (Some(path), Some(script)) = (&args.record, session.recording()) {
                write(path, &script.to_ron())?;
            }
            result?;
            dump(&session, args.dump.as_deref())
        }
        Command::Replay(args) => {
            let session = Session::<S::Game>::replay(&script::<S>(&args.script)?)?;
            let (result, session) = play::run::<S>(session, client, &args.adapter, args.zoom);
            result?;
            dump(&session, args.dump.as_deref())
        }
        Command::Headless(args) => {
            headless::run::<S>(&args, &script::<S>(&args.script)?, client).map(|_| ())
        }
    }
}

fn script<S: Scene>(path: &Path) -> anyhow::Result<InputScript<Act<S>>> {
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
