//! An endless block of rock, somebody who flies, and a drill. No physics.
mod game;
mod levels;
mod picture;
mod rock;
mod save;
mod stress;
mod text;
mod tour;
mod window;

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

#[derive(Parser)]
struct Options {
    /// Keep the holes in this file. Without it they are gone at the end.
    #[arg(long)]
    world: Option<PathBuf>,
    /// Fly a fixed tour without a window, and write pictures and times here.
    #[arg(long)]
    tour: Option<PathBuf>,
    /// Drill this many holes around the start, then time more of them.
    #[arg(long)]
    stress: Option<u32>,
    #[arg(long, default_value_t = 1920)]
    width: u32,
    #[arg(long, default_value_t = 1080)]
    height: u32,
}

fn main() -> Result<()> {
    let options = Options::parse();
    if let Some(holes) = options.stress {
        return stress::run(options.world.as_deref(), holes);
    }
    let game = game::Game::new(options.world.as_deref())?;
    let size = [options.width, options.height];
    match options.tour {
        Some(folder) => tour::fly(game, size, &folder),
        None => window::play(game, size),
    }
}
