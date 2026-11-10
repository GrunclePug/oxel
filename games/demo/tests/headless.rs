//! End to end: run the `oxel-demo` binary headless on lavapipe, twice in fresh
//! processes, and compare its dumps and screenshots with each other and with
//! the committed goldens. Run with `OXEL_BLESS=1` (`make golden`) to rewrite them.

use std::path::{Path, PathBuf};
use std::process::Command;

use oxel_render::{Image, Tolerance, check_golden};

/// The tour's length; the dump is taken at the end.
const TICKS: u64 = 720;

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn script(name: &str) -> PathBuf {
    manifest().join(format!("tests/scripts/{name}.input.ron"))
}

fn headless(args: &[&str], script: &Path, out: &Path) {
    let status = Command::new(env!("CARGO_BIN_EXE_oxel-demo"))
        .args(["headless", "--adapter", "software"])
        .args(args)
        .arg("--script")
        .arg(script)
        .arg("--out")
        .arg(out)
        .status()
        .expect("run oxel-demo");
    assert!(
        status.success(),
        "oxel-demo headless {args:?} failed: {status}"
    );
}

fn shot(dir: &Path, t: u64) -> PathBuf {
    dir.join(format!("shot-{t:06}.png"))
}

/// Through the doorway onto the dais, then third person: the woman standing
/// (359), running past a lamp (400), standing through a camera swing (539),
/// walking (580, 600), fading into a sprint (604) and sprinting (640); back to
/// first person. Run twice, then against the goldens.
#[test]
fn tour_matches_goldens() {
    let shots: [u64; 12] = [0, 120, 200, 349, 359, 400, 539, 580, 600, 604, 640, 720];
    let list: Vec<String> = shots.iter().map(u64::to_string).collect();
    let dumps = TICKS.to_string();
    let args = ["--shots", &list.join(","), "--dumps", &dumps];
    let a = tempfile::tempdir().expect("tempdir");
    let b = tempfile::tempdir().expect("tempdir");
    headless(&args, &script("tour"), a.path());
    headless(&args, &script("tour"), b.path());

    let dump = format!("state-{TICKS:06}.ron");
    let dump_a = std::fs::read_to_string(a.path().join(&dump)).expect("dump");
    let dump_b = std::fs::read_to_string(b.path().join(&dump)).expect("dump");
    assert_eq!(dump_a, dump_b, "two processes disagree");
    // Recorded from the palette renderer before the switch to the physically
    // based one, and never re-blessed: rendering must not feed back.
    let pinned = manifest().join(format!("tests/pinned/tour-{TICKS}-palette.ron"));
    let pinned = std::fs::read_to_string(&pinned).expect("pinned dump");
    assert!(
        dump_a == pinned,
        "the dump differs from the one the palette renderer made"
    );
    for t in shots {
        let ia = Image::read_png(&shot(a.path(), t)).expect("shot");
        let ib = Image::read_png(&shot(b.path(), t)).expect("shot");
        assert!(ia == ib, "tick {t}: two runs on the same driver differ");
    }

    // Check everything before failing, so one CI run reports (and uploads) every mismatch.
    let mut failures = Vec::new();
    let golden_dump = manifest().join(format!("tests/golden/tour-{TICKS}.ron"));
    if std::env::var_os("OXEL_BLESS").is_some() {
        std::fs::write(&golden_dump, &dump_a).expect("write golden");
    } else {
        match std::fs::read_to_string(&golden_dump) {
            Ok(want) if want == dump_a => {}
            Ok(_) => failures.push(format!("dump differs from {}", golden_dump.display())),
            Err(e) => failures.push(format!("{}: {e}; run `make golden`", golden_dump.display())),
        }
    }
    for t in shots {
        let image = Image::read_png(&shot(a.path(), t)).expect("shot");
        let golden = manifest().join(format!("tests/golden/tour-{t:03}.png"));
        if let Err(e) = check_golden(&golden, &image, Tolerance::default()) {
            failures.push(e);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `--crawl`, `--profile`, `--subframes` and `--display` measure without
/// changing the run.
#[test]
fn measuring_leaves_the_simulation_alone() {
    // The tour stands still for its first 30 ticks, then walks.
    let plain = tempfile::tempdir().expect("tempdir");
    let measured = tempfile::tempdir().expect("tempdir");
    let common = ["--ticks", "60", "--dumps", "60"];
    headless(&common, &script("tour"), plain.path());
    let mut args = common.to_vec();
    args.extend([
        "--crawl",
        "--profile",
        "--subframes",
        "2",
        "--display",
        "768x432",
        "--shots",
        "60",
    ]);
    headless(&args, &script("tour"), measured.path());
    let dump = |dir: &Path| std::fs::read_to_string(dir.join("state-000060.ron")).expect("dump");
    assert!(
        dump(plain.path()) == dump(measured.path()),
        "measuring changed the run"
    );
    let canvas = Image::read_png(&shot(measured.path(), 60)).expect("shot");
    let display = Image::read_png(&measured.path().join("display-000060.png")).expect("display");
    assert_eq!((canvas.width, canvas.height), (384, 216));
    assert_eq!((display.width, display.height), (768, 432));

    // One frame at tick 0, then two per tick: 120 frame pairs.
    let crawl = std::fs::read_to_string(measured.path().join("crawl.txt")).expect("crawl.txt");
    let summary = crawl.lines().nth(1).expect("summary line");
    assert!(summary.starts_with("summary frames 120 "), "{summary}");
    let pairs: Vec<Vec<u64>> = crawl
        .lines()
        .skip(3)
        .map(|l| {
            l.split_whitespace()
                .map(|w| w.parse().expect("number"))
                .collect()
        })
        .collect();
    assert_eq!(pairs.len(), 120);
    // Ticks 1 to 30 stand still (pairs 1 to 60): nothing on screen changes,
    // even with a flickering lamp in view, because --crawl holds lights steady.
    let (idle, moving) = pairs.split_at(60);
    assert!(
        idle.iter().all(|p| p[1] > 0 && p[2] == 0 && p[3] == 0),
        "standing still changed pixels"
    );
    assert!(moving.iter().any(|p| p[2] > 0), "walking changed nothing");

    let profile =
        std::fs::read_to_string(measured.path().join("profile.txt")).expect("profile.txt");
    for (stage, want) in [
        ("tick", 60),
        ("interpolate", 121),
        ("prepare", 121),
        ("encode", 121),
        ("cpu frame", 121),
        // Lavapipe has timestamp queries, so the GPU passes are timed too.
        ("gpu shadows", 121),
        ("gpu world", 121),
        ("gpu composite", 121),
    ] {
        let row = profile
            .lines()
            .find(|l| l.starts_with(stage))
            .unwrap_or_else(|| panic!("no {stage} row:\n{profile}"));
        let n: u64 = row[stage.len()..]
            .split_whitespace()
            .next()
            .and_then(|w| w.parse().ok())
            .unwrap_or_else(|| panic!("no count in {row}"));
        assert_eq!(n, want, "{row}");
    }
    assert!(
        profile.contains("gpu composite (with present to 768x432)"),
        "{profile}"
    );
}
