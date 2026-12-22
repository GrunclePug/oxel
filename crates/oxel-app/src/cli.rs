//! The command line every game shares.

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use clap::{Args, Parser, Subcommand};
use oxel_render::{AdapterChoice, WaterDebug};

/// An Oxel game.
#[derive(Parser, Debug)]
#[command(version, about)]
pub struct Cli {
    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// Run modes.
#[derive(Subcommand, Debug)]
pub enum Command {
    /// Play in a window.
    Play(PlayArgs),
    /// Play back a recording or script in a window.
    Replay(ReplayArgs),
    /// Play an input script offscreen, writing screenshots and state dumps.
    Headless(HeadlessArgs),
}

/// Arguments of `play`.
#[derive(Args, Debug)]
pub struct PlayArgs {
    /// Simulation seed.
    #[arg(long, default_value_t = 0)]
    pub seed: u64,
    /// Internal resolution; by default the canvas scale picked in the pause
    /// menu, else the game's default.
    #[arg(long)]
    pub res: Option<Resolution>,
    /// RON file mapping action names to replacement lists of keys, buttons or wheel inputs.
    #[arg(long)]
    pub bindings: Option<PathBuf>,
    /// Write the session's input here on exit, as an input script that replays it.
    #[arg(long)]
    pub record: Option<PathBuf>,
    /// Write the final state dump here on exit.
    #[arg(long)]
    pub dump: Option<PathBuf>,
    /// Quit after this many ticks.
    #[arg(long)]
    pub ticks: Option<u64>,
    /// Adapter: `auto`, `software` (lavapipe), or part of an adapter's name.
    #[arg(long, default_value = "auto")]
    pub adapter: AdapterChoice,
    /// Lighting tier: `raster`, or `rt` for ray-traced terms (needs ray queries).
    #[arg(long, default_value = "raster")]
    pub tier: oxel_render::Tier,
    /// Water diagnostic mode. See docs/demo.md for the list.
    #[arg(long, default_value = "off")]
    pub water_debug: WaterDebug,
    /// Write per-stage timings here on exit.
    #[arg(long)]
    pub profile: Option<PathBuf>,
}

/// Arguments of `replay`.
#[derive(Args, Debug)]
pub struct ReplayArgs {
    /// Recording or input script to play back (`*.input.ron`).
    pub file: PathBuf,
    /// Internal resolution.
    #[arg(long, default_value = "384x216")]
    pub res: Resolution,
    /// Write the final state dump here on exit.
    #[arg(long)]
    pub dump: Option<PathBuf>,
    /// Adapter: `auto`, `software` (lavapipe), or part of an adapter's name.
    #[arg(long, default_value = "auto")]
    pub adapter: AdapterChoice,
    /// Lighting tier: `raster`, or `rt` for ray-traced terms (needs ray queries).
    #[arg(long, default_value = "raster")]
    pub tier: oxel_render::Tier,
    /// Water diagnostic mode. See docs/demo.md for the list.
    #[arg(long, default_value = "off")]
    pub water_debug: WaterDebug,
    /// Write per-stage timings here on exit.
    #[arg(long)]
    pub profile: Option<PathBuf>,
}

/// Arguments of `headless`.
#[derive(Args, Debug)]
pub struct HeadlessArgs {
    /// Input script to play (`*.input.ron`).
    #[arg(long)]
    pub script: PathBuf,
    /// Ticks to run; defaults to the script's length. Ticks past its end have no input.
    #[arg(long)]
    pub ticks: Option<u64>,
    /// Simulation seed; defaults to the script's seed.
    #[arg(long)]
    pub seed: Option<u64>,
    /// Internal resolution.
    #[arg(long, default_value = "384x216")]
    pub res: Resolution,
    /// Ticks to save screenshots at, comma-separated.
    #[arg(long, value_delimiter = ',')]
    pub shots: Vec<u64>,
    /// Also save a screenshot every N ticks.
    #[arg(long)]
    pub shot_every: Option<u64>,
    /// Ticks to save state dumps at, comma-separated.
    #[arg(long, value_delimiter = ',')]
    pub dumps: Vec<u64>,
    /// Also save a dump every N ticks.
    #[arg(long)]
    pub dump_every: Option<u64>,
    /// Adapter: `auto`, `software` (lavapipe), or part of an adapter's name.
    #[arg(long, default_value = "auto")]
    pub adapter: AdapterChoice,
    /// Lighting tier: `raster`, or `rt` for ray-traced terms (needs ray queries).
    #[arg(long, default_value = "raster")]
    pub tier: oxel_render::Tier,
    /// Water diagnostic mode. See docs/demo.md for the list.
    #[arg(long, default_value = "off")]
    pub water_debug: WaterDebug,
    /// Also present to an offscreen display of this size, and save it with each screenshot.
    #[arg(long)]
    pub display: Option<Resolution>,
    /// Frames rendered per tick, at alpha 1/K, 2/K, ..., 1, to exercise interpolation.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=16))]
    pub subframes: u32,
    /// Measure pixel crawl between consecutive frames into `crawl.txt`.
    #[arg(long)]
    pub crawl: bool,
    /// Write per-stage timings to `profile.txt`.
    #[arg(long)]
    pub profile: bool,
    #[cfg(feature = "audio")]
    /// Mix the snapshots' sounds into `audio.wav` (48 kHz float stereo, one
    /// tick of frames per tick run) and write its checksum to `run.txt`.
    #[arg(long)]
    pub audio: bool,
    /// The anchored canvas: `on`, or `off` for the naive baseline.
    #[arg(long, default_value = "on", value_parser = on_off, action = clap::ArgAction::Set)]
    pub stabilize: bool,
    /// Save the simulation after tick TICK to PATH; repeatable.
    #[arg(long, num_args = 2, value_names = ["TICK", "PATH"], action = clap::ArgAction::Append)]
    pub save_at: Vec<String>,
    /// Start from this save instead of tick 0, playing the script from the save's tick.
    #[arg(long, conflicts_with = "seed")]
    pub load: Option<PathBuf>,
    /// Output directory.
    #[arg(long)]
    pub out: PathBuf,
}

fn on_off(s: &str) -> Result<bool, String> {
    match s {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(format!("{s:?} isn't on or off")),
    }
}

impl HeadlessArgs {
    /// Whether tick `t` gets a screenshot.
    pub fn shot_at(&self, t: u64) -> bool {
        self.shots.contains(&t)
            || self
                .shot_every
                .is_some_and(|n| n > 0 && t.is_multiple_of(n))
    }

