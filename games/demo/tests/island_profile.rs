//! Explicit, quiet-window-only diagnostic replays; never acceptance timings.
use std::{fmt::Write as _, path::Path, time::Instant};

use oxel_core::{Game, InputScript, SimRunner};
use oxel_demo::{Act, assets::model, island::Island, walk};
use oxel_render::{AdapterChoice, Gpu, ProfileOmit, RenderConfig, Renderer};

const MESHES: &[oxel_asset::ModelId] = &[
    model::FOLIAGE_TREE_NEAR,
    model::FOLIAGE_TREE_MID,
    model::FOLIAGE_SHRUB_NEAR,
    model::FOLIAGE_SHRUB_MID,
    model::FOLIAGE_GRASS_NEAR,
    model::FOLIAGE_GRASS_MID,
];
const IMPOSTORS: &[oxel_asset::ModelId] = &[
    model::FOLIAGE_TREE_VIEW0,
    model::FOLIAGE_TREE_VIEW1,
    model::FOLIAGE_TREE_VIEW2,
    model::FOLIAGE_TREE_VIEW3,
    model::FOLIAGE_TREE_VIEW4,
    model::FOLIAGE_TREE_VIEW5,
    model::FOLIAGE_TREE_VIEW6,
    model::FOLIAGE_TREE_VIEW7,
];

#[expect(
    clippy::disallowed_methods,
    reason = "diagnostic wall time never enters simulation"
)]
fn now() -> Instant {
    Instant::now()
}

fn run<G: Game<Action = Act>>(name: &str, island: bool, bare: bool, omit: Option<ProfileOmit>) {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let script_name = if island { "island" } else { "tour" };
    let text =
        std::fs::read_to_string(manifest.join(format!("tests/scripts/{script_name}.input.ron")))
            .unwrap();
    let script = InputScript::<Act>::parse(&text).unwrap();
    let frames = script.compile().unwrap();
    let client = if island {
        oxel_demo::client::island()
    } else {
        oxel_demo::client::gallery()
    };
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let mut renderer = Renderer::new(
        &gpu,
        RenderConfig {
            profile: true,
            profile_omit: omit,
            look: client.look,
            ..Default::default()
        },
        &oxel_demo::assets::asset_set(),
    )
    .unwrap();
    if island {
        let env = oxel_app::TerrainEnv::for_game("oxel-demo");
        let world = oxel_demo::island::prepare(env.cache.as_deref(), env.threads).unwrap();
        let terrain = if bare {
            walk::terrain(world, oxel_demo::client::ISLAND_VIEW)
        } else {
            walk::forest_terrain(world, oxel_demo::client::ISLAND_VIEW)
        };
        renderer.set_terrain(&gpu, Some(terrain)).unwrap();
    }
    let out = manifest.join(format!("../../target/island-profile/{name}"));
    std::fs::create_dir_all(&out).unwrap();
    let mut runner = SimRunner::<G>::new(script.seed).unwrap();
    assert!(
        std::process::Command::new("python")
            .arg(manifest.join("tools/quiet_profile.py"))
            .arg(out.join("preflight.txt"))
            .status()
            .unwrap()
            .success(),
        "quiet-window dependency: no diagnostic render started"
    );
    let load = std::fs::read_to_string("/proc/loadavg").unwrap();
    std::fs::write(
        out.join("run.txt"),
        format!("adapter: {}\nload: {load}omit: {omit:?}\n", gpu.describe()),
    )
    .unwrap();
    let mut csv = String::from(
        "tick,x,y,z,yaw,frame_ms,tick_ms,interpolate_ms,prepare_ms,encode_ms,foliage_ms,terrain_ms,instances_ms,shadows_ms,world_ms,composite_ms,patches_selected,patches_drawn,levels,triangles,shadow_triangles,cascades,rebased,terrain_casters\n",
    );
    for tick in 0..=script.ticks {
        let start = now();
        if tick > 0 {
            runner
                .step(&frames[usize::try_from(tick - 1).unwrap()])
                .unwrap();
        }
        let tick_ms = start.elapsed().as_secs_f64() * 1000.0;
        let start = now();
        let info = renderer.render(&gpu, runner.prev(), runner.curr(), 1.0);
        let frame_ms = start.elapsed().as_secs_f64() * 1000.0;
        let g = info.gpu.expect("diagnostic requires GPU timestamps");
        let c = info.cpu;
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
        let levels = info
            .terrain_levels
            .iter()
            .map(|(l, n)| format!("{l}:{n}"))
            .collect::<Vec<_>>()
            .join(";");
        let casters = info
            .terrain_casters
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(";");
        writeln!(csv, "{tick},{},{},{},{},{frame_ms},{tick_ms},{},{},{},{},{},{},{},{},{},{},{},{levels},{},{},{},{},{casters}",
            info.camera.pos.x, info.camera.pos.y, info.camera.pos.z, info.camera.yaw,
            ms(c.interpolate), ms(c.prepare), ms(c.encode), ms(c.foliage), ms(c.terrain), ms(c.instances),
            ms(g.shadows), ms(g.world), ms(g.composite), info.terrain_patches.0, info.terrain_patches.1,
            info.triangles, info.shadow_triangles, info.cascade_redraws, info.rebased).unwrap();
        if island && [0, 240, 420, 540, 780, 1200].contains(&tick) {
            renderer
                .capture(&gpu)
                .unwrap()
                .write_png(&out.join(format!("shot-{tick:04}.png")))
                .unwrap();
        }
    }
    std::fs::write(out.join("frames.csv"), csv).unwrap();
    let dump = runner.dump().unwrap();
    std::fs::write(out.join("state.ron"), &dump).unwrap();
    if island {
        assert_eq!(
            dump,
            std::fs::read_to_string(manifest.join("tests/golden/island-1200.ron")).unwrap()
        );
    }
}

#[test]
#[ignore = "quiet window: make -C games/demo island-profile"]
fn island_profile() {
    run::<Island>("full", true, false, None);
}

#[test]
#[ignore = "quiet window: make -C games/demo island-profile"]
fn island_profile_bare() {
    run::<Island>("bare", true, true, None);
}

#[test]
#[ignore = "quiet window: make -C games/demo island-profile"]
fn island_profile_gallery() {
    run::<oxel_demo::Demo>("gallery", false, false, None);
}

#[test]
#[ignore = "quiet window: make -C games/demo island-profile-components"]
fn island_profile_components() {
    for (name, omit) in [
        ("no-fine-terrain", ProfileOmit::TerrainLevels(0, 2)),
        ("no-far-terrain", ProfileOmit::TerrainLevels(3, u8::MAX)),
        ("no-foliage-meshes", ProfileOmit::Models(MESHES)),
        ("no-impostors", ProfileOmit::Models(IMPOSTORS)),
        ("no-water", ProfileOmit::Water),
    ] {
        run::<Island>(name, true, false, Some(omit));
    }
}
