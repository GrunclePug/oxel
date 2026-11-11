//! `oxel-demo`: walk a small lamplit gallery on the Oxel engine, or, with
//! `--island` anywhere on the command line, a generated island.

use std::process::ExitCode;

use oxel_app::clap::{self, Parser};
use oxel_demo::client;

#[derive(Parser)]
#[command(name = "oxel-demo", version = env!("CARGO_PKG_VERSION"))]
struct Options {
    /// Explore the generated island instead of the gallery.
    #[arg(long, global = true)]
    island: bool,
    #[command(flatten)]
    engine: oxel_app::Cli,
}

fn main() -> ExitCode {
    let options = Options::parse();
    if options.island {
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
    use clap::CommandFactory;

    #[test]
    fn help_and_global_scene_option() {
        let help = Options::command().render_long_help().to_string();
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
