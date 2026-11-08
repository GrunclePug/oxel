//! `oxel diff` and `oxel crawl --report`, run as a user would.

use std::process::Command;

use oxel_render::Image;

fn oxel(args: &[&std::ffi::OsStr]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_oxel"))
        .args(args)
        .output()
        .expect("run oxel")
}

#[test]
fn diff_passes_within_tolerance_and_fails_beyond_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = |name: &str| dir.path().join(name);
    let a = Image::new(100, 100, [40, 40, 40, 255]);
    let mut close = a.clone();
    // 10 of 10000 pixels (0.1%) differ: at the limit, so it passes.
    for x in 0..10 {
        close.set(x, 0, [200, 0, 0, 255]);
    }
    let mut far = close.clone();
    far.set(50, 50, [200, 0, 0, 255]);
    let mut slight = a.clone();
    slight.set(1, 1, [48, 48, 48, 255]);
    for (name, img) in [
        ("a", &a),
        ("close", &close),
        ("far", &far),
        ("slight", &slight),
    ] {
        img.write_png(&path(&format!("{name}.png"))).expect("write");
    }
    let run = |b: &str, out: Option<&str>| {
        let mut args = vec![
            "diff".into(),
            path("a.png").into_os_string(),
            path(b).into_os_string(),
        ];
        if let Some(o) = out {
            args.push("--out".into());
            args.push(path(o).into_os_string());
        }
        let refs: Vec<&std::ffi::OsStr> = args.iter().map(|a| a.as_os_str()).collect();
        oxel(&refs)
    };
    let same = run("slight.png", None);
    assert!(
        same.status.success(),
        "a change of 8 is within the channel tolerance"
    );
    assert!(String::from_utf8_lossy(&same.stdout).starts_with("0 of 10000"));
    assert!(run("close.png", None).status.success());
    let failed = run("far.png", Some("diff.png"));
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("don't match"));
    let diff = Image::read_png(&path("diff.png")).expect("diff image");
    assert_eq!(
        diff.get(50, 50),
        [255, 0, 255, 255],
        "differing pixels are magenta"
    );
}

#[test]
fn crawl_report_summarizes_headless_runs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let runs = [
        (
            "anchored",
            "summary frames 1200 considered 99 crawl 6.6019 shimmer 0.6480 rebases 164 crawling-frames 674",
        ),
        (
            "surface",
            "summary frames 1200 considered 98 crawl 10.2588 shimmer 0.9468 rebases 0 crawling-frames 929",
        ),
    ];
    let mut args: Vec<std::ffi::OsString> = vec!["crawl".into(), "--report".into()];
    for (name, summary) in runs {
        let d = dir.path().join(name);
        std::fs::create_dir(&d).expect("mkdir");
        std::fs::write(
            d.join("crawl.txt"),
            format!("# crawl: test\n{summary}\nframe considered crawl shimmer rebased\n"),
        )
        .expect("write");
        args.push(d.into_os_string());
    }
    let refs: Vec<&std::ffi::OsStr> = args.iter().map(|a| a.as_os_str()).collect();
    let out = oxel(&refs);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let table = String::from_utf8_lossy(&out.stdout);
    let anchored = table
        .lines()
        .find(|l| l.contains("anchored"))
        .expect("anchored row");
    let cols: Vec<&str> = anchored.split_whitespace().collect();
    assert_eq!(
        cols[1..],
        ["1200", "6.6019", "0.6480", "164", "674"],
        "{table}"
    );
    assert!(
        table
            .lines()
            .any(|l| l.contains("surface") && l.contains("10.2588"))
    );
    let missing = oxel(&[
        "crawl".as_ref(),
        "--report".as_ref(),
        dir.path().as_os_str(),
    ]);
    assert!(
        !missing.status.success(),
        "a directory without crawl.txt fails"
    );
}
