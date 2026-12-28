#![cfg(test)]

//! River geometry checks and manual terrain profiling.
#![cfg(feature = "client")]

use std::fmt::Write as _;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use oxel_demo::walk::{self, Shot, Spots, View};
use oxel_landscape::World;
use oxel_render::{
    AdapterChoice, CrawlCount, CrawlFrame, Gpu, Image, RenderConfig, Renderer, crawl,
};

/// Headless view distance: the whole island (4 km across) from anywhere on
/// it; the sea apron reaches beyond.
const HEADLESS_VIEW: f64 = 6000.0;
/// Full view distance, for frame times on a real GPU.
const FULL_VIEW: f64 = 12_000.0;

fn island() -> &'static Arc<World> {
    static W: OnceLock<Arc<World>> = OnceLock::new();
    W.get_or_init(|| walk::world(oxel_landscape::default_threads()))
}

fn config(profile: bool) -> RenderConfig {
    RenderConfig {
        width: 384,
        height: 216,
        profile,
        look: walk::look(),
        ..RenderConfig::default()
    }
}

fn renderer(gpu: &Gpu, view: f64, profile: bool) -> Renderer {
    let assets = oxel_demo::assets::asset_set();
    let mut r = Renderer::new(gpu, config(profile), &assets).expect("renderer");
    r.set_terrain(gpu, Some(walk::terrain(island(), view)))
        .expect("the terrain materials are map sets");
    r
}
#[test]
fn generated_river_fans_keep_bank_heights_downhill() {
    use oxel_core::glam::Vec3Swizzles;
    use oxel_demo::water_frames::frame_terrain;
    use oxel_water::WaterBody;

    let geometry = frame_terrain("river-seam").field.water_geometry().unwrap();
    let mut checked = 0;
    let mut joined = 0;
    let mut max_shift = 0.0_f64;
    let mut max_rise = 0.0_f64;
    for body in &geometry.water.bodies {
        let WaterBody::River(river) = body else {
            continue;
        };
        checked += 1;
        let sections = river.sections();
        let mut triangles = river.triangles();
        let mut previous = [f64::INFINITY; 2];
        let mut end = None;
        for (i, section) in sections.iter().enumerate() {
            let banks = if i + 1 < sections.len() {
                // The two triangles share a diagonal and carry both banks
                // of this section, followed by both of the next section.
                let [a, c, b] = triangles.next().unwrap();
                let [_, d, _] = triangles.next().unwrap();
                end = Some([b, c]);
                [a, d]
            } else {
                end.unwrap()
            };
            for (side, (vertex, sign)) in banks.iter().zip([-1.0, 1.0]).enumerate() {
                let nominal =
                    section.center.xz() + section.tangent.perp() * (section.half_width * sign);
                let height = vertex.position.y;
                if vertex.position.xz().distance_squared(nominal) < 1e-16 {
                    max_shift = max_shift.max((height - section.center.y).abs());
                } else {
                    joined += 1;
                }
                max_rise = max_rise.max(height - previous[side]);
                previous[side] = height;
            }
        }
        assert!(triangles.next().is_none());
    }
    assert!(
        checked > 1 && joined > 0,
        "probe must include trimmed rivers"
    );
    println!(
        "{checked} generated rivers, {joined} joined vertices: maximum bank shift {max_shift:.3} m and rise {max_rise:.3} m"
    );
    assert!(
        max_shift < 1e-8,
        "an unmoved bank shifted by {max_shift:.3} m"
    );
    assert!(max_rise < 1e-8, "a bank rose by {max_rise:.3} m downstream");
}

