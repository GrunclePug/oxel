//! The middle of a sloping pane moves sideways in the picture when snow raises it.
//! The clean body under the snow cannot supply that motion.
use glam::{DQuat, DVec3};
use oxel_coat::{Base, Coat, Stuff, Surface, shapes::Mesh};
use oxel_coat_render::{Coats, Paint, Snapshot};
use oxel_ground::{Column, Domain, Location};
use oxel_ground_render::{
    Actors, Gpu, Renderer, Scene, Settings, Style, Sun, camera::Orbit, motion_known, offscreen,
};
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
