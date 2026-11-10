//! Pixel-stability regression tests (SPEC 8.6) on lavapipe: the anchored canvas
//! keeps idle frames and turns within an anchor cell exactly stable, keeps
//! rotation crawl far below the naive renderer's, and is no worse than the
//! naive renderer with surface-stable shading while walking and orbiting.

use std::path::Path;
use std::process::Command;

type Row = (u64, u64, u64, bool);

/// Runs `oxel crawl` and returns the per-frame CSV rows (considered, crawl, shimmer, rebased).
fn run(variant: &str, path: &str, out: &Path) -> Vec<Row> {
    let status = Command::new(env!("CARGO_BIN_EXE_oxel"))
        .args([
            "crawl",
            "--adapter",
            "software",
            "--variants",
            variant,
            "--paths",
            path,
        ])
        .arg("--out")
        .arg(out)
        .status()
        .expect("run oxel");
    assert!(status.success(), "oxel crawl failed: {status}");
    let csv = std::fs::read_to_string(out.join(format!("{variant}-{path}.csv"))).expect("csv");
    csv.lines()
        .skip(1)
        .map(|line| {
            let f: Vec<u64> = line
                .split(',')
                .map(|v| v.parse().expect("number"))
                .collect();
            (f[1], f[2], f[3], f[4] == 1)
        })
        .collect()
}

fn pct(rows: &[Row], pick: fn(&Row) -> u64) -> f64 {
    let considered: u64 = rows.iter().map(|r| r.0).sum();
    // Pixel counts stay far below 2^53.
    100.0 * rows.iter().map(pick).sum::<u64>() as f64 / considered as f64
}

#[test]
fn anchored_canvas_keeps_pixels_stable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut failures = Vec::new();

    let idle = run("anchored-3", "idle", dir.path());
    if idle.iter().any(|r| r.1 != 0 || r.2 != 0) {
        failures.push("idle frames changed".to_string());
    }

    let mut rotation = Vec::new();
    for path in [
        "yaw-slow",
        "yaw-medium",
        "yaw-fast",
        "pitch",
        "yaw-pitched",
        "roll",
    ] {
        let rows = run("anchored-3", path, dir.path());
        // Between re-anchors the canvas is rasterized with an identical projection.
        let crawling = rows.iter().filter(|r| !r.3 && r.1 != 0).count();
        if crawling != 0 {
            failures.push(format!(
                "{path}: {crawling} frames crawl without a re-anchor"
            ));
        }
        rotation.extend(rows);
    }
    // Measured on lavapipe (docs/stability.md) with the physically based
    // shading at 384x216: 1.67% crawl and 0.434% shimmer over these paths,
    // against 13.09% and 2.99% for the naive renderer with surface-stable
    // shading. (The palette path measured 1.32% and 0.128% at 320x180: its
    // light bands hid most changes of shade.) The bounds leave about 20% for
    // driver differences.
    let crawl = pct(&rotation, |r| r.1);
    let shimmer = pct(&rotation, |r| r.2);
    if crawl > 2.0 || shimmer > 0.52 {
        failures.push(format!(
            "rotation: crawl {crawl:.3}%, shimmer {shimmer:.3}%"
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Runs `oxel crawl` with the display metric at 3x and returns, from crawl.txt,
/// crawl% and shimmer% on the canvas, then on the presented image.
fn run_display(variant: &str, path: &str, out: &Path) -> [f64; 4] {
    let status = Command::new(env!("CARGO_BIN_EXE_oxel"))
        .args(["crawl", "--adapter", "software", "--display-metric", "3"])
        .args(["--variants", variant, "--paths", path])
        .arg("--out")
        .arg(out)
        .status()
        .expect("run oxel");
    assert!(status.success(), "oxel crawl failed: {status}");
    let report = std::fs::read_to_string(out.join("crawl.txt")).expect("report");
    let line = report
        .lines()
        .find(|l| l.split_whitespace().take(2).eq([variant, path]))
        .expect("row for the path");
    let f: Vec<&str> = line.split_whitespace().collect();
    // variant path frames considered crawl% shimmer% rebases crawling d-crawl% d-shimmer%
    [4, 5, 8, 9].map(|i| f[i].parse().expect("percentage"))
}

#[test]
fn walking_and_orbiting_are_no_worse_than_surface_stable_shading() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut failures = Vec::new();
    // Shimmer ceilings: measured 2.50% and 1.65% with the physically based
    // shading (docs/stability.md), plus about 20%. The palette path's were
    // 0.75% and 0.5%: continuous shading changes more pixels' shade than
    // four light bands did.
    for (kind, paths, ceiling) in [
        ("translation", &["strafe", "walk"][..], 3.0),
        (
            "orbit",
            &["orbit-slow", "orbit-medium", "orbit-tight"][..],
            2.0,
        ),
    ] {
        let mut anchored = Vec::new();
        let mut surface = Vec::new();
        for path in paths {
            anchored.extend(run("anchored-3", path, dir.path()));
            surface.extend(run("surface", path, dir.path()));
        }
        let (ac, as_) = (pct(&anchored, |r| r.1), pct(&anchored, |r| r.2));
        let (sc, ss) = (pct(&surface, |r| r.1), pct(&surface, |r| r.2));
        // "No worse", with 2% relative slack: the two variants judge slightly different pixel sets.
        if ac > sc * 1.02 || as_ > ss * 1.02 {
            failures.push(format!(
                "{kind}: anchored {ac:.3}% / {as_:.3}%, surface {sc:.3}% / {ss:.3}%"
            ));
        }
        if as_ > ceiling {
            failures.push(format!("{kind}: shimmer {as_:.3}% over {ceiling}%"));
        }
    }
    let a = run_display("anchored-3", "walk", dir.path());
    let s = run_display("surface", "walk", dir.path());
    if a[2] > s[2] * 1.1 || a[3] > s[3] * 1.1 {
        failures.push(format!(
            "walk at 3x: anchored {:.3}% / {:.3}%, surface {:.3}% / {:.3}%",
            a[2], a[3], s[2], s[3]
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
