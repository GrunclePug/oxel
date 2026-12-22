//! `oxel crawl`: render the camera paths through the crawl hall under several
//! renderer variants and report the pixel-crawl metric.

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::Args;
use oxel_render::{
    AdapterChoice, CrawlCount, CrawlFrame, DisplayConfig, Gpu, Image, RenderConfig, Renderer,
    Shading, StabilizerConfig, Tier, crawl, crawl_display, crawl_map,
};

use oxel_core::libm;

use crate::hall::hall;
use crate::paths::{PATHS, Path, kind};

/// Arguments of `oxel crawl`.
#[derive(Args, Debug)]
pub struct CrawlArgs {
    /// Variants: `raw` (naive, no surface-stable shading), `surface` (naive with
    /// texel snapping and mips), `anchored-<theta in degrees>` (anchored canvas
    /// with surface-stable shading).
    #[arg(long, value_delimiter = ',', default_value = "raw,surface,anchored-3")]
    pub variants: Vec<String>,
    /// Paths to run; all by default.
    #[arg(long, value_delimiter = ',')]
    pub paths: Vec<String>,
    /// Save a sheet of consecutive display frames from the middle of each path.
    #[arg(long)]
    pub sheets: bool,
    /// First frame of the sheets; the middle of each path by default.
    #[arg(long)]
    pub sheet_start: Option<u32>,
    /// Display scale for the sheets.
    #[arg(long, default_value_t = 3)]
    pub scale: u32,
    /// Also measure crawl on the presented image at this display scale.
    #[arg(long)]
    pub display_metric: Option<u32>,
    /// Present with the sharp filter instead of point sampling.
    #[arg(long)]
    pub sharp: bool,
    /// Also write the canvas and a crawl map (crawl red, shimmer magenta) for these frames.
    #[arg(long, value_delimiter = ',')]
    pub maps: Vec<u32>,
    /// Adapter: `software` (lavapipe, the reference), `auto`, or part of a name.
    #[arg(long, default_value = "software")]
    pub adapter: AdapterChoice,
    /// Lighting tier: `raster` (default) or `rt` (ray-traced).
    #[arg(long, default_value = "raster")]
    pub tier: Tier,
    /// Output directory.
    #[arg(long, required_unless_present = "report")]
    pub out: Option<PathBuf>,
    /// Instead of measuring, summarize the `crawl.txt` files that `headless --crawl`
    /// wrote into these directories.
    #[arg(long, num_args = 1.., conflicts_with = "out")]
    pub report: Vec<PathBuf>,
    /// With `--report`, also sum the per-frame rows over these inclusive frame
    /// ranges (`first-last`), one table row per report and range.
    #[arg(long, value_delimiter = ',', requires = "report")]
    pub frames: Vec<String>,
}

impl CrawlArgs {
    /// The output directory, which clap requires unless `--report` is given.
    fn out(&self) -> &std::path::Path {
        self.out
            .as_deref()
            .expect("clap requires --out without --report")
    }
}

/// One renderer setup to measure.
pub struct Variant {
    /// Its name in reports.
    pub name: String,
    /// The stabilizer.
    pub stabilizer: StabilizerConfig,
    /// Surface-stable shading.
    pub shading: Shading,
}

/// Parses a variant name.
///
/// # Errors
///
/// Rejects unknown names and anchored thresholds outside 0.5 to 20 degrees.
pub fn variant(name: &str) -> anyhow::Result<Variant> {
    let off = StabilizerConfig {
        enabled: false,
        ..Default::default()
    };
    let (stabilizer, shading) = match name {
        "raw" => (
            off,
            Shading {
                texel_snap: false,
                mips: false,
                parallax: false,
            },
        ),
        "surface" => (off, Shading::default()),
        _ => {
            let Some(theta) = name.strip_prefix("anchored-") else {
                bail!("unknown variant {name:?}: use raw, surface or anchored-<degrees>");
            };
            let theta: f64 = theta.parse().with_context(|| format!("variant {name:?}"))?;
            if !(0.5..=20.0).contains(&theta) {
                bail!("variant {name:?}: theta must be 0.5 to 20 degrees");
            }
            let stabilizer = StabilizerConfig {
                enabled: true,
                theta: theta.to_radians(),
                phi: theta.to_radians(),
                // Snapped anchors land within half a lattice step of the camera, well inside theta.
                // rounded so the lattice divides a full turn.
                lattice: (360.0 / libm::round(360.0 / (theta * 2.0 / 3.0))).to_radians(),
            };
            (stabilizer, Shading::default())
        }
    };
    Ok(Variant {
        name: name.to_string(),
        stabilizer,
        shading,
    })
}

