//! Software-rendered water fixtures and observable regressions.
use std::path::Path;

use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::glam::{DQuat, DVec2, DVec3};
use oxel_core::water::{Area, Pool, River, Water, WaterBody};
use oxel_core::{CameraState, EntityKey, Instance, InstanceFlags, Snapshot, Tick};
use oxel_render::{AdapterChoice, Gpu, Image, RenderConfig, Renderer, Tolerance, check_golden};

fn pool() -> Water {
    Water {
        bodies: vec![WaterBody::Pool(Pool {
            surface: 0.0,
            area: Area::Rect {
                min: DVec2::splat(-20.0),
                max: DVec2::splat(20.0),
            },
        })],
    }
}

fn fixture() -> (AssetSet, Snapshot) {
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([40.0, 0.2, 40.0], [0.48, 0.42, 0.28]),
            MeshData::cuboid([5.0, 1.9, 40.0], [0.48, 0.42, 0.28]),
            MeshData::cuboid([0.4, 1.0, 0.4], [0.8, 0.12, 0.04]),
        ],
        vec![],
    );
    let place = |key, model, pos| Instance {
        key: EntityKey(key),
        model: ModelId(model),
        pos,
        rot: DQuat::IDENTITY,
        scale: 1.0,
        flags: InstanceFlags::STATIC,
        fade: 0,
        skinned: None,
    };
    let scene = Snapshot {
        camera: CameraState {
            pos: DVec3::new(0.0, 2.0, 7.0),
            pitch: -0.4,
            ..Default::default()
        },
        instances: vec![
            place(1, 0, DVec3::new(0.0, -2.1, 0.0)),
            place(2, 1, DVec3::new(-5.0, -1.0, 0.0)),
            place(3, 2, DVec3::new(0.0, -1.5, 0.0)),
        ],
        environment: oxel_core::Environment {
            ambient: [0.2; 3],
            fog: None,
            weather: Default::default(),
            sky: Some(oxel_core::snapshot::Sky {
                hour: 12.0,
                sun: DVec3::new(-0.5, 0.8, 0.3).normalize(),
                moon: DVec3::new(0.5, -0.8, -0.3).normalize(),
                pole: DVec3::new(0.0, 0.7, -0.7).normalize(),
                illuminance: 8.0,
                haze: 1.0,
                daylight: 1.0,
            }),
        },
        ..Default::default()
    };
    (assets, scene)
}

fn render(renderer: &mut Renderer, gpu: &Gpu, scene: &Snapshot) -> Image {
    renderer.render(gpu, scene, scene, 1.0);
    renderer.capture_canvas(gpu).expect("capture water")
}

#[test]
fn water_goldens_and_observable_effects() {
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let (assets, mut scene) = fixture();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).expect("renderer");
    let dry = render(&mut renderer, &gpu, &scene);
    renderer.set_water(pool());
    let lake = render(&mut renderer, &gpu, &scene);
    assert_ne!(dry, lake, "water must affect the visible ground");
    assert_eq!(
        lake,
        render(&mut renderer, &gpu, &scene),
        "same tick and camera repeat exactly"
    );
    check_golden(
        Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/golden/water-lake.png"
        )),
        &lake,
        Tolerance::default(),
    )
    .expect("lake golden");
    renderer.set_water(Water {
        bodies: vec![WaterBody::River(River {
            from: DVec3::new(0.0, 0.3, 15.0),
            to: DVec3::new(0.0, -0.3, -20.0),
            half_width: 2.0,
            speed: 1.5,
        })],
    });
    let river = render(&mut renderer, &gpu, &scene);
    check_golden(
        Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/golden/water-river.png"
        )),
        &river,
        Tolerance::default(),
    )
    .expect("river golden");
    scene.tick = Tick(120);
    let moved = render(&mut renderer, &gpu, &scene);
    assert_ne!(
        river, moved,
        "river current must advect the surface pattern"
    );
    let still = Water {
        bodies: vec![WaterBody::River(River {
            from: DVec3::new(0.0, 0.3, 15.0),
            to: DVec3::new(0.0, -0.3, -20.0),
            half_width: 2.0,
            speed: 0.0,
        })],
    };
    renderer.set_water(still.clone());
    assert_ne!(
        moved,
        render(&mut renderer, &gpu, &scene),
        "River::speed changes advection at the same tick"
    );
    renderer.set_water(pool());
    scene.camera.pos = DVec3::new(0.0, -0.6, 7.0);
    scene.camera.pitch = 0.25;
    let underwater = render(&mut renderer, &gpu, &scene);
    check_golden(
        Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/golden/water-underwater.png"
        )),
        &underwater,
        Tolerance::default(),
    )
    .expect("underwater golden");
    scene.camera.pos.y = -1.4;
    let deep = render(&mut renderer, &gpu, &scene);
    assert_ne!(underwater, deep, "diving changes extinction and visibility");
    // An ocean coast: a half-plane of water with a dry bank and shallow shelf.
    renderer.set_water(Water {
        bodies: vec![WaterBody::Pool(Pool {
            surface: 0.0,
            area: Area::Rect {
                min: DVec2::new(-3.0, -1000.0),
                max: DVec2::splat(1000.0),
            },
        })],
    });
    scene.camera.pos = DVec3::new(0.0, 2.0, 7.0);
    scene.camera.pitch = -0.4;
    let coast = render(&mut renderer, &gpu, &scene);
    check_golden(
        Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/golden/water-coast.png"
        )),
        &coast,
        Tolerance::default(),
    )
    .expect("coast golden");
    // The committed fixtures predate configurable looks. Pin exact pixels,
    // independently of the tolerance-based golden comparisons above.
    for (name, image) in [
        ("lake", lake),
        ("river", river),
        ("underwater", underwater),
        ("coast", coast),
    ] {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/water-{name}.png"));
        assert_eq!(
            image,
            Image::read_png(&path).unwrap(),
            "default look: {name}"
        );
    }
}

