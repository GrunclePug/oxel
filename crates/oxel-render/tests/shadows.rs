//! Shadows land behind their casters along every axis, and are cached.

use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    CameraState, EntityKey, Environment, Instance, InstanceFlags, PointLight, Snapshot, libm,
};
use std::path::Path;

use oxel_render::{AdapterChoice, Gpu, Image, RenderConfig, Renderer, Tolerance, check_golden};

fn lavapipe() -> Gpu {
    Gpu::new(&AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"))
}

fn place(key: u64, model: u32, pos: DVec3) -> Instance {
    Instance {
        key: EntityKey(key),
        model: ModelId(model),
        pos,
        rot: DQuat::IDENTITY,
        scale: 1.0,
        flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
        fade: 0,
        skinned: None,
    }
}

/// A camera at `eye` looking at `at`.
fn look(eye: DVec3, at: DVec3) -> CameraState {
    let f = (at - eye).normalize();
    CameraState {
        pos: eye,
        yaw: libm::atan2(-f.x, -f.z),
        pitch: libm::asin(f.y),
        ..Default::default()
    }
}

fn brightness(p: [u8; 4]) -> u32 {
    u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
}

#[test]
fn opaque_alpha_and_cutout_coverage_match_and_fades_redraw() {
    let gpu = lavapipe();
    let surface = oxel_asset::Surface::textured(0, 16.0);
    let meshes = vec![
        MeshData::cuboid_surfaced([0.4; 3], surface.clone()),
        MeshData::cuboid_surfaced([6.0, 6.0, 0.1], surface),
    ];
    let snapshot = Snapshot {
        camera: look(DVec3::new(1.4, 0.3, 0.6), DVec3::new(0.0, 0.0, 2.95)),
        instances: vec![place(1, 0, DVec3::Z), place(2, 1, DVec3::Z * 3.0)],
        lights: vec![PointLight {
            key: EntityKey(9),
            pos: DVec3::ZERO,
            color: [1.5; 3],
            radius: 12.0,
            shadows: true,
        }],
        ..Default::default()
    };
    let mut expected = None;
    for cutout in [false, true] {
        let mut input = meshes.clone();
        if cutout {
            for v in input.iter_mut().flat_map(|m| &mut m.vertices) {
                v.flags |= oxel_asset::mesh::FLAG_CUTOUT;
            }
        }
        let texture = oxel_asset::TextureData {
            width: 8,
            height: 8,
            pixels: vec![[255; 4]; 64],
        };
        let assets = AssetSet::from_meshes(input, vec![texture]);
        let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).expect("renderer");
        for fade in [0, 4, 0] {
            let mut frame = snapshot.clone();
            frame.instances[0].fade = fade;
            let info = renderer.render(&gpu, &frame, &frame, 1.0);
            assert!(
                info.shadow_faces > 0,
                "fade changes invalidate cached shadows"
            );
            if fade == 0 {
                let image = renderer.capture_canvas(&gpu).expect("capture");
                if let Some(ref want) = expected {
                    assert_eq!(&image, want);
                } else {
                    expected = Some(image);
                }
            }
        }
    }
}