#[test]
fn river_seam_has_one_surface_at_the_inside_bend() {
    use oxel_core::glam::{DVec2, Vec3Swizzles};
    use oxel_demo::water_frames::frame_terrain;
    use oxel_water::WaterBody;

    let terrain = frame_terrain("river-seam");
    let geometry = terrain.field.water_geometry().unwrap();
    let min = DVec2::new(-660.0, 1113.0);
    let max = DVec2::new(-637.0, 1120.0);
    let triangles: Vec<_> = geometry
        .water
        .bodies
        .iter()
        .filter_map(|body| match body {
            WaterBody::River(river) if river.touches(min, max) => Some(river.triangles()),
            _ => None,
        })
        .flatten()
        .collect();
    let mut covered = 0;
    let mut widest_stack = 0.0_f64;
    for z in 0..28 {
        for x in 0..92 {
            let p = min + DVec2::new(f64::from(x), f64::from(z)) * 0.25;
            let mut low = f64::INFINITY;
            let mut high = f64::NEG_INFINITY;
            for &[a, b, c] in &triangles {
                let ab = (b.position - a.position).xz();
                let ac = (c.position - a.position).xz();
                let q = p - a.position.xz();
                let det = ab.perp_dot(ac);
                if det.abs() < 1e-12 {
                    continue;
                }
                let u = q.perp_dot(ac) / det;
                let v = ab.perp_dot(q) / det;
                if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
                    let height = a.position.y
                        + u * (b.position.y - a.position.y)
                        + v * (c.position.y - a.position.y);
                    low = low.min(height);
                    high = high.max(height);
                }
            }
            if low.is_finite() {
                covered += 1;
                widest_stack = widest_stack.max(high - low);
            }
        }
    }
    assert!(covered > 1000, "the probe must cover the inside bend");
    assert!(
        widest_stack < 1e-6,
        "stacked ribbon heights differ by {widest_stack:.3} m"
    );
}

fn full_crawl_frame(gpu: &Gpu, renderer: &mut Renderer, snap: &oxel_core::Snapshot) -> CrawlFrame {
    let info = renderer.render(gpu, snap, snap, 1.0);
    let (dist, mask) = renderer.capture_debug(gpu).unwrap();
    CrawlFrame {
        projection: info.projection,
        color: renderer.capture_prefog(gpu).unwrap(),
        dist,
        mask,
        display: None,
    }
}

#[test]
#[ignore = "900-frame full-scene rotation measurement at each canvas scale"]
fn full_scene_wave_rotation() {
    full_scene_lake_rotation(true);
}

#[test]
#[ignore = "calm control for the full-scene wave rotation measurement"]
fn full_scene_calm_rotation() {
    full_scene_lake_rotation(false);
}

fn full_scene_lake_rotation(waves: bool) {
    use oxel_core::Tick;
    use oxel_demo::water_frames::{snapshot, terrain};
    use oxel_render::{Terrain, TerrainField, TerrainSamples};

    struct Calm(Arc<dyn TerrainField>);
    impl TerrainField for Calm {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            self.0.bounds()
        }
        fn sea_level(&self) -> Option<f64> {
            self.0.sea_level()
        }
        fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
            self.0.ocean_domain()
        }
        fn sea_look(&self) -> oxel_water::WaterLook {
            oxel_water::WaterLook {
                waves: None,
                ..self.0.sea_look()
            }
        }
        fn water_geometry(&self) -> Option<oxel_water::WaterScene> {
            let mut scene = self.0.water_geometry()?;
            for look in &mut scene.looks {
                look.waves = None;
            }
            Some(scene)
        }
        fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
            self.0.sample(origin, spacing, side)
        }
    }

    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let assets = oxel_demo::assets::asset_set();
    let mut terrain = terrain();
    if !waves {
        terrain = Terrain {
            field: Arc::new(Calm(terrain.field)),
            ..terrain
        };
    }
    let label = if waves { "waves" } else { "calm" };
    for (width, height) in [(384, 216), (768, 432)] {
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        renderer.set_terrain(&gpu, Some(terrain.clone())).unwrap();
        let mut combined = CrawlCount::default();
        for (path, frames, speed) in [("yaw-slow", 600, 0.05), ("yaw-medium", 300, 0.4)] {
            let mut snap = snapshot(2).unwrap();
            snap.tick = Tick(37);
            let yaw = snap.camera.yaw;
            let mut previous: Option<CrawlFrame> = None;
            let mut total = CrawlCount::default();
            let mut water = 0;
            for step in 0..frames {
                snap.camera.yaw = yaw + (f64::from(step) * speed).to_radians();
                let current = full_crawl_frame(&gpu, &mut renderer, &snap);
                if step == 0 {
                    water = current.mask.iter().filter(|&&m| m & 4 != 0).count();
                    assert!(water > 0 && current.mask.iter().any(|&m| m & 5 == 1));
                }
                if let Some(prev) = &previous {
                    let count = crawl(prev, &current);
                    if prev.projection.anchor == current.projection.anchor {
                        assert_eq!(count.crawl, 0, "{path} {width}: crawl inside an anchor");
                    }
                    total.add(count);
                }
                previous = Some(current);
            }
            println!(
                "lake shore {label} {width}x{height} {path}: {:.4}% crawl, {:.4}% shimmer over {} pixels ({water} water pixels in first canvas)",
                total.crawl_pct(),
                total.shimmer_pct(),
                total.considered,
            );
            combined.add(total);
        }
        println!(
            "lake shore {label} {width}x{height} combined: {:.4}% crawl, {:.4}% shimmer (limits: 1.6% / 0.25%)",
            combined.crawl_pct(),
            combined.shimmer_pct(),
        );
    }
}

