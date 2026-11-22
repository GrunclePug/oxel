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
    static ROOT: OnceLock<DVec3> = OnceLock::new();
    *ROOT.get_or_init(find_root)
}

fn find_root() -> DVec3 {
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

/// A single full-size tree on flat ground: no nearer stand or hill can
/// hide the mid/impostor transition or the eight-view sector boundaries.
struct Clearing;
struct BareClearing;
impl oxel_render::TerrainField for BareClearing {
    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        Clearing.bounds()
    }
    fn sea_level(&self) -> Option<f64> {
        None
    }
    fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
        None
    }
    fn sea_look(&self) -> oxel_core::water::WaterLook {
        Default::default()
    }
    fn water_geometry(&self) -> Option<oxel_core::water::WaterScene> {
        None
    }
    fn sample(&self, p: [f64; 2], spacing: f64, side: usize) -> oxel_render::TerrainSamples {
        Clearing.sample(p, spacing, side)
    }
}
impl oxel_render::TerrainField for Clearing {
    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        ([-512.0; 2], [512.0; 2])
    }
    fn sea_level(&self) -> Option<f64> {
        None
    }
    fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
        None
    }
    fn sea_look(&self) -> oxel_core::water::WaterLook {
        Default::default()
    }
    fn water_geometry(&self) -> Option<oxel_core::water::WaterScene> {
        None
    }
    fn sample(&self, _: [f64; 2], _: f64, side: usize) -> oxel_render::TerrainSamples {
        let mut weights = [0; oxel_render::TERRAIN_MATERIALS];
        weights[0] = 255;
        oxel_render::TerrainSamples {
            side,
            heights: vec![0.0; side * side],
            normals: vec![[0.0, 1.0, 0.0]; side * side],
            weights: vec![weights; side * side],
            water: vec![f32::NAN; side * side],
        }
    }
    fn foliage(&self, x: i32, z: i32) -> Vec<oxel_render::foliage::Plant> {
        if (x, z) != (0, 0) {
            return Vec::new();
        }
        let field = walk::forest_terrain(world(), 512.0).field;
        let p = root();
        let mut tree = field
            .foliage((p.x / 64.0).floor() as i32, (p.z / 64.0).floor() as i32)
            .into_iter()
            .find(|p| p.near == oxel_demo::assets::model::FOLIAGE_TREE_NEAR)
            .unwrap();
        tree.pos = DVec3::ZERO;
        tree.scale = 1.0;
        tree.yaw = 0.0;
        vec![tree]
    }
}

fn clearing(gpu: &Gpu) -> Renderer {
    let mut r = renderer(gpu, false, false);
    let mut t = walk::terrain(world(), 512.0);
    t.field = Arc::new(Clearing);
    r.set_terrain(gpu, Some(t)).unwrap();
    r
}

fn clearing_snapshot(x: f64, z: f64) -> Snapshot {
    static BASE: OnceLock<Snapshot> = OnceLock::new();
    let mut s = BASE.get_or_init(|| snapshot(14.0)).clone();
    s.instances.clear();
    let eye = DVec3::new(x, 4.0, z);
    s.camera = walk::look_at(eye, DVec3::Y * 4.0);
    s
}

