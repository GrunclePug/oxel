use super::{Camera, Mode, Quality, guides, matrices};
use crate::{
    DEPTH, Driver, HDR, MOTION, Mesh, Meter, Picture, Renderer, Scene, Settings, Style, Sun,
    Upscale, camera, gpu::texture, offscreen,
};
use bytemuck::Zeroable;
use glam::Mat4;
use half::f16;
use oxel_ground::{Column, Domain, Location};
use std::{
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    thread,
};
use wgpu::{Features, TextureUsages};

/// Vulkan forbids a wait for the whole device while another thread uses a queue of it, and
/// wgpu also submits on its own, as before a mapping. NGX takes one thread at a time, also
/// to release a context.
#[test]
fn other_threads_submit_and_map_while_contexts_go() {
    let gpu = Driver::default().open(None).unwrap();
    let Some(runtime) = &gpu.dlss else {
        eprintln!("No supported NVIDIA device with the DLSS runtime");
        return;
    };
    /// Ends the other threads, also when this one panics.
    struct Ends<'a>(&'a AtomicBool);
    impl Drop for Ends<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let ends = AtomicBool::new(false);
    let rounds = AtomicU32::new(0);
    let output = [640, 360];
    thread::scope(|s| {
        let busy = s.spawn(|| {
            let image = offscreen(&gpu.device, [64, 64]);
            while !ends.load(Ordering::Relaxed) {
                gpu.queue.submit([]);
                gpu.read_pixels(&image).unwrap();
                rounds.fetch_add(1, Ordering::Relaxed);
            }
        });
        let _ends = Ends(&ends);
        let qualities = [Quality::Quality, Quality::Balanced, Quality::Performance];
        let turns = |quality| {
            for _ in 0..3 {
                let camera = Camera::new(&gpu, runtime, Mode { output, quality }).unwrap();
                let before = rounds.load(Ordering::Relaxed);
                while rounds.load(Ordering::Relaxed) == before {
                    assert!(!busy.is_finished(), "the other thread is gone");
                    thread::yield_now();
                }
                drop(camera);
            }
        };
        // Contexts come and go beside each other too.
        thread::scope(|s| {
            for quality in qualities {
                s.spawn(move || turns(quality));
            }
        });
    });
    gpu.wait().unwrap();
}