/// One path's totals.
#[derive(Clone, Debug, Default)]
pub struct PathResult {
    /// Variant name.
    pub variant: String,
    /// Path name.
    pub path: &'static str,
    /// Frames rendered.
    pub frames: u32,
    /// Summed counts.
    pub count: CrawlCount,
    /// Frames where the anchor changed (not counting the first).
    pub rebases: u32,
    /// Frames with any crawl.
    pub crawling_frames: u32,
    /// Per frame: considered, crawl, shimmer, whether the anchor changed.
    pub per_frame: Vec<(CrawlCount, bool)>,
    /// Summed counts on the presented image, if measured.
    pub display: Option<CrawlCount>,
}

/// Runs `oxel crawl`.
///
/// # Errors
///
/// Returns GPU, rendering and file errors.
pub fn run(args: &CrawlArgs) -> anyhow::Result<()> {
    if !args.report.is_empty() {
        let mut rows = Vec::new();
        for dir in &args.report {
            let file = dir.join("crawl.txt");
            let text = std::fs::read_to_string(&file)
                .with_context(|| format!("read {}", file.display()))?;
            rows.push((dir.display().to_string(), text));
        }
        print!("{}", summary_table(&rows)?);
        if !args.frames.is_empty() {
            let ranges = args
                .frames
                .iter()
                .map(|r| frame_range(r))
                .collect::<anyhow::Result<Vec<_>>>()?;
            print!("{}", range_table(&rows, &ranges)?);
        }
        return Ok(());
    }
    let variants: Vec<Variant> = args
        .variants
        .iter()
        .map(|v| variant(v))
        .collect::<Result<_, _>>()?;
    let paths: Vec<&Path> = if args.paths.is_empty() {
        PATHS.iter().collect()
    } else {
        args.paths
            .iter()
            .map(|n| {
                PATHS
                    .iter()
                    .find(|p| p.name == n)
                    .with_context(|| format!("unknown path {n:?}"))
            })
            .collect::<Result<_, _>>()?
    };
    std::fs::create_dir_all(args.out())
        .with_context(|| format!("create {}", args.out().display()))?;
    let gpu = Gpu::new_tier(&args.adapter, args.tier).context("open GPU")?;
    let mut results = Vec::new();
    for v in &variants {
        for path in &paths {
            let (result, sheet) = run_path(&gpu, v, path, args)?;
            eprintln!(
                "{:<12} {:<13} crawl {:>7.3}%  shimmer {:>7.3}%  rebases {:>4}",
                result.variant,
                result.path,
                result.count.crawl_pct(),
                result.count.shimmer_pct(),
                result.rebases
            );
            let mut csv = String::from("frame,considered,crawl,shimmer,rebased\n");
            for (i, (c, rebased)) in result.per_frame.iter().enumerate() {
                let _ = writeln!(
                    csv,
                    "{},{},{},{},{}",
                    i + 1,
                    c.considered,
                    c.crawl,
                    c.shimmer,
                    u8::from(*rebased)
                );
            }
            let file = args.out().join(format!("{}-{}.csv", v.name, path.name));
            std::fs::write(&file, csv).with_context(|| format!("write {}", file.display()))?;
            if let Some(sheet) = sheet {
                let file = args.out().join(format!("{}-{}.png", v.name, path.name));
                sheet
                    .write_png(&file)
                    .with_context(|| format!("write {}", file.display()))?;
            }
            results.push(result);
        }
    }
    let report = report(&results, &gpu.describe());
    let file = args.out().join("crawl.txt");
    std::fs::write(&file, &report).with_context(|| format!("write {}", file.display()))?;
    print!("{report}");
    Ok(())
}