#[test]
#[ignore = "moving-eye evidence: make -C games/demo foliage-band"]
fn impostor_band_and_sector() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/foliage-band");
    std::fs::create_dir_all(&out).unwrap();
    for name in ["band", "sector"] {
        let mut r = clearing(&gpu);
        let mut prev: Option<Image> = None;
        let mut max_pop = 0;
        for i in 0..=96 {
            let (x, z) = if name == "band" {
                (0.0, 144.0 + f64::from(i) * 0.5)
            } else {
                (
                    220.0 * oxel_core::libm::tan(std::f64::consts::PI / 8.0)
                        + (f64::from(i) - 48.0) * 0.125,
                    220.0,
                )
            };
            let s = clearing_snapshot(x, z);
            r.render(&gpu, &s, &s, 1.0);
            let image = r.capture(&gpu).unwrap();
            if let Some(p) = prev {
                // Central 48x32 crop contains the entire isolated tree.
                // A changed pixel differs by at least 16/255 in one RGB channel.
                let mut pop = 0;
                for y in 92..124 {
                    for x in 168..216 {
                        let k = (y * 384 + x) * 4;
                        if (0..3).any(|c| p.rgba[k + c].abs_diff(image.rgba[k + c]) >= 16) {
                            pop += 1;
                        }
                    }
                }
                max_pop = max_pop.max(pop);
            }
            if [0, 48, 96].contains(&i) {
                image
                    .write_png(&out.join(format!("{name}-{i}.png")))
                    .unwrap();
            }
            prev = Some(image);
        }
        println!("{name}: maximum changed tree pixels {max_pop}");
        std::fs::write(
            out.join(format!("{name}.txt")),
            format!("maximum changed tree pixels: {max_pop}\n"),
        )
        .unwrap();
        // Recorded from the unchanged nearest-view selection: band 10,
        // sector 24. This bound rejects that sector swap rather than comparing
        // the blended renderer against another invocation of itself.
        let bound = if name == "band" { 12 } else { 16 };
        assert!(
            max_pop <= bound,
            "{name}: pop bound of {bound} changed pixels exceeded: {max_pop}"
        );
    }
}

fn shots() -> [(&'static str, f64); 3] {
    [("near", 14.0), ("mid", 110.0), ("impostor", 220.0)]
}

#[test]
fn forest_shots_and_idle_are_stable() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    for (name, d) in shots() {
        let snap = if name == "impostor" {
            clearing_snapshot(0.0, d)
        } else {
            snapshot(d)
        };
        let mut r = if name == "impostor" {
            clearing(&gpu)
        } else {
            renderer(&gpu, true, false)
        };
        r.render(&gpu, &snap, &snap, 1.0);
        let a = r.capture(&gpu).unwrap();
        r.render(&gpu, &snap, &snap, 1.0);
        assert_eq!(a.rgba, r.capture(&gpu).unwrap().rgba, "idle {name}");
        check_golden(&golden(name), &a, Tolerance::default()).unwrap();
        let mut bare = renderer(&gpu, false, false);
        if name == "impostor" {
            let mut t = walk::terrain(world(), 512.0);
            t.field = Arc::new(BareClearing);
            bare.set_terrain(&gpu, Some(t)).unwrap();
        }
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
            changed > if name == "impostor" { 2 } else { 50 },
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
        if name == "impostor" {
            r = clearing(&gpu);
        }
        let s = if name == "impostor" {
            clearing_snapshot(0.0, d)
        } else {
            snapshot(d)
        };
        r.render(&gpu, &s, &s, 1.0);
        r.capture(&gpu).unwrap().write_png(&golden(name)).unwrap();
    }
}

#[test]
#[ignore = "capture density trial before restoring assets: make -C games/demo foliage-density-shot"]
fn foliage_density_shot() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let mut r = renderer(&gpu, true, false);
    let s = snapshot(14.0);
    r.render(&gpu, &s, &s, 1.0);
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/evidence/foliage-density-16.png");
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    r.capture(&gpu).unwrap().write_png(&out).unwrap();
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
    let out = std::env::var_os("OXEL_ROTATION_OUT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/{folder}")),
        PathBuf::from,
    );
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
#[ignore = "paired tour guard: make -C games/demo foliage-tour QUIET_WINDOW=reserved PROFILE_POLICY=quiet PROFILE_RUN=<unique>"]
fn island_without_foliage_profile() {
    let out = std::path::PathBuf::from(
        std::env::var_os("OXEL_PROFILE_OUT").expect("use the guarded paired driver"),
    );
    assert!(
        out.join("preflight.txt").is_file(),
        "driver preflight required"
    );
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
        "--dumps",
        "1200",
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
    args.push(out.into_os_string());
    let client = oxel_demo::client::island().terrain(bare);
    assert_eq!(
        oxel_app::run_with::<oxel_demo::island::Island>(&client, args),
        std::process::ExitCode::SUCCESS
    );
}