/// Bare metal near and far, metal and paint below a clear coat, dull stone, open ground, and
/// paint that has lost two thirds of its coat.
#[test]
fn the_guides_follow_the_material_and_not_the_weight_of_its_mirror() {
    let gpu = Driver::native().open(None).unwrap();
    let size = [7, 1];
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
    let hdr = |texels: [[f32; 4]; 7]| {
        let halves = texels.as_flattened().iter().map(|&v| f16::from_f32(v));
        picture(HDR, bytemuck::cast_slice(&halves.collect::<Vec<_>>()))
    };
    // As by surface_guide: the first actor slot is negative, and the ground has the 11th.
    let tag = |slot: u16| f16::from_bits(1024 + ((slot - 1) << 11)).to_f32();
    let normal = |tag| [0., 1., 0., tag];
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
        hdr([plain, plain, plain, plain, plain, tag(11), plain].map(normal)),
        finishes(&gpu, size, base),
        hdr([[0.; 4]; 7]),
        // The mirror pass blends little of the first, and nothing from the second on.
        hdr([
            [0.7, 0.3, 0.1, 0.6],
            [0.; 4],
            [0.; 4],
            [0.; 4],
            [0.; 4],
            [0.; 4],
            [0.; 4],
        ]),
        hdr([[0., 0., 0., 7.]; 7]),
        // All of the first term and nothing of the second.
        picture(wgpu::TextureFormat::Rgba8Unorm, &[255, 255, 0, 0].repeat(7)),
    ];
    let guides = guides::Guides::new(&gpu.device, guides::pipeline(&gpu.device), size);
    let mut meter = Meter::default();
    let mut read = |mut cmd: wgpu::CommandEncoder, combined| {
        let view = guides::View {
            inverse: Mat4::IDENTITY.to_cols_array(),
            traced: 1,
            combined,
            ..Zeroable::zeroed()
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
    let third = 0.04 / 3.;
    near(diffuse[6], base.map(|c| (1. - third) * 0.96 * c));
    near(specular[6], [third + (1. - third) * 0.04; 3]);
    let worn = 0.25 + (0.06 - 0.25) / 3.;
    for (at, rough) in [(1, 0.25), (2, 0.06), (3, 0.06), (4, 0.25), (6, worn)] {
        assert!(
            (normals[at][3] - rough).abs() < 0.01,
            "{at}: {:?}",
            normals[at]
        );
    }
    // Before the scene for rays is there, the same bits are only a roughness.
    let [diffuse, specular, _] = read(gpu.device.create_command_encoder(&Default::default()), 0);
    for at in 0..7 {
        near(diffuse[at], base.map(|c| 0.96 * c));
        near(specular[at], [0.04; 3]);
    }
}

/// The base colour and what the renderer itself packs beside it, by column.
fn finishes(gpu: &crate::Gpu, size: [u32; 2], base: [f32; 3]) -> wgpu::TextureView {
    let rows = "
        @vertex fn full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
            return vec4f(vec2f(f32((i << 1u) & 2u), f32(i & 2u)) * 2. - 1., 0., 1.);
        }
        @fragment fn packed(@builtin(position) at: vec4f) -> @location(0) vec4f {
            // Coat, metal, open sky and whether it is ground.
            let rows = array(vec4f(0., 1., 0., 0.), vec4f(0., 0.95, 0., 0.), vec4f(1., 1., 0., 0.),
                vec4f(1., 0., 0., 0.), vec4f(-1., 0., 1., 0.), vec4f(0., 0., 1., 1.), vec4f(0.3, 0., 0., 0.));
            let m = rows[u32(at.x)];
            return vec4f(BASE, pack_finish(0.25, m.x, m.y, m.z, m.w > 0.));
        }"
        .replace("BASE", &format!("{:?}, {:?}, {:?}", base[0], base[1], base[2]));
    let code = [include_str!("../../shaders/finish.wgsl"), &rows];
    let pipeline = crate::gpu::Pipeline {
        label: "Finishes",
        shader: &crate::Gpu::shader(&gpu.device, "Finishes", &code),
        layouts: &[],
        buffers: &[],
        vertex: "full",
        fragment: Some("packed"),
        format: HDR,
        depth: None,
        blend: None,
        cull: None,
        samples: 1,
    }
    .create(&gpu.device);
    let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT;
    let image = texture(&gpu.device, "Finishes", size, HDR, usage).create_view(&Default::default());
    let mut cmd = gpu.device.create_command_encoder(&Default::default());
    let mut meter = Meter::default();
    let mut pass = crate::targets::pass(&mut cmd, &mut meter, "Finishes", Some(&image), None, true);
    pass.set_pipeline(&pipeline);
    pass.draw(0..3, 0..1);
    drop(pass);
    gpu.queue.submit([cmd.finish()]);
    image
}

