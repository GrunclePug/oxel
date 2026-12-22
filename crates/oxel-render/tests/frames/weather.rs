//! Seeded weather fixtures on the software Vulkan adapter.
use std::path::Path;

use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::snapshot::Sky;
use oxel_core::weather::{WeatherConditions, WeatherKind};
use oxel_core::{
    CameraState, EntityKey, Environment, Instance, InstanceFlags, PointLight, Snapshot, Tick,
};
use oxel_render::{
    AdapterChoice, CrawlCount, CrawlFrame, Gpu, Image, RenderConfig, Renderer, Tolerance,
    check_golden, crawl,
};

fn fixture() -> (AssetSet, Snapshot) {
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([80.0, 0.2, 80.0], [0.45, 0.4, 0.3]),
            MeshData::cuboid([2.0, 4.0, 2.0], [0.5, 0.3, 0.2]),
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
    let sun = DVec3::new(-0.5, 0.8, 0.3).normalize();
    let scene = Snapshot {
        tick: Tick(120),
        camera: CameraState {
            pos: DVec3::new(0.0, 2.0, 8.0),
            pitch: -0.12,
            ..Default::default()
        },
        instances: vec![
            place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
            place(2, 1, DVec3::new(-4.0, 2.0, -8.0)),
            place(3, 1, DVec3::new(4.0, 2.0, -25.0)),
        ],
        lights: vec![PointLight {
            key: EntityKey(4),
            pos: DVec3::new(2.0, 2.0, -4.0),
            color: [20.0, 10.0, 3.0],
            radius: 18.0,
            shadows: true,
        }],
        environment: Environment {
            ambient: [0.03; 3],
            sky: Some(Sky {
                hour: 12.0,
                sun,
                moon: -sun,
                pole: DVec3::Z,
                illuminance: 8.0,
                haze: 1.0,
                daylight: 1.0,
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    (assets, scene)
}

fn conditions(kind: WeatherKind) -> WeatherConditions {
    let (rain, snow, ash, cloud, fog_density) = match kind {
        WeatherKind::Rain => (0.8, 0.0, 0.0, 1.0, 2.5),
        WeatherKind::Snow => (0.0, 0.8, 0.0, 0.9, 3.0),
        WeatherKind::Ash => (0.0, 0.0, 0.7, 0.8, 4.0),
        WeatherKind::Fog => (0.0, 0.0, 0.0, 0.65, 10.0),
        _ => unreachable!(),
    };
    WeatherConditions {
        kind,
        rain,
        snow,
        ash,
        cloud,
        fog_density,
        wind: DVec3::new(7.0, 0.0, 1.0),
    }
}

fn render(r: &mut Renderer, gpu: &Gpu, scene: &Snapshot) -> Image {
    r.render(gpu, scene, scene, 1.0);
    r.capture_canvas(gpu)
        .expect("read the rendered weather frame")
}

#[test]
fn added_fog_fades_continuously_from_clear() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let (assets, mut scene) = fixture();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    let clear = render(&mut renderer, &gpu, &scene);
    // Existing Clear has zero precipitation, neutral density and cloud 0.1.
    // The renderer subtracts 0.1 before cloud attenuation, so this is the
    // unchanged shading baseline with every weather contribution zero.
    scene.environment.weather = WeatherConditions::neutral();
    assert_eq!(
        clear,
        render(&mut renderer, &gpu, &scene),
        "Off: zero pixel tolerance"
    );
    scene.environment.weather = Default::default();
    // The first Clear -> Overcast tick in the seed-1 island reproduction.
    // Freeze everything else to isolate the added fog from sky and animation.
    // The abrupt layer changed RGB by 2.316536 levels on average here.
    scene.environment.weather.fog_density = 1.0 + 1.0 / 600.0;
    let first = render(&mut renderer, &gpu, &scene);
    let mean = clear
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(first.rgba.as_chunks::<4>().0)
        .map(|(a, b)| (0..3).map(|i| f64::from(a[i].abs_diff(b[i]))).sum::<f64>())
        .sum::<f64>()
        / (f64::from(clear.width) * f64::from(clear.height) * 3.0);
    println!("first weather fog tick mean RGB change: {mean}");
    assert!(mean < 0.1, "fog pops at the clear boundary: {mean}");
    scene.environment.weather.fog_density = 2.0;
    assert_ne!(
        first,
        render(&mut renderer, &gpu, &scene),
        "fog still closes in"
    );
    scene.environment.weather.fog_density = 1.0;
    assert_eq!(
        clear,
        render(&mut renderer, &gpu, &scene),
        "return to clear"
    );
}

#[test]
fn weather_goldens_repeat_and_animate() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let (assets, mut scene) = fixture();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    let clear = render(&mut renderer, &gpu, &scene);
    let mut failures = Vec::new();
    for (name, kind) in [
        ("rain", WeatherKind::Rain),
        ("snow", WeatherKind::Snow),
        ("fog", WeatherKind::Fog),
        ("ash", WeatherKind::Ash),
    ] {
        scene.environment.weather = conditions(kind);
        scene.tick = Tick(120);
        let image = render(&mut renderer, &gpu, &scene);
        assert_ne!(clear, image, "{name} must change the scene");
        assert_eq!(image, render(&mut renderer, &gpu, &scene), "same tick");
        let mut fresh = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
        assert_eq!(image, render(&mut fresh, &gpu, &scene), "no render history");
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/weather-{name}.png"));
        if let Err(e) = check_golden(&path, &image, Tolerance::default()) {
            failures.push(e);
        }
        if kind != WeatherKind::Fog {
            scene.tick = Tick(150);
            assert_ne!(image, render(&mut renderer, &gpu, &scene), "falling {name}");
            scene.tick = Tick(120);
            scene.environment.weather.wind.x = -7.0;
            assert_ne!(
                image,
                render(&mut renderer, &gpu, &scene),
                "wind moves {name}"
            );
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn weather_changes_materials_and_stays_out_of_interiors() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let (assets, mut scene) = fixture();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    render(&mut renderer, &gpu, &scene);
    let clear = renderer.capture_prefog(&gpu).unwrap();
    scene.environment.weather.rain = 1.0;
    render(&mut renderer, &gpu, &scene);
    let wet = renderer.capture_prefog(&gpu).unwrap();
    assert_ne!(
        wet, clear,
        "wet material changes before atmospheric effects"
    );
    scene.environment.weather.rain = 0.0;
    scene.environment.weather.snow = 1.0;
    render(&mut renderer, &gpu, &scene);
    assert_ne!(
        renderer.capture_prefog(&gpu).unwrap(),
        clear,
        "snow ground scattering"
    );
    scene.environment.weather = Default::default();
    scene.environment.sky = None;
    let indoor_clear = render(&mut renderer, &gpu, &scene);
    for kind in [
        WeatherKind::Rain,
        WeatherKind::Snow,
        WeatherKind::Fog,
        WeatherKind::Ash,
    ] {
        scene.environment.weather = conditions(kind);
        assert_eq!(
            indoor_clear,
            render(&mut renderer, &gpu, &scene),
            "indoors {kind:?}"
        );
    }
}

#[test]
fn weather_rotation_stays_on_the_anchored_canvas() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let (assets, mut scene) = fixture();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    // Freeze simulation time while turning: animation is intentional motion,
    // and must not be counted as camera-induced crawl. The metric measures
    // before fog; also check exact final pixels, including precipitation,
    // on frames that retain their anchor.
    for kind in [
        WeatherKind::Rain,
        WeatherKind::Snow,
        WeatherKind::Fog,
        WeatherKind::Ash,
    ] {
        scene.environment.weather = conditions(kind);
        let mut combined = CrawlCount::default();
        let mut stable = false;
        let mut rebased = false;
        for (name, frames, speed) in [("yaw-slow", 32, 0.05), ("yaw-medium", 16, 0.4)] {
            let mut previous: Option<CrawlFrame> = None;
            let mut previous_final: Option<Image> = None;
            let mut total = CrawlCount::default();
            for i in 0..frames {
                scene.camera.yaw = (f64::from(i) * speed).to_radians();
                let info = renderer.render(&gpu, &scene, &scene, 1.0);
                let (dist, mask) = renderer.capture_debug(&gpu).unwrap();
                let final_image = renderer.capture_canvas(&gpu).unwrap();
                let current = CrawlFrame {
                    projection: info.projection,
                    color: renderer.capture_prefog(&gpu).unwrap(),
                    dist,
                    mask,
                    display: None,
                };
                if let Some(prev) = &previous {
                    let count = crawl(prev, &current);
                    if prev.projection.anchor == current.projection.anchor {
                        stable = true;
                        assert_eq!(count.crawl, 0);
                        assert_eq!(previous_final.as_ref().unwrap(), &final_image);
                    } else {
                        rebased = true;
                    }
                    total.add(count);
                }
                previous = Some(current);
                previous_final = Some(final_image);
            }
            println!(
                "{kind:?} {name}: considered {}, crawl {:.4}%, shimmer {:.4}%",
                total.considered,
                total.crawl_pct(),
                total.shimmer_pct()
            );
            assert!(total.considered > 100000);
            combined.add(total);
        }
        assert!(stable && rebased, "exercise both camera paths for {kind:?}");
        assert!(
            combined.crawl_pct() <= 1.6,
            "{kind:?} combined crawl {}",
            combined.crawl_pct()
        );
        assert!(
            combined.shimmer_pct() <= 0.25,
            "{kind:?} combined shimmer {}",
            combined.shimmer_pct()
        );
    }
}