/// Renders one path under one variant.
///
/// # Errors
///
/// Returns rendering errors.
pub fn run_path(
    gpu: &Gpu,
    v: &Variant,
    path: &Path,
    args: &CrawlArgs,
) -> anyhow::Result<(PathResult, Option<Image>)> {
    let (assets, scene) = hall();
    // The display metric needs every frame presented; sheets only need a few.
    let scale = args.display_metric.unwrap_or(args.scale);
    let canvas = RenderConfig::default();
    let display = (args.sheets || args.display_metric.is_some()).then_some(DisplayConfig {
        width: canvas.width * scale,
        height: canvas.height * scale,
        sharp: args.sharp,
    });
    let config = RenderConfig {
        stabilizer: v.stabilizer,
        shading: v.shading,
        display,
        ..RenderConfig::default()
    };
    let mut renderer = Renderer::new(gpu, config, &assets).context("create renderer")?;
    let mut result = PathResult {
        variant: v.name.clone(),
        path: path.name,
        frames: path.frames,
        ..Default::default()
    };
    let sheet_start = args.sheet_start.unwrap_or(path.frames / 2);
    let mut sheet_frames = Vec::new();
    let mut prev: Option<CrawlFrame> = None;
    for i in 0..path.frames {
        let mut snap = scene.clone();
        snap.camera = (path.camera)(i);
        let info = renderer.render(gpu, &snap, &snap, 1.0);
        let color = renderer.capture_prefog(gpu)?;
        let (dist, mask) = renderer.capture_debug(gpu)?;
        let display_image = if args.display_metric.is_some() {
            renderer.capture_display(gpu)?
        } else {
            None
        };
        let frame = CrawlFrame {
            display: display_image,
            projection: info.projection,
            color,
            dist,
            mask,
        };
        if let Some(p) = &prev {
            let c = if args.maps.contains(&i) {
                let (c, map) = crawl_map(p, &frame);
                let base = args.out().join(format!("{}-{}-{i:04}", v.name, path.name));
                map.upscale(2).write_png(&base.with_extension("map.png"))?;
                frame
                    .color
                    .upscale(2)
                    .write_png(&base.with_extension("canvas.png"))?;
                c
            } else {
                crawl(p, &frame)
            };
            result.count.add(c);
            result.per_frame.push((c, info.rebased));
            if let Some(k) = args.display_metric {
                result
                    .display
                    .get_or_insert_with(CrawlCount::default)
                    .add(crawl_display(p, &frame, k));
            }
            if c.crawl > 0 {
                result.crawling_frames += 1;
            }
            if info.rebased && v.stabilizer.enabled {
                result.rebases += 1;
            }
        }
        if args.sheets && (sheet_start..sheet_start + 6).contains(&i) {
            let img = match &frame.display {
                Some(img) => Some(img.clone()),
                None => renderer.capture_display(gpu)?,
            };
            sheet_frames.extend(img);
        }
        prev = Some(frame);
    }
    let sheet = (!sheet_frames.is_empty()).then(|| contact_sheet(&sheet_frames, 3));
    Ok((result, sheet))
}

/// Lays images out in a grid with 4-pixel white gaps.
fn contact_sheet(images: &[Image], cols: u32) -> Image {
    let (w, h) = (images[0].width, images[0].height);
    let n = u32::try_from(images.len()).expect("few images");
    let rows = n.div_ceil(cols);
    let gap = 4;
    let mut sheet = Image::new(
        cols * w + (cols - 1) * gap,
        rows * h + (rows - 1) * gap,
        [255; 4],
    );
    for (i, img) in (0..n).zip(images) {
        let (ox, oy) = ((i % cols) * (w + gap), (i / cols) * (h + gap));
        for y in 0..h {
            for x in 0..w {
                sheet.set(ox + x, oy + y, img.get(x, y));
            }
        }
    }
    sheet
}