#[test]
fn shadows_fall_behind_casters_on_every_axis() {
    let gpu = lavapipe();
    let axes = [
        (DVec3::X, DVec3::Y),
        (DVec3::NEG_X, DVec3::Y),
        (DVec3::Y, DVec3::Z),
        (DVec3::NEG_Y, DVec3::Z),
        (DVec3::Z, DVec3::Y),
        (DVec3::NEG_Z, DVec3::Y),
    ];
    for (axis, up) in axes {
        // A thin wall across the axis 3 m out, and a small block 1 m out.
        let a = axis.abs().as_vec3();
        let wall = (oxel_core::glam::Vec3::ONE - a) * 6.0 + a * 0.1;
        let assets = AssetSet::from_meshes(
            vec![
                MeshData::cuboid([0.4, 0.4, 0.4], [0.8, 0.8, 0.8]),
                MeshData::cuboid(wall.to_array(), [0.8, 0.8, 0.8]),
            ],
            Vec::new(),
        );
        let side = axis.cross(up);
        let target = axis * 2.95;
        let mut config = RenderConfig::default();
        config.stabilizer.enabled = false;
        // No bounced light, so the shadow holds only the dim ambient.
        config.look.bounce = 0.0;
        let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
        let snapshot = Snapshot {
            camera: look(axis * 0.6 + side * 1.4 + up * 0.3, target),
            instances: vec![place(1, 0, axis), place(2, 1, axis * 3.0)],
            lights: vec![PointLight {
                key: EntityKey(9),
                pos: DVec3::ZERO,
                color: [1.5, 1.5, 1.5],
                radius: 12.0,
                shadows: true,
            }],
            environment: Environment {
                ambient: [0.01, 0.01, 0.01],
                ..Default::default()
            },
            ..Default::default()
        };
        let info = renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        assert_eq!(info.shadow_redraws, 1);
        // A new light draws all six faces.
        assert_eq!(info.shadow_faces, 6, "axis {axis}");
        let image = renderer.capture_canvas(&gpu).expect("capture");
        let pixel = |p: DVec3| {
            let c = info.projection.world_to_canvas(p).expect("in front");
            // Projections land inside the canvas.
            image.get(c.x as u32, c.y as u32)
        };
        let shadowed = brightness(pixel(target));
        let lit = brightness(pixel(target + up * 1.8));
        assert!(
            shadowed * 3 < lit,
            "axis {axis}: shadow {shadowed}, lit {lit}"
        );

        // Nothing moved: the shadow map is reused.
        let again = renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        assert_eq!(again.shadow_redraws, 0, "axis {axis}");
        // A caster moved: it's redrawn.
        let mut moved = snapshot.clone();
        moved.instances[0].pos += up * 0.1;
        let after = renderer.render(&gpu, &moved, &moved, 1.0);
        assert_eq!(after.shadow_redraws, 1);
        // Only the faces the block reaches into are redrawn, not all six.
        assert!(
            (1..6).contains(&after.shadow_faces),
            "axis {axis}: {} faces",
            after.shadow_faces
        );
        // The camera moved: still cached.
        let mut turned = moved.clone();
        turned.camera.pos += side * 0.3;
        assert_eq!(
            renderer.render(&gpu, &turned, &turned, 1.0).shadow_redraws,
            0
        );
    }
}

fn floor_scene(light_height: f64, shadows: bool) -> (AssetSet, Snapshot) {
    let assets = AssetSet::from_meshes(
        vec![MeshData::cuboid([12.0, 0.2, 12.0], [0.8, 0.8, 0.8])],
        Vec::new(),
    );
    let snapshot = Snapshot {
        camera: look(DVec3::new(0.0, 2.0, 4.0), DVec3::new(0.0, 0.0, 0.0)),
        instances: vec![place(1, 0, DVec3::new(0.0, -0.1, 0.0))],
        lights: vec![PointLight {
            key: EntityKey(9),
            pos: DVec3::new(0.3, light_height, -0.5),
            color: [1.5, 1.2, 0.9],
            radius: 6.0,
            shadows,
        }],
        environment: Environment {
            ambient: [0.0, 0.0, 0.0],
            ..Default::default()
        },
        ..Default::default()
    };
    (assets, snapshot)
}

#[test]
fn a_lone_floor_has_no_self_shadow_even_under_a_low_light() {
    // A floor is its own only caster: every pixel darker with shadows on is acne.
    let gpu = lavapipe();
    for height in [3.0, 1.0, 0.3] {
        let mut images = Vec::new();
        for shadows in [false, true] {
            let (assets, snapshot) = floor_scene(height, shadows);
            let mut config = RenderConfig::default();
            config.stabilizer.enabled = false;
            let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
            renderer.render(&gpu, &snapshot, &snapshot, 1.0);
            images.push(renderer.capture_canvas(&gpu).expect("capture"));
        }
        let (w, h) = (images[0].width, images[0].height);
        let darker = (0..w)
            .flat_map(|x| (0..h).map(move |y| (x, y)))
            .filter(|&(x, y)| brightness(images[1].get(x, y)) < brightness(images[0].get(x, y)))
            .count();
        assert_eq!(darker, 0, "light at {height} m: {darker} pixels of acne");
    }
}