#[test]
fn bodies_can_have_different_looks() {
    use oxel_core::water::{WaterLook, WaterScene};
    use std::sync::Arc;
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let (assets, mut scene) = fixture();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    let mut water = pool();
    let WaterBody::Pool(left) = &mut water.bodies[0] else {
        unreachable!()
    };
    let mut right = left.clone();
    left.area = Area::Rect {
        min: DVec2::splat(-20.0),
        max: DVec2::new(0.0, 20.0),
    };
    right.area = Area::Rect {
        min: DVec2::new(0.0, -20.0),
        max: DVec2::splat(20.0),
    };
    water.add(WaterBody::Pool(right));
    scene.water = Some(Arc::new(WaterScene {
        water: water.clone(),
        looks: vec![],
    }));
    let default = render(&mut renderer, &gpu, &scene);
    scene.water = Some(Arc::new(WaterScene {
        water,
        looks: vec![
            WaterLook::default(),
            WaterLook {
                scatter: [0.2, 0.02, 0.005],
                absorption: [0.1, 0.8, 1.0],
                foam_strength: 0.0,
                ..Default::default()
            },
        ],
    }));
    let styled = render(&mut renderer, &gpu, &scene);
    assert_ne!(default, styled);
    let changes = (0..styled.height)
        .flat_map(|y| (0..styled.width).map(move |x| (x, y)))
        .filter(|&(x, y)| styled.get(x, y) != default.get(x, y))
        .count();
    assert!(changes > 100, "a body look changes visible pixels");
}

