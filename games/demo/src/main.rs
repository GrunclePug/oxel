//! `oxel-demo`: walk a small lamplit gallery on the Oxel engine, or, with
//! `--island` before or after the subcommand, a generated island.

use std::process::ExitCode;

use oxel_app::clap::{self, CommandFactory, FromArgMatches, Parser};
use oxel_demo::client;

#[derive(Parser)]
struct Options {
    /// Explore the generated island instead of the gallery.
    #[arg(long, global = true)]
    island: bool,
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