#[test]
fn static_scenes_keep_their_shadows_between_ticks() {
    let gpu = lavapipe();
    let (assets, mut snapshot) = floor_scene(1.0, true);
    // Both radii cover every floor range; membership stays unchanged.
    snapshot.lights[0].radius = 20.0;
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).expect("renderer");
    renderer.render(&gpu, &snapshot, &snapshot, 1.0);
    // Interpolating between identical snapshots changes nothing.
    for alpha in [0.3, 0.6, 0.95] {
        assert_eq!(
            renderer
                .render(&gpu, &snapshot, &snapshot, alpha)
                .shadow_redraws,
            0
        );
    }
    // A light jittering a few millimetres across a grid line keeps its grid point.
    let mut jitter = snapshot.clone();
    for (i, dx) in [0.0312, 0.0313, 0.0309, 0.0316, 0.0311]
        .into_iter()
        .enumerate()
    {
        jitter.lights[0].pos.x = 0.3 + dx;
        let info = renderer.render(&gpu, &jitter, &jitter, 1.0);
        if i > 0 {
            assert_eq!(info.shadow_redraws, 0, "jitter step {i}");
        }
    }
    // A flickering radius with the same retained ranges stays cached.
    jitter.lights[0].radius = 20.5;
    assert_eq!(
        renderer.render(&gpu, &jitter, &jitter, 1.0).shadow_redraws,
        0
    );
}

#[test]
fn expanded_radius_redraws_retained_ranges_like_a_fresh_renderer() {
    let gpu = lavapipe();
    // One caster has two blocks on +Z. The far block enters the reach
    // after expansion and casts a visible shadow on a separate wall.
    let mut mesh = MeshData::cuboid([0.5; 3], [1.0; 3]);
    for v in &mut mesh.vertices {
        v.pos[2] += 2.0;
    }
    let mut far = MeshData::cuboid([1.5, 1.5, 0.2], [1.0; 3]);
    for v in &mut far.vertices {
        v.pos[0] += 2.0;
        v.pos[2] += 8.0;
    }
    let offset = u32::try_from(mesh.vertices.len()).unwrap();
    mesh.indices.extend(far.indices.iter().map(|i| i + offset));
    mesh.vertices.extend(far.vertices);
    let assets = AssetSet::from_meshes(
        vec![mesh, MeshData::cuboid([8.0, 8.0, 0.2], [1.0; 3])],
        vec![],
    );
    let mut wall = place(2, 1, DVec3::Z * 10.0);
    wall.flags = InstanceFlags::STATIC;
    let mut frame = Snapshot {
        camera: look(DVec3::new(4.0, 1.0, 5.0), DVec3::Z * 10.0),
        instances: vec![place(1, 0, DVec3::ZERO), wall],
        lights: vec![PointLight {
            key: EntityKey(9),
            pos: DVec3::ZERO,
            color: [2.0; 3],
            radius: 4.0,
            shadows: true,
        }],
        ..Default::default()
    };
    let mut cached = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    cached.render(&gpu, &frame, &frame, 1.0);
    assert_eq!(cached.render(&gpu, &frame, &frame, 1.0).shadow_faces, 0);
    frame.lights[0].radius = 12.0;
    assert!(cached.render(&gpu, &frame, &frame, 1.0).shadow_faces > 0);
    let image = cached.capture_canvas(&gpu).unwrap();
    let mut fresh = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    fresh.render(&gpu, &frame, &frame, 1.0);
    assert!(
        image == fresh.capture_canvas(&gpu).unwrap(),
        "expanded shadow must match a fresh map"
    );
}

