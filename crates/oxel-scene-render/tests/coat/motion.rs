//! The middle of a sloping pane moves sideways in the picture when snow raises it.
//! The clean body under the snow cannot supply that motion.
use glam::{DQuat, DVec3};
use oxel_coat::{Base, Coat, Stuff, Surface, shapes::Mesh};
use oxel_ground::{Column, Domain, Location};
use oxel_ground_render::{
    Actors, Gpu, Renderer, Scene, Settings, Style, Sun, camera::Orbit, motion_known, offscreen,
};
use oxel_scene_render::coat::{Coats, Paint, Snapshot};
use std::sync::Arc;

#[test]
fn snow_reprojects_to_the_last_picture_on_paint_and_glass() {
    const SIZE: u32 = 161;
    let gpu = Gpu::new(&wgpu::Instance::default(), None).expect("a graphics driver");
    let mut renderer = Renderer::new(
        &gpu,
        [SIZE; 2],
        wgpu::TextureFormat::Rgba8Unorm,
        Style::natural(),
        Sun::default(),
        None,
    )
    .unwrap();
    let mut coats = Coats::default();
    coats.restyle(&renderer.kit(&gpu)).unwrap();
    let pane = Mesh {
        corners: vec![[-1., -1., 0.], [-1., 1., 0.], [1., 1., 0.], [1., -1., 0.]],
        normals: vec![[0., 0., -1.]; 4],
        triangles: vec![[0, 1, 2], [2, 3, 0]],
    };
    let surface = Arc::new(Surface::new(&pane.corners, &pane.triangles, 0.0625));
    let shape = coats.shape(&gpu, &pane, &surface);
    let base = coats.thing(
        &gpu,
        shape,
        Paint {
            colour: [0.1; 3],
            rough: 0.5,
            metal: 0.,
        },
    );
    let layer = coats.layer(&gpu, shape);
    let mut coat = Coat::new(surface.clone(), Base::PAINT);
    let clean = Snapshot::default();
    coat.spread(Stuff::Snow, 20., 0.2, |_| true);
    let snow = clean.next(&coat);
    let spot = surface.spots.iter().position(|s| s.area > 0.).unwrap();
    let deep = f64::from(coat.stock(spot as u32).snow);
    let world = Domain::new_empty(|_: [f64; 2]| Column::default());
    let mut mesh = oxel_ground::Mesh::default();
    let orbit = Orbit {
        target: Location::new(0., 3., 0.),
        yaw: 0.,
        pitch: 0.,
        range: 3.,
        ..Orbit::default()
    };
    world.mesh(orbit.target, 300., 2, &mut mesh);
    let lens = orbit.lens(mesh.anchor, [SIZE; 2], 0.);
    let target = offscreen(&gpu.device, [SIZE; 2]);
    let view = target.create_view(&Default::default());
    let turn = DQuat::from_rotation_y(0.7);
    let normal = turn * DVec3::NEG_Z;
    for glass in [false, true] {
        coats.glaze(shape, if glass { 0 } else { pane.triangles.len() });
        let mut previous = None;
        for (t, x, cut) in [
            (0.25, 0., false),
            (0.75, -0.05, false),
            (0.75, -0.05, false),
            (1., 0., true),
        ] {
            let at = orbit.target.translated([x, 0., 0.]);
            coats.place(base, at, turn.to_array());
            coats.show_sample(&gpu, layer, clean.towards(&snow, t), at, turn.to_array());
            let mut settings = Settings {
                targets: true,
                rays: gpu.rays && glass,
                cut,
                ..Settings::default()
            };
            settings.culling.occlusion = glass;
            let mut cmd = gpu.device.create_command_encoder(&Default::default());
            renderer.draw(
                &gpu,
                &mut cmd,
                &view,
                Scene {
                    mesh: &mesh,
                    lens: &lens,
                    settings,
                    particles: &[],
                    imprints: None,
                    foam: &[],
                    swell: None,
                    wakes: &[],
                    churns: &[],
                    flames: &[],
                    globe: None,
                },
                &mut coats,
            );
            gpu.queue.submit([cmd.finish()]);
            let bytes = gpu.read_pixels(renderer.targets().unwrap().motion).unwrap();
            let motion = bytemuck::cast_slice::<_, [f32; 2]>(&bytes)[(SIZE * SIZE / 2) as usize];
            let offset = x * DVec3::X + (deep * f64::from(t) + 2e-4) * normal;
            if let Some(old) = previous
                && !cut
            {
                // Intersect the middle ray with the lifted plane. Follow that same
                // point back by undoing both the translation and the change in lift.
                let hit = DVec3::Z * (offset.dot(normal) / normal.z);
                let centre = DVec3::from_array(orbit.target.relative_to(mesh.anchor));
                let before = lens
                    .view_proj_f64
                    .project_point3(centre + hit - offset + old);
                let expected = -before.x * 0.5 * f64::from(SIZE);
                assert!(
                    (f64::from(motion[0]) - expected).abs() < 0.1 && motion[1].abs() < 0.1,
                    "glass {glass}, t {t}: {motion:?}, expected {expected} px"
                );
            } else {
                assert!(!motion_known(motion), "glass {glass}, t {t}: {motion:?}");
            }
            previous = Some(offset);
        }
    }
}