/// Without a known motion a point stood still in the world. Zero would mean that it went
/// along with the camera, and the last picture was dragged with it.
#[test]
fn a_point_of_unknown_motion_stands_still_in_the_world() {
    let gpu = Driver::native().open(None).unwrap();
    let (size, output) = ([16, 9], [32, 18]);
    let clear = |format, colour: [f64; 2]| {
        let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT;
        let image = texture(&gpu.device, "Surface", size, format, usage);
        let view = image.create_view(&Default::default());
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        let depth = format == DEPTH;
        drop(cmd.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[(!depth).then(|| wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: colour[0],
                        g: colour[1],
                        b: 0.,
                        a: 0.,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: depth.then(|| wgpu::RenderPassDepthStencilAttachment {
                view: &view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(colour[0] as f32),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        }));
        gpu.queue.submit([cmd.finish()]);
        view
    };
    let guides = guides::Guides::new(&gpu.device, guides::pipeline(&gpu.device), size);
    let jitter = [0.3, -0.2];
    let motion = |z: f64, moved: [f64; 2], now: &crate::Lens, last: Option<&crate::Lens>| {
        let surfaces = [
            clear(DEPTH, [z, 0.]),
            clear(HDR, [0., 1.]),
            clear(HDR, [0.; 2]),
            clear(MOTION, moved),
            clear(HDR, [0.; 2]),
            clear(HDR, [0.; 2]),
            clear(HDR, [1., 0.]),
        ];
        let before = last.map(|last| last.view_proj_f64 * now.inverse);
        let view = guides::View {
            inverse: now.inverse.as_mat4().to_cols_array(),
            before: before.unwrap_or_default().as_mat4().to_cols_array(),
            jitter,
            output: output.map(|n: u32| n as f32),
            known: u32::from(before.is_some()),
            ..Zeroable::zeroed()
        };
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        guides.draw(
            &gpu,
            &mut cmd,
            &mut Meter::default(),
            view,
            surfaces.each_ref(),
        );
        gpu.queue.submit([cmd.finish()]);
        let bytes = gpu.read_pixels(guides.targets[4].texture()).unwrap();
        let halves: &[[f16; 2]] = bytemuck::cast_slice(&bytes);
        halves
            .iter()
            .map(|p| p.map(f16::to_f32))
            .collect::<Vec<_>>()
    };
    let orbit = |x: f64, yaw| camera::Orbit {
        target: Location::ZERO.translated([x, 1., 0.]),
        yaw,
        ..Default::default()
    };
    let now = orbit(0.4, 0.31).lens(Location::ZERO, output, 0.);
    let last = orbit(0., 0.3).lens(Location::ZERO, output, 0.);
    let unknown = [1e30; 2];
    // Ground some metres away, and the sky.
    for z in [camera::NEAR / 6., 0.] {
        let seen = motion(z, unknown, &now, Some(&last));
        let mut most = 0_f64;
        for (i, seen) in seen.iter().enumerate() {
            let px = [i % size[0] as usize, i / size[0] as usize].map(|k| k as f64 + 0.5);
            let uv: [f64; 2] = [0, 1].map(|k| (px[k] - f64::from(jitter[k])) / f64::from(size[k]));
            let there = glam::DVec4::new(2. * uv[0] - 1., 1. - 2. * uv[1], z, 1.);
            let was = last.view_proj_f64 * (now.inverse * there);
            let was = [0.5 + 0.5 * was.x / was.w, 0.5 - 0.5 * was.y / was.w];
            for k in 0..2 {
                let moved = (uv[k] - was[k]) * f64::from(output[k]);
                most = most.max(moved.abs());
                assert!(
                    (f64::from(seen[k]) - moved).abs() < 0.01,
                    "{seen:?} px at {px:?}, {moved} along {k}"
                );
            }
        }
        assert!(most > 0.1, "nothing moved");
    }
    // What is known goes through, and without a last picture there is nothing to go by.
    let known = motion(0.01, [3., -2.], &now, Some(&last));
    assert!(known.iter().all(|&m| m == [3., -2.]), "{known:?}");
    let first = motion(0.01, unknown, &now, None);
    assert!(first.iter().all(|&m| m == [0.; 2]), "{first:?}");
    // The last lens looked the other way.
    let behind = orbit(0., 0.3 + std::f64::consts::PI).lens(Location::ZERO, output, 0.);
    let off = motion(0., unknown, &now, Some(&behind));
    let [w, h] = output.map(|n| n as f32);
    assert!(
        off.iter().all(|m| m[0].abs() >= w || m[1].abs() >= h),
        "{off:?}"
    );
}

/// Under water the picture has another depth and motion than the opaque scene.
#[test]
fn a_lens_under_water_leaves_the_picture_to_the_temporal_resolve() {
    let gpu = Driver::default().open(None).unwrap();
    if !gpu.supports_ray_reconstruction() {
        eprintln!("No supported NVIDIA device with the DLSS runtime");
        return;
    }
    let mut world = Domain::new_empty(|_: [f64; 2]| Column {
        water_level: Some(8.),
        ..Column::default()
    });
    world.set_weather(0., 15., false);
    let mut mesh = Mesh::default();
    world.mesh(Location::ZERO, 600., 2, &mut mesh);
    let size = [640, 360];
    let target = offscreen(&gpu.device, size);
    let format = target.format();
    let (style, sun) = (Style::natural(), Sun::default());
    let mut renderer = Renderer::new(&gpu, size, format, style, sun, None).unwrap();
    renderer.meter = Meter::start(&gpu).unwrap();
    let mut seen = Vec::new();
    // Height of what the lens looks at, m.
    for (time, height) in [20., 20., 3., 3., 3., 20., 20.].into_iter().enumerate() {
        let orbit = camera::Orbit {
            target: Location::ZERO.translated([0., height, 0.]),
            pitch: 0.1,
            range: 4.,
            ..Default::default()
        };
        let lens = orbit.lens(mesh.anchor, size, 0.);
        let settings = Settings {
            rays: true,
            time: time as f64 / 60.,
            picture: Picture {
                bounce: 1,
                upscale: Upscale::DlssBalanced,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        let view = target.create_view(&Default::default());
        renderer.draw(
            &gpu,
            &mut cmd,
            &view,
            plain(&mesh, &lens, settings),
            &mut (),
        );
        gpu.queue.submit([cmd.finish()]);
        gpu.wait().unwrap();
        let times = renderer.meter.read(&gpu).unwrap();
        let ran = |pass| times.iter().any(|&(label, _)| label == pass);
        seen.push([ran("DLSS Ray Reconstruction"), ran("Reconstruct HDR")]);
        assert_ne!(renderer.screen.size, size, "it keeps its input resolution");
    }
    let [rr, temporal] = [[true, false], [false, true]];
    assert_eq!(seen, [rr, rr, temporal, temporal, temporal, rr, rr]);
}

/// The guides compiled anew, in a frame, at every change of size or quality.
#[test]
fn the_guides_compile_once_and_beside_the_others() {
    let gpu = Driver::default().open(None).unwrap();
    let Some(runtime) = &gpu.dlss else {
        eprintln!("No supported NVIDIA device with the DLSS runtime");
        return;
    };
    let format = offscreen(&gpu.device, [64, 64]).format();
    let (style, sun) = (Style::natural(), Sun::default());
    let renderer = Renderer::new(&gpu, [64, 64], format, style, sun, None).unwrap();
    assert!(runtime.guides.get().is_none());
    let prepared = renderer.draft().prepare(&gpu, Style::natural(), true);
    drop(prepared.unwrap());
    let compiled = runtime.guides.get().expect("compiled later, in a frame");
    for (output, quality) in [
        ([640, 360], Quality::Quality),
        ([817, 461], Quality::Balanced),
    ] {
        let camera = Camera::new(&gpu, runtime, Mode { output, quality }).unwrap();
        assert_eq!(camera.guides.pipeline(), compiled);
    }
}

fn plain<'a>(mesh: &'a Mesh, lens: &'a crate::Lens, settings: Settings) -> Scene<'a> {
    Scene {
        mesh,
        particles: &[],
        imprints: None,
        foam: &[],
        swell: None,
        wakes: &[],
        churns: &[],
        flames: &[],
        globe: None,
        lens,
        settings,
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
        let settings = Settings {
            rays,
            cut,
            picture: Picture {
                bounce: 1,
                upscale,
                half_bounce,
                ..Default::default()
            },
            ..Default::default()
        };
        let scene = plain(&mesh, &lens, settings);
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

/// How far `a` lies right of and below `b`, px, and how much of the contrast of `b` it has.
fn beside(a: &[f32], b: &[f32], [w, h]: [usize; 2]) -> ([f64; 2], f64) {
    let slope = |p: &[f32], i: usize| {
        [p[i + 1] - p[i - 1], p[i + w] - p[i - w]].map(|d| 0.5 * f64::from(d))
    };
    let (mut m, mut r, mut contrast) = ([0.; 3], [0.; 2], [0.; 2]);
    // Below the sky.
    for i in (h / 3..h - 4).flat_map(|y| y * w + 4..y * w + w - 4) {
        let ([ax, ay], [bx, by]) = (slope(a, i), slope(b, i));
        let off = f64::from(a[i] - b[i]);
        m = [m[0] + bx * bx, m[1] + bx * by, m[2] + by * by];
        r = [r[0] - bx * off, r[1] - by * off];
        contrast = [
            contrast[0] + ax * ax + ay * ay,
            contrast[1] + bx * bx + by * by,
        ];
    }
    let all = m[0] * m[2] - m[1] * m[1];
    let shift = [m[2] * r[0] - m[1] * r[1], m[0] * r[1] - m[1] * r[0]].map(|s| s / all);
    (shift, (contrast[0] / contrast[1]).sqrt())
}

/// The lens shifts each picture by a part of a pixel. DLSS got that the wrong way round, so
/// what stood still went to and fro by a quarter of a pixel in every picture and lost its edges.
#[test]
fn the_picture_keeps_its_place_and_its_edges() {
    let gpu = Driver::default().open(None).unwrap();
    if !gpu.supports_ray_reconstruction() {
        eprintln!("No supported NVIDIA device with the DLSS runtime");
        return;
    }
    // Blocks of up to 70 cm in the plain.
    let world = Domain::new_empty(|at: [f64; 2]| {
        let [i, j] = at.map(|v| (v / 1.5).floor() as i64);
        let some = (i.wrapping_mul(73_856_093) ^ j.wrapping_mul(19_349_663)).rem_euclid(7);
        Column {
            height: if (i + j) % 3 == 0 {
                0.12 * some as f64
            } else {
                0.
            },
            hardness: 1.,
            ..Column::default()
        }
    });
    let mut mesh = Mesh::default();
    world.mesh(Location::ZERO, 600., 2, &mut mesh);
    let size = [960, 540];
    let double = size.map(|s| 2 * s);
    let format = offscreen(&gpu.device, size).format();
    let shoot = |renderer: &mut Renderer, target: &wgpu::Texture, lens: &crate::Lens, upscale| {
        let settings = Settings {
            rays: true,
            picture: Picture {
                bounce: 1,
                upscale,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        let view = target.create_view(&Default::default());
        let scene = plain(&mesh, lens, settings);
        renderer.draw(&gpu, &mut cmd, &view, scene, &mut ());
        gpu.queue.submit([cmd.finish()]);
    };
    let start = |size| {
        let (style, sun) = (Style::natural(), Sun::default());
        let renderer = Renderer::new(&gpu, size, format, style, sun, None).unwrap();
        (renderer, offscreen(&gpu.device, size))
    };
    let read = |target: &wgpu::Texture| -> Vec<f32> {
        let pixels = gpu.read_pixels(target).unwrap();
        let luma = |p: &[u8; 4]| {
            [1., 2., 1.]
                .iter()
                .zip(p)
                .map(|(k, &v)| k * f32::from(v))
                .sum()
        };
        pixels.as_chunks::<4>().0.iter().map(luma).collect()
    };
    // How the lens moves to the right in m/s and turns in rad/s.
    for (slides, turns, least) in [(0., 0., 0.9), (0., 0.5, 0.8), (20., 0., 0.7)] {
        let lens = |picture: u32, size| {
            let t = f64::from(picture) / 60.;
            let orbit = camera::Orbit {
                target: Location::ZERO.translated([slides * t, 0., 0.]),
                yaw: turns * t,
                pitch: 0.25,
                range: 6.,
                ..Default::default()
            };
            orbit.lens(mesh.anchor, size, 0.)
        };
        let (mut renderer, target) = start(size);
        for picture in 0..36 {
            shoot(
                &mut renderer,
                &target,
                &lens(picture, size),
                Upscale::DlssBalanced,
            );
            if picture < 32 {
                continue;
            }
            let got = read(&target);
            // The same place in full detail, by a lens that stands still.
            let (mut fine, large) = start(double);
            for _ in 0..16 {
                shoot(&mut fine, &large, &lens(picture, double), Upscale::Off);
            }
            let (all, [w, h]) = (read(&large), size.map(|s| s as usize));
            let truth: Vec<_> = (0..w * h)
                .map(|i| {
                    let at = 4 * w * (i / w) + 2 * (i % w);
                    0.25 * (all[at] + all[at + 1] + all[at + 2 * w] + all[at + 2 * w + 1])
                })
                .collect();
            let (shift, contrast) = beside(&got, &truth, [w, h]);
            eprintln!("{slides} m/s {turns} rad/s: {shift:.3?} px, contrast {contrast:.2}");
            assert!(shift.iter().all(|s| s.abs() < 0.08), "off by {shift:?} px");
            assert!(contrast > least, "{contrast:.2} of the edges are left");
        }
    }
}