/// Six shadowed lights down a corridor, each beside a post, in snapshot
/// order `order`: light `i` sits `2 + 2i` m from the camera.
fn corridor(order: &[u32]) -> (AssetSet, Snapshot) {
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([6.0, 0.2, 20.0], [0.8, 0.8, 0.8]),
            MeshData::cuboid([0.3, 1.6, 0.3], [0.8, 0.8, 0.8]),
        ],
        Vec::new(),
    );
    let mut instances = vec![place(1, 0, DVec3::new(0.0, -0.1, -8.0))];
    let mut lights = Vec::new();
    for &i in order {
        let z = -2.0 - 2.0 * f64::from(i);
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        instances.push(place(10 + u64::from(i), 1, DVec3::new(side * 0.9, 0.8, z)));
        lights.push(PointLight {
            key: EntityKey(100 + u64::from(i)),
            pos: DVec3::new(side * 1.5, 1.2, z),
            color: [0.9, 0.8, 0.6],
            radius: 4.0,
            shadows: true,
        });
    }
    let snapshot = Snapshot {
        camera: look(DVec3::new(0.0, 1.6, 0.0), DVec3::new(0.0, 0.4, -8.0)),
        instances,
        lights,
        environment: Environment {
            ambient: [0.05, 0.05, 0.05],
            ..Default::default()
        },
        ..Default::default()
    };
    (assets, snapshot)
}

#[test]
fn the_four_nearest_lights_cast_shadows_whatever_the_order() {
    let gpu = lavapipe();
    let nearest: Vec<u64> = (100..104).collect();
    let mut first: Option<Image> = None;
    for order in [
        [0, 1, 2, 3, 4, 5],
        [5, 4, 3, 2, 1, 0],
        [4, 5, 0, 1, 2, 3],
        [2, 4, 0, 5, 3, 1],
    ] {
        let (assets, snapshot) = corridor(&order);
        let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).expect("renderer");
        let info = renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        let mut held: Vec<u64> = info.shadow_slots.iter().flatten().map(|k| k.0).collect();
        held.sort_unstable();
        assert_eq!(held, nearest, "order {order:?}");
        assert_eq!(info.shadow_redraws, 4);
        let image = renderer.capture(&gpu).expect("capture");
        match &first {
            None => {
                let path =
                    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/shadow-nearest.png");
                check_golden(&path, &image, Tolerance::default()).unwrap_or_else(|e| panic!("{e}"));
                first = Some(image);
            }
            Some(f) => assert!(*f == image, "order {order:?} renders differently"),
        }
    }
}

/// Twelve lights down a corridor in snapshot order `order`: light `i` sits
/// `1.5 + 1.5i` m ahead, radius 3 m, except light 10, whose 12 m reach comes
/// within 4.6 m of the eye. Light 0, beside the eye, casts shadows past a post.
fn twelve(order: &[u32]) -> (AssetSet, Snapshot) {
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([6.0, 0.2, 40.0], [0.8, 0.8, 0.8]),
            MeshData::cuboid([0.3, 1.6, 0.3], [0.8, 0.8, 0.8]),
        ],
        Vec::new(),
    );
    let instances = vec![
        place(1, 0, DVec3::new(0.0, -0.1, -18.0)),
        place(2, 1, DVec3::new(-0.9, 0.8, -1.8)),
    ];
    let lights = order
        .iter()
        .map(|&i| {
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            PointLight {
                key: EntityKey(100 + u64::from(i)),
                pos: DVec3::new(side * 1.5, 1.2, -1.5 - 1.5 * f64::from(i)),
                color: if i == 10 {
                    [0.3, 0.3, 0.9]
                } else {
                    [0.9, 0.8, 0.6]
                },
                radius: if i == 10 { 12.0 } else { 3.0 },
                shadows: i == 0,
            }
        })
        .collect();
    let snapshot = Snapshot {
        camera: look(DVec3::new(0.0, 1.6, 0.0), DVec3::new(0.0, 0.4, -8.0)),
        instances,
        lights,
        environment: Environment {
            ambient: [0.05, 0.05, 0.05],
            ..Default::default()
        },
        ..Default::default()
    };
    (assets, snapshot)
}

