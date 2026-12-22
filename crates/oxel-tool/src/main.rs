//! `oxel`: developer tool for the Oxel engine.

use oxel_tool::{anims, crawl_cmd, diff, look, preview, retarget, rt_spike, sky, terrain_maps};

use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Developer tool for the Oxel engine.
#[derive(Parser, Debug)]
#[command(name = "oxel", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Measure pixel crawl along camera paths through the crawl hall.
    Crawl(crawl_cmd::CrawlArgs),
    /// Render an asset to a PNG contact sheet.
    Preview(preview::PreviewArgs),
    /// Write humanoid gait cycles or quadruped idle, walk, run and lunge clips.
    Anims(anims::AnimsArgs),
    /// Turn a motion clip made on another skeleton into a body's animation.
    Retarget(retarget::RetargetArgs),
    /// Measure the ray-traced tier: builds, traces and rays a second.
    RtSpike(rt_spike::RtSpikeArgs),
    /// Compare two images with the golden-test tolerance.
    Diff(diff::DiffArgs),
    /// Render the look prototype's chamber (docs/rendering.md).
    Look(look::LookArgs),
    /// Turn the fetched scanned materials into the look prototype's maps.
    LookMaps(look::MapsArgs),
    /// Render the demo's yard through the day, with crawl and cost (docs/rendering.md).
    Sky(sky::SkyArgs),
    /// Turn the fetched scanned terrain materials into map sets (docs/terrain.md).
    TerrainMaterials(terrain_maps::TerrainMapsArgs),
}

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let cli = Cli::parse();
    let result = match &cli.command {
        Command::Crawl(args) => crawl_cmd::run(args),
        Command::Preview(args) => preview::run(args),
        Command::Anims(args) => anims::run(args),
        Command::Retarget(args) => retarget::run(args),
        Command::RtSpike(args) => rt_spike::run(args),
        Command::Diff(args) => diff::run(args),
        Command::Look(args) => look::run(args),
        Command::LookMaps(args) => look::run_maps(args),
        Command::Sky(args) => sky::run(args),
        Command::TerrainMaterials(args) => terrain_maps::run(args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("oxel: {e:#}");
            ExitCode::FAILURE
        }
    }
}
