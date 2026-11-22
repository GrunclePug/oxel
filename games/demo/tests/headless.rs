//! End to end: run the `oxel-demo` binary headless on lavapipe, twice in fresh
//! processes, and compare its dumps and screenshots with each other and with
//! the committed goldens. Run with `OXEL_BLESS=1` (`make golden`) to rewrite them.

use std::path::{Path, PathBuf};
use std::process::Command;

use oxel_render::{Image, Tolerance, WaterDebug, check_golden};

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

#[test]
fn water_debug_keeps_the_headless_simulation_dump() {
    let root = tempfile::tempdir().unwrap();
    let run = |res, mode| {
        let out = root.path().join(res).join(mode);
        headless(
            &[
                "--res",
                res,
                "--ticks",
                "3",
                "--water-debug",
                mode,
                "--dumps",
                "3",
            ],
            &script("tour"),
            &out,
        );
        std::fs::read(out.join("state-000003.ron")).unwrap()
    };
    let baseline = run("384x216", "off");
    for res in ["384x216", "768x432"] {
        for (mode, debug) in WaterDebug::MODES {
            if res == "384x216" && debug == WaterDebug::Off {
                continue;
            }
            assert_eq!(baseline, run(res, mode), "{res} {mode}");
        }
    }
}

#[test]
fn creature_encounter_golden_fresh_processes_and_save() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    for out in [a.path(), b.path()] {
        headless(
            &["--shots", "200", "--dumps", "100,200,350,500"],
            &script("creature"),
            out,
        );
    }
    for tick in [100, 200, 350, 500] {
        let path = format!("state-{tick:06}.ron");
        assert_eq!(
            std::fs::read(a.path().join(&path)).unwrap(),
            std::fs::read(b.path().join(&path)).unwrap()
        );
    }
    check_golden(
        &manifest().join("tests/golden/creature-200.png"),
        &Image::read_png(&shot(a.path(), 200)).unwrap(),
        Tolerance::default(),
    )
    .unwrap();
    let failures = loads_against_straight("creature", "on", &[100, 200, 350]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn hostile_encounter_goldens_fresh_processes_and_save() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    for out in [a.path(), b.path()] {
        headless(
            &[
                "--shots",
                "20,200,300,400,600",
                "--dumps",
                "100,180,400,600,1100",
            ],
            &script("hostiles"),
            out,
        );
    }
    for tick in [100, 180, 400, 600, 1100] {
        let path = format!("state-{tick:06}.ron");
        assert_eq!(
            std::fs::read(a.path().join(&path)).unwrap(),
            std::fs::read(b.path().join(&path)).unwrap()
        );
    }
    for tick in [20, 200, 300, 400, 600] {
        let image = Image::read_png(&shot(a.path(), tick)).unwrap();
        check_golden(
            &manifest().join(format!("tests/golden/hostiles-{tick:03}.png")),
            &image,
            Tolerance::default(),
        )
        .unwrap();
    }
    // Tick 290 saves during the player's active swing, before it hits the melee fighter.
    let failures = loads_against_straight("hostiles", "on", &[100, 290]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A wall impact remains as a model instance; a dummy takes 25 health.
/// Flight and stuck saves resume through both shots to the same dumps.
#[test]
fn ranged_shots_match_goldens_and_load() {
    let out = tempfile::tempdir().unwrap();
    headless(
        &["--shots", "63,90,162,180", "--dumps", "90,180"],
        &script("ranged"),
        out.path(),
    );
    let wall = std::fs::read_to_string(out.path().join("state-000090.ron")).unwrap();
    let end = std::fs::read_to_string(out.path().join("state-000180.ron")).unwrap();
    assert!(wall.contains("Stuck"), "{wall}");
    assert!(end.contains("current: 75"), "{end}");
    for t in [63, 90, 162, 180] {
        let image = Image::read_png(&shot(out.path(), t)).unwrap();
        // The wall arrow is seen end-on. Allow channel rounding, but no
        // differing pixels: the whole-frame allowance can hide its disappearance.
        let tolerance = if t == 90 {
            Tolerance {
                channel: 8,
                max_fraction: 0.0,
            }
        } else {
            Tolerance::default()
        };
        check_golden(
            &manifest().join(format!("tests/golden/ranged-{t:03}.png")),
            &image,
            tolerance,
        )
        .unwrap();
    }
    assert!(loads_against_straight("ranged", "on", &[63, 90, 162]).is_empty());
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
    // The historical renderer predates the automatic weather resource. Keep
    // every historical value pinned; the current golden below pins weather too.
    let legacy_dump: String = dump_a
        .split_inclusive('\n')
        .filter(|line| !line.starts_with("        \"weather\": "))
        .collect();
    assert!(
        legacy_dump == pinned,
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

#[test]
fn grounding_turns_repeat_in_fresh_processes() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let ticks = [75, 105, 195, 225, 285];
    let list = "75,105,195,225,285";
    let args = [
        "--shots",
        list,
        "--dumps",
        "60,75,105,119,120,195,225,239,240,285,299",
    ];
    headless(&args, &script("turning"), a.path());
    headless(&args, &script("turning"), b.path());
    for tick in ticks {
        let dump = format!("state-{tick:06}.ron");
        assert_eq!(
            std::fs::read(a.path().join(&dump)).unwrap(),
            std::fs::read(b.path().join(&dump)).unwrap(),
            "turn dump {tick}"
        );
        assert_eq!(
            std::fs::read(shot(a.path(), tick)).unwrap(),
            std::fs::read(shot(b.path(), tick)).unwrap(),
            "turn image {tick}"
        );
    }
    // FNV-1a of the exact dumps captured before turn timing was configurable:
    // the default 60-tick turn must not drift. A change that alters these dumps on
    // purpose updates the hashes here and says why in its change.
    for (tick, expected) in [
        (60, 0x6b5375b651f1cc95),
        (75, 0x1570f17416f303e9),
        (105, 0xc3b908acc46bf35f),
        (119, 0x60f03c8668fc9001),
        (120, 0x8a7aac5dfb2e9713),
        (195, 0x7e2d09972ca243b6),
        (225, 0x4e0b45db66f794ec),
        (239, 0x3bd1498206ac258b),
        (240, 0x40a6ab635ec9381d),
        (285, 0x45c5616e0c7d9f74),
        (299, 0x92ce6b6700aba474),
    ] {
        let bytes = std::fs::read(a.path().join(format!("state-{tick:06}.ron"))).unwrap();
        let hash = bytes.iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
        assert_eq!(
            hash, expected,
            "pre-duration turn dump at tick {tick}: if this change to the default turn is intended, update the pinned hash"
        );
    }
}

/// How many ticks after a load every frame is compared.
const AFTER_LOAD: u64 = 60;

/// Runs `script` straight with the stabilizer `stabilize` (`on` or `off`),
/// saving at each of `saves`, then loads each save in a fresh process and
/// compares every screenshot from the load tick to [`AFTER_LOAD`] ticks
/// later, and the dump at the end, with the straight run's. Returns one line
/// per differing screenshot or dump, with its differing pixel count.
fn loads_against_straight(name: &str, stabilize: &str, saves: &[u64]) -> Vec<String> {
    let full = tempfile::tempdir().expect("tempdir");
    let last = saves.iter().max().expect("a save") + AFTER_LOAD;
    let ticks: Vec<u64> = (0..=last)
        .filter(|t| saves.iter().any(|s| (*s..=s + AFTER_LOAD).contains(t)))
        .collect();
    let list = |ticks: &[u64]| {
        ticks
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",")
    };
    let ends: Vec<u64> = saves.iter().map(|s| s + AFTER_LOAD).collect();
    let mut args: Vec<String> = [
        "--stabilize",
        stabilize,
        "--ticks",
        &last.to_string(),
        "--shots",
        &list(&ticks),
        "--dumps",
        &list(&ends),
    ]
    .map(String::from)
    .to_vec();
    let path = |t: u64| full.path().join(format!("save-{t}.ron"));
    for &t in saves {
        args.extend([
            "--save-at".into(),
            t.to_string(),
            path(t).display().to_string(),
        ]);
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    headless(&refs, &script(name), full.path());

    let mut failures = Vec::new();
    for &t in saves {
        let end = t + AFTER_LOAD;
        let loaded = tempfile::tempdir().expect("tempdir");
        let shots: Vec<u64> = (t..=end).collect();
        let save = path(t).display().to_string();
        let args = [
            "--stabilize",
            stabilize,
            "--load",
            &save,
            "--ticks",
            &end.to_string(),
            "--shots",
            &list(&shots),
            "--dumps",
            &end.to_string(),
        ];
        headless(&args, &script(name), loaded.path());
        let dump = format!("state-{end:06}.ron");
        let want = std::fs::read_to_string(full.path().join(&dump)).expect("dump");
        let got = std::fs::read_to_string(loaded.path().join(&dump)).expect("dump");
        if want != got {
            failures.push(format!(
                "{name} {stabilize}, load {t}: dump at {end} differs"
            ));
        }
        for s in shots {
            let a = Image::read_png(&shot(full.path(), s)).expect("shot");
            let b = Image::read_png(&shot(loaded.path(), s)).expect("shot");
            if a != b {
                let n = oxel_render::compare(&a, &b, 0).map_or(u32::MAX, |c| c.differing);
                failures.push(format!(
                    "{name} {stabilize}, load {t}: shot {s} differs in {n} pixels"
                ));
            }
        }
    }
    failures
}

/// Indoors, mid-turn: the tour turns from tick 230 to 349, so a save at 262
/// holds an anchor the turn chose frames earlier; at 400 she runs past a lamp
/// in third person, her body's detail and the lights drawn chosen with hold
/// margins. Loaded in a fresh process, every frame for 60 ticks is the
/// straight run's, with the anchored canvas on and off.
#[test]
fn tour_loaded_mid_turn_draws_the_same_frames() {
    let mut failures = loads_against_straight("tour", "on", &[262, 400]);
    failures.extend(loads_against_straight("tour", "off", &[262, 400]));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Outdoors, loads at ticks off the sky's minute steps draw the same frames
/// as a straight run, sky and anchor alike: 194 (running), 230 (mid-turn)
/// and 521 (standing still since 449, the anchor chosen long before), every
/// frame for 60 ticks after each, with the anchored canvas on and off.
#[test]
fn yard_save_and_load_draws_the_same_sky() {
    let mut failures = loads_against_straight("yard", "on", &[194, 230, 521]);
    failures.extend(loads_against_straight("yard", "off", &[194, 230, 521]));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Doors and interiors (SPEC 5.22): the village under its afternoon sun
/// (15), the cottage's front door swinging open (145), the lamplit room
/// inside with no sky (200), the doorway seen from inside as daylight glare
/// (300), on the threshold (420) and out on the green again (470), against
/// goldens. Two processes dump the same door and occupancy, and a save with
/// the door half open (140) loads into the same frames for 60 ticks.
#[test]
fn village_door_and_interior_match_goldens_and_load() {
    let shots: [u64; 6] = [15, 145, 200, 300, 420, 470];
    // Every frame while her eye crosses the threshold on the way out
    // (weight 0.64 at 430, 0.32 at 446).
    let crossing = 425..=450u64;
    let list: Vec<String> = shots
        .iter()
        .copied()
        .chain(crossing.clone())
        .map(|t| t.to_string())
        .collect();
    let args = ["--shots", &list.join(","), "--dumps", "129,200,480"];
    let a = tempfile::tempdir().expect("tempdir");
    let b = tempfile::tempdir().expect("tempdir");
    headless(&args, &script("village"), a.path());
    headless(&args, &script("village"), b.path());
    let dump = |dir: &Path, t: u64| {
        std::fs::read_to_string(dir.join(format!("state-{t:06}.ron"))).expect("dump")
    };
    for t in [129, 200, 480] {
        assert_eq!(
            dump(a.path(), t),
            dump(b.path(), t),
            "tick {t}: two processes disagree"
        );
    }
    let closed = dump(a.path(), 129);
    assert!(
        closed.contains("\"Indoors\": (interior: None, weight: 0.0)"),
        "{closed}"
    );
    let inside = dump(a.path(), 200);
    assert!(
        inside.contains("\"Door\": (hinge:") && inside.contains("state: Open"),
        "{inside}"
    );
    assert!(inside.contains("\"Indoors\": (interior: Some("), "{inside}");
    let read = |t: u64| Image::read_png(&shot(a.path(), t)).expect("shot");
    let mut failures = Vec::new();
    for t in shots {
        assert!(
            read(t) == Image::read_png(&shot(b.path(), t)).expect("shot"),
            "tick {t}: two runs differ"
        );
        let golden = manifest().join(format!("tests/golden/village-{t:03}.png"));
        if let Err(e) = check_golden(&golden, &read(t), Tolerance::default()) {
            failures.push(e);
        }
    }
    // No cut at the threshold: the sky fades in over the frames, so no
    // frame differs from the one before by more than a small mean step (a
    // one-frame switch between indoor and outdoor light differs by tens).
    let mut worst = (0, 0.0f64);
    for t in crossing.clone().skip(1) {
        let (p, q) = (read(t - 1), read(t));
        let sum: u64 = p
            .rgba
            .iter()
            .zip(&q.rgba)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum();
        let mean = sum as f64 / p.rgba.len() as f64;
        if mean > worst.1 {
            worst = (t, mean);
        }
    }
    println!("largest step across the threshold: {worst:?}");
    assert!(
        worst.1 < 4.0,
        "tick {}: the frame jumps by {:.2} on average",
        worst.0,
        worst.1
    );
    failures.extend(loads_against_straight("village", "on", &[140]));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Changing clothes (SPEC 5.18): in third person she takes off her dress
/// (60) and boots (120), takes the staff (180), walks, runs and sprints,
/// then dresses again and puts the staff away. Each change shows, against
/// goldens; the dump records her outfit once changed; and saves with the
/// dress off and the staff in hand (230) or mid-sprint (390) load into the
/// same frames for 60 ticks.
#[test]
fn dressing_matches_goldens_and_loads() {
    let shots: [u64; 6] = [50, 100, 170, 230, 390, 599];
    let list: Vec<String> = shots.iter().map(u64::to_string).collect();
    let args = ["--shots", &list.join(","), "--dumps", "230,599"];
    let dir = tempfile::tempdir().expect("tempdir");
    headless(&args, &script("dress"), dir.path());
    let read = |t: u64| Image::read_png(&shot(dir.path(), t)).expect("shot");
    let differ = |a: u64, b: u64| oxel_render::compare(&read(a), &read(b), 8).map(|c| c.differing);
    // She stands still from 10 to 240, so only her clothes change the frame.
    for (a, b) in [(50, 100), (100, 170), (170, 230)] {
        let n = differ(a, b).expect("same size");
        assert!(n > 100, "{a} to {b}: {n} pixels change");
    }
    let dump = |t: u64| std::fs::read_to_string(dir.path().join(format!("state-{t:06}.ron")));
    let changed = dump(230).expect("dump");
    assert!(changed.contains("Outfit"), "a changed outfit is dumped");
    // Dressed again with the staff put away, she dumps as if never changed.
    assert!(!dump(599).expect("dump").contains("Outfit"));
    let mut failures = Vec::new();
    for t in shots {
        let golden = manifest().join(format!("tests/golden/dress-{t:03}.png"));
        if let Err(e) = check_golden(&golden, &read(t), Tolerance::default()) {
            failures.push(e);
        }
    }
    failures.extend(loads_against_straight("dress", "on", &[230, 390]));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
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

/// `--audio` mixes the scripted run into `audio.wav`: the same bits in two
/// fresh processes, matching the mix `tests/sounds.rs` pins, and the run's
/// dump is the same as without it.
#[test]
fn audio_is_the_same_every_run_and_leaves_the_dump_alone() {
    let dirs: Vec<_> = (0..3)
        .map(|_| tempfile::tempdir().expect("tempdir"))
        .collect();
    let common = ["--res", "96x54", "--dumps", "300"];
    let mut with = common.to_vec();
    with.push("--audio");
    headless(&with, &script("sounds"), dirs[0].path());
    headless(&with, &script("sounds"), dirs[1].path());
    headless(&common, &script("sounds"), dirs[2].path());
    let read = |dir: &Path, name: &str| std::fs::read(dir.join(name)).expect(name);
    let wav = read(dirs[0].path(), "audio.wav");
    assert!(wav == read(dirs[1].path(), "audio.wav"), "audio differs");
    // 300 ticks of 800 stereo f32 frames after a 44-byte header (with
    // the float format's fact chunk, 58).
    let data = 300 * 800 * 2 * 4;
    assert!(
        wav.len() >= data + 44 && wav.len() <= data + 58,
        "{}",
        wav.len()
    );
    let run = String::from_utf8(read(dirs[0].path(), "run.txt")).expect("run.txt");
    assert!(
        run.contains("audio: 240000 frames, checksum 91ee0a851b9a9d80"),
        "{run}"
    );
    assert!(!dirs[2].path().join("audio.wav").exists());
    let dump = |dir: &Path| read(dir, "state-000300.ron");
    assert!(
        dump(dirs[0].path()) == dump(dirs[2].path()),
        "--audio changed the run"
    );
}
