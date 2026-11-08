//! `oxel diff`: compare two images the way the golden tests do (SPEC 5.12).

use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::Args;
use oxel_render::{Image, Tolerance, compare};

/// Arguments of `diff`.
#[derive(Args, Debug)]
pub struct DiffArgs {
    /// The expected image.
    pub a: PathBuf,
    /// The actual image.
    pub b: PathBuf,
    /// Write the expected image here, darkened, with differing pixels in magenta.
    #[arg(long)]
    pub out: Option<PathBuf>,
}

/// Compares the images with the golden tolerance; fails when they don't match.
///
/// # Errors
///
/// Unreadable images, different sizes, or more differing pixels than the tolerance allows.
pub fn run(args: &DiffArgs) -> anyhow::Result<()> {
    let read = |p: &PathBuf| Image::read_png(p).with_context(|| format!("read {}", p.display()));
    let (a, b) = (read(&args.a)?, read(&args.b)?);
    let tolerance = Tolerance::default();
    let Some(c) = compare(&a, &b, tolerance.channel) else {
        bail!(
            "sizes differ: {}x{} and {}x{}",
            a.width,
            a.height,
            b.width,
            b.height
        );
    };
    if let Some(out) = &args.out {
        c.diff
            .write_png(out)
            .with_context(|| format!("write {}", out.display()))?;
    }
    let fraction = f64::from(c.differing) / f64::from(c.total.max(1));
    println!(
        "{} of {} pixels differ by more than {} ({:.4}%; tolerance {:.4}%)",
        c.differing,
        c.total,
        tolerance.channel,
        fraction * 100.0,
        tolerance.max_fraction * 100.0
    );
    if !c.matches(tolerance) {
        bail!("the images don't match");
    }
    Ok(())
}