    /// Checks the schedule against the run length.
    ///
    /// # Errors
    ///
    /// Rejects shot or dump ticks past `ticks`, and intervals of 0.
    pub fn check_schedule(&self, ticks: u64) -> Result<(), String> {
        for (what, list) in [("--shots", &self.shots), ("--dumps", &self.dumps)] {
            if let Some(t) = list.iter().find(|&&t| t > ticks) {
                return Err(format!("{what}: tick {t} is past the run's {ticks} ticks"));
            }
        }
        for (t, _) in self.saves()? {
            if t > ticks {
                return Err(format!(
                    "--save-at: tick {t} is past the run's {ticks} ticks"
                ));
            }
        }
        for (what, every) in [
            ("--shot-every", self.shot_every),
            ("--dump-every", self.dump_every),
        ] {
            if every == Some(0) {
                return Err(format!("{what} must be at least 1"));
            }
        }
        Ok(())
    }

    /// The `--save-at` pairs as ticks and paths.
    ///
    /// # Errors
    ///
    /// Rejects a tick that isn't a number.
    pub fn saves(&self) -> Result<Vec<(u64, PathBuf)>, String> {
        self.save_at
            .chunks(2)
            .map(|pair| match pair {
                [tick, path] => tick
                    .parse()
                    .map(|t| (t, PathBuf::from(path)))
                    .map_err(|_| format!("--save-at: {tick:?} isn't a tick")),
                _ => Err("--save-at takes a tick and a path".to_string()),
            })
            .collect()
    }

    /// Whether tick `t` gets a dump.
    pub fn dump_at(&self, t: u64) -> bool {
        self.dumps.contains(&t)
            || self
                .dump_every
                .is_some_and(|n| n > 0 && t.is_multiple_of(n))
    }
}

/// A `WIDTHxHEIGHT` size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolution {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl FromStr for Resolution {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bad = || format!("{s:?} isn't WIDTHxHEIGHT, such as 384x216");
        let (w, h) = s.split_once('x').ok_or_else(bad)?;
        let width: u32 = w.parse().map_err(|_| bad())?;
        let height: u32 = h.parse().map_err(|_| bad())?;
        if width < 2 || height < 2 || width > 8192 || height > 8192 {
            return Err(format!("{s:?}: each side must be 2 to 8192"));
        }
        if !width.is_multiple_of(2) || !height.is_multiple_of(2) {
            return Err(format!("{s:?}: both sides must be even"));
        }
        Ok(Self { width, height })
    }
}

