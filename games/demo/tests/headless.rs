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

/// Outdoors, the drawn sky depends on the snapshot alone: loading the yard at
/// ticks off the sky's minute steps (191, mid-run; 230, mid-turn) continues to
/// the same screenshots and dump as a straight run, at 300 and 440. The
/// anchored canvas is off here: its anchor is kept between frames, so a save
/// made mid-turn reloads to a different picture, a separate matter.
#[test]
fn yard_save_and_load_draws_the_same_sky() {
    let full = tempfile::tempdir().expect("tempdir");
    let saves: Vec<(u64, PathBuf)> = [191, 230]
        .into_iter()
        .map(|t| (t, full.path().join(format!("save-{t}.ron"))))
        .collect();
    let mut args: Vec<String> = [
        "--stabilize",
        "off",
        "--ticks",
        "440",
        "--shots",
        "300,440",
        "--dumps",
        "440",
    ]
    .map(String::from)
    .to_vec();
    for (t, path) in &saves {
        args.push("--save-at".into());
        args.push(t.to_string());
        args.push(path.to_str().expect("path").into());
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    headless(&refs, &script("yard"), full.path());

    for (t, path) in &saves {
        let loaded = tempfile::tempdir().expect("tempdir");
        let args = [
            "--stabilize",
            "off",
            "--load",
            path.to_str().expect("path"),
            "--ticks",
            "440",
            "--shots",
            "300,440",
            "--dumps",
            "440",
        ];
        headless(&args, &script("yard"), loaded.path());
        let dump = "state-000440.ron";
        let want = std::fs::read_to_string(full.path().join(dump)).expect("dump");
        let got = std::fs::read_to_string(loaded.path().join(dump)).expect("dump");
        assert_eq!(want, got, "dump at 440 differs after loading at {t}");
        for s in [300, 440] {
            let a = Image::read_png(&shot(full.path(), s)).expect("shot");
            let b = Image::read_png(&shot(loaded.path(), s)).expect("shot");
            assert!(a == b, "shot at {s} differs after loading at {t}");
        }
    }
}

/// Saving mid-run and loading in a fresh process continues bit-identically:
/// running 600 ticks straight matches running 300, saving, loading in a fresh
/// process and running 300 more, both by state dump and screenshot at tick 600.
/// Saving mid-crossfade (tick 602, while fading into sprint) also continues
/// identically to tick 610.
#[test]
fn save_and_load_continues_bit_identically() {
    let full_dir = tempfile::tempdir().expect("tempdir");
    let save_300 = full_dir.path().join("save-300.ron");
    let save_602 = full_dir.path().join("save-602.ron");
    let save_300_str = save_300.to_str().expect("path");
    let save_602_str = save_602.to_str().expect("path");

    // Run straight 610 ticks: taking shots at 600 and 610, dumps at 600 and 610,
    // and saving at tick 300 and tick 602 (mid-crossfade).
    headless(
        &[
            "--ticks",
            "610",
            "--shots",
            "600,610",
            "--dumps",
            "600,610",
            "--save-at",
            "300",
            save_300_str,
            "--save-at",
            "602",
            save_602_str,
        ],
        &script("tour"),
        full_dir.path(),
    );

    // 1. Load at tick 300 in a fresh process and run to tick 600.
    let loaded_dir = tempfile::tempdir().expect("tempdir");
    headless(
        &[
            "--load",
            save_300_str,
            "--ticks",
            "600",
            "--shots",
            "600",
            "--dumps",
            "600",
        ],
        &script("tour"),
        loaded_dir.path(),
    );

    let dump_straight_600 =
        std::fs::read_to_string(full_dir.path().join("state-000600.ron")).expect("dump 600");
    let dump_loaded_600 =
        std::fs::read_to_string(loaded_dir.path().join("state-000600.ron")).expect("dump 600");
    assert_eq!(
        dump_straight_600, dump_loaded_600,
        "dump at tick 600 differs after loading at tick 300"
    );

    let shot_straight_600 = Image::read_png(&shot(full_dir.path(), 600)).expect("shot 600");
    let shot_loaded_600 = Image::read_png(&shot(loaded_dir.path(), 600)).expect("shot 600");
    assert!(
        shot_straight_600 == shot_loaded_600,
        "screenshot at tick 600 differs after loading at tick 300"
    );

    // 2. Mid-crossfade: load at tick 602 in a fresh process and run to tick 610.
    let crossfade_dir = tempfile::tempdir().expect("tempdir");
    headless(
        &[
            "--load",
            save_602_str,
            "--ticks",
            "610",
            "--shots",
            "610",
            "--dumps",
            "610",
        ],
        &script("tour"),
        crossfade_dir.path(),
    );

    let dump_straight_610 =
        std::fs::read_to_string(full_dir.path().join("state-000610.ron")).expect("dump 610");
    let dump_crossfade_610 =
        std::fs::read_to_string(crossfade_dir.path().join("state-000610.ron")).expect("dump 610");
    assert_eq!(
        dump_straight_610, dump_crossfade_610,
        "dump at tick 610 differs after loading mid-crossfade at tick 602"
    );

    let shot_straight_610 = Image::read_png(&shot(full_dir.path(), 610)).expect("shot 610");
    let shot_crossfade_610 = Image::read_png(&shot(crossfade_dir.path(), 610)).expect("shot 610");
    assert!(
        shot_straight_610 == shot_crossfade_610,
        "screenshot at tick 610 differs after loading mid-crossfade at tick 602"
    );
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
