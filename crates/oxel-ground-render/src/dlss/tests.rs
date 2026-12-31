use super::{Camera, Mode, Quality, guides, matrices};
use crate::{
    DEPTH, Driver, HDR, Mesh, Meter, Picture, Renderer, Scene, Settings, Style, Sun, Upscale,
    camera, gpu::texture, offscreen,
};
use glam::Mat4;
use half::f16;
use oxel_ground::{Column, Domain, Location};
use std::{
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    thread,
};
use wgpu::{Features, TextureUsages};

/// Vulkan forbids a wait for the whole device while another thread uses a queue of it, and
/// wgpu also submits on its own, as before a mapping.
#[test]
fn other_threads_submit_and_map_while_contexts_go() {
    let gpu = Driver::default().open(None).unwrap();
    let Some(sdk) = &gpu.dlss else {
        eprintln!("No supported NVIDIA device with the DLSS runtime");
        return;
    };
    let ends = AtomicBool::new(false);
    let rounds = AtomicU32::new(0);
    thread::scope(|s| {
        s.spawn(|| {
            let image = offscreen(&gpu.device, [64, 64]);
            while !ends.load(Ordering::Relaxed) {
                gpu.queue.submit([]);
                gpu.read_pixels(&image).unwrap();
                rounds.fetch_add(1, Ordering::Relaxed);
            }
        });
        for quality in [Quality::Quality, Quality::Balanced, Quality::Performance].repeat(3) {
            let output = [640, 360];
            let camera = Camera::new(&gpu, sdk, Mode { output, quality });
            let before = rounds.load(Ordering::Relaxed);
            while rounds.load(Ordering::Relaxed) == before {
                thread::yield_now();
            }
            drop(camera.unwrap());
        }
        ends.store(true, Ordering::Relaxed);
    });
    gpu.wait().unwrap();
}

/// Bare metal near and far, metal and paint below a clear coat, dull stone and open ground.
#[test]
fn the_guides_follow_the_material_and_not_the_weight_of_its_mirror() {
    let gpu = Driver::native().open(None).unwrap();
    let size = [6, 1];
    let base = [0.8, 0.4, 0.2];
    let picture = |format, texels: &[u8]| {
        let image = texture(
            &gpu.device,
            "Surface",
            size,
            format,
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        );
        gpu.queue.write_texture(
            image.as_image_copy(),
            texels,
            wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(texels.len() as u32),
                ..Default::default()
            },
            image.size(),
        );
        image.create_view(&Default::default())
    };
    let hdr = |texels: [[f32; 4]; 6]| {
        let halves = texels.as_flattened().iter().map(|&v| f16::from_f32(v));
        picture(HDR, bytemuck::cast_slice(&halves.collect::<Vec<_>>()))
    };
    // As by surface_guide: the first actor slot is negative, and the ground has the 11th.
    let tag = |slot: u16| f16::from_bits(1024 + ((slot - 1) << 11)).to_f32();
    let normal = |tag| [0., 1., 0., tag];
    let finish = |fine: f32| [base[0], base[1], base[2], (16. * 32. + fine) / 2048.];
    let depth = {
        let image = texture(
            &gpu.device,
            "Depth",
            size,
            DEPTH,
            TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
        );
        image.create_view(&Default::default())
    };
    let mut cmd = gpu.device.create_command_encoder(&Default::default());
    drop(cmd.begin_render_pass(&wgpu::RenderPassDescriptor {
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(0.5),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    }));
    let plain = -tag(1);
    let surfaces = [
        depth,
        hdr([plain, plain, plain, plain, plain, tag(11)].map(normal)),
        // As by packed_finish: 8 for a coat and up to 7 for metal, or the sky over ground.
        hdr([7., 7., 15., 8., 0., 15.].map(finish)),
        hdr([[0.; 4]; 6]),
        // The mirror pass blends little of the first, and nothing from the second on.
        hdr([
            [0.7, 0.3, 0.1, 0.6],
            [0.; 4],
            [0.; 4],
            [0.; 4],
            [0.; 4],
            [0.; 4],
        ]),
        hdr([[0., 0., 0., 7.]; 6]),
        // All of the first term and nothing of the second.
        picture(wgpu::TextureFormat::Rgba8Unorm, &[255, 255, 0, 0].repeat(6)),
    ];
    let guides = guides::Guides::new(&gpu.device, size);
    let mut meter = Meter::default();
    let mut read = |mut cmd: wgpu::CommandEncoder, combined| {
        let view = guides::View {
            inverse: Mat4::IDENTITY.to_cols_array(),
            jitter: [0.; 2],
            traced: 1,
            combined,
        };
        guides.draw(&gpu, &mut cmd, &mut meter, view, surfaces.each_ref());
        gpu.queue.submit([cmd.finish()]);
        [0, 1, 2].map(|target: usize| -> Vec<[f32; 4]> {
            let bytes = gpu.read_pixels(guides.targets[target].texture()).unwrap();
            let halves: &[[f16; 4]] = bytemuck::cast_slice(&bytes);
            halves.iter().map(|p| p.map(f16::to_f32)).collect()
        })
    };
    let [diffuse, specular, normals] = read(cmd, 1);
    let near = |a: [f32; 4], b: [f32; 3]| {
        assert!(
            a.iter().zip(b).all(|(a, b)| (a - b).abs() < 2e-3),
            "{a:?} is not {b:?}"
        );
    };
    // Whatever the mirror pass blends there, metal has a coloured mirror and nothing diffuse.
    for metal in [0, 1] {
        near(diffuse[metal], [0.; 3]);
        near(specular[metal], base);
    }
    for dull in [4, 5] {
        near(diffuse[dull], base.map(|c| 0.96 * c));
        near(specular[dull], [0.04; 3]);
    }
    // A coat mirrors 4 % and leaves the rest to what is below it.
    near(diffuse[2], [0.; 3]);
    near(specular[2], base.map(|c| 0.04 + 0.96 * c));
    near(diffuse[3], base.map(|c| 0.96 * 0.96 * c));
    near(specular[3], [0.04 + 0.96 * 0.04; 3]);
    for (at, rough) in [(1, 0.25), (2, 0.06), (3, 0.06), (4, 0.25)] {
        assert!(
            (normals[at][3] - rough).abs() < 0.01,
            "{at}: {:?}",
            normals[at]
        );
    }
    // Before the scene for rays is there, the same bits are only a roughness.
    let [diffuse, specular, _] = read(gpu.device.create_command_encoder(&Default::default()), 0);
    for at in 0..6 {
        near(diffuse[at], base.map(|c| 0.96 * c));
        near(specular[at], [0.04; 3]);
    }
}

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
    // The game switches with pipelines that another thread prepared.
    let prepared = renderer.draft().prepare(&gpu, Style::natural(), true);
    let bounce = prepared.unwrap().bounce.unwrap();
    assert!(bounce.fresh_half.is_some(), "compiled later, in a frame");
}
