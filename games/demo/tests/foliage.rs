//! Forest render regressions and an explicitly invoked rotation/budget report.
use oxel_core::{Snapshot, glam::DVec3};
use oxel_demo::walk::{self, Shot, View};
use oxel_render::{
    AdapterChoice, CrawlCount, CrawlFrame, Gpu, Image, RenderConfig, Renderer, Tolerance,
    check_golden, crawl,
};
use oxel_terrain::{Biome, World, foliage::Kind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

fn world() -> &'static Arc<World> {
    static W: OnceLock<Arc<World>> = OnceLock::new();
    W.get_or_init(|| walk::world(1))
}

fn root() -> DVec3 {
    let w = world();
    let mut cells: Vec<_> = w
        .biome
        .iter()
        .enumerate()
        .filter(|&(_, b)| *b == Biome::Forest)
        .map(|(i, _)| {
            let (x, z) = w.cell_centre(i);
            (x * x + z * z, x, z)
        })
        .collect();
    cells.sort_by(|a, b| a.0.total_cmp(&b.0));
    cells
        .into_iter()
        .find_map(|(_, x, z)| {
            w.foliage((x / 64.0).floor() as i32, (z / 64.0).floor() as i32)
                .into_iter()
                .find(|p| p.kind == Kind::Tree)
                .map(|p| p.pos)
        })
        .expect("forested island")
}

fn snapshot(distance: f64) -> Snapshot {
    let assets = oxel_demo::assets::asset_set();
    let p = root();
    let eye = p + DVec3::new(0.0, 3.0, distance);
    let mut s = walk::snapshot(
        &assets,
        world(),
        &Shot {
            name: "forest",
            hour: walk::MORNING,
            view: View::Free {
                eye: eye.to_array(),
                target: [p.x, p.z],
            },
        },
    );
    s.camera = walk::look_at(eye, p + DVec3::Y * 4.0);
    s
}

fn renderer(gpu: &Gpu, forest: bool, profile: bool) -> Renderer {
    let mut r = Renderer::new(
        gpu,
        RenderConfig {
            width: 384,
            height: 216,
            look: walk::look(),
            profile,
            ..Default::default()
        },
        &oxel_demo::assets::asset_set(),
    )
    .unwrap();
    let t = if forest {
        walk::forest_terrain(world(), 6000.0)
    } else {
        walk::terrain(world(), 6000.0)
    };
    r.set_terrain(gpu, Some(t)).unwrap();
    r
}

fn golden(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/foliage-{name}.png"))
}

fn shots() -> [(&'static str, f64); 3] {
    [("near", 14.0), ("mid", 110.0), ("impostor", 220.0)]
}

#[test]
fn forest_shots_and_idle_are_stable() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    for (name, d) in shots() {
        let snap = snapshot(d);
        let mut r = renderer(&gpu, true, false);
        r.render(&gpu, &snap, &snap, 1.0);
        let a = r.capture(&gpu).unwrap();
        r.render(&gpu, &snap, &snap, 1.0);
        assert_eq!(a.rgba, r.capture(&gpu).unwrap().rgba, "idle {name}");
        check_golden(&golden(name), &a, Tolerance::default()).unwrap();
        let mut bare = renderer(&gpu, false, false);
        bare.render(&gpu, &snap, &snap, 1.0);
        let b = bare.capture(&gpu).unwrap();
        let changed = a
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.rgba.as_chunks::<4>().0.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            changed > 50,
            "{name}: foliage must change visible pixels ({changed})"
        );
    }
}

#[test]
#[ignore = "rebuild reference images with make -C games/demo foliage-goldens"]
fn rebuild_foliage_goldens() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let mut r = renderer(&gpu, true, false);
    for (name, d) in shots() {
        let s = snapshot(d);
        r.render(&gpu, &s, &s, 1.0);
        r.capture(&gpu).unwrap().write_png(&golden(name)).unwrap();
    }
}

#[test]
#[ignore = "forest rotation and frame budget: make -C games/demo foliage-report"]
fn forest_rotation_and_budget() {
    rotation_report(120, 60, "foliage");
}

#[test]
#[ignore = "full 900-frame forest acceptance run: make -C games/demo foliage-report-full"]
fn forest_full_rotation_and_budget() {
    rotation_report(600, 300, "foliage-full");
}