/// The underlying rigid part stays still. Only the two joints move the cloth
/// and therefore the mud on it, by different amounts during each picture.
#[test]
fn mud_reprojects_with_the_cloth_at_picture_rates() {
    use oxel_ground_render::{
        Ball,
        skin::{Anchor, Screw},
    };
    const SIZE: u32 = 161;
    let gpu = Gpu::new(&wgpu::Instance::default(), None).unwrap();
    let mut renderer = Renderer::new(
        &gpu,
        [SIZE; 2],
        wgpu::TextureFormat::Rgba8Unorm,
        Style::natural(),
        Sun::default(),
        None,
    )
    .unwrap();
    let mut coats = Coats::default();
    coats.restyle(&renderer.kit(&gpu)).unwrap();
    let cloth = Mesh {
        corners: vec![
            [-0.6, -0.6, 0.],
            [-0.6, 0.6, 0.],
            [0.6, 0.6, 0.],
            [0.6, -0.6, 0.],
        ],
        normals: vec![[0., 0., -1.]; 4],
        triangles: vec![[0, 1, 2], [2, 3, 0]],
    };
    let anchors: Vec<_> = cloth
        .corners
        .iter()
        .map(|&position| Anchor {
            position,
            linear: 0.35,
            joints: [[0, 1, 0, 0], [0; 4]],
            weights: [[170, 85, 0, 0], [0; 4]],
        })
        .collect();
    let surface = Arc::new(Surface::new(&cloth.corners, &cloth.triangles, 0.03));
    let shape = coats.attached(&gpu, &cloth, &surface, &anchors);
    let layer = coats.layer(&gpu, shape);
    let sleeve = coats.layer(&gpu, shape);
    assert!(!coats.needs_pose(&[sleeve, layer]));
    // Overlays do not write depth, so put a stationary solid plate behind the
    // cloth so the sky pass does not overwrite its motion vectors.
    let back = Mesh {
        corners: vec![
            [-1., -1., 0.05],
            [-1., 1., 0.05],
            [1., 1., 0.05],
            [1., -1., 0.05],
        ],
        normals: vec![[0., 0., -1.]; 4],
        triangles: vec![[0, 1, 2], [2, 3, 0]],
    };
    let back_surface = Arc::new(Surface::new(&back.corners, &back.triangles, 0.0625));
    let back_shape = coats.shape(&gpu, &back, &back_surface);
    let base = coats.thing(
        &gpu,
        back_shape,
        Paint {
            colour: [0.1; 3],
            rough: 0.5,
            metal: 0.,
        },
    );
    let mut mud = Coat::new(surface.clone(), Base::CLOTH);
    mud.spread(Stuff::Mud, 4., 0.55, |_| true);
    let dirty = Snapshot::default().next(&mud);
    let world = Domain::new_empty(|_: [f64; 2]| Column::default());
    let mut mesh = oxel_ground::Mesh::default();
    let orbit = Orbit {
        target: Location::new(0., 3., 0.),
        yaw: 0.,
        pitch: 0.,
        range: 2.,
        ..Orbit::default()
    };
    coats.place(base, orbit.target, DQuat::IDENTITY.to_array());
    world.mesh(orbit.target, 300., 2, &mut mesh);
    let lens = orbit.lens(mesh.anchor, [SIZE; 2], 0.);
    let target = offscreen(&gpu.device, [SIZE; 2]);
    let view = target.create_view(&Default::default());
    let joint = |x: f32, angle: f32| {
        let turn = glam::Quat::from_rotation_z(angle);
        let shift = glam::Quat::from_xyzw(0.5 * x, 0., 0., 0.);
        Screw {
            turn: turn.to_array(),
            dual: (shift * turn).to_array(),
        }
    };
    let centre = DVec3::from_array(orbit.target.relative_to(mesh.anchor));
    let angle = std::f64::consts::FRAC_PI_3;
    for hz in [30, 60, 144] {
        let step = 1.5 / f64::from(hz);
        for frame in 0..6 {
            let cut = matches!(frame, 0 | 4);
            let dx = (f64::from(frame) * step) as f32;
            let joints = match frame {
                4 => [joint(0.2, angle as f32), joint(0.2, -angle as f32)],
                5 => [joint(0.2, 0.); 2],
                // Two thirds travel twice as far, one third backwards.
                _ => [joint(2. * dx, 0.), joint(-dx, 0.)],
            };
            if frame != 3 {
                let pose = oxel_scene_render::coat::Pose {
                    bounds: Ball::enclosing(&cloth.corners),
                    joints: Arc::new(joints),
                };
                // Setting the pose first also works when a second, previously
                // clean layer comes into view on the same set of joints.
                coats.pose(&gpu, &[sleeve, layer], &pose);
                let sample = if frame == 0 {
                    Snapshot::default().sample()
                } else {
                    dirty.sample()
                };
                let at = orbit.target.translated([1., 0., 0.]);
                coats.show_sample(&gpu, sleeve, sample, at, DQuat::IDENTITY.to_array());
                coats.show_sample(
                    &gpu,
                    layer,
                    dirty.sample(),
                    orbit.target,
                    DQuat::IDENTITY.to_array(),
                );
                assert!(coats.needs_pose(&[sleeve, layer]));
                assert_eq!(coats.needs_pose(&[sleeve]), frame != 0);
            }
            let mut cmd = gpu.device.create_command_encoder(&Default::default());
            renderer.draw(
                &gpu,
                &mut cmd,
                &view,
                Scene {
                    mesh: &mesh,
                    lens: &lens,
                    settings: Settings {
                        targets: true,
                        rays: gpu.rays && hz == 144,
                        cut,
                        ..Settings::default()
                    },
                    particles: &[],
                    imprints: None,
                    foam: &[],
                    swell: None,
                    wakes: &[],
                    churns: &[],
                    flames: &[],
                    globe: None,
                },
                &mut coats,
            );
            gpu.queue.submit([cmd.finish()]);
            let bytes = gpu.read_pixels(renderer.targets().unwrap().motion).unwrap();
            let motion = bytemuck::cast_slice::<_, [f32; 2]>(&bytes)[(SIZE * SIZE / 2) as usize];
            if cut {
                assert!(!motion_known(motion), "{hz} Hz on a cut {motion:?}");
                continue;
            }
            let previous = match frame {
                // A film can draw again with no new pose after motion.
                3 => DVec3::ZERO,
                5 => {
                    // The centre ray now passes through (-0.2, 0) in the
                    // cloth. Previous turns were ±60° about Z in the ratio
                    // 2:1, so their mean quaternion has one third the sine.
                    let arc = 2. * ((angle * 0.5).tan() / 3.).atan();
                    let rigid = DVec3::new(arc.cos(), arc.sin(), 0.);
                    let linear = DVec3::new(angle.cos(), angle.sin() / 3., 0.);
                    0.2 * (DVec3::X - rigid.lerp(linear, 0.35))
                }
                _ => -step * DVec3::X,
            };
            let old = lens.view_proj_f64.project_point3(centre + previous);
            let pixels = f64::from(SIZE) * 0.5;
            let [x, y] = [-old.x * pixels, old.y * pixels];
            assert!(
                (f64::from(motion[0]) - x).abs() < 0.08 && (f64::from(motion[1]) - y).abs() < 0.08,
                "{hz} Hz, picture {frame} misplaces mud {motion:?}, expected [{x}, {y}] px"
            );
        }
    }

    // Adjacent panels are stored relative to different bones. Reassign a
    // patch without moving its anchor, UVs, normal or any of the skeleton.
    // Its grains must still be on the same threads, including at the seam.
    coats.forget(sleeve);
    coats.forget(layer);
    let mut picture = |offset: f32| {
        let local = Mesh {
            corners: cloth
                .corners
                .iter()
                .map(|&[x, y, z]| [x, y - offset, z])
                .collect(),
            triangles: cloth.triangles.clone(),
            normals: cloth.normals.clone(),
        };
        let shape = coats.attached(&gpu, &local, &surface, &anchors);
        let patch = coats.layer(&gpu, shape);
        let pose = oxel_scene_render::coat::Pose {
            bounds: Ball::enclosing(&cloth.corners),
            joints: Arc::new([joint(0., 0.); 2]),
        };
        coats.pose(&gpu, &[patch], &pose);
        coats.show_sample(
            &gpu,
            patch,
            dirty.sample(),
            orbit.target,
            DQuat::IDENTITY.to_array(),
        );
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        renderer.draw(
            &gpu,
            &mut cmd,
            &view,
            Scene {
                mesh: &mesh,
                lens: &lens,
                settings: Settings {
                    targets: true,
                    cut: true,
                    ..Settings::default()
                },
                particles: &[],
                imprints: None,
                foam: &[],
                swell: None,
                wakes: &[],
                churns: &[],
                flames: &[],
                globe: None,
            },
            &mut coats,
        );
        gpu.queue.submit([cmd.finish()]);
        let albedo = gpu.read_pixels(renderer.targets().unwrap().albedo).unwrap();
        coats.forget(patch);
        coats.forget_shape(shape);
        albedo
    };
    let a = picture(0.);
    let b = picture(0.46);
    let changed = a.iter().zip(&b).filter(|(a, b)| a != b).count();
    eprintln!("{changed} albedo bytes differ across a change of panel origin");
    assert_eq!(changed, 0);
}
