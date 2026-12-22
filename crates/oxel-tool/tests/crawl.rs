//! Short samples of the same hall and camera paths used by `oxel crawl`.
use clap::{Args, Command, FromArgMatches};
use oxel_render::{AdapterChoice, Gpu};
use oxel_tool::crawl_cmd::{CrawlArgs, run_path, variant};
use oxel_tool::paths::{PATHS, Path};

#[test]
fn anchored_turns_are_stable_and_walking_limits_shimmer() {
    let cmd = CrawlArgs::augment_args(Command::new("crawl"));
    let matches = cmd.try_get_matches_from(["crawl", "--out", "."]).unwrap();
    let mut args = CrawlArgs::from_arg_matches(&matches).unwrap();
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let run = |name, frames, mode, args: &CrawlArgs| {
        let path = PATHS.iter().find(|p| p.name == name).unwrap();
        let sample = Path { frames, ..*path };
        let (result, _) = run_path(&gpu, &variant(mode).unwrap(), &sample, args).unwrap();
        assert!(result.count.considered > 0, "{name}");
        result
    };

    for name in ["idle", "pitch", "roll", "yaw-medium"] {
        let result = run(name, 16, "anchored-3", &args);
        let mut stable = 0;
        for (count, rebased) in result.per_frame {
            if !rebased {
                stable += 1;
                assert_eq!((count.crawl, count.shimmer), (0, 0), "{name}");
            }
        }
        assert!(stable > 0);
        assert_eq!(result.rebases == 0, name == "idle", "{name}");
    }

    args.display_metric = Some(3);
    let anchored = run("walk", 24, "anchored-3", &args);
    let surface = run("walk", 24, "surface", &args);
    // The projections cover slightly different sets of visible pixels.
    assert!(anchored.count.crawl_pct() <= surface.count.crawl_pct() * 1.02);
    assert!(anchored.count.shimmer_pct() <= surface.count.shimmer_pct() * 1.02);
    let display = anchored.display.unwrap();
    let baseline = surface.display.unwrap();
    assert!(display.considered > 0 && baseline.considered > 0);
    assert!(display.crawl_pct() <= baseline.crawl_pct() * 1.1);
    assert!(display.shimmer_pct() <= baseline.shimmer_pct() * 1.1);
}
