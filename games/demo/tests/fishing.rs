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
fn fishing_line_width_in_both_views() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = AssetSet::from_meshes(vec![], vec![]);
    for (name, eye) in [("first", DVec3::ZERO), ("third", DVec3::new(0.0, 1.0, 3.0))] {
        let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
        let mut shot = Snapshot::default();
        shot.camera.pos = eye;
        shot.environment.ambient = [0.7; 3];
        renderer.render(&gpu, &shot, &shot, 1.0);
        let background = renderer.capture_canvas(&gpu).unwrap();
        let from = DVec3::new(-0.25, -0.15, -0.6);
        let end = DVec3::new(1.0, 0.5, -8.0);
        shot.bobbers.push(oxel_core::fishing::Bobber {
            who: EntityKey(1),
            from,
            pos: end - DVec3::Y * 0.07,
            phase: oxel_core::fishing::Phase::Waiting,
        });
        renderer.render(&gpu, &shot, &shot, 1.0);
        let image = renderer.capture_canvas(&gpu).unwrap();
        let projection = renderer.last_projection().unwrap();
        let a = projection.world_to_canvas(from).unwrap();
        let b = projection.world_to_canvas(end).unwrap();
        let direction = b - a;
        let mut pixels = 0;
        let mut max_width = 0.0_f64;
        for y in 0..image.height {
            for x in 0..image.width {
                if image.get(x, y) == background.get(x, y) {
                    continue;
                }
                let p = oxel_core::glam::DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
                let t = (p - a).dot(direction) / direction.length_squared();
                // Exclude the bobber and endpoint caps; check the whole intervening line.
                if !(0.02..0.9).contains(&t) {
                    continue;
                }
                let width = (p - (a + direction * t)).length() * 2.0;
                max_width = max_width.max(width);
                pixels += 1;
            }
        }
        eprintln!("{name}: {pixels} line pixels, maximum width {max_width:.3}");
        assert!(pixels > 20);
        assert!(max_width <= 2.5, "{name}: width {max_width}");
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/golden/fishing-line-{name}.png"));
        check_golden(&path, &image, Tolerance::default()).unwrap();
    }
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
    let mut region_total = oxel_render::CrawlCount::default();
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
            let mut region = frame.clone();
            let a = frame
                .projection
                .world_to_canvas(shot.bobbers[0].from)
                .unwrap();
            let b = frame
                .projection
                .world_to_canvas(shot.bobbers[0].pos)
                .unwrap();
            for y in 0..region.color.height {
                for x in 0..region.color.width {
                    if f64::from(x) < a.x.min(b.x) - 4.0
                        || f64::from(x) > a.x.max(b.x) + 4.0
                        || f64::from(y) < a.y.min(b.y) - 4.0
                        || f64::from(y) > a.y.max(b.y) + 4.0
                    {
                        region.mask[usize::try_from(y * region.color.width + x).unwrap()] = 0;
                    }
                }
            }
            region_total.add(oxel_render::crawl(&old, &region));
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
    eprintln!(
        "line region: {region_total:?}, crawl {:.4}%, shimmer {:.4}%",
        region_total.crawl_pct(),
        region_total.shimmer_pct()
    );
    assert!(region_total.considered > 0);
    assert!(region_total.crawl_pct() <= 1.6);
    assert!(region_total.shimmer_pct() <= 0.16);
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

#[test]
fn fishing_line_width_in_first_and_third_person() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    for (name, pos, pitch) in [
        ("first", DVec3::new(0.0, 1.6, 3.5), -0.2),
        ("third", DVec3::new(0.0, 2.3, 6.0), -0.3),
    ] {
        let mut shot = Snapshot {
            camera: CameraState {
                pos,
                pitch,
                ..Default::default()
            },
            ..Default::default()
        };
        shot.environment.ambient = [0.7; 3];
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig::default(),
            &AssetSet::from_meshes(vec![], vec![]),
        )
        .unwrap();
        renderer.render(&gpu, &shot, &shot, 1.0);
        let background = renderer.capture_canvas(&gpu).unwrap();
        shot.bobbers.push(oxel_core::fishing::Bobber {
            who: EntityKey(1),
            from: DVec3::new(0.3, 0.6, 2.5),
            pos: DVec3::new(0.0, 0.0, -3.0),
            phase: oxel_core::fishing::Phase::Waiting,
        });
        renderer.render(&gpu, &shot, &shot, 1.0);
        let image = renderer.capture_canvas(&gpu).unwrap();
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/golden/fishing-{name}.png"));
        check_golden(&path, &image, Tolerance::default()).unwrap();
        let projection = renderer.last_projection().unwrap();
        let a = projection.world_to_canvas(shot.bobbers[0].from).unwrap();
        let b = projection
            .world_to_canvas(shot.bobbers[0].pos + DVec3::Y * 0.07)
            .unwrap();
        let direction = (b - a).normalize();
        let normal = oxel_core::glam::DVec2::new(-direction.y, direction.x);
        let length = a.distance(b);
        let mut offsets = Vec::new();
        for y in 0..image.height {
            for x in 0..image.width {
                if image.get(x, y) == background.get(x, y) {
                    continue;
                }
                let delta = oxel_core::glam::DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5) - a;
                let along = delta.dot(direction) / length;
                if (0.1..0.8).contains(&along) {
                    offsets.push((along, delta.dot(normal)));
                }
            }
        }
        assert!(!offsets.is_empty());
        let min = offsets.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let max = offsets
            .iter()
            .map(|p| p.1)
            .fold(f64::NEG_INFINITY, f64::max);
        eprintln!("{name} line pixel-centre span: {}", max - min);
        assert!(
            max - min <= 2.0,
            "{name}: width exceeds two pixels: {min}..{max}"
        );
        for i in 1..8 {
            let along = f64::from(i) / 10.0;
            assert!(
                offsets.iter().any(|p| (p.0 - along).abs() * length <= 1.5),
                "{name}: gap at {along}"
            );
        }
    }
}