impl fmt::Display for Resolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_resolutions() {
        let cases = [
            ("384x216", Some((384, 216))),
            ("320x180", Some((320, 180))),
            ("640x360", Some((640, 360))),
            ("321x180", None),
            ("320", None),
            ("0x180", None),
            ("320x180x2", None),
            ("ax b", None),
        ];
        for (text, want) in cases {
            let got = text.parse::<Resolution>().ok().map(|r| (r.width, r.height));
            assert_eq!(got, want, "{text}");
        }
    }

    #[test]
    fn schedules_shots_and_dumps() {
        let cli = Cli::try_parse_from([
            "game",
            "headless",
            "--script",
            "s.ron",
            "--out",
            "o",
            "--shots",
            "0,7",
            "--shot-every",
            "5",
            "--dumps",
            "3",
        ])
        .expect("parses");
        let Command::Headless(args) = cli.command else {
            panic!("headless");
        };
        let shots: Vec<u64> = (0..12).filter(|&t| args.shot_at(t)).collect();
        let dumps: Vec<u64> = (0..12).filter(|&t| args.dump_at(t)).collect();
        assert_eq!(shots, [0, 5, 7, 10]);
        assert_eq!(dumps, [3]);
        assert_eq!(args.subframes, 1);
        assert!(args.stabilize && !args.crawl && !args.profile);
        assert!(args.check_schedule(7).is_ok());
        assert!(args.check_schedule(6).is_err(), "shot at 7 is past 6 ticks");
    }

    #[test]
    fn parses_play_and_replay() {
        let cli = Cli::try_parse_from(["game", "play", "--record", "r.ron", "--ticks", "60"])
            .expect("parses");
        let Command::Play(args) = cli.command else {
            panic!("play");
        };
        assert_eq!(args.seed, 0);
        assert_eq!(args.record.as_deref(), Some(std::path::Path::new("r.ron")));
        assert_eq!(args.ticks, Some(60));
        assert_eq!(args.res, None);
        let cli = Cli::try_parse_from(["game", "replay", "r.ron"]).expect("parses");
        let Command::Replay(args) = cli.command else {
            panic!("replay");
        };
        assert_eq!(args.file, std::path::Path::new("r.ron"));
    }

    #[test]
    fn every_runner_accepts_the_same_water_debug_modes() {
        for runner in [
            &["game", "play"][..],
            &["game", "replay", "recording.ron"],
            &["game", "headless", "--script", "s.ron", "--out", "o"],
        ] {
            let parse = |mode| {
                let mut args = runner.to_vec();
                if let Some(name) = mode {
                    args.extend(["--water-debug", name]);
                }
                Cli::try_parse_from(args).map(|cli| match cli.command {
                    Command::Play(args) => args.water_debug,
                    Command::Replay(args) => args.water_debug,
                    Command::Headless(args) => args.water_debug,
                })
            };
            assert_eq!(parse(None).unwrap(), WaterDebug::Off);
            for (name, mode) in WaterDebug::MODES {
                assert_eq!(parse(Some(name)).unwrap(), mode);
            }
            assert!(parse(Some("missing")).is_err());
        }
    }

    #[test]
    fn parses_measurement_flags() {
        let parse = |extra: &[&str]| {
            let mut argv = vec!["game", "headless", "--script", "s", "--out", "o"];
            argv.extend_from_slice(extra);
            Cli::try_parse_from(argv)
        };
        let cli = parse(&[
            "--crawl",
            "--profile",
            "--stabilize",
            "off",
            "--subframes",
            "4",
        ])
        .expect("parses");
        let Command::Headless(args) = cli.command else {
            panic!("headless");
        };
        assert!(args.crawl && args.profile && !args.stabilize);
        assert_eq!(args.subframes, 4);
        assert!(parse(&["--stabilize", "maybe"]).is_err());
        assert!(parse(&["--subframes", "0"]).is_err());
    }

    #[test]
    fn parses_saves_and_loads() {
        let parse = |extra: &[&str]| {
            let mut argv = vec!["game", "headless", "--script", "s", "--out", "o"];
            argv.extend_from_slice(extra);
            Cli::try_parse_from(argv).map(|cli| match cli.command {
                Command::Headless(args) => args,
                _ => panic!("headless"),
            })
        };
        let args =
            parse(&["--save-at", "300", "a.ron", "--save-at", "602", "b.ron"]).expect("parses");
        assert_eq!(
            args.saves().expect("ticks"),
            [(300, PathBuf::from("a.ron")), (602, PathBuf::from("b.ron"))]
        );
        assert!(args.check_schedule(602).is_ok());
        assert!(args.check_schedule(601).is_err(), "a save past the run");
        let args = parse(&["--save-at", "x", "a.ron"]).expect("parses");
        assert!(args.saves().is_err());
        assert!(parse(&["--save-at", "300"]).is_err(), "no path");
        let args = parse(&["--load", "a.ron"]).expect("parses");
        assert_eq!(args.load.as_deref(), Some(std::path::Path::new("a.ron")));
        assert!(parse(&["--load", "a.ron", "--seed", "3"]).is_err());
    }

    #[test]
    fn rejects_zero_intervals() {
        let cli = Cli::try_parse_from([
            "game",
            "headless",
            "--script",
            "s",
            "--out",
            "o",
            "--dump-every",
            "0",
        ])
        .expect("parses");
        let Command::Headless(args) = cli.command else {
            panic!("headless");
        };
        let err = args.check_schedule(10).expect_err("zero interval");
        assert!(err.contains("--dump-every"), "{err}");
    }
}
