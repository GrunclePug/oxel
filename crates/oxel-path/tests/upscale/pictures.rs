//! Known coverage and motion, through the real compute pass. The input here
//! is analytic so the reference can integrate the same instant 64 times.
use half::f16;
use oxel_path::upscale::{Input, Mask, Resolve, Temporal, jitter};
use wgpu::*;

const W: usize = 128;
const H: usize = 64;
const SIZE: [u32; 2] = [W as u32, H as u32];

struct Card {
    device: Device,
    queue: Queue,
    temporal: Temporal,
    depth: f32,
    foreground: Option<(RenderPipeline, u32)>,
    alpha_mask: bool,
    subpixel: bool,
}
impl Card {
    fn new() -> Self {
        let instance = Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
            .expect("headless adapter");
        eprintln!("{}", adapter.get_info().name);
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
            .expect("compute device");
        let temporal = Temporal::new(&device);
        Self {
            device,
            queue,
            temporal,
            depth: 0.25,
            foreground: None,
            alpha_mask: false,
            subpixel: false,
        }
    }

    fn draw(
        &mut self,
        size: [u32; 2],
        jitter: [f32; 2],
        reset: bool,
        exposure: f32,
        field: impl Fn(f32, f32) -> [f32; 3],
    ) -> Vec<f32> {
        let [width, height] = size;
        let extent = Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let image = |format, usage| {
            self.device.create_texture(&TextureDescriptor {
                label: None,
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::TEXTURE_BINDING | usage,
                view_formats: &[],
            })
        };
        let depth = image(
            TextureFormat::Depth32Float,
            TextureUsages::RENDER_ATTACHMENT,
        );
        let colour = image(TextureFormat::Rgba16Float, TextureUsages::COPY_DST);
        let motion = image(TextureFormat::Rg32Float, TextureUsages::COPY_DST);
        let mask = image(TextureFormat::R8Unorm, TextureUsages::COPY_DST);
        let mut light = Vec::new();
        let mut flow = Vec::new();
        let mut coverage = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let [value, speed, reactive] = field(
                    (x as f32 + 0.5 - jitter[0]) * W as f32 / width as f32,
                    (y as f32 + 0.5 - jitter[1]) * H as f32 / height as f32,
                );
                light.extend(
                    [
                        value * exposure,
                        0.,
                        0.,
                        if self.alpha_mask { 1. - reactive } else { 1. },
                    ]
                    .map(|v| f16::from_f32(v).to_le_bytes())
                    .as_flattened(),
                );
                flow.extend([speed, 0.].map(f32::to_le_bytes).as_flattened());
                coverage.push((reactive * 255.) as u8);
            }
        }
        for (texture, data, bytes) in [
            (&colour, light, 8),
            (&motion, flow, 8),
            (&mask, coverage, 1),
        ] {
            self.queue.write_texture(
                texture.as_image_copy(),
                &data,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * bytes),
                    rows_per_image: None,
                },
                extent,
            );
        }
        let view = |texture: &Texture| texture.create_view(&Default::default());
        let mut commands = self.device.create_command_encoder(&Default::default());
        let mut pass = commands.begin_render_pass(&RenderPassDescriptor {
            label: Some("Known distance"),
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: &view(&depth),
                depth_ops: Some(Operations {
                    load: LoadOp::Clear(self.depth),
                    store: StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        if let Some((pipeline, edge)) = &self.foreground {
            pass.set_pipeline(pipeline);
            pass.set_scissor_rect(0, 0, *edge, height);
            pass.draw(0..3, 0..1);
        }
        drop(pass);
        let mask_view = view(&mask);
        let result = self.temporal.resolve(
            &self.device,
            &self.queue,
            &mut commands,
            Input {
                colour: &view(&colour),
                motion: &view(&motion),
                depth: &view(&depth),
                mask: if self.subpixel {
                    Mask::Subpixel(&mask_view)
                } else if self.alpha_mask {
                    Mask::Transmittance
                } else {
                    Mask::Reactive(&mask_view)
                },
                guides: None,
                timestamps: None,
                jitter,
                render_size: size,
                output_size: SIZE,
                exposure,
                reset,
            },
        );
        let buffer = self.device.create_buffer(&BufferDescriptor {
            label: None,
            size: (W * H * 8) as u64,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        commands.copy_texture_to_buffer(
            result.texture().as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(W as u32 * 8),
                    rows_per_image: None,
                },
            },
            result.texture().size(),
        );
        self.queue.submit([commands.finish()]);
        buffer
            .slice(..)
            .map_async(MapMode::Read, |ok| ok.expect("readback"));
        self.device
            .poll(PollType::wait_indefinitely())
            .expect("picture finished");
        let bytes = buffer.slice(..).get_mapped_range().expect("mapped picture");
        bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|p| f16::from_le_bytes([p[0], p[1]]).to_f32())
            .collect()
    }
}

/// The same output pixel sees a dark leaf at some sample positions and
/// bright sky at the others. Both surfaces stay still throughout.
#[test]
fn a_silhouette_keeps_its_subpixel_coverage() {
    let mut card = Card::new();
    card.depth = 0.;
    let shader = card.device.create_shader_module(ShaderModuleDescriptor {
        label: None,
        source: ShaderSource::Wgsl(
            "@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
                let p=array(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.));
                return vec4f(p[i],0.75,1.);
            }"
            .into(),
        ),
    });
    let pipeline = card
        .device
        .create_render_pipeline(&RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: None,
            primitive: Default::default(),
            multisample: Default::default(),
            depth_stencil: Some(DepthStencilState {
                format: TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
    let mut picture = vec![];
    for i in 0..16 {
        let offset = jitter(i);
        card.foreground = Some((pipeline.clone(), 64 + u32::from(offset[0] > 0.)));
        picture = card.draw(SIZE, offset, false, 1., |x, _| {
            [f32::from(u8::from(x > 64.5)), 0., 0.]
        });
    }
    assert!((picture[64] - 0.5).abs() < 0.04, "coverage {}", picture[64]);
    assert_eq!((picture[63], picture[65]), (0., 1.));
    card.foreground = None;
    let sky = card.draw(SIZE, [0.; 2], false, 1., |_, _| [1., 0., 0.]);
    assert_eq!(sky[64], 1., "departed silhouette");

    // Follow the cab while the background slides past. Neither motion
    // vector alone can locate the whole of this half-covered pixel.
    let mut error = 0.;
    for i in 0..16 {
        let offset = jitter(i);
        card.foreground = Some((pipeline.clone(), 64 + u32::from(offset[0] > 0.)));
        let frame = card.draw(SIZE, offset, i == 0, 1., |x, _| {
            if x > 64.5 { [1., 3., 0.] } else { [0.; 3] }
        });
        error += (frame[64] - 0.5).abs() / 16.;
        assert_eq!((frame[62], frame[66]), (0., 1.));
    }
    assert!(error < 0.29, "edge against moving background {error}");
}

// A slanted fence with wire narrower than a pixel above leaning blades.
// Driving carries both across the screen. Wind bends the tips farther.
fn shift(y: f32, t: f32) -> f32 {
    let wind = if y < 32. {
        0.
    } else {
        (64. - y) * 0.08 * (1. - (t - 12.).abs() / 12.)
    };
    1.21 * t + wind
}
fn pattern(x: f32, y: f32, t: f32) -> f32 {
    let u = x - shift(y, t);
    let lit = if y < 32. {
        (y - 0.09 * u).rem_euclid(8.) < 0.55 || (u + 0.17 * y).rem_euclid(14.) < 1.3
    } else {
        (u + 0.28 * y + 1.2 * (u.rem_euclid(27.) / 13.5 - 1.).abs()).rem_euclid(3.7) < 0.9
    };
    f32::from(u8::from(lit))
}
fn reference(t: f32, samples: usize) -> Vec<f32> {
    (0..W * H)
        .map(|i| {
            (0..samples)
                .map(|k| {
                    let [x, y] = if samples == 4 {
                        [
                            [0.375, 0.125],
                            [0.875, 0.375],
                            [0.125, 0.625],
                            [0.625, 0.875],
                        ][k]
                    } else {
                        [(k % 8) as f32 / 8. + 0.0625, (k / 8) as f32 / 8. + 0.0625]
                    };
                    pattern((i % W) as f32 + x, (i / W) as f32 + y, t)
                })
                .sum::<f32>()
                / samples as f32
        })
        .collect()
}

#[test]
fn wire_and_blades_converge_and_shimmer_less_in_motion() {
    let mut card = Card::new();
    let mut picture = vec![];
    for i in 0..16 {
        picture = card.draw(SIZE, jitter(i), false, 1., |x, y| {
            [pattern(x, y, 0.), 0., 0.]
        });
    }
    let truth = reference(0., 64);
    let error = |a: &[f32]| {
        a.iter()
            .zip(&truth)
            .map(|(x, y)| (x - y).abs())
            .sum::<f32>()
            / (W * H) as f32
    };
    let four = error(&reference(0., 4));
    let calm = error(&picture);
    eprintln!("Mean absolute error to 64 samples, four {four:.5}, calm {calm:.5}");
    assert!(calm < 0.035 && calm < four);
    let wire = truth.iter().enumerate().take(W * 30).filter(|(i, v)| {
        let x = (i % W) as f32 + 0.5;
        let y = (i / W) as f32 + 0.5;
        **v > 0.3 && (x + 0.17 * y).rem_euclid(14.) > 3.
    });
    assert!(wire.clone().count() > 200);
    assert!(wire.into_iter().all(|(i, _)| picture[i] > 0.12));

    let mut sum = [[0.; 2]; 2];
    let mut last = [reference(0., 4), picture];
    for i in 1..=32 {
        let t = i as f32;
        let now = [
            reference(t, 4),
            card.draw(SIZE, jitter(i), false, 1., |x, y| {
                [pattern(x, y, t), shift(y, t) - shift(y, t - 1.), 0.]
            }),
        ];
        for y in 1..H - 1 {
            let line = y as f32 + 0.5;
            let dx = shift(line, t) - shift(line, t - 1.);
            for x in 4..W - 4 {
                let u = x as f32 - dx;
                let j = y * W + u.floor() as usize;
                for mode in 0..2 {
                    let old = last[mode][j] * (1. - u.fract()) + last[mode][j + 1] * u.fract();
                    sum[y / 32][mode] += (now[mode][y * W + x] - old).abs();
                }
            }
        }
        last = now;
    }
    for (kind, [four, calm]) in ["fence", "grass"].into_iter().zip(sum) {
        let count = (32 * 31 * (W - 8)) as f32;
        eprintln!(
            "{kind} mean change along motion, four {:.5}, calm {:.5}",
            four / count,
            calm / count
        );
        assert!(calm < four);
    }
}

#[test]
fn cut_exposure_sparkles_and_resizes() {
    let mut card = Card::new();
    let checker = |x: f32, y: f32| f32::from(((x as u32 + y as u32) % 2) as u8);
    card.draw(SIZE, [0.; 2], false, 1., |x, y| [checker(x, y), 0., 0.]);
    let bright = card.draw(SIZE, [0.; 2], false, 4., |x, y| [checker(x, y), 0., 0.]);
    assert_eq!(&bright[..2], &[0., 4.]);
    for (reset, motion, mask) in [
        (true, 0., 0.),
        (false, 1e30, 0.),
        (false, 0., 1.),
        (false, 0., 0.),
    ] {
        let inverted = card.draw(SIZE, [0.; 2], reset, 1., |x, y| {
            [1. - checker(x, y), motion, mask]
        });
        assert_eq!(&inverted[..2], &[1., 0.]);
        if mask == 0. {
            card.draw(SIZE, [0.; 2], true, 1., |x, y| [checker(x, y), 0., 0.]);
        }
    }
    for size in [[99, 49], [86, 43], [76, 38], [64, 32]] {
        let all = card.draw(size, jitter(5), false, 1., |_, _| [0.75, 0., 0.]);
        assert_eq!(all.len(), W * H);
        assert!(all.iter().all(|v| (v - 0.75).abs() < 0.001));
    }
}

/// Move silhouettes across a high-frequency background at the very same
/// depth. Depth rejection alone cannot remove even a single ghost pixel here.
#[test]
fn a_wheel_person_shower_of_stones_and_flame_leave_no_trail() {
    let mut card = Card::new();
    let shape = |x: f32, y: f32| {
        let radius = |a: f32, b: f32| (x - a) * (x - a) + (y - b) * (y - b);
        let wheel = (49.0..100.).contains(&radius(15., 17.));
        let person = radius(39., 12.) < 16.
            || ((16.0..34.).contains(&y) && (x - 39.).abs() < 3.)
            || ((34.0..46.).contains(&y) && ((x - 39.).abs() - (y - 34.) * 0.3).abs() < 1.5);
        let stones = (0..7).any(|i| radius(60. + (i * 13 % 19) as f32, 8. + i as f32 * 7.) < 5.);
        let flame = (10.0..50.).contains(&y) && (x - 99.).abs() < (y - 10.) * 0.25;
        (wheel || person || stones || flame, flame)
    };
    let bed = |x: f32, y: f32| {
        if (x as u32 + y as u32).is_multiple_of(2) {
            0.25
        } else {
            0.75
        }
    };
    let mut count = [0; 4];
    for i in 0..6 {
        let dx = i as f32 * 3.;
        let frame = card.draw(SIZE, [0.; 2], false, 1., |x, y| match shape(x - dx, y) {
            (_, true) => [4. + dx, 0., 1.],
            (true, _) => [1., 3., 0.],
            _ => [bed(x, y), 0., 0.],
        });
        if i == 0 {
            continue;
        }
        for (j, v) in frame.into_iter().enumerate() {
            let (x, y) = ((j % W) as f32 + 0.5, (j / W) as f32 + 0.5);
            let (now, flame) = shape(x - dx, y);
            if flame {
                assert_eq!(v, 4. + dx);
            }
            if !now && shape(x - dx + 3., y).0 {
                count[((x - dx + 3.) as usize / 26).min(3)] += 1;
                assert_eq!(v, bed(x, y), "trail at ({x}, {y}) in frame {i}");
            }
        }
    }
    assert!(count.iter().all(|n| *n > 40), "{count:?}");
}

#[test]
fn light_changes_disocclusions_and_a_stopping_camera() {
    let mut card = Card::new();
    card.alpha_mask = true;
    for i in 0..16 {
        card.draw(SIZE, jitter(i), false, 1., |_, _| [0.75, 0., 0.]);
    }
    let dark = card.draw(SIZE, [0.; 2], false, 1., |_, _| [0.125, 0., 0.]);
    assert_eq!(dark[100], 0.125, "old lighting remained");
    let flash = card.draw(SIZE, [0.; 2], false, 1., |x, _| {
        if x < 1. {
            [8., 0., 1.]
        } else {
            [0.125, 0., 0.]
        }
    });
    assert_eq!(&flash[..2], &[8., 0.125]);
    let clear = card.draw(SIZE, [0.; 2], false, 1., |_, _| [0., 0., 0.]);
    assert_eq!(clear[0], 0.);

    let bars = |x: f32, _: f32| [f32::from(u8::from(x as u32 % 2 == 1)), 0., 0.];
    card.draw(SIZE, [0.; 2], true, 1., |_, _| [0.5, 1e30, 0.]);
    let second = card.draw(SIZE, [0.; 2], false, 1., bars);
    assert_eq!(second[16], 0.25, "cut discarded its first sample");
    card.depth = 0.75;
    let clear = card.draw(SIZE, [0.; 2], false, 1., bars);
    assert_eq!(clear[16], 0., "different surface at rest");

    card.draw(SIZE, [0.; 2], true, 1., |_, _| [0.5, 12., 0.]);
    card.depth = 0.81;
    let near = card.draw(SIZE, [0.; 2], false, 1., |x, y| [bars(x, y)[0], 12., 0.]);
    assert_eq!(near[16], 0.25, "lost foreground approaching the lens");
    let stopped = card.draw(SIZE, [0.; 2], false, 1., |x, _| {
        [if x < 17. { 0.265625 } else { 0.125 }, 0., 0.]
    });
    assert!(
        stopped[16] < 0.265625 && stopped[16] > 0.25,
        "lost history when stopping"
    );
}

#[test]
fn enlargement_resolves_a_pattern_on_the_output_grid() {
    let mut card = Card::new();
    for size in [[99, 49], [86, 43], [76, 38], [64, 32]] {
        let mut last = vec![];
        for i in 0..16 {
            last = card.draw(size, jitter(i), i == 0, 1., |x, y| {
                [(x + y) / (W + H) as f32, 0., 0.]
            });
        }
        for y in 3..H - 3 {
            for x in 3..W - 3 {
                let expected = (x + y + 1) as f32 / (W + H) as f32;
                assert!(
                    (last[y * W + x] - expected).abs() < 0.006,
                    "{size:?} at {x},{y}"
                );
            }
        }
    }
}

/// Yesterday's dark edge must not cap a newly visible bright strip.
#[test]
fn subpixel_surfaces_respect_a_change_of_depth() {
    let mut card = Card::new();
    card.subpixel = true;
    card.draw(SIZE, [0.; 2], true, 1., |_, _| [0., 0., 0.5]);
    card.depth = 0.75;
    let strip = card.draw(SIZE, [0.; 2], false, 1., |x, _| {
        [if x as u32 == 8 { 1. } else { 0. }, 0., 0.5]
    });
    assert_eq!(&strip[7..10], &[0., 1., 0.]);
}

#[test]
fn light_can_reach_a_stationary_strip() {
    let mut card = Card::new();
    card.subpixel = true;
    card.draw(SIZE, [0.; 2], true, 1., |_, _| [0., 0., 0.5]);
    let mut centre = 0.;
    for _ in 0..16 {
        let frame = card.draw(SIZE, [0.; 2], false, 1., |x, _| {
            [if x as u32 == 8 { 1. } else { 0. }, 0., 0.5]
        });
        centre = frame[W * 10 + 8];
    }
    assert!(centre > 0.65, "a lit strip stayed dark at {centre}");
}
