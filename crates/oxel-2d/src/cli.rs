//! The command line every 2D game shares.

use std::path::PathBuf;
use std::str::FromStr;

use clap::{Args, Parser, Subcommand};
use oxel_render::AdapterChoice;

/// A 2D Oxel game.
#[derive(Parser, Debug)]
#[command(version, about)]
pub struct Cli {
    /// What to do; plays when left out.
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Run modes.
#[derive(Subcommand, Debug)]
pub enum Command {
    /// Play in a window.
    Play(PlayArgs),
    /// Play back a recording or script in a window.
    Replay(ReplayArgs),
    /// Play a script offscreen, writing screenshots and a state dump.
    Headless(HeadlessArgs),
}

impl Default for Command {
    fn default() -> Self {
        Self::Play(PlayArgs::default())
    }
}

/// Arguments of `play`.
#[derive(Args, Debug, Default)]
pub struct PlayArgs {
    /// The world with this seed, saved or new. Goes on with the last one
    /// played when left out.
    #[arg(long)]
    pub seed: Option<u64>,
    /// Start a new world, over again if the seed already has one.
    #[arg(long)]
    pub new: bool,
    /// Screen pixels per art pixel; picked from the window's height by default.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=16))]
    pub zoom: Option<u32>,
    /// Write the session's input here on exit, as a script that replays it.
    /// The world is a new one and isn't saved, also with `--dump` or `--ticks`.
    #[arg(long)]
    pub record: Option<PathBuf>,
    /// Write the final state here on exit.
    #[arg(long)]
    pub dump: Option<PathBuf>,
    /// Quit after this many ticks.
    #[arg(long)]
    pub ticks: Option<u64>,
    /// Adapter: `auto`, `software` (lavapipe), or part of an adapter's name.
    #[arg(long, default_value = "auto")]
    pub adapter: AdapterChoice,
}

/// Arguments of `replay`.
#[derive(Args, Debug)]
pub struct ReplayArgs {
    /// The recording or script.
    pub script: PathBuf,
    /// Screen pixels per art pixel; picked from the window's height by default.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=16))]
    pub zoom: Option<u32>,
    /// Write the final state here on exit.
    #[arg(long)]
    pub dump: Option<PathBuf>,
    /// Adapter: `auto`, `software` (lavapipe), or part of an adapter's name.
    #[arg(long, default_value = "auto")]
    pub adapter: AdapterChoice,
}

/// Arguments of `headless`.
#[derive(Args, Debug)]
pub struct HeadlessArgs {
    /// The recording or script.
    #[arg(long)]
    pub script: PathBuf,
    /// Directory for the screenshots and the final `dump.ron`.
    #[arg(long)]
    pub out: PathBuf,
    /// Ticks to take a screenshot after, separated by commas; 0 is the start.
    #[arg(long, value_delimiter = ',')]
    pub shots: Vec<u64>,
    /// Screenshot size.
    #[arg(long, default_value = "960x540")]
    pub size: Size,
    /// Screen pixels per art pixel; picked from the height by default.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=16))]
    pub zoom: Option<u32>,
    /// Adapter: `auto`, `software` (lavapipe), or part of an adapter's name.
    #[arg(long, default_value = "auto")]
    pub adapter: AdapterChoice,
}

/// A picture's size, written `960x540`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
}

impl FromStr for Size {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let side = |s: &str| {
            s.parse::<u32>()
                .ok()
                .filter(|side| (16..=8192).contains(side))
        };
        s.split_once('x')
            .and_then(|(w, h)| Some((side(w)?, side(h)?)))
            .map(|(width, height)| Self { width, height })
            .ok_or_else(|| format!("{s:?} isn't a size like 960x540, from 16 to 8192 a side"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_by_default_and_reads_sizes() {
        let cli = Cli::parse_from(["game"]);
        assert!(cli.command.is_none());
        assert_eq!(
            "640x360".parse(),
            Ok(Size {
                width: 640,
                height: 360
            })
        );
        for bad in ["", "640", "640x", "0x360", "640x9000", "axb"] {
            assert!(bad.parse::<Size>().is_err(), "{bad}");
        }
    }
}