/// The report: one row per variant and path, then totals per path kind.
/// `d-` columns are measured on the presented image (`--display-metric`).
pub fn report(results: &[PathResult], adapter: &str) -> String {
    let pct = |d: Option<CrawlCount>| {
        d.map_or(("-".to_string(), "-".to_string()), |d| {
            (
                format!("{:.4}", d.crawl_pct()),
                format!("{:.4}", d.shimmer_pct()),
            )
        })
    };
    let mut out = String::new();
    let _ = writeln!(out, "# oxel crawl: {adapter}");
    let _ = writeln!(
        out,
        "{:<14} {:<13} {:>6} {:>10} {:>9} {:>9} {:>8} {:>8} {:>10} {:>10}",
        "variant",
        "path",
        "frames",
        "considered",
        "crawl%",
        "shimmer%",
        "rebases",
        "crawling",
        "d-crawl%",
        "d-shimmer%"
    );
    for r in results {
        let (dc, ds) = pct(r.display);
        let _ = writeln!(
            out,
            "{:<14} {:<13} {:>6} {:>10} {:>9.4} {:>9.4} {:>8} {:>8} {:>10} {:>10}",
            r.variant,
            r.path,
            r.frames,
            r.count.considered,
            r.count.crawl_pct(),
            r.count.shimmer_pct(),
            r.rebases,
            r.crawling_frames,
            dc,
            ds
        );
    }
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "{:<14} {:<13} {:>9} {:>9} {:>10} {:>10}",
        "variant", "kind", "crawl%", "shimmer%", "d-crawl%", "d-shimmer%"
    );
    let mut variants: Vec<&str> = results.iter().map(|r| r.variant.as_str()).collect();
    variants.dedup();
    for v in variants {
        for k in ["idle", "rotation", "translation", "orbit", "play"] {
            let mut total = CrawlCount::default();
            let mut display: Option<CrawlCount> = None;
            for r in results
                .iter()
                .filter(|r| r.variant == v && kind(r.path) == k)
            {
                total.add(r.count);
                if let Some(d) = r.display {
                    display.get_or_insert_with(CrawlCount::default).add(d);
                }
            }
            if total.considered > 0 {
                let (dc, ds) = pct(display);
                let _ = writeln!(
                    out,
                    "{:<14} {:<13} {:>9.4} {:>9.4} {:>10} {:>10}",
                    v,
                    k,
                    total.crawl_pct(),
                    total.shimmer_pct(),
                    dc,
                    ds
                );
            }
        }
    }
    out
}

/// A table of the summary lines of `headless --crawl` reports, given as (name, text) pairs.
///
/// # Errors
///
/// Fails when a report has no summary line.
pub fn summary_table(reports: &[(String, String)]) -> anyhow::Result<String> {
    let width = reports
        .iter()
        .map(|(n, _)| n.len())
        .max()
        .unwrap_or(0)
        .max(3);
    let mut out = format!(
        "{:<width$} {:>7} {:>9} {:>9} {:>8} {:>9}\n",
        "run", "frames", "crawl%", "shimmer%", "rebases", "crawling"
    );
    for (name, text) in reports {
        let line = text
            .lines()
            .find(|l| l.starts_with("summary "))
            .with_context(|| format!("{name}: no summary line in crawl.txt"))?;
        let words: Vec<&str> = line.split_whitespace().collect();
        let field = |key: &str| {
            words
                .iter()
                .position(|w| *w == key)
                .and_then(|i| words.get(i + 1))
                .copied()
                .with_context(|| format!("{name}: no {key} in the summary"))
        };
        let _ = writeln!(
            out,
            "{name:<width$} {:>7} {:>9} {:>9} {:>8} {:>9}",
            field("frames")?,
            field("crawl")?,
            field("shimmer")?,
            field("rebases")?,
            field("crawling-frames")?
        );
    }
    Ok(out)
}