#[test]
fn submerged_body_uses_its_absorption_and_scatter() {
    use oxel_core::water::{WaterLook, WaterScene};
    use std::sync::Arc;
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let (assets, mut scene) = fixture();
    scene.camera.pos.y = -1.0;
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    let mut water = Water {
        bodies: vec![WaterBody::River(River {
            from: DVec3::new(0.0, 0.0, 20.0),
            to: DVec3::new(0.0, 0.0, -20.0),
            half_width: 20.0,
            speed: 1.0,
        })],
    };
    // Start with the default golden-backed look, then change only absorption,
    // then only scattering. Each must independently affect the composite.
    let draw = |renderer: &mut Renderer, scene: &mut Snapshot, water: &Water, look| {
        scene.water = Some(Arc::new(WaterScene {
            water: water.clone(),
            looks: vec![look],
        }));
        render(renderer, &gpu, scene)
    };
    let default = draw(&mut renderer, &mut scene, &water, WaterLook::default());
    let brown = WaterLook {
        absorption: [0.12, 0.3, 0.6],
        scatter: [0.06, 0.025, 0.008],
        ..Default::default()
    };
    let absorbing = draw(
        &mut renderer,
        &mut scene,
        &water,
        WaterLook {
            scatter: WaterLook::default().scatter,
            ..brown
        },
    );
    let scattering = draw(
        &mut renderer,
        &mut scene,
        &water,
        WaterLook {
            absorption: WaterLook::default().absorption,
            ..brown
        },
    );
    // Downward rays through the bottom quarter hit only opaque seabed,
    // so changed surface shading cannot satisfy these composite checks.
    let bottom = default.rgba.len() * 3 / 4;
    assert!(
        default.rgba[bottom..] != absorbing.rgba[bottom..],
        "underwater absorption changes seabed pixels"
    );
    assert!(
        default.rgba[bottom..] != scattering.rgba[bottom..],
        "underwater scattering changes seabed pixels"
    );
    let river = draw(&mut renderer, &mut scene, &water, brown);
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/water-underwater-brown.png");
    river.write_png(&out).unwrap();
    // A styled body away from the eye must not tint the containing default body.
    water.bodies.push(WaterBody::River(River {
        from: DVec3::new(40.0, 10.0, 0.0),
        to: DVec3::new(40.0, 0.0, 30.0),
        half_width: 1.0,
        speed: 1.0,
    }));
    scene.water = Some(Arc::new(WaterScene {
        water,
        looks: vec![WaterLook::default(), brown],
    }));
    assert_eq!(default, render(&mut renderer, &gpu, &scene));
}

#[test]
fn water_rotation_stability() {
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let (assets, mut scene) = fixture();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).expect("renderer");
    renderer.set_water(pool());
    let mut total = oxel_render::CrawlCount::default();
    for (name, frames, speed) in [("yaw-slow", 600, 0.05), ("yaw-medium", 300, 0.4)] {
        let mut previous: Option<oxel_render::CrawlFrame> = None;
        let mut path = oxel_render::CrawlCount::default();
        for frame in 0..frames {
            scene.camera.yaw = (f64::from(frame) * speed).to_radians();
            let info = renderer.render(&gpu, &scene, &scene, 1.0);
            let (dist, mask) = renderer.capture_debug(&gpu).expect("debug capture");
            let current = oxel_render::CrawlFrame {
                projection: info.projection,
                color: renderer.capture_prefog(&gpu).expect("prefog"),
                dist,
                mask,
                display: None,
            };
            if let Some(prev) = &previous {
                let count = oxel_render::crawl(prev, &current);
                if prev.projection.anchor == current.projection.anchor {
                    assert_eq!(count.crawl, 0, "rotation within an anchor is exact");
                }
                path.add(count);
            }
            previous = Some(current);
        }
        println!(
            "water {name}: crawl {:.4}%, shimmer {:.4}%",
            path.crawl_pct(),
            path.shimmer_pct()
        );
        total.add(path);
    }
    println!(
        "water combined: considered {}, crawl {:.4}%, shimmer {:.4}%",
        total.considered,
        total.crawl_pct(),
        total.shimmer_pct()
    );
    assert!(total.considered > 100000);
    assert!(total.crawl_pct() <= 1.6);
    assert!(total.shimmer_pct() <= 0.25);
}

#[test]
fn depth_absorbs_red_before_blue() {
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let (assets, mut scene) = fixture();
    scene.instances.truncate(1);
    scene.environment.sky = None;
    scene.environment.ambient = [1.0; 3];
    scene.camera.pos = DVec3::new(0.0, 2.0, 0.0);
    scene.camera.pitch = -std::f64::consts::FRAC_PI_2;
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
    renderer.set_water(pool());
    let mut colors = Vec::new();
    for depth in [0.5, 2.0, 8.0] {
        scene.instances[0].pos.y = -depth - 0.1;
        let image = render(&mut renderer, &gpu, &scene);
        colors.push(image.get(image.width / 2, image.height / 2));
    }
    println!("depth 0.5, 2, 8 m: {colors:?}");
    assert!(colors[0][0] > colors[1][0] && colors[1][0] > colors[2][0]);
    assert!(
        colors[2][2] > colors[2][0],
        "deep water is blue rather than red"
    );
    assert!(
        colors[0][0] - colors[2][0] > colors[0][2].saturating_sub(colors[2][2]),
        "red extinguishes faster"
    );
}