/// Crawl on slow and medium turns at the valley and on the ridge, and
/// frame times, into `target/terrain-walk/report.txt`, with every shot.
#[test]
#[ignore = "minutes on lavapipe: run by make terrain-walk"]
fn walk_report() {
    let out = std::env::var_os("OXEL_ROTATION_OUT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/terrain-walk"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&out).expect("out dir");
    let assets = oxel_demo::assets::asset_set();
    let spots = Spots::find(island());
    let mut report = String::new();
    let mut failures = Vec::new();
    writeln!(report, "spots: {spots:?}").expect("write");
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    for shot in walk::shots(&spots) {
        let mut r = renderer(&gpu, HEADLESS_VIEW, false);
        let snap = walk::snapshot(&assets, island(), &shot);
        r.render(&gpu, &snap, &snap, 1.0);
        let image = r.capture(&gpu).expect("capture");
        image
            .write_png(&out.join(format!("{}.png", shot.name)))
            .expect("write");
    }
    // Valley/ridge retain the outdoor targets. The street uses only its
    // scene-specific exception, also guarded independently by terrain-street.
    let street = island()
        .sites
        .iter()
        .find(|s| s.name == "Haven")
        .expect("pinned town");
    for (name, at, crawl_limit, shimmer_limit) in [
        ("valley", spots.valley, 1.6, 0.25),
        ("ridge", spots.ridge, 1.6, 0.25),
        ("street", [street.centre.0, street.centre.1], 3.49, 1.342),
    ] {
        let mut all = CrawlCount::default();
        let mut all_bands = [CrawlCount::default(); 2];
        let mut unanchored_crawl = 0;
        for (turn, frames, speed) in [("yaw-slow", 600u32, 0.05), ("yaw-medium", 300, 0.4)] {
            if name == "street" && turn == "yaw-slow" {
                continue;
            }
            let frames = if name == "street" { 120 } else { frames };
            let t = turn_crawl(&gpu, &assets, at, frames, speed);
            let c = t.total;
            unanchored_crawl += t.crawling;
            all.add(c);
            for (a, b) in all_bands.iter_mut().zip(t.bands) {
                a.add(b);
            }
            writeln!(
                report,
                "crawl {name} {turn}: crawl {:.3}% shimmer {:.3}% ({} of {} pixels), rebases {}, crawling frames without a rebase {}",
                c.crawl_pct(),
                c.shimmer_pct(),
                c.crawl,
                c.considered,
                t.rebases,
                t.crawling
            )
            .expect("write");
            std::fs::write(out.join("report.txt"), &report).expect("write partial report");
        }
        writeln!(
            report,
            "crawl {name} both turns: crawl {:.3}% shimmer {:.3}%",
            all.crawl_pct(),
            all.shimmer_pct()
        )
        .expect("write");
        for (b, (lo, hi)) in all_bands.iter().zip(BANDS) {
            writeln!(
                report,
                "crawl {name} both turns, {lo} to {hi} m: crawl {:.3}% shimmer {:.3}% of {} pixels ({} crawl, {} shimmer)",
                b.crawl_pct(),
                b.shimmer_pct(),
                b.considered,
                b.crawl,
                b.shimmer
            )
            .expect("write");
        }
        std::fs::write(out.join("report.txt"), &report).expect("write bands");
        assert_eq!(unanchored_crawl, 0, "{name}: crawl without a re-anchor");
        // Valley retains its unchanged-renderer count. The ridge ceiling is
        // re-pinned by the 2026-11-14 contract-fix scope decision. Compare
        // ratios so the guards also work if visibility changes.
        let baseline = match name {
            "valley" => Some((116_045u64, 71_938_626u64)),
            "ridge" => Some((15_748, 10_691_078)),
            _ => None,
        };
        if let Some((shimmer, considered)) = baseline {
            let near = all_bands[0];
            assert!(near.considered > 0);
            if u128::from(near.shimmer) * u128::from(considered)
                > u128::from(shimmer) * u128::from(near.considered)
            {
                failures.push(format!("{name}: near shimmer exceeds pinned baseline"));
            }
        }
        if all.crawl_pct() > crawl_limit || all.shimmer_pct() > shimmer_limit {
            failures.push(format!(
                "{name}: terrain regression: crawl {:.3}%, shimmer {:.3}%",
                all.crawl_pct(),
                all.shimmer_pct()
            ));
        }
    }
    let adapters = [
        (AdapterChoice::Software, HEADLESS_VIEW),
        (AdapterChoice::Auto, FULL_VIEW),
    ];
    for (choice, view) in adapters {
        let Ok(gpu) = Gpu::new(&choice) else {
            writeln!(report, "times {choice:?}: no adapter").expect("write");
            continue;
        };
        let name = gpu.adapter.get_info().name;
        let line = times(&gpu, &assets, &spots, view);
        writeln!(report, "times {name}, view {view} m: {line}").expect("write");
    }
    std::fs::write(out.join("report.txt"), &report).expect("write report");
    print!("{report}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A turn on the spot at `at` (first person, morning).
fn turn_crawl(
    gpu: &Gpu,
    assets: &oxel_asset::AssetSet,
    at: [f64; 2],
    frames: u32,
    speed: f64,
) -> Turn {
    turn_crawl_with_ssao(gpu, assets, at, frames, speed, true)
}

fn turn_crawl_with_ssao(
    gpu: &Gpu,
    assets: &oxel_asset::AssetSet,
    at: [f64; 2],
    frames: u32,
    speed: f64,
    ssao: bool,
) -> Turn {
    let mut cfg = config(false);
    if !ssao {
        cfg.look.ssao = 0.0;
    }
    let mut r = Renderer::new(gpu, cfg, assets).unwrap();
    r.set_terrain(gpu, Some(walk::terrain(island(), HEADLESS_VIEW)))
        .unwrap();
    let base = walk::snapshot(
        assets,
        island(),
        &Shot {
            name: "turn",
            hour: walk::MORNING,
            view: View::First { at, toward: at },
        },
    );
    let mut prev: Option<CrawlFrame> = None;
    let mut total = CrawlCount::default();
    let mut bands = [CrawlCount::default(); 2];
    let (mut rebases, mut crawling) = (0, 0);
    for i in 0..frames {
        let mut snap = base.clone();
        snap.camera.yaw = (-10.0 + speed * f64::from(i)).to_radians();
        snap.camera.pitch = -4f64.to_radians();
        let info = r.render(gpu, &snap, &snap, 1.0);
        let color = r.capture_prefog(gpu).expect("capture");
        let (dist, mask) = r.capture_debug(gpu).expect("capture");
        let frame = CrawlFrame {
            projection: info.projection,
            color,
            dist,
            mask,
            display: None,
        };
        if let Some(p) = &prev {
            let c = crawl(p, &frame);
            total.add(c);
            // The same frame pair with only one band's pixels considered
            // (crawl skips pixels with no distance).
            for (band, (lo, hi)) in bands.iter_mut().zip(BANDS) {
                let mut f = frame.clone();
                for d in &mut f.dist {
                    if *d < lo || *d >= hi {
                        *d = 0.0;
                    }
                }
                band.add(crawl(p, &f));
            }
            if info.rebased {
                rebases += 1;
            } else if c.crawl > 0 {
                crawling += 1;
            }
        }
        prev = Some(frame);
    }
    Turn {
        total,
        bands,
        rebases,
        crawling,
    }
}

#[test]
#[ignore = "diagnostic knockout, never acceptance"]
fn street_ssao_probe() {
    street_probe(false);
}

#[test]
#[ignore = "120-frame lavapipe regression guard: make terrain-street"]
fn street_full_probe() {
    street_probe(true);
}

fn street_probe(ssao: bool) {
    std::fs::create_dir_all(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/terrain-walk"),
    )
    .unwrap();
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    let street = island().sites.iter().find(|s| s.name == "Haven").unwrap();
    let t = turn_crawl_with_ssao(
        &gpu,
        &assets,
        [street.centre.0, street.centre.1],
        120,
        0.4,
        ssao,
    );
    assert_eq!(t.crawling, 0);
    if ssao {
        assert!(t.total.considered > 0, "street guard needs visible pixels");
        assert!(
            t.total.crawl_pct() <= 3.49 && t.total.shimmer_pct() <= 1.342,
            "street regression: {:.4}% crawl / {:.4}% shimmer",
            t.total.crawl_pct(),
            t.total.shimmer_pct()
        );
    }
    println!(
        "SSAO_{ssao} street: {:.4}/{:.4}; near {:.4}; no-rebase {}",
        t.total.crawl_pct(),
        t.total.shimmer_pct(),
        t.bands[0].shimmer_pct(),
        t.crawling
    );
}

/// Distance bands (m) the crawl is split by: near ground and far land.
const BANDS: [(f32, f32); 2] = [(0.0, 1000.0), (1000.0, f32::INFINITY)];

/// A turn's crawl: overall, per [`BANDS`] band, re-anchors, and frames
/// that crawled without one.
struct Turn {
    total: CrawlCount,
    bands: [CrawlCount; 2],
    rebases: u32,
    crawling: u32,
}

#[test]
#[ignore = "quiet host required: run by make terrain-timing"]
fn timing_report() {
    let assets = oxel_demo::assets::asset_set();
    let spots = Spots::find(island());
    for (choice, view) in [
        (AdapterChoice::Software, HEADLESS_VIEW),
        (AdapterChoice::Auto, FULL_VIEW),
    ] {
        let gpu = Gpu::new(&choice).expect("timing adapter");
        println!(
            "times {}, view {view} m: {}",
            gpu.adapter.get_info().name,
            times(&gpu, &assets, &spots, view)
        );
    }
}

/// Detailed samples for contract-cost attribution; preserves the timing path.
#[test]
#[ignore = "diagnostic only: retains shot/frame/pass samples; requires an authorized interval"]
fn timing_attribution() {
    attribution(true);
}

#[test]
#[ignore = "diagnostic only: SSAO knockout; never acceptance evidence"]
fn timing_attribution_no_ssao() {
    attribution(false);
}

fn attribution(ssao: bool) {
    let assets = oxel_demo::assets::asset_set();
    let spots = Spots::find(island());
    for (choice, view) in [
        (AdapterChoice::Software, HEADLESS_VIEW),
        (AdapterChoice::Auto, FULL_VIEW),
    ] {
        let gpu = Gpu::new(&choice).expect("timing adapter");
        let mut records = Vec::new();
        for shot in walk::shots(&spots) {
            let mut cfg = config(true);
            if !ssao {
                cfg.look.ssao = 0.0;
            }
            let mut r = Renderer::new(&gpu, cfg, &assets).expect("renderer");
            r.set_terrain(&gpu, Some(walk::terrain(island(), view)))
                .expect("terrain maps");
            let snap = walk::snapshot(&assets, island(), &shot);
            r.render(&gpu, &snap, &snap, 1.0);
            for frame in 0..20 {
                let info = r.render(&gpu, &snap, &snap, 1.0);
                let _: Image = r.capture(&gpu).expect("capture");
                let t = info.gpu.expect("timestamp queries");
                records.push((shot.name, frame, [t.shadows, t.world, t.composite]));
            }
        }
        let mut totals: Vec<_> = records
            .iter()
            .map(|(_, _, t)| (t[0] + t[1] + t[2]).as_secs_f64() * 1000.0)
            .collect();
        totals.sort_by(f64::total_cmp);
        // Emit only after sampling, so recording cannot perturb measured frames.
        println!(
            "ATTR adapter={:?} view={view} ssao={ssao} median={:.6}",
            gpu.adapter.get_info().name,
            totals[totals.len() / 2]
        );
        for (shot, frame, t) in records {
            println!(
                "SAMPLE {shot} {frame} {:.6} {:.6} {:.6}",
                t[0].as_secs_f64() * 1000.0,
                t[1].as_secs_f64() * 1000.0,
                t[2].as_secs_f64() * 1000.0
            );
        }
    }
}

/// Median and worst GPU milliseconds per frame over 20 frames of every
/// shot, after a first frame that builds the patches (its CPU time, the
/// patch builds included, is reported apart).
fn times(gpu: &Gpu, assets: &oxel_asset::AssetSet, spots: &Spots, view: f64) -> String {
    let mut all = Vec::new();
    let mut stages = [0.0; 3];
    let mut cpu = Vec::new();
    let mut first = Vec::new();
    for shot in walk::shots(spots) {
        let mut r = renderer(gpu, view, true);
        let snap = walk::snapshot(assets, island(), &shot);
        let info = r.render(gpu, &snap, &snap, 1.0);
        first.push((info.cpu.prepare + info.cpu.encode).as_secs_f64() * 1000.0);
        for _ in 0..20 {
            let info = r.render(gpu, &snap, &snap, 1.0);
            let _: Image = r.capture(gpu).expect("capture");
            let Some(t) = info.gpu else {
                return "no timestamp queries on this adapter".into();
            };
            all.push((t.shadows + t.world + t.composite).as_secs_f64() * 1000.0);
            for (sum, time) in stages.iter_mut().zip([t.shadows, t.world, t.composite]) {
                *sum += time.as_secs_f64() * 1000.0;
            }
            cpu.push((info.cpu.prepare + info.cpu.encode).as_secs_f64() * 1000.0);
        }
    }
    all.sort_by(f64::total_cmp);
    cpu.sort_by(f64::total_cmp);
    first.sort_by(f64::total_cmp);
    let samples = f64::from(u32::try_from(all.len()).expect("frame count fits u32"));
    println!(
        "stage means: shadows {:.3} ms, world {:.3} ms, composite {:.3} ms",
        stages[0] / samples,
        stages[1] / samples,
        stages[2] / samples
    );
    format!(
        "gpu median {:.2} ms, worst {:.2} ms; cpu prepare+encode median {:.2} ms; first frame (all patches built) cpu median {:.1} ms, worst {:.1} ms",
        all[all.len() / 2],
        all[all.len() - 1],
        cpu[cpu.len() / 2],
        first[first.len() / 2],
        first[first.len() - 1]
    )
}
