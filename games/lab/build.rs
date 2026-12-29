//! Puts the commit and the time of the build into the game, so that nobody
//! plays an old one without knowing it.
use std::{
    path::Path,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

fn says(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn main() {
    let commit =
        says("git", &["rev-parse", "--short=8", "HEAD"]).unwrap_or_else(|| "no commit".into());
    // Without the lock, somebody else's git goes on beside this one.
    let edited = says(
        "git",
        &[
            "--no-optional-locks",
            "status",
            "--porcelain",
            "--untracked-files=no",
        ],
    );
    let edited = if edited.is_some_and(|s| !s.is_empty()) {
        " + edits"
    } else {
        ""
    };
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // By the clock on the wall of whoever builds.
    let when = says("date", &["+%-d %b %H:%M"]).unwrap_or_else(|| "at an unknown time".into());
    println!("cargo:rustc-env=BUILD_COMMIT={commit}{edited}");
    println!("cargo:rustc-env=BUILD_WHEN={when}");
    println!("cargo:rustc-env=BUILD_SECONDS={seconds}");

    // Whatever changes the game, and every commit and checkout. A path that does not exist
    // would build it anew each time.
    for path in [
        "build.rs",
        "Cargo.toml",
        "src",
        "styles",
        "../../crates",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    if let Some(log) =
        says("git", &["rev-parse", "--git-path", "logs/HEAD"]).filter(|p| Path::new(p).exists())
    {
        println!("cargo:rerun-if-changed={log}");
    }
}
