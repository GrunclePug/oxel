//! `oxel-demo`: walk a small lamplit gallery on the Oxel engine, or, with
//! `--island` before or after the subcommand, a generated island.

use std::process::ExitCode;

use oxel_app::clap::{self, CommandFactory, FromArgMatches, Parser};
use oxel_demo::client;
use oxel_demo::water_frames;

#[derive(Parser)]
struct Options {
    /// Explore the generated island instead of the gallery.
    #[arg(long, global = true)]
    island: bool,
    /// Walk the hall stairs in cutaway at this height in decimetres.
    #[arg(long, global = true, value_parser = ["14", "18", "21"], conflicts_with = "island")]
    stairs: Option<String>,
    /// Inspect a fixed river, lake or ocean frame.
    #[arg(long, global = true, value_parser = water_frames::FRAMES, conflicts_with_all = ["island", "stairs"])]
    water_frame: Option<String>,
    #[command(flatten)]
    engine: oxel_app::Cli,
}

/// The demo's parser, named and versioned from its client so `--help`,
/// `--version` and the `<name>:` error prefix agree.
fn command() -> clap::Command {
    let client = client::gallery();
    Options::command()
        .name(client.name)
        .version(client.version)
        .about(env!("CARGO_PKG_DESCRIPTION"))
}

