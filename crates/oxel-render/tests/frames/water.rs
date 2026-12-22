//! Software-rendered water fixtures and observable regressions.
use std::path::Path;

use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::glam::{DQuat, DVec2, DVec3};
use oxel_core::{CameraState, EntityKey, Instance, InstanceFlags, Snapshot, Tick};
use oxel_render::{
    AdapterChoice, Gpu, Image, RenderConfig, Renderer, Tolerance, WaterDebug, check_golden,
};
use oxel_water::{Area, Pool, River, Water, WaterBody};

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
fn direct_underwater_fog_is_constant_within_a_texel() {
    use oxel_asset::mesh::{FLAG_EMISSIVE, Surface};
    use oxel_asset::texture::TextureData;
    use oxel_water::{WaterLook, WaterScene};
    use std::sync::Arc;

    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let wall = MeshData::cuboid_surfaced(
        [8.0, 6.0, 0.2],
        Surface {
            flags: FLAG_EMISSIVE,
            ..Surface::textured(0, 0.5)
        },
    );
    let assets = AssetSet::from_meshes(
        vec![wall],
        vec![TextureData {
            width: 8,
            height: 8,
            pixels: vec![[220, 220, 220, 255]; 64],
        }],
    );
    let mut scene = Snapshot {
        camera: CameraState {
            pos: DVec3::new(0.0, -0.15, 0.0),
            ..Default::default()
        },
        instances: vec![Instance {
            key: EntityKey(1),
            model: ModelId(0),
            pos: DVec3::new(0.0, -1.5, -4.1),
            rot: DQuat::IDENTITY,
            scale: 1.0,
            flags: InstanceFlags::STATIC,
            fade: 0,
            skinned: None,
        }],
        ..Default::default()
    };
    let mut failures = Vec::new();
    for (width, height) in [(384, 216), (768, 432)] {
        let config = RenderConfig {
            width,
            height,
            water_debug: WaterDebug::NoCaustics,
            ..Default::default()
        };
        let mut renderer = Renderer::new(&gpu, config, &assets).unwrap();
        for absorption in [0.14, 0.65] {
            scene.water = Some(Arc::new(WaterScene {
                water: pool(),
                looks: vec![WaterLook {
                    absorption: [absorption; 3],
                    ..Default::default()
                }],
            }));
            let projection = renderer.render(&gpu, &scene, &scene, 1.0).projection;
            let image = renderer.capture_canvas(&gpu).unwrap();
            let (dist, mask) = renderer.capture_debug(&gpu).unwrap();
            let mut range = [u8::MAX, u8::MIN];
            let mut distances = [f32::INFINITY, 0.0_f32];
            let mut samples = 0;
            for y in 0..image.height {
                for x in 0..image.width {
                    let i = (y * image.width + x) as usize;
                    if mask[i] & 4 != 0 || dist[i] <= 0.0 {
                        continue;
                    }
                    let ray =
                        projection.canvas_dir(DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
                    let p = projection.eye + ray * f64::from(dist[i]) - scene.instances[0].pos;
                    if !(0.05..1.95).contains(&p.x) || !(-1.95..-0.05).contains(&p.y) {
                        continue;
                    }
                    let green = image.get_index(i)[1];
                    range = [range[0].min(green), range[1].max(green)];
                    distances = [distances[0].min(dist[i]), distances[1].max(dist[i])];
                    samples += 1;
                }
            }
            println!(
                "{width}x{height}, absorption {absorption}: {samples} pixels in one texel, distances {distances:?}, green {range:?}"
            );
            assert!(samples > 1000 && distances[1] - distances[0] > 0.5);
            if range[1] - range[0] > 1 {
                failures.push((width, absorption, range));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "fog changed within a texel: {failures:?}"
    );
}

#[test]
fn water_absorption_and_foam_knockouts_match_the_authored_terms() {
    use oxel_water::{WaterLook, WaterScene};
    use std::sync::Arc;

    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let (assets, mut scene) = fixture();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    let water = |look| {
        Some(Arc::new(WaterScene {
            water: pool(),
            looks: vec![look],
        }))
    };
    scene.water = water(WaterLook::default());
    let normal = render(&mut renderer, &gpu, &scene);
    for (mode, look) in [
        (
            WaterDebug::NoFoam,
            WaterLook {
                foam_strength: 0.0,
                ..Default::default()
            },
        ),
        (
            WaterDebug::NoDepthAbsorption,
            WaterLook {
                absorption: [0.0; 3],
                ..Default::default()
            },
        ),
    ] {
        renderer.set_water_debug(mode);
        let knockout = render(&mut renderer, &gpu, &scene);
        assert_ne!(knockout.rgba, normal.rgba, "{mode:?} changed nothing");
        let mut authored = scene.clone();
        authored.water = water(look);
        renderer.set_water_debug(WaterDebug::Off);
        let expected = render(&mut renderer, &gpu, &authored);
        assert!(knockout == expected, "{mode:?} affected a second term");
    }
}

#[test]
fn water_shadow_knockout_preserves_opaque_point_shadows() {
    use oxel_core::PointLight;

    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let (assets, mut scene) = fixture();
    scene.environment.sky = None;
    scene.instances[2].flags = InstanceFlags::CASTS_SHADOW;
    scene.lights.push(PointLight {
        key: EntityKey(10),
        pos: DVec3::new(-1.0, -0.2, 0.0),
        color: [12.0; 3],
        radius: 6.0,
        shadows: true,
    });
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    renderer.set_water(pool());
    let normal = render(&mut renderer, &gpu, &scene);
    let (_, mask) = renderer.capture_debug(&gpu).unwrap();
    renderer.set_water_debug(WaterDebug::NoShadows);
    let knockout = render(&mut renderer, &gpu, &scene);
    scene.lights[0].shadows = false;
    renderer.set_water_debug(WaterDebug::Off);
    let unshadowed = render(&mut renderer, &gpu, &scene);
    let mut changed = 0;
    for (i, m) in mask.into_iter().enumerate() {
        let a = normal.get_index(i);
        let b = knockout.get_index(i);
        let c = unshadowed.get_index(i);
        if m & 4 != 0 {
            assert_eq!(b, c, "point shadow remains in water at pixel {i}");
            changed += usize::from(a != b);
        } else {
            assert_eq!(a, b, "the knockout changed opaque pixel {i}");
        }
    }
    assert!(changed > 25, "the point shadow never reached the water");
}

#[test]
fn underwater_rays_see_opaque_objects_in_both_media() {
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let (assets, mut scene) = fixture();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).expect("renderer");
    renderer.set_water(pool());
    let mut marker = scene.instances.pop().expect("the coloured box");
    scene.camera.pos = DVec3::new(0.0, -0.6, 7.0);
    // Place the box first where its mirror image lies outside Snell's
    // window, then above the lake where refraction raises it into the window.
    for (name, pitch, pos) in [
        ("reflection", 0.25, DVec3::new(0.0, -1.5, 0.0)),
        ("refraction", 0.83, DVec3::new(0.0, 1.0, 5.3)),
    ] {
        scene.camera.pitch = pitch;
        let background = render(&mut renderer, &gpu, &scene);
        marker.pos = pos;
        scene.instances.push(marker);
        let marker_image = render(&mut renderer, &gpu, &scene);
        let (_, mask) = renderer.capture_debug(&gpu).expect("water mask");
        scene.instances.pop();
        let (background, _) = background.rgba.as_chunks::<4>();
        let (marker_pixels, _) = marker_image.rgba.as_chunks::<4>();
        let changed = background
            .iter()
            .zip(marker_pixels)
            .zip(mask)
            .filter(|&((a, b), m)| m & 8 != 0 && (0..3).any(|c| a[c].abs_diff(b[c]) >= 8))
            .count();
        println!("{name}: {changed} underside pixels show the box");
        assert!(changed > 25, "{name} lost the opaque box");

        renderer.set_water_debug(WaterDebug::NoReflectionTrace);
        let no_trace_background = render(&mut renderer, &gpu, &scene);
        scene.instances.push(marker);
        let no_trace_marker = render(&mut renderer, &gpu, &scene);
        let (_, mask) = renderer.capture_debug(&gpu).unwrap();
        scene.instances.pop();
        let changes = (0..mask.len())
            .filter(|&i| mask[i] & 8 != 0)
            .filter(|&i| {
                let a = no_trace_background.get_index(i);
                let b = no_trace_marker.get_index(i);
                (0..3).any(|c| a[c].abs_diff(b[c]) >= 8)
            })
            .count();
        if name == "reflection" {
            assert_eq!(changes, 0, "the reflected marker is still traced");
        } else {
            assert!(changes > 25, "the knockout also removed refraction");
        }
        renderer.set_water_debug(WaterDebug::Off);
    }
}

#[test]
fn near_plane_split_follows_visual_height() {
    use oxel_core::glam::Vec3Swizzles;
    use oxel_water::{WaterLook, WaterScene, WaterWaves};
    use std::sync::Arc;

    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let assets = AssetSet::from_meshes(vec![], vec![]);
    let water = pool();
    let eye_xz = DVec2::new(2.0, -3.0);
    let tick = Tick(23);
    for (width, height) in [(384, 216), (768, 432)] {
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                ..Default::default()
            },
            &assets,
        )
        .expect("renderer");
        for amplitude in [0.0, WaterWaves::OCEAN.amplitude] {
            let waves = WaterWaves {
                amplitude,
                ..WaterWaves::OCEAN
            };
            let surface = |p| {
                water.bodies[0]
                    .visual_height(p, eye_xz, tick.0 as f64, waves)
                    .expect("the camera and near plane are inside the pool")
            };
            let water_scene = Arc::new(WaterScene {
                water: water.clone(),
                looks: vec![WaterLook {
                    scatter: [0.08, 0.18, 0.29],
                    waves: Some(waves),
                    ..Default::default()
                }],
            });
            for offset in [-0.013, 0.013] {
                let scene = Snapshot {
                    tick,
                    water: Some(water_scene.clone()),
                    camera: CameraState {
                        pos: DVec3::new(eye_xz.x, surface(eye_xz) + offset, eye_xz.y),
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let p = renderer.render(&gpu, &scene, &scene, 1.0).projection;
                let image = renderer.capture_canvas(&gpu).expect("canvas");
                let (dist, mask) = renderer.capture_debug(&gpu).expect("water mask");
                let (left, top) = p.screen_crop();
                let mut samples = [0, 0];
                let forward = p.anchor * DVec3::NEG_Z;
                for y in top..top + height {
                    for x in left..left + width {
                        let i = (y * p.canvas.0 + x) as usize;
                        let ray = p.canvas_dir(DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
                        let near = p.eye + ray * (0.05 / ray.dot(forward));
                        let wet = surface(near.xz()) - near.y;
                        // Triangle interpolation differs from the analytic
                        // wave between metre-spaced mesh vertices.
                        if wet.abs() < 0.004 {
                            continue;
                        }
                        let underwater = if mask[i] & 4 != 0 {
                            let hit = p.eye + f64::from(dist[i]) * ray;
                            if (hit - p.eye).length() > 0.40 {
                                continue;
                            }
                            assert!((hit.y - surface(hit.xz())).abs() < 0.009);
                            mask[i] & 8 != 0
                        } else {
                            image.get(x, y)[2] > 32
                        };
                        assert_eq!(underwater, wet > 0.0, "pixel ({x}, {y}), {wet} m");
                        samples[usize::from(underwater)] += 1;
                    }
                }
                println!(
                    "{width}x{height}, amplitude {amplitude}, {offset:+} m: {samples:?} dry/wet"
                );
                assert!(samples.into_iter().all(|count| count > width * height / 12));
            }
        }
    }
}

#[test]
fn near_plane_waterline_uses_draw_coverage() {
    use oxel_core::glam::Vec3Swizzles;
    use oxel_water::{WaterLook, WaterScene, WaterWaves};
    use std::sync::Arc;

    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let (assets, mut scene) = fixture();
    scene.camera = CameraState {
        pos: DVec3::new(0.0, -0.085, 0.0),
        ..Default::default()
    };
    scene.instances.truncate(1);
    scene.environment.sky = None;
    scene.environment.ambient = [0.0; 3];
    let waves = WaterWaves {
        amplitude: 0.12,
        ..WaterWaves::LAKE
    };
    let edge = -0.025;
    scene.water = Some(Arc::new(WaterScene {
        water: Water {
            bodies: vec![WaterBody::Pool(Pool {
                surface: 0.0,
                // The eye is outside the pool. The entire near plane is
                // inside it, and intersects the chop in some phases.
                area: Area::Rect {
                    min: DVec2::splat(-20.0),
                    max: DVec2::new(20.0, edge),
                },
            })],
        },
        looks: vec![WaterLook {
            scatter: [1.0, 0.0, 0.0],
            absorption: [0.0; 3],
            waves: Some(waves),
            ..Default::default()
        }],
    }));
    for (width, height) in [(384, 216), (768, 432)] {
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                ..Default::default()
            },
            &assets,
        )
        .expect("renderer");
        let mut split = false;
        let mut disagreements = 0;
        for tick in [0, 10, 20, 30, 40, 50, 60] {
            scene.tick = Tick(tick);
            let p = renderer.render(&gpu, &scene, &scene, 1.0).projection;
            let image = renderer.capture_canvas(&gpu).expect("canvas");
            let (_, mask) = renderer.capture_debug(&gpu).expect("surface mask");
            let (left, top) = p.screen_crop();
            let mut counts = [[0; 2]; 2];
            let forward = p.anchor * DVec3::NEG_Z;
            let h = |q| waves.displacement(q, tick as f64, 0.0, 0.0);
            let mut wrong = [0; 2];
            for x in left..left + width {
                let mut underwater = false;
                for y in top..top + height {
                    let i = (y * p.canvas.0 + x) as usize;
                    let ray = p.canvas_dir(DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
                    let near = p.eye + ray * (0.05 / ray.dot(forward));
                    let a = DVec2::new(near.x.floor(), -1.0);
                    let f = (near.xz() - a) / DVec2::new(1.0, 1.0 + edge);
                    let b = if f.x > f.y {
                        DVec2::X
                    } else {
                        DVec2::Y * (1.0 + edge)
                    };
                    // Interpolate the independently sampled three vertices
                    // of the draw triangle that contains the near-plane ray.
                    let wet = h(a) * (1.0 - f.max_element())
                        + h(a + b) * (f.x - f.y).abs()
                        + h(a + DVec2::new(1.0, 1.0 + edge)) * f.min_element()
                        - near.y;
                    if wet.abs() < 0.0002 {
                        continue;
                    }
                    let surface = mask[i] & 4 != 0;
                    let actual = if surface {
                        mask[i] & 8 != 0
                    } else {
                        image.get(x, y)[0] > 80
                    };
                    wrong[usize::from(surface)] +=
                        u32::from(actual != (wet > 0.0) || (underwater && !actual));
                    underwater |= actual;
                    counts[usize::from(surface)][usize::from(actual)] += 1;
                }
            }
            split |= counts.iter().map(|c| c[0]).sum::<u32>() > width
                && counts.iter().map(|c| c[1]).sum::<u32>() > width;
            println!("{width}x{height}, tick {tick}: dry/wet {counts:?}, disagreements {wrong:?}");
            disagreements += wrong.iter().sum::<u32>();
        }
        assert!(split, "fixture must cross the near plane");
        assert_eq!(
            disagreements, 0,
            "direct and surface media must match the draw triangles"
        );

        // In the other direction, the eye is under the pool but the
        // near plane is outside it. Empty map texels must keep the air.
        let mut out = scene.clone();
        out.tick = Tick(0);
        out.camera.pos.z = edge - 0.02;
        out.camera.yaw = std::f64::consts::PI;
        renderer.render(&gpu, &out, &out, 1.0);
        let image = renderer.capture(&gpu).expect("air outside the pool");
        assert!(
            image
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[0] <= 80)
        );
    }
}

#[test]
fn pool_edge_gate_keeps_the_eyes_actual_depth() {
    use oxel_water::{WaterLook, WaterScene};
    use std::sync::Arc;

    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let (assets, mut scene) = fixture();
    scene.instances.clear();
    scene.environment.sky = None;
    scene.camera = CameraState {
        // The centre ray enters the pool at the near plane from either eye.
        pos: DVec3::new(0.0, -0.18, 0.02),
        ..Default::default()
    };
    scene.water = Some(Arc::new(WaterScene {
        water: Water {
            bodies: vec![WaterBody::Pool(Pool {
                surface: 0.0,
                area: Area::Rect {
                    min: DVec2::splat(-20.0),
                    max: DVec2::new(20.0, 0.0),
                },
            })],
        },
        looks: vec![WaterLook {
            scatter: [0.55, 0.0, 0.0],
            absorption: [2.0, 0.0, 0.0],
            ..Default::default()
        }],
    }));
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    let outside = render(&mut renderer, &gpu, &scene);
    scene.camera.pos.z = -0.02;
    let inside = render(&mut renderer, &gpu, &scene);
    let center = |image: &Image| image.get(image.width / 2, image.height / 2)[0];
    assert!(
        center(&outside).saturating_sub(center(&inside)) >= 10,
        "a ray entering from air must skip the hypothetical eye depth: outside {}, inside {}",
        center(&outside),
        center(&inside)
    );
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
        bodies: vec![WaterBody::River(River::straight(
            DVec3::new(0.0, 0.3, 15.0),
            DVec3::new(0.0, -0.3, -20.0),
            2.0,
            1.5,
        ))],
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
        bodies: vec![WaterBody::River(River::straight(
            DVec3::new(0.0, 0.3, 15.0),
            DVec3::new(0.0, -0.3, -20.0),
            2.0,
            0.0,
        ))],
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
}

#[test]
fn bodies_can_have_different_looks() {
    use oxel_water::{WaterLook, WaterScene};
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
    use oxel_water::{WaterLook, WaterScene};
    use std::sync::Arc;
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let (assets, mut scene) = fixture();
    scene.camera.pos.y = -1.0;
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    let mut water = Water {
        bodies: vec![WaterBody::River(River::straight(
            DVec3::new(0.0, 0.0, 20.0),
            DVec3::new(0.0, 0.0, -20.0),
            20.0,
            1.0,
        ))],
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
    water.bodies.push(WaterBody::River(River::straight(
        DVec3::new(40.0, 10.0, 0.0),
        DVec3::new(40.0, 0.0, 30.0),
        1.0,
        1.0,
    )));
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
    let mut stable = false;
    let mut rebased = false;
    for (name, frames, speed) in [("yaw-slow", 32, 0.05), ("yaw-medium", 16, 0.4)] {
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
                    stable = true;
                    assert_eq!(count.crawl, 0, "rotation within an anchor is exact");
                } else {
                    rebased = true;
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
    assert!(stable && rebased, "expected a steady anchor and a rebase");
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
