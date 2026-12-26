//! What the game says when the graphics card has no memory left, since other
//! programs may have filled it before.
use anyhow::Result;
use oxel_ground_render::Gpu;
use std::{process::Command, sync::Arc};
use wgpu::{Error, Instance, Surface};

/// The card, for a game that leaves with a sentence instead of a panic once
/// it is full.
pub fn open(instance: &Instance, surface: Option<&Surface<'_>>) -> Result<Gpu> {
    let gpu = Gpu::new(instance, surface)?;
    let device = gpu.device.clone();
    gpu.device
        .on_uncaptured_error(Arc::new(move |error| match error {
            Error::OutOfMemory { .. } => {
                let own = device
                    .generate_allocator_report()
                    .map(|r| r.total_reserved_bytes);
                eprintln!("{}", full(own, card()));
                std::process::exit(1)
            }
            other => panic!("wgpu error: {other}"),
        }));
    Ok(gpu)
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