fn main() -> ExitCode {
    let options = match Options::from_arg_matches(&command().get_matches()) {
        Ok(options) => options,
        Err(e) => e.exit(),
    };
    if let Some(shot) = options.water_frame {
        let client = water_frames::client(&shot).scene(shot.clone());
        match shot.as_str() {
            "bend-bank" => oxel_app::run_cli::<water_frames::Fixed<0>>(options.engine, &client),
            "bend-above" => oxel_app::run_cli::<water_frames::Fixed<1>>(options.engine, &client),
            "lake-shore" => oxel_app::run_cli::<water_frames::Fixed<2>>(options.engine, &client),
            "lake-under" => oxel_app::run_cli::<water_frames::Fixed<4>>(options.engine, &client),
            "lake-bed" => oxel_app::run_cli::<water_frames::Fixed<5>>(options.engine, &client),
            "lake-grazing" => oxel_app::run_cli::<water_frames::Fixed<6>>(options.engine, &client),
            "lake-waterline" => {
                oxel_app::run_cli::<water_frames::Fixed<7>>(options.engine, &client)
            }
            "bend-downstream" => {
                oxel_app::run_cli::<water_frames::Fixed<8>>(options.engine, &client)
            }
            "bend-bank-figure" => {
                oxel_app::run_cli::<water_frames::Fixed<9>>(options.engine, &client)
            }
            "bend-channel" => oxel_app::run_cli::<water_frames::Fixed<10>>(options.engine, &client),
            "bend-raised-bank" => {
                oxel_app::run_cli::<water_frames::Fixed<14>>(options.engine, &client)
            }
            "ocean-beach" => oxel_app::run_cli::<water_frames::Fixed<11>>(options.engine, &client),
            "lake-grazing-above" => {
                oxel_app::run_cli::<water_frames::Fixed<12>>(options.engine, &client)
            }
            "bend-downstream-calm" => {
                oxel_app::run_cli::<water_frames::Fixed<13>>(options.engine, &client)
            }
            "bend-shallows" => {
                oxel_app::run_cli::<water_frames::Fixed<15>>(options.engine, &client)
            }
            "lake-grazing-calm" => {
                oxel_app::run_cli::<water_frames::Fixed<16>>(options.engine, &client)
            }
            "bend-channel-calm" => {
                oxel_app::run_cli::<water_frames::Fixed<17>>(options.engine, &client)
            }
            "lake-bank-figure" => {
                oxel_app::run_cli::<water_frames::Fixed<18>>(options.engine, &client)
            }
            "lake-chop" => oxel_app::run_cli::<water_frames::Fixed<19>>(options.engine, &client),
            "lake-under-oblique" => {
                oxel_app::run_cli::<water_frames::Fixed<20>>(options.engine, &client)
            }
            "lake-under-lamp" => {
                oxel_app::run_cli::<water_frames::Fixed<21>>(options.engine, &client)
            }
            "lake-crossing" => {
                oxel_app::run_cli::<water_frames::Fixed<22>>(options.engine, &client)
            }
            "ocean-crossing" => {
                oxel_app::run_cli::<water_frames::Fixed<23>>(options.engine, &client)
            }
            "bend-low-bank" => {
                oxel_app::run_cli::<water_frames::Fixed<24>>(options.engine, &client)
            }
            "bend-low-bank-calm" => {
                oxel_app::run_cli::<water_frames::Fixed<25>>(options.engine, &client)
            }
            "bend-shallows-grazing" => {
                oxel_app::run_cli::<water_frames::Fixed<26>>(options.engine, &client)
            }
            "lake-chop-waterline" => {
                oxel_app::run_cli::<water_frames::Fixed<27>>(options.engine, &client)
            }
            "lake-swimmer-head" => {
                oxel_app::run_cli::<water_frames::Fixed<28>>(options.engine, &client)
            }
            "river-seam" => oxel_app::run_cli::<water_frames::Fixed<29>>(options.engine, &client),
            "river-seam-yaw-left" => {
                oxel_app::run_cli::<water_frames::Fixed<30>>(options.engine, &client)
            }
            "river-seam-yaw-right" => {
                oxel_app::run_cli::<water_frames::Fixed<31>>(options.engine, &client)
            }
            "lake-phase-sweep" => {
                oxel_app::run_cli::<water_frames::Fixed<32>>(options.engine, &client)
            }
            "lake-head-1m" => oxel_app::run_cli::<water_frames::Fixed<33>>(options.engine, &client),
            "lake-head-3m" => oxel_app::run_cli::<water_frames::Fixed<34>>(options.engine, &client),
            "lake-head-6m" => oxel_app::run_cli::<water_frames::Fixed<35>>(options.engine, &client),
            "below-sea-bend" => {
                oxel_app::run_cli::<water_frames::Fixed<36>>(options.engine, &client)
            }
            "below-sea-basin" => {
                oxel_app::run_cli::<water_frames::Fixed<37>>(options.engine, &client)
            }
            "below-sea-under" => {
                oxel_app::run_cli::<water_frames::Fixed<38>>(options.engine, &client)
            }
            "river-bed-shadow" => {
                oxel_app::run_cli::<water_frames::Fixed<39>>(options.engine, &client)
            }
            "river-sun-casters" => {
                oxel_app::run_cli::<water_frames::Fixed<40>>(options.engine, &client)
            }
            "river-foliage-shadow" => {
                oxel_app::run_cli::<water_frames::Fixed<41>>(options.engine, &client)
            }
            "river-wide-foliage-shadow" => {
                oxel_app::run_cli::<water_frames::Fixed<42>>(options.engine, &client)
            }
            "river-snell-bank" => {
                oxel_app::run_cli::<water_frames::Fixed<43>>(options.engine, &client)
            }
            _ => oxel_app::run_cli::<water_frames::Fixed<3>>(options.engine, &client),
        }
    } else if let Some(height) = options.stairs {
        let client = client::stairs().scene(format!("stairs-{height}"));
        match height.as_str() {
            "14" => oxel_app::run_cli::<oxel_demo::stairs::Stairs<14>>(options.engine, &client),
            "21" => oxel_app::run_cli::<oxel_demo::stairs::Stairs<21>>(options.engine, &client),
            _ => oxel_app::run_cli::<oxel_demo::stairs::Stairs<18>>(options.engine, &client),
        }
    } else if options.island {
        oxel_app::run_cli::<oxel_demo::island::Island>(
            options.engine,
            &client::island().scene("island"),
        )
    } else {
        oxel_app::run_cli::<oxel_demo::Demo>(options.engine, &client::gallery().scene("gallery"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_and_global_scene_option() {
        let help = command().render_long_help().to_string();
        assert!(help.contains(client::gallery().name), "{help}");
        assert_eq!(
            command().get_version(),
            Some(client::gallery().version),
            "the parser's version comes from the client"
        );
        for expected in ["--island", "play", "replay", "headless"] {
            assert!(help.contains(expected), "{help}");
        }
        for args in [
            vec!["demo", "--island", "play"],
            vec!["demo", "play", "--island"],
        ] {
            assert!(
                Options::try_parse_from(args)
                    .expect("global option parses")
                    .island
            );
        }
        let options = Options::try_parse_from(["demo", "replay", "--", "--island"])
            .expect("literal filename");
        assert!(!options.island);
    }
}
