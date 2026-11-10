//! `oxel crawl`: render the camera paths through the crawl hall under several
//! renderer variants and report the pixel-crawl metric (SPEC 8.4 to 8.7).

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::Args;
use oxel_render::{
    AdapterChoice, CrawlCount, CrawlFrame, DisplayConfig, Gpu, Image, RenderConfig, Renderer,
    Shading, StabilizerConfig, crawl, crawl_display, crawl_map,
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
    /// Output directory.
    #[arg(long, required_unless_present = "report")]
    pub out: Option<PathBuf>,
    /// Instead of measuring, summarize the `crawl.txt` files that `headless --crawl`
    /// wrote into these directories.
    #[arg(long, num_args = 1.., conflicts_with = "out")]
    pub report: Vec<PathBuf>,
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
    let gpu = Gpu::new(&args.adapter).context("open GPU")?;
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
