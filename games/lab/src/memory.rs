//! What the game says when the graphics card has no memory left, since other
//! programs may have filled it before, and how it ends without a crash in the driver.
use anyhow::{Result, bail};
use oxel_ground_render::Gpu;
use std::{
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    process::Command,
    sync::{Arc, Mutex, OnceLock, PoisonError, Weak},
    thread::{panicking, sleep},
    time::{Duration, Instant},
};
use wgpu::{Error, Instance, Surface};

/// What the player reads at the end, once the card was full.
static FULL: OnceLock<String> = OnceLock::new();
/// Those who use a card, for each one that was opened.
static USERS: Mutex<Vec<Weak<()>>> = Mutex::new(Vec::new());
/// The driver may still compile a large shader for somebody, which nothing can stop.
const LONGEST: Duration = Duration::from_secs(180);

/// Runs the game, and comes back when no thread uses the card any more, however the game
/// ended. Only then may the program end.
pub fn end(game: impl FnOnce() -> Result<()>) -> Result<()> {
    let end = catch_unwind(AssertUnwindSafe(game));
    rest(LONGEST);
    check()?;
    end.unwrap_or_else(|panic| resume_unwind(panic))
}
/// Waits until nobody uses the card, but not for ever.
pub fn rest(most: Duration) {
    let users = std::mem::take(&mut *USERS.lock().unwrap_or_else(PoisonError::into_inner));
    let start = Instant::now();
    while users.iter().any(|u| u.strong_count() > 0) {
        if start.elapsed() > most {
            eprintln!("The graphics card is still in use after {most:?}");
            return;
        }
        sleep(Duration::from_millis(2));
    }
}
/// Whether the card was full, which any thread may have found out.
pub fn check() -> Result<()> {
    if let Some(full) = FULL.get() {
        bail!("{full}")
    }
    Ok(())
}

/// The card, for a game that leaves with a sentence instead of a panic once
/// it is full.
pub fn open(instance: &Instance, surface: Option<&Surface<'_>>) -> Result<Gpu> {
    let gpu = Gpu::new(instance, surface)?;
    let mut users = USERS.lock().unwrap_or_else(PoisonError::into_inner);
    users.push(gpu.users());
    drop(users);
    let device = gpu.device.clone();
    gpu.device
        .on_uncaptured_error(Arc::new(move |error| match error {
            Error::OutOfMemory { .. } => {
                FULL.get_or_init(|| {
                    let report = device.generate_allocator_report();
                    full(report.map(|r| r.total_reserved_bytes), card())
                });
                give_up();
            }
            // Nothing works any more after that.
            _ if FULL.get().is_some() => give_up(),
            other => panic!("wgpu error: {other}"),
        }));
    Ok(gpu)
}

/// Ends this thread, or its part in the game, without a word. An exit from here would leave
/// the others at work in the driver.
fn give_up() {
    if !panicking() {
        resume_unwind(Box::new("the graphics card is full"));
    }
}

/// Bytes in use and in all, from the tool of the driver. Only Nvidia has one.
fn card() -> Option<[u64; 2]> {
    let out = Command::new("nvidia-smi")
        .args([
            "--query-gpu=memory.used,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    read(std::str::from_utf8(&out.stdout).ok()?)
}
fn read(line: &str) -> Option<[u64; 2]> {
    let (used, all) = line.lines().next()?.split_once(',')?;
    Some([
        used.trim().parse::<u64>().ok()? << 20,
        all.trim().parse::<u64>().ok()? << 20,
    ])
}
fn full(own: Option<u64>, card: Option<[u64; 2]>) -> String {
    let gb = |bytes: u64| bytes as f64 / f64::from(1 << 30);
    let used = card.map(|[used, all]| format!(": {:.1} of {:.1} GB are in use", gb(used), gb(all)));
    let mine = own.map(|b| {
        format!(
            "{} {:.1} GB by this game",
            if used.is_some() { "," } else { ":" },
            gb(b)
        )
    });
    format!(
        "The graphics card has no memory left{}{}. Close another program that uses it and start again.",
        used.unwrap_or_default(),
        mine.unwrap_or_default()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::truck::Truck;
    use oxel_walker::draw::Figure;
    use std::{env, process::exit, thread};
    use wgpu::{Extent3d, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages};

    /// 128 GB, which no card has, so that the driver refuses it at once.
    fn fill(gpu: &Gpu) {
        let _ = gpu.device.create_texture(&TextureDescriptor {
            label: Some("Too much"),
            size: Extent3d {
                width: 2048,
                height: 2048,
                depth_or_array_layers: 2048,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D3,
            format: TextureFormat::Rgba32Float,
            usage: TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
    }
    /// A start in which the card is full after so many milliseconds.
    fn start(after: u64) -> Result<()> {
        let gpu = open(&Instance::default(), None)?;
        let alone = gpu.clone();
        // Nobody waits for this one, or knows of it.
        thread::spawn(move || drop(Figure::new(&alone)));
        thread::scope(|s| {
            s.spawn(|| drop(Figure::new(&gpu)));
            s.spawn(|| drop(Truck::new(&gpu)));
            thread::sleep(Duration::from_millis(after));
            fill(&gpu);
        });
        Ok(())
    }
    /// The driver crashed when the program ended while threads still loaded pictures.
    #[test]
    fn the_game_ends_without_a_crash_while_it_still_loads() {
        const NAME: &str = "LAB_FULL_AFTER_MS";
        if let Ok(after) = env::var(NAME) {
            let end = end(|| start(after.parse()?));
            eprintln!("{end:?}");
            exit(i32::from(end.is_err()));
        }
        let me = env::current_exe().unwrap();
        let name = thread::current().name().unwrap().to_owned();
        let times: Vec<_> = (0..20).map(|n| 25 * n).collect();
        for some in times.chunks(4) {
            let started = some.iter().map(|after| {
                Command::new(&me)
                    .args(["--exact", &name, "--nocapture"])
                    .env(NAME, after.to_string())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::piped())
                    .spawn()
                    .unwrap()
            });
            for (after, game) in some.iter().zip(started.collect::<Vec<_>>()) {
                let out = game.wait_with_output().unwrap();
                let says = String::from_utf8_lossy(&out.stderr);
                assert_eq!(out.status.code(), Some(1), "after {after} ms: {says}");
                assert!(says.contains("has no memory left"), "{says}");
            }
        }
    }
    #[test]
    fn a_full_card_is_named_with_who_fills_it() {
        let card = read("27472, 32607\n");
        assert_eq!(card, Some([27472 << 20, 32607 << 20]));
        assert_eq!(
            full(Some(3 << 29), card),
            "The graphics card has no memory left: 26.8 of 31.8 GB are in use, 1.5 GB by this game. Close another program that uses it and start again."
        );
        assert_eq!(
            full(Some(3 << 29), None),
            "The graphics card has no memory left: 1.5 GB by this game. Close another program that uses it and start again."
        );
        assert_eq!(
            full(None, read("[N/A], [N/A]")),
            "The graphics card has no memory left. Close another program that uses it and start again."
        );
    }
}