fn rotation_report(slow_frames: u32, medium_frames: u32, folder: &str) {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/{folder}"));
    std::fs::create_dir_all(&out).unwrap();
    let mut report = String::new();
    let mut failures = Vec::new();
    let mut combined = CrawlCount::default();
    // Preserve the slow/medium 2:1 sampling ratio of the terrain walk.
    for (name, frames, speed) in [
        ("yaw-slow", slow_frames, 0.05),
        ("yaw-medium", medium_frames, 0.4),
    ] {
        let mut r = renderer(&gpu, true, true);
        let base = snapshot(14.0);
        let mut prev = None;
        let mut total = CrawlCount::default();
        let mut ms = 0.0;
        let mut parts = [0.0; 3];
        let mut no_rebase = 0;
        for i in 0..frames {
            let mut s = base.clone();
            s.camera.yaw += f64::from(i) * speed * std::f64::consts::PI / 180.0;
            let info = r.render(&gpu, &s, &s, 1.0);
            let color = r.capture_prefog(&gpu).unwrap();
            if i == 0 {
                let image: Image = r.capture(&gpu).unwrap();
                image.write_png(&out.join("forest.png")).unwrap();
            }
            if let Some(t) = info.gpu {
                ms += (t.shadows + t.world + t.composite).as_secs_f64() * 1000.0;
                for (a, b) in parts.iter_mut().zip([t.shadows, t.world, t.composite]) {
                    *a += b.as_secs_f64() * 1000.0;
                }
                if i == 0 {
                    println!("first GPU parts {:?}", [t.shadows, t.world, t.composite]);
                }
            }
            let (dist, mask) = r.capture_debug(&gpu).unwrap();
            let f = CrawlFrame {
                projection: info.projection,
                color,
                dist,
                mask,
                display: None,
            };
            if let Some(p) = &prev {
                let c = crawl(p, &f);
                total.add(c);
                if !info.rebased {
                    no_rebase += c.crawl;
                }
            }
            prev = Some(f);
        }
        let mean = ms / f64::from(frames);
        combined.add(total);
        report += &format!(
            "{name}: crawl {:.3}%, shimmer {:.3}%, no-rebase crawl {no_rebase}, mean GPU {mean:.2} ms; shadow/world/composite means {:?}\n",
            total.crawl_pct(),
            total.shimmer_pct(),
            parts.map(|v| v / f64::from(frames))
        );
        std::fs::write(out.join("report.txt"), &report).unwrap();
        print!("{report}");
        if no_rebase != 0 || mean <= 0.0 || mean > 40.0 {
            failures.push(name);
        }
    }
    report += &format!(
        "both turns: crawl {:.3}%, shimmer {:.3}%\n",
        combined.crawl_pct(),
        combined.shimmer_pct()
    );
    std::fs::write(out.join("report.txt"), &report).unwrap();
    println!("{report}");
    if combined.crawl_pct() > 1.6 || combined.shimmer_pct() > 0.25 {
        failures.push("combined stability");
    }
    assert!(failures.is_empty(), "failed {failures:?}: {report}");
}

#[test]
#[ignore = "diagnostic terrain/body cost without foliage: make -C games/demo foliage-baseline"]
fn island_without_foliage_profile() {
    fn bare(env: &oxel_app::TerrainEnv) -> anyhow::Result<oxel_app::Terrain> {
        let world = oxel_demo::island::prepare(env.cache.as_deref(), env.threads)?;
        Ok(walk::terrain(world, oxel_demo::client::ISLAND_VIEW))
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut args: Vec<std::ffi::OsString> = [
        "oxel-demo",
        "headless",
        "--adapter",
        "software",
        "--profile",
        "--script",
    ]
    .into_iter()
    .map(std::ffi::OsString::from)
    .collect();
    args.push(
        manifest
            .join("tests/scripts/island.input.ron")
            .into_os_string(),
    );
    args.push("--out".into());
    args.push(
        manifest
            .join("../../target/foliage-bare-tour")
            .into_os_string(),
    );
    let client = oxel_demo::client::island().terrain(bare);
    assert_eq!(
        oxel_app::run_with::<oxel_demo::island::Island>(&client, args),
        std::process::ExitCode::SUCCESS
    );
}