#[test]
fn the_eight_nearest_reaches_are_lit_whatever_the_order() {
    let gpu = lavapipe();
    // Reach distances: light i about (1.5i + 2.1) - 3, light 10 about 4.6.
    let nearest: Vec<EntityKey> = [100, 101, 102, 103, 104, 105, 106, 110]
        .into_iter()
        .map(EntityKey)
        .collect();
    let mut first: Option<Image> = None;
    for order in [
        (0..12).collect::<Vec<u32>>(),
        (0..12).rev().collect(),
        vec![11, 1, 9, 3, 7, 5, 10, 4, 8, 2, 6, 0],
        vec![7, 8, 9, 11, 1, 2, 3, 4, 5, 6, 10, 0],
        vec![5, 11, 2, 8, 10, 1, 7, 4, 9, 3, 6, 0],
    ] {
        let (assets, snapshot) = twelve(&order);
        let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).expect("renderer");
        let info = renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        assert_eq!(info.lit, nearest, "order {order:?}");
        // Light 0, last in most orders, still gets its shadow.
        assert_eq!(
            info.shadow_slots[0],
            Some(EntityKey(100)),
            "order {order:?}"
        );
        assert_eq!(info.shadow_redraws, 1);
        let image = renderer.capture(&gpu).expect("capture");
        match &first {
            None => {
                let path =
                    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/lights-nearest.png");
                check_golden(&path, &image, Tolerance::default()).unwrap_or_else(|e| panic!("{e}"));
                first = Some(image);
            }
            Some(f) => assert!(*f == image, "order {order:?} renders differently"),
        }
    }
}

/// The lit set, frame to frame, as the camera walks along z through `zs`
/// beside twelve lights 2 m apart (light `i` at z = -2i, radius 3 m).
fn walk_lights(zs: &[f64]) -> Vec<Vec<EntityKey>> {
    let gpu = lavapipe();
    let assets = AssetSet::from_meshes(
        vec![MeshData::cuboid([1.0, 1.0, 1.0], [0.8, 0.8, 0.8])],
        Vec::new(),
    );
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).expect("renderer");
    let lights: Vec<PointLight> = (0..12u32)
        .map(|i| PointLight {
            key: EntityKey(100 + u64::from(i)),
            pos: DVec3::new(1.5, 1.2, -2.0 * f64::from(i)),
            color: [1.0, 1.0, 1.0],
            radius: 3.0,
            shadows: false,
        })
        .collect();
    zs.iter()
        .map(|&z| {
            let snapshot = Snapshot {
                camera: look(DVec3::new(0.0, 1.6, z), DVec3::new(0.0, 1.6, z - 5.0)),
                instances: vec![place(9, 0, DVec3::new(0.0, 0.0, z - 3.0))],
                lights: lights.clone(),
                ..Default::default()
            };
            renderer.render(&gpu, &snapshot, &snapshot, 1.0).lit
        })
        .collect()
}

/// How many times each light entered or left the set.
fn changes(sets: &[Vec<EntityKey>]) -> Vec<usize> {
    (100..112)
        .map(|k| {
            let key = EntityKey(k);
            sets.windows(2)
                .filter(|w| w[0].contains(&key) != w[1].contains(&key))
                .count()
        })
        .collect()
}

