use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::{
    CameraState, EntityKey, Instance, InstanceFlags, Snapshot,
    glam::{DQuat, DVec3},
};
use oxel_demo::fishing::{self, State, Step};
use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer, Tolerance, check_golden};

#[test]
fn fishing_script_pins() {
    let dumps = fishing::run(include_str!("../data/fishing-script.ron")).unwrap();
    assert_eq!(dumps.join("\n"), include_str!("fishing-script.dump"));
    assert!(
        dumps.last().unwrap().contains("drops: [(item:"),
        "second catch remains available when the pack is full"
    );
}
#[test]
#[ignore]
fn record_fishing_pins() {
    let dumps = fishing::run(include_str!("../data/fishing-script.ron")).unwrap();
    std::fs::write(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fishing-script.dump"),
        dumps.join("\n"),
    )
    .unwrap();
}
#[test]
fn fishing_bobber_on_sea_golden() {
    let mut state = State::default();
    state.apply(Step::Cast).unwrap();
    state.apply(Step::Tick(3)).unwrap();
    let mut shot = Snapshot::default();
    state.extract(&mut shot);
    assert_eq!(shot.bobbers[0].pos, DVec3::new(0.0, 0.0, -1.0));
    shot.camera = CameraState {
        pos: DVec3::new(2.0, 2.3, 5.0),
        yaw: 0.3,
        pitch: -0.4,
        ..Default::default()
    };
    shot.environment.ambient = [0.7; 3];
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([20.0, 0.2, 20.0], [0.28, 0.25, 0.18]),
            MeshData::cuboid([1.5, 0.25, 4.0], [0.35, 0.22, 0.1]),
        ],
        vec![],
    );
    for (key, model, pos) in [
        (10, 0, DVec3::new(0.0, -1.0, 0.0)),
        (11, 1, DVec3::new(0.0, 0.25, 3.7)),
    ] {
        shot.instances.push(Instance {
            key: EntityKey(key),
            model: ModelId(model),
            pos,
            rot: DQuat::IDENTITY,
            scale: 1.0,
            flags: InstanceFlags::STATIC,
            fade: 0,
            skinned: None,
        });
    }
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    renderer.render(&gpu, &shot, &shot, 1.0);
    let actual = renderer.capture_canvas(&gpu).unwrap();
    let path = std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/fishing-bobber.png"
    ));
    check_golden(path, &actual, Tolerance::default()).unwrap();
    let mut previous = None;
    let mut total = oxel_render::CrawlCount::default();
    for i in 0..25 {
        shot.camera.yaw = 0.3 + f64::from(i) * 0.005;
        renderer.render(&gpu, &shot, &shot, 1.0);
        let (dist, mask) = renderer.capture_debug(&gpu).unwrap();
        let frame = oxel_render::CrawlFrame {
            projection: renderer.last_projection().unwrap(),
            color: renderer.capture_prefog(&gpu).unwrap(),
            dist,
            mask,
            display: None,
        };
        if let Some(old) = previous {
            total.add(oxel_render::crawl(&old, &frame));
        }
        previous = Some(frame);
    }
    eprintln!(
        "fishing turn: crawl {:.4}%, shimmer {:.4}%",
        total.crawl_pct(),
        total.shimmer_pct()
    );
    assert!(total.considered > 0);
    assert!(total.crawl_pct() <= 1.6);
    assert!(total.shimmer_pct() <= 0.16);
    shot.camera.yaw = 0.3;
    shot.bobbers[0].phase = oxel_core::fishing::Phase::Bite;
    renderer.render(&gpu, &shot, &shot, 1.0);
    assert_ne!(
        actual,
        renderer.capture_canvas(&gpu).unwrap(),
        "bite state changes visible bobber colour"
    );
    shot.bobbers.clear();
    renderer.render(&gpu, &shot, &shot, 1.0);
    assert_ne!(
        actual,
        renderer.capture_canvas(&gpu).unwrap(),
        "bobber and line affect visible pixels"
    );
}
