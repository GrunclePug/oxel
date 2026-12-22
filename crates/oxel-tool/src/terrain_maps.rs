//! `oxel terrain-materials`: the terrain's scanned map sets (docs/terrain.md).
//!
//! Each terrain surface's source, fetched by `tools/terrain/fetch_terrain.py`
//! and recorded in `SOURCES-terrain.txt`, becomes `terrain_<surface>.base.png`
//! and `terrain_<surface>.surface.png` beside a `terrain_<surface>.ron`
//! material. Terrain surfaces are dielectric, so the surface map's alpha,
//! metallic elsewhere, holds the material's height for height blending:
//! its displacement map stretched to the full range between its 1st and
//! 99th percentiles, so every surface's stones compete on the same scale.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use clap::Args;
use oxel_render::Image;
use oxel_render::terrain::TERRAIN_SURFACES;

use crate::look::{downsample, scanned_maps, write_maps};

/// Arguments of `oxel terrain-materials`.
#[derive(Args, Debug)]
pub struct TerrainMapsArgs {
    /// The fetched sources (`tools/terrain/fetch_terrain.py`).
    #[arg(long, default_value = ".scratch/terrain-src")]
    pub src: PathBuf,
    /// Where the map sets and materials are written; it holds
    /// `SOURCES-terrain.txt`.
    #[arg(long, default_value = "games/demo/assets/material")]
    pub out: PathBuf,
}

/// Core terrain surfaces required in every `SOURCES-terrain.txt`; extended
/// surfaces (`moss`, `mud`, `gravel`, `redrock`) are included when listed.
const CORE_SURFACES: usize = 10;

/// Each surface's source (`ambientcg/Grass004`) from a `SOURCES-terrain.txt`.
///
/// # Errors
///
/// Returns an error when a core surface has no source line.
pub fn sources(text: &str) -> anyhow::Result<Vec<(&'static str, String)>> {
    let mut out = Vec::new();
    for (idx, &surface) in TERRAIN_SURFACES.iter().enumerate() {
        let found = text.lines().filter(|l| !l.starts_with('#')).find_map(|l| {
            let mut f = l.split_whitespace();
            (f.next() == Some(surface)).then(|| f.next().map(str::to_owned))?
        });
        match found {
            Some(source) => out.push((surface, source)),
            None if idx < CORE_SURFACES => {
                bail!("no source for terrain surface {surface:?}");
            }
            None => {}
        }
    }
    Ok(out)
}

/// Stretches `heights` (0..=1) so its 1st and 99th percentiles span 0..=255.
pub fn stretch(heights: &[f64]) -> Vec<u8> {
    let mut sorted = heights.to_vec();
    sorted.sort_by(f64::total_cmp);
    let at = |q: usize| {
        sorted
            .get(sorted.len().saturating_sub(1) * q / 100)
            .copied()
    };
    let (lo, hi) = (at(1).unwrap_or(0.0), at(99).unwrap_or(1.0));
    let span = (hi - lo).max(1e-6);
    // In 0..=255 by the clamp.
    heights
        .iter()
        .map(|h| (((h - lo) / span).clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect()
}

/// Runs `oxel terrain-materials`.
///
/// # Errors
///
/// Returns I/O errors, missing sources and maps of the wrong size.
pub fn run(args: &TerrainMapsArgs) -> anyhow::Result<()> {
    let record = args.out.join("SOURCES-terrain.txt");
    let text =
        std::fs::read_to_string(&record).with_context(|| format!("read {}", record.display()))?;
    for (surface, source) in sources(&text)? {
        let dir = args.src.join(&source);
        let name = format!("terrain_{surface}");
        let mut m =
            scanned_maps(&dir, &name).with_context(|| format!("{surface}: {}", dir.display()))?;
        m.metallic = height(&dir, m.size)?;
        write_maps(&args.out, &m)?;
        let ron = format!(
            "// Terrain {surface} (scanned {source}, SOURCES-terrain.txt); the\n\
             // surface map's alpha is height, for height blending.\n\
             Material(\n    base: \"{name}.base.png\",\n    surface: \"{name}.surface.png\",\n)\n"
        );
        std::fs::write(args.out.join(format!("{name}.ron")), ron)?;
        println!("{surface}: {source}");
    }
    Ok(())
}

/// The source's displacement map at `size` texels, stretched.
fn height(dir: &Path, size: u32) -> anyhow::Result<Vec<u8>> {
    let path = dir.join("disp.png");
    if !path.exists() {
        bail!("{}: no displacement map", path.display());
    }
    let disp = Image::read_png_any(&path).with_context(|| format!("read {}", path.display()))?;
    let h: Vec<f64> = downsample(&disp, size, |p| [f64::from(p[0]) / 255.0; 3])?
        .into_iter()
        .map(|v| v[0])
        .collect();
    Ok(stretch(&h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_name_every_surface_in_order() {
        let text = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../games/demo/assets/material/SOURCES-terrain.txt"),
        )
        .expect("the record is committed");
        let s = sources(&text).expect("every surface has a source");
        assert_eq!(s.len(), CORE_SURFACES);
        assert_eq!(s[0], ("grass", "ambientcg/Grass004".to_owned()));
        assert_eq!(s[3], ("rock", "polyhaven/rock_face".to_owned()));
        assert!(sources("# nothing\ngrass a/b\n").is_err());
    }

    #[test]
    fn stretch_spans_the_full_range() {
        let h: Vec<f64> = (0..1000)
            .map(|i| 0.4 + 0.2 * f64::from(i) / 999.0)
            .collect();
        let s = stretch(&h);
        assert_eq!(s[0], 0);
        assert_eq!(s[999], 255);
        assert!(s.windows(2).all(|w| w[0] <= w[1]));
        let flat = stretch(&[0.5; 16]);
        assert!(flat.iter().all(|&v| v == 0));
    }
}