/// Parses an inclusive frame range, `first-last`.
fn frame_range(text: &str) -> anyhow::Result<(u32, u32)> {
    let (a, b) = text
        .split_once('-')
        .with_context(|| format!("frame range {text:?}: expected first-last"))?;
    let (a, b): (u32, u32) = (
        a.parse().with_context(|| format!("frame range {text:?}"))?,
        b.parse().with_context(|| format!("frame range {text:?}"))?,
    );
    anyhow::ensure!(a <= b, "frame range {text:?}: first after last");
    Ok((a, b))
}

/// Sums the per-frame rows (`frame considered crawl shimmer rebased`) of
/// `headless --crawl` reports, given as (name, text) pairs, over each
/// inclusive frame range: crawl%, shimmer%, re-anchors, and the frames that
/// crawled without one.
///
/// # Errors
///
/// Fails on a malformed per-frame row.
pub fn range_table(reports: &[(String, String)], ranges: &[(u32, u32)]) -> anyhow::Result<String> {
    let width = reports
        .iter()
        .map(|(n, _)| n.len())
        .max()
        .unwrap_or(0)
        .max(3);
    let mut out = format!(
        "{:<width$} {:>11} {:>7} {:>9} {:>9} {:>8} {:>16}\n",
        "run", "range", "frames", "crawl%", "shimmer%", "rebases", "crawling-steady"
    );
    for (name, text) in reports {
        let mut rows = Vec::new();
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() != 5 || f[0].parse::<u32>().is_err() {
                continue;
            }
            let n = f
                .iter()
                .map(|v| v.parse::<u64>())
                .collect::<Result<Vec<_>, _>>()
                .with_context(|| format!("{name}: bad row {line:?}"))?;
            rows.push(n);
        }
        for &(a, b) in ranges {
            let sel: Vec<&Vec<u64>> = rows
                .iter()
                .filter(|r| (u64::from(a)..=u64::from(b)).contains(&r[0]))
                .collect();
            let considered: u64 = sel.iter().map(|r| r[1]).sum();
            let crawl: u64 = sel.iter().map(|r| r[2]).sum();
            let shimmer: u64 = sel.iter().map(|r| r[3]).sum();
            let rebases = sel.iter().filter(|r| r[4] != 0).count();
            let steady = sel.iter().filter(|r| r[4] == 0 && r[2] != 0).count();
            // Pixel counts stay far below 2^53.
            let pct = |v: u64| 100.0 * v as f64 / considered.max(1) as f64;
            let _ = writeln!(
                out,
                "{name:<width$} {:>11} {:>7} {:>9.4} {:>9.4} {:>8} {:>16}",
                format!("{a}-{b}"),
                sel.len(),
                pct(crawl),
                pct(shimmer),
                rebases,
                steady
            );
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_table_sums_only_frames_in_range() {
        let text = "# crawl\nsummary frames 4\nframe considered crawl shimmer rebased\n\
                    1 100 0 0 0\n2 100 10 2 1\n3 100 0 0 0\n4 100 50 50 0\n";
        let table = range_table(&[("run".to_string(), text.to_string())], &[(2, 3), (4, 4)])
            .expect("table");
        let rows: Vec<Vec<&str>> = table
            .lines()
            .skip(1)
            .map(|l| l.split_whitespace().collect())
            .collect();
        assert_eq!(rows[0], ["run", "2-3", "2", "5.0000", "1.0000", "1", "0"]);
        assert_eq!(rows[1], ["run", "4-4", "1", "50.0000", "50.0000", "0", "1"]);
        for bad in ["5", "3-2", "a-b"] {
            assert!(frame_range(bad).is_err(), "{bad}");
        }
        assert_eq!(frame_range("231-349").expect("range"), (231, 349));
    }
}
