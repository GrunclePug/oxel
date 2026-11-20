//! The island (`oxel-demo --island`): a scripted walk down the beach into
//! the sea and back, run headless on lavapipe twice in fresh processes and
//! against the goldens, and replayed through a windowed replay session to
//! the same final dump. Run with `OXEL_BLESS=1` (`make golden`) to rewrite
//! the goldens.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use oxel_app::Session;
use oxel_core::{InputScript, Rng};
use oxel_demo::Act;
use oxel_demo::island::Island;
use oxel_render::{Image, Tolerance, check_golden};

/// The walk's length; the last dump is taken at the end.
const TICKS: u64 = 1200;
/// Mid-swim, just before she turns back.
const SWIMMING: u64 = 500;
/// The ticks shot: at the start; sprinting down the beach; wading in;
/// swimming through the turn; wading back out; back up the beach.
const SHOTS: [u64; 6] = [0, 240, 420, 540, 780, 1200];

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn script() -> PathBuf {
    manifest().join("tests/scripts/island.input.ron")
}

/// Runs the walk headless into `out`, with `cache` as `XDG_CACHE_HOME`.
fn headless(cache: &Path, out: &Path) {
    let list: Vec<String> = SHOTS.iter().map(u64::to_string).collect();
    let status = Command::new(env!("CARGO_BIN_EXE_oxel-demo"))
        .env("XDG_CACHE_HOME", cache)
        .args(["headless", "--island", "--adapter", "software"])
        .args(["--shots", &list.join(",")])
        .args(["--dumps", &format!("{SWIMMING},{TICKS}")])
        .arg("--script")
        .arg(script())
        .arg("--out")
        .arg(out)
        .status()
        .expect("run oxel-demo");
    assert!(
        status.success(),
        "oxel-demo headless --island failed: {status}"
    );
}

fn dump(dir: &Path, t: u64) -> String {
    std::fs::read_to_string(dir.join(format!("state-{t:06}.ron"))).expect("dump")
}

fn shot(dir: &Path, t: u64) -> Image {
    Image::read_png(&dir.join(format!("shot-{t:06}.png"))).expect("shot")
}

fn golden_dump() -> PathBuf {
    manifest().join(format!("tests/golden/island-{TICKS}.ron"))
}

/// Twice in fresh processes (the first generating the island into the
/// cache, the second loading it), the same dumps and shots; she swims at
/// [`SWIMMING`] and walks out of the sea by the end; against the goldens.
#[test]
fn the_island_walk_matches_goldens() {
    let cache = tempfile::tempdir().expect("tempdir");
    let a = tempfile::tempdir().expect("tempdir");
    let b = tempfile::tempdir().expect("tempdir");
    headless(cache.path(), a.path());
    let grids = cache.path().join("oxel-demo/terrain");
    let cached = std::fs::read_dir(&grids)
        .map(|d| d.count())
        .unwrap_or_default();
    assert!(cached > 0, "nothing cached in {}", grids.display());
    headless(cache.path(), b.path());

    for t in [SWIMMING, TICKS] {
        assert!(
            dump(a.path(), t) == dump(b.path(), t),
            "tick {t}: two runs disagree"
        );
    }
    for t in SHOTS {
        let (generated, cached) = (shot(a.path(), t), shot(b.path(), t));
        if generated != cached {
            let out = manifest().join("../../target/oxel-test-out/island-cache");
            std::fs::create_dir_all(&out).unwrap();
            generated
                .write_png(&out.join(format!("generated-{t}.png")))
                .unwrap();
            cached
                .write_png(&out.join(format!("cached-{t}.png")))
                .unwrap();
            panic!(
                "tick {t}: generated and cached world images differ, see {}",
                out.display()
            );
        }
    }
    let swimming = dump(a.path(), SWIMMING);
    assert!(swimming.contains("mode: Swimming"), "{swimming}");
    let end = dump(a.path(), TICKS);
    assert!(end.contains("mode: Walking"), "{end}");

    let mut failures = Vec::new();
    if std::env::var_os("OXEL_BLESS").is_some() {
        std::fs::write(golden_dump(), &end).expect("write golden");
    } else {
        let differs = match std::fs::read_to_string(golden_dump()) {
            Ok(want) if want == end => None,
            Ok(_) => Some(format!("dump differs from {}", golden_dump().display())),
            Err(e) => Some(format!(
                "{}: {e}; run `make golden`",
                golden_dump().display()
            )),
        };
        if let Some(e) = differs {
            // Beside the images check_golden leaves, for `make golden-ci`.
            let out = manifest().join("../../target/oxel-test-out/games/demo/tests/golden");
            let _ = std::fs::create_dir_all(&out);
            let _ = std::fs::write(out.join(format!("island-{TICKS}.ron")), &end);
            failures.push(e);
        }
    }
    for t in SHOTS {
        let golden = manifest().join(format!("tests/golden/island-{t:04}.png"));
        if let Err(e) = check_golden(&golden, &shot(a.path(), t), Tolerance::default()) {
            failures.push(e);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The windowed replay rule (SPEC 7.11): the walk replayed through a
/// replay session, as `oxel-demo replay --island` drives it from a
/// window's uneven frame times, reaches the headless run's final dump.
#[test]
fn a_replay_session_reaches_the_headless_dump() {
    let text = std::fs::read_to_string(script()).expect("script");
    let script = InputScript::<Act>::parse(&text).expect("script parses");
    let mut session = Session::<Island>::replay(&script).expect("replay");
    let mut rng = Rng::new(5);
    while !session.finished() {
        // Frames from 1 ms to 50 ms, with the odd stall that drops ticks.
        let ms = if rng.chance(0.01) {
            200
        } else {
            1 + rng.below(50)
        };
        session
            .advance(Duration::from_millis(u64::from(ms)))
            .expect("tick");
    }
    assert_eq!(session.ticks(), TICKS);
    let got = session.runner().dump().expect("dump");
    // Pin movement and every pre-existing field independently of new contacts.
    for player in session
        .runner()
        .sim
        .world
        .query::<&mut oxel_demo::island::Islander>()
        .iter()
    {
        player.ground = None;
        player.swimmer.walker.clear_grounding();
    }
    let legacy = session.runner().dump().expect("legacy dump");
    assert_eq!(
        legacy,
        include_str!("pinned/island-1200-before-grounding.ron"),
        "grounding changed existing island simulation state"
    );
    let want = std::fs::read_to_string(golden_dump()).expect("golden dump; run `make golden`");
    if got != want {
        let out = manifest().join("../../target/oxel-test-out/games/demo/tests/golden");
        std::fs::create_dir_all(&out).expect("test output directory");
        std::fs::write(out.join(format!("island-{TICKS}.ron")), &got).expect("actual dump");
    }
    assert!(got == want, "the replay differs from the headless run");
}