#[test]
fn lights_enter_and_leave_once_per_crossing() {
    // Walking the row in 5 cm steps: each light enters at most once and
    // leaves at most once, the set always full.
    let zs: Vec<f64> = (0..=440).map(|i| 0.5 - 0.05 * f64::from(i)).collect();
    let sets = walk_lights(&zs);
    assert!(sets.iter().all(|s| s.len() == 8));
    for (k, n) in changes(&sets).into_iter().enumerate() {
        let first_in = sets[0].contains(&EntityKey(100 + k as u64));
        let last_in = sets[sets.len() - 1].contains(&EntityKey(100 + k as u64));
        let expected = usize::from(first_in != last_in);
        assert_eq!(n, expected, "light {k}");
    }
    // Light 0 (z 0) and light 8 (z -16) are equally far at z -8. Swaying
    // 0.4 m either side, inside the margin, never swaps them.
    let sway: Vec<f64> = (0..40)
        .map(|i| if i % 2 == 0 { -7.6 } else { -8.4 })
        .collect();
    let sets = walk_lights(&sway);
    assert!(
        changes(&sets).iter().all(|&n| n == 0),
        "{:?}",
        changes(&sets)
    );
}

type Slots = [Option<EntityKey>; 4];

/// The slots held, frame to frame, as the camera walks along x through `xs`.
fn walk(xs: &[f64]) -> Vec<Slots> {
    let gpu = lavapipe();
    let assets = AssetSet::from_meshes(
        vec![MeshData::cuboid([1.0, 1.0, 1.0], [0.8, 0.8, 0.8])],
        Vec::new(),
    );
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).expect("renderer");
    let light = |key: u64, pos: DVec3| PointLight {
        key: EntityKey(key),
        pos,
        color: [1.0, 1.0, 1.0],
        radius: 4.0,
        shadows: true,
    };
    // Three lights always among the nearest, and A (key 1) and B (key 2)
    // either side, competing for the fourth slot; A comes first.
    let lights = vec![
        light(1, DVec3::new(-3.0, 1.0, 0.0)),
        light(2, DVec3::new(3.0, 1.0, 0.0)),
        light(3, DVec3::new(0.0, 1.0, -0.5)),
        light(4, DVec3::new(0.0, 1.0, 0.5)),
        light(5, DVec3::new(0.0, 2.0, 0.0)),
    ];
    let mut out: Vec<Slots> = Vec::new();
    for &x in xs {
        let snapshot = Snapshot {
            camera: look(DVec3::new(x, 1.0, 0.0), DVec3::new(x, 1.0, -5.0)),
            instances: vec![place(9, 0, DVec3::new(0.0, 0.0, -1.0))],
            lights: lights.clone(),
            ..Default::default()
        };
        let info = renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        if let Some(prev) = out.last() {
            // Kept slots stay cached: only a handed-over slot is redrawn.
            let changed = prev
                .iter()
                .zip(&info.shadow_slots)
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(info.shadow_redraws as usize, changed, "x {x}");
        }
        out.push(info.shadow_slots);
    }
    out
}

fn handovers(slots: &[Slots]) -> usize {
    slots.windows(2).filter(|w| w[0] != w[1]).count()
}

#[test]
fn a_slot_changes_hands_once_per_crossing() {
    // Walking from A to B in 5 cm steps hands A's slot to B exactly once,
    // past the margin (B more than 1 m nearer, x > 0.5).
    let xs: Vec<f64> = (0..=100).map(|i| -2.5 + 0.05 * f64::from(i)).collect();
    let slots = walk(&xs);
    assert_eq!(handovers(&slots), 1);
    assert!(slots[0].contains(&Some(EntityKey(1))));
    assert!(slots[100].contains(&Some(EntityKey(2))));
    let at = slots
        .windows(2)
        .position(|w| w[0] != w[1])
        .expect("one handover")
        + 1;
    assert!(xs[at] > 0.5 && xs[at] < 0.6, "handed over at x {}", xs[at]);
    // Swaying back and forth across the midpoint, inside the margin, never
    // hands it over.
    let sway: Vec<f64> = (0..60)
        .map(|i| if i % 2 == 0 { -0.4 } else { 0.4 })
        .collect();
    assert_eq!(handovers(&walk(&sway)), 0);
}
