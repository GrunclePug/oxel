use super::{Mode, matrices};
use crate::{
    Driver, Mesh, Meter, Picture, Renderer, Scene, Settings, Style, Sun, Upscale, camera, offscreen,
};
use glam::Mat4;
use oxel_ground::{Column, Domain, Location};
use wgpu::Features;

#[test]
fn reflected_ray_matrices_keep_roll_and_the_output_aspect() {
    let output = [1919, 1081];
    let orbit = camera::Orbit {
        roll: 0.2,
        target: Location::ZERO.translated([31., 8., -21.]),
        ..Default::default()
    };
    let mut lens = orbit.lens(Location::ZERO, output, 0.);
    lens.size = [1113, 627];
    let (view, projection) = matrices(&lens, output);
    let from_rows = |data| Mat4::from_cols_array(&data).transpose();
    let view = from_rows(view);
    assert!(view.transform_point3(lens.eye).length() < 1e-5);
    assert!((from_rows(projection) * view).abs_diff_eq(lens.view_proj, 1e-5));
}

#[test]
fn only_shaded_ray_traced_frames_request_reconstruction() {
    let size = [1280, 720];
    let mut settings = Settings {
        rays: true,
        picture: Picture {
            bounce: 1,
            upscale: Upscale::DlssBalanced,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(Mode::requested(&settings, size).is_some());
    settings.view = 3;
    assert!(Mode::requested(&settings, size).is_none());
    settings.view = 0;
    settings.rays = false;
    assert!(Mode::requested(&settings, size).is_none());
    settings.rays = true;
    settings.picture.bounce = 0;
    assert!(Mode::requested(&settings, size).is_none());
    settings.picture.bounce = 1;
    settings.picture.upscale = Upscale::Balanced;
    assert!(Mode::requested(&settings, size).is_none());
}

#[test]
fn reconstructs_the_output_after_cuts_resizes_and_switching_denoisers() {
    let gpu = Driver::default().open(None).unwrap();
    if !gpu.supports_ray_reconstruction() {
        eprintln!("No supported NVIDIA device with the DLSS runtime");
        return;
    }
    let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
    world.set_weather(0., 15., false);
    let mut mesh = Mesh::default();
    world.mesh(Location::ZERO, 600., 2, &mut mesh);
    let small = [640, 360];
    let odd = [817, 461];
    let mut renderer = Renderer::new(
        &gpu,
        small,
        offscreen(&gpu.device, small).format(),
        Style::natural(),
        Sun::default(),
        None,
    )
    .unwrap();
    let timed = gpu
        .device
        .features()
        .contains(Features::TIMESTAMP_QUERY | Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
    if timed {
        renderer.meter = Meter::start(&gpu).unwrap();
    }
    use Upscale::*;
    for (size, upscale, half_bounce, cut, rays) in [
        (small, Off, true, false, true),
        (small, DlssBalanced, true, false, true),
        (small, DlssBalanced, true, false, true),
        (small, DlssBalanced, true, true, true),
        (odd, DlssQuality, true, false, true),
        (odd, DlssPerformance, false, false, true),
        (odd, Quality, true, false, true),
        (odd, Off, true, false, true),
        (small, DlssBalanced, true, false, true),
        (small, DlssBalanced, true, false, false),
    ] {
        let target = offscreen(&gpu.device, size);
        let lens = camera::Orbit::default().lens(mesh.anchor, size, 0.);
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        let scene = Scene {
            mesh: &mesh,
            particles: &[],
            imprints: None,
            foam: &[],
            swell: None,
            wakes: &[],
            churns: &[],
            flames: &[],
            globe: None,
            lens: &lens,
            settings: Settings {
                rays,
                cut,
                picture: Picture {
                    bounce: 1,
                    upscale,
                    half_bounce,
                    ..Default::default()
                },
                ..Default::default()
            },
        };
        renderer.draw(
            &gpu,
            &mut cmd,
            &target.create_view(&Default::default()),
            scene,
            &mut (),
        );
        gpu.queue.submit([cmd.finish()]);
        let pixels = gpu.read_pixels(&target).unwrap();
        let active = rays && upscale.portable() != upscale;
        assert_eq!(renderer.reconstructs_rays(), active, "{size:?} {upscale:?}");
        assert_eq!(renderer.screen.size == size, !rays || upscale == Off);
        if active {
            let bounce = renderer.bounce.as_ref().unwrap();
            assert!(!bounce.reuses() && bounce.filter().is_none());
            assert_eq!(bounce.fresh_half().is_some(), half_bounce);
            if cut {
                assert_eq!(renderer.phase, 1);
            }
        }
        for (y, row) in pixels.chunks_exact(4 * size[0] as usize).enumerate() {
            assert!(
                row.as_chunks::<4>().0.iter().any(|p| p[..3] != [0, 0, 0]),
                "black row {y} in {size:?} {upscale:?}"
            );
        }
        if timed {
            let times = renderer.meter.read(&gpu).unwrap();
            let ran = |pass| times.iter().any(|&(label, _)| label == pass);
            assert_eq!(ran("DLSS Ray Reconstruction"), active);
            assert_eq!(ran("DLSS guides"), active);
            assert_eq!(ran("Reconstruct HDR"), upscale == Quality);
            assert_eq!(ran("Diffuse finish"), rays && !active);
            assert_eq!(ran("Diffuse direct"), rays && half_bounce);
        }
    }
}
