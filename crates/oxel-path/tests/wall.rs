//! A white floor beside a red wall. Look straight down through an orthographic
//! camera. The wall is out of view, so a screen-space approximation cannot pass.
use oxel_path::{Bounce, Scene, View};
use wgpu::{util::DeviceExt, *};

const SIZE: Extent3d = Extent3d {
    width: 32,
    height: 1,
    depth_or_array_layers: 1,
};
const MATERIAL: &str = "
@group(0) @binding(5) var<storage,read> colours: array<vec4f>;
fn surface(hit: RayIntersection, p: vec3f, incoming: vec3f) -> Surface {
    return Surface(vec3f(-1.,0.,0.),colours[hit.instance_custom_data].rgb);
}
fn mask(dice: f32) -> u32 { return 255u; }
";

fn card() -> Option<(Device, Queue)> {
    let instance = Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
    if !adapter
        .features()
        .contains(Features::EXPERIMENTAL_RAY_QUERY)
    {
        return None;
    }
    Some(
        pollster::block_on(adapter.request_device(&DeviceDescriptor {
            required_features: Features::EXPERIMENTAL_RAY_QUERY,
            experimental_features: oxel_experimental::ray_query_opt_in(),
            required_limits:
                Limits::default().using_minimum_supported_acceleration_structure_values(),
            ..Default::default()
        }))
        .expect("open the ray adapter"),
    )
}

fn wall(device: &Device, cmd: &mut CommandEncoder) -> Tlas {
    let vertices = device.create_buffer_init(&util::BufferInitDescriptor {
        label: None,
        usage: BufferUsages::BLAS_INPUT,
        contents: bytemuck::cast_slice(&[
            [1.1_f32, 0., -4.],
            [1.1, 4., -4.],
            [1.1, 4., 4.],
            [1.1, 0., -4.],
            [1.1, 4., 4.],
            [1.1, 0., 4.],
        ]),
    });
    let size = BlasTriangleGeometrySizeDescriptor {
        vertex_format: VertexFormat::Float32x3,
        vertex_count: 6,
        index_format: None,
        index_count: None,
        flags: AccelerationStructureGeometryFlags::OPAQUE,
    };
    let blas = device.create_blas(
        &CreateBlasDescriptor {
            label: None,
            flags: AccelerationStructureFlags::empty(),
            update_mode: AccelerationStructureUpdateMode::Build,
        },
        BlasGeometrySizeDescriptors::Triangles {
            descriptors: vec![size.clone()],
        },
    );
    let mut tlas = device.create_tlas(&CreateTlasDescriptor {
        label: None,
        flags: AccelerationStructureFlags::empty(),
        update_mode: AccelerationStructureUpdateMode::Build,
        max_instances: 1,
    });
    tlas[0] = Some(TlasInstance::new(
        &blas,
        [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
        0,
        255,
    ));
    let build = BlasBuildEntry {
        blas: &blas,
        geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
            size: &size,
            vertex_buffer: &vertices,
            first_vertex: 0,
            vertex_stride: 12,
            index_buffer: None,
            first_index: None,
            transform_buffer: None,
            transform_buffer_offset: None,
        }]),
    };
    cmd.build_acceleration_structures([&build], [&tlas]);
    tlas
}

fn draw(
    device: &Device,
    queue: &Queue,
    bounce: &Bounce,
    output: &Texture,
    view: &View,
) -> Vec<[f32; 3]> {
    render(device, queue, output, |pass| bounce.draw(queue, pass, view))
}

fn render(
    device: &Device,
    queue: &Queue,
    output: &Texture,
    record: impl FnOnce(&mut RenderPass<'_>),
) -> Vec<[f32; 3]> {
    let mut cmd = device.create_command_encoder(&Default::default());
    let attachment = RenderPassColorAttachment {
        view: &output.create_view(&Default::default()),
        depth_slice: None,
        resolve_target: None,
        ops: Operations {
            load: LoadOp::Clear(Color::BLACK),
            store: StoreOp::Store,
        },
    };
    {
        let mut pass = cmd.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(attachment)],
            ..Default::default()
        });
        record(&mut pass);
    }
    read(device, queue, cmd, output)
}

fn read(
    device: &Device,
    queue: &Queue,
    mut cmd: CommandEncoder,
    output: &Texture,
) -> Vec<[f32; 3]> {
    let buffer = device.create_buffer(&BufferDescriptor {
        label: None,
        size: 256,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    cmd.copy_texture_to_buffer(
        output.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout::default(),
        },
        SIZE,
    );
    queue.submit([cmd.finish()]);
    buffer
        .slice(..)
        .map_async(MapMode::Read, |r| r.expect("read colours"));
    device
        .poll(PollType::wait_indefinitely())
        .expect("complete the bounce");
    buffer
        .slice(..)
        .get_mapped_range()
        .expect("one row")
        .as_chunks::<8>()
        .0
        .iter()
        .map(|p| {
            std::array::from_fn(|i| half::f16::from_le_bytes([p[2 * i], p[2 * i + 1]]).to_f32())
        })
        .collect()
}

#[test]
fn only_the_near_side_picks_up_strong_red_light() {
    let Some((device, queue)) = card() else {
        eprintln!("No ray adapter. Skipping the wall.");
        return;
    };
    let mut cmd = device.create_command_encoder(&Default::default());
    let mut tlas = wall(&device, &mut cmd);
    let target = |format, sample_count| {
        device.create_texture(&TextureDescriptor {
            label: None,
            size: SIZE,
            mip_level_count: 1,
            sample_count,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING
                | TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    };
    let texture = |format| target(format, 1);
    let depth = texture(TextureFormat::Depth32Float).create_view(&Default::default());
    let output = texture(TextureFormat::Rgba16Float);
    let [normals, albedo] = std::array::from_fn(|_| {
        texture(TextureFormat::Rgba16Float).create_view(&Default::default())
    });
    let colours = [
        (
            &normals,
            Color {
                r: 0.,
                g: 1.,
                b: 0.,
                a: 0.5,
            },
        ),
        (&albedo, Color::WHITE),
    ]
    .map(|(view, c)| {
        Some(RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: LoadOp::Clear(c),
                store: StoreOp::Store,
            },
        })
    });
    drop(cmd.begin_render_pass(&RenderPassDescriptor {
        color_attachments: &colours,
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view: &depth,
            depth_ops: Some(Operations {
                load: LoadOp::Clear(0.5),
                store: StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    }));
    queue.submit([cmd.finish()]);
    let materials = device.create_buffer_init(&util::BufferInitDescriptor {
        label: None,
        usage: BufferUsages::STORAGE,
        contents: bytemuck::cast_slice(&[1_f32, 0., 0., 1.]),
    });
    let bounce = Bounce::new(
        &device,
        Scene {
            instances: &tlas,
            materials: &materials,
            depth: &depth,
            normals: &normals,
            albedo: &albedo,
        },
        MATERIAL,
        oxel_path::Lighting::Diffuse,
    );
    let mut view = View {
        clip: [
            [1., 0., 0., 0.],
            [0., 0., 1., 0.],
            [0., 1., 0., 0.],
            [0., 0., 0.5, 1.],
        ],
        inverse: [
            [1., 0., 0., 0.],
            [0., 0., 1., 0.],
            [0., 1., 0., 0.],
            [0., -0.5, 0., 1.],
        ],
        eye: [0., 2., 0.],
        reach: 10.,
        sun: [-0.8, 0.6, 0.],
        seed: 0,
        direct: [1.; 3],
        samples: 256,
        diffuse: [0.; 3],
        bias: 0.001,
    };
    let reference = draw(&device, &queue, &bounce, &output, &view);
    view.samples = 4096;
    let many = draw(&device, &queue, &bounce, &output, &view);
    // The safety ceiling must bound both work and the divisor.
    view.samples = 8192;
    assert_eq!(draw(&device, &queue, &bounce, &output, &view), many);
    let error = reference
        .iter()
        .zip(many)
        .map(|(a, b)| (a[0] - b[0]).abs())
        .sum::<f32>()
        / 32.;
    eprintln!(
        "far {:?} near {:?} mean error {error}",
        reference[0], reference[31]
    );
    assert!(error < 0.008);
    assert!(reference[31][0] > reference[0][0] + 0.035);
    assert!(
        reference
            .iter()
            .all(|p| (p[1] - 0.6 / std::f32::consts::PI).abs() < 0.001 && p[1] == p[2])
    );
    // Reuse the binding. The very next picture must have no reflected red.
    tlas[0].as_mut().expect("wall").transform[3] = 20.;
    let mut cmd = device.create_command_encoder(&Default::default());
    cmd.build_acceleration_structures([], [&tlas]);
    queue.submit([cmd.finish()]);
    view.samples = 1;
    assert!(
        draw(&device, &queue, &bounce, &output, &view)
            .iter()
            .all(|p| p[0] == p[1] && p[1] > 0.)
    );
    view.direct = [0.; 3];
    assert!(
        draw(&device, &queue, &bounce, &output, &view)
            .iter()
            .all(|p| *p == [0.; 3])
    );

    let indirect = Bounce::new(
        &device,
        Scene {
            instances: &tlas,
            materials: &materials,
            depth: &depth,
            normals: &normals,
            albedo: &albedo,
        },
        MATERIAL,
        oxel_path::Lighting::Indirect,
    );
    // The sun belongs to the raster pass. Half the sky goes into this one.
    view.direct = [4.; 3];
    view.diffuse = [std::f32::consts::PI; 3];
    assert!(
        draw(&device, &queue, &indirect, &output, &view)
            .iter()
            .all(|p| (p[0] - 0.5).abs() < 0.001)
    );
    // A single row also exercises the bottom partial tile on every rotation.
    let motion = texture(TextureFormat::Rg16Float).create_view(&Default::default());
    let paint = oxel_path::Surfaces::new(&device);
    let covered = |format| target(format, 4).create_view(&Default::default());
    let mut history = Bounce::guided(
        &device,
        Scene {
            instances: &tlas,
            materials: &materials,
            depth: &depth,
            normals: &normals,
            albedo: &albedo,
        },
        MATERIAL,
        oxel_path::Guides {
            motion: Some((&motion, [SIZE.width, SIZE.height])),
            paint: &paint,
            colour: &covered(TextureFormat::Rgba16Float),
            depth: &covered(TextureFormat::Depth32Float),
        },
    );
    let mut sample = |scale, previous| {
        let mut light = view;
        if let Some(scale) = scale {
            light.diffuse = [scale * std::f32::consts::PI; 3];
        } else {
            light.samples = 0;
        }
        render(&device, &queue, &output, |pass| {
            history.frame(
                &queue,
                pass,
                light,
                oxel_path::Motion {
                    previous,
                    jitter: [0.; 2],
                    render_per_output: [1.; 2],
                },
            );
        })
    };
    let same = Some(view.clip);
    assert!(
        sample(Some(1.), None)
            .iter()
            .all(|p| (p[0] - 0.5).abs() < 0.001)
    );
    for _ in 0..4 {
        assert!(
            sample(Some(0.94), same)
                .iter()
                .all(|p| p[0] > 0.471 && p[0] < 0.5)
        );
    }
    // No draw wrote the other slot. Never revive its older contents.
    sample(None, same);
    assert!(
        sample(Some(1.), same)
            .iter()
            .all(|p| (p[0] - 0.5).abs() < 0.001)
    );
    // An incompatible depth, a cut and a light switch all discard the past.
    let mut far = view.clip;
    far[3][3] = 2.;
    for prev in [Some(far), None] {
        assert!(
            sample(Some(1.), prev)
                .iter()
                .all(|p| (p[0] - 0.5).abs() < 0.001)
        );
        sample(Some(0.94), same);
    }
    assert!(sample(Some(0.), same).iter().all(|p| *p == [0.; 3]));
    // The wall has moved out of range. Every continuation now sees
    // uniform sky. A different actor or previous vertex depth must reject
    // old illumination even with exactly zero screen-space velocity.
    let spare = texture(TextureFormat::Rgba16Float).create_view(&Default::default());
    let mut filtered = Bounce::filtered(
        &device,
        Scene {
            instances: &tlas,
            materials: &materials,
            depth: &depth,
            normals: &normals,
            albedo: &albedo,
        },
        MATERIAL,
        oxel_path::Guides {
            motion: Some((&motion, [SIZE.width, SIZE.height])),
            paint: &paint,
            colour: &covered(TextureFormat::Rgba16Float),
            depth: &covered(TextureFormat::Depth32Float),
        },
        &spare,
    );
    let mut estimate = |strength: f32, z: f64, actor: f64, reach: f32, jitter: f32| {
        let mut cmd = device.create_command_encoder(&Default::default());
        let guide = filtered.filter().unwrap().geometry();
        fn clear(view: &TextureView, c: Color) -> Option<RenderPassColorAttachment<'_>> {
            Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(c),
                    store: StoreOp::Store,
                },
            })
        }
        drop(cmd.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[clear(
                guide,
                Color {
                    r: 0.,
                    g: 1.,
                    b: z,
                    a: actor + 0.25,
                },
            )],
            ..Default::default()
        }));
        let colour = output.create_view(&Default::default());
        drop(cmd.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[clear(&colour, Color::BLACK)],
            ..Default::default()
        }));
        let mut pass = filtered.filter().unwrap().begin(&mut cmd, &colour, None);
        let mut sky = view;
        sky.reach = reach;
        sky.diffuse = [strength * std::f32::consts::PI; 3];
        filtered.frame(
            &queue,
            &mut pass,
            sky,
            oxel_path::Motion {
                previous: same,
                jitter: [jitter, 0.],
                render_per_output: [1.; 2],
            },
        );
        drop(pass);
        for step in filtered.filter().unwrap().stages(&colour) {
            step.draw(&mut cmd, None);
        }
        read(&device, &queue, cmd, &output)
    };
    for (strength, z, actor, expected) in [
        (1., 0.5, 11., 0.5),
        (0.94, 0.5, 11., 0.485),
        (1., 0.25, 11., 0.5),
        (0.94, 0.5, 12., 0.47),
        (1., 0., 12., 0.5),
        (0., 0.5, 12., 0.),
    ] {
        for rgb in estimate(strength, z, actor, view.reach, 0.) {
            assert!(
                rgb.iter().all(|v| (v - expected).abs() < 0.001),
                "{rgb:?} vs {expected}"
            );
        }
    }
    // A subpixel shift samples both old texels. Even at the border
    // their surviving weights renormalize to the same uniform light.
    estimate(1., 0.5, 11., view.reach, 0.);
    for rgb in estimate(0.94, 0.5, 11., view.reach, 0.375) {
        assert!((rgb[0] - 0.485).abs() < 0.001);
    }
    assert!(
        estimate(1., 0.5, 11., 0.1, 0.)
            .iter()
            .all(|rgb| *rgb == [0.; 3])
    );
    for rgb in estimate(0.94, 0.5, 11., view.reach, 0.) {
        assert!((rgb[0] - 0.47).abs() < 0.001);
    }
    view.samples = 0;
    assert!(
        draw(&device, &queue, &indirect, &output, &view)
            .iter()
            .all(|p| *p == [0.; 3])
    );
    // Bring the red wall back. It cannot return green light. A lamp
    // behind it casts no green, while the wall beyond a lamp is irrelevant.
    tlas[0].as_mut().expect("wall").transform[3] = 0.;
    let mut cmd = device.create_command_encoder(&Default::default());
    cmd.build_acceleration_structures([], [&tlas]);
    queue.submit([cmd.finish()]);
    let mut combined = Bounce::combined(
        &device,
        Scene {
            instances: &tlas,
            materials: &materials,
            depth: &depth,
            normals: &normals,
            albedo: &albedo,
        },
        MATERIAL,
        oxel_path::Guides {
            motion: Some((&motion, [SIZE.width, SIZE.height])),
            paint: &paint,
            colour: &covered(TextureFormat::Rgba16Float),
            depth: &covered(TextureFormat::Depth32Float),
        },
        Some(&spare),
        None,
    );
    let mut light = |lamps: &[oxel_path::Emitter], sun: f32| {
        let mut cmd = device.create_command_encoder(&Default::default());
        let colour = output.create_view(&Default::default());
        let guide = combined.filter().unwrap().geometry();
        let tag = half::f16::from_bits(1024 + 2047).to_f64();
        let clear = [
            (&colour, Color::BLACK),
            (
                guide,
                Color {
                    r: 0.,
                    g: 1.,
                    b: 0.5,
                    a: tag,
                },
            ),
        ]
        .map(|(view, c)| {
            Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(c),
                    store: StoreOp::Store,
                },
            })
        });
        drop(cmd.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &clear,
            ..Default::default()
        }));
        let mut sources = oxel_path::Sources {
            count: lamps.len() as u32,
            clear: 1.,
            ..Default::default()
        };
        sources.lights[..lamps.len()].copy_from_slice(lamps);
        combined.illuminate(sources);
        let mut pass = combined.filter().unwrap().begin(&mut cmd, &colour, None);
        combined.frame(
            &queue,
            &mut pass,
            View {
                samples: 1,
                sun: [0., 1., 0.],
                direct: [sun; 3],
                diffuse: [0.; 3],
                ..view
            },
            oxel_path::Motion {
                previous: same,
                jitter: [0.; 2],
                render_per_output: [1.; 2],
            },
        );
        drop(pass);
        for step in combined.filter().unwrap().stages(&colour) {
            step.draw(&mut cmd, None);
        }
        read(&device, &queue, cmd, &output)
    };
    let mut lamp = oxel_path::Emitter {
        position: [2., 1., 0., 8.],
        intensity: [0., std::f32::consts::PI, 0., 0.01],
        aim: [0., 0., 0., -2.],
    };
    assert!(light(&[lamp], 0.).iter().all(|p| p[1] == 0.));
    lamp.position[0] = 0.;
    let one = light(&[lamp], 0.);
    assert!((one[16][1] - 1.).abs() < 0.01);
    for _ in 0..8 {
        let two = light(&[lamp, lamp], 0.);
        for (a, b) in one.iter().zip(two) {
            assert!((a[1] * 2. - b[1]).abs() < 0.003, "{a:?} vs {b:?}");
        }
    }
    // Nearby bright lobes on opposite sides of a blocker cannot be
    // represented by just one visibility sample. The second is hidden.
    let mut broad = lamp;
    broad.intensity[3] = 0.25;
    let mut hidden = broad;
    hidden.position[0] = 2.;
    let visible = light(&[broad], 0.);
    for _ in 0..4 {
        for (a, b) in visible.iter().zip(light(&[broad, hidden], 0.)) {
            assert!((a[1] - b[1]).abs() < 0.002, "blocked lobe: {a:?} vs {b:?}");
        }
    }
    lamp.aim = [0., 1., 0., 0.9];
    assert!(light(&[lamp], 0.).iter().all(|p| p[1] == 0.));
    assert!(
        light(&[], std::f32::consts::PI)
            .iter()
            .all(|p| (p[1] - 1.).abs() < 0.001)
    );
    assert!(light(&[], 0.).iter().all(|p| *p == [0.; 3]));
}

/// An eight-metre tile with a dry strip, a sloping wave, and a flat
/// second chart two metres lower. Both kinds of ray use this function.
#[test]
fn water_uses_the_current_height_and_stops_at_the_bank() {
    let Some((device, queue)) = card() else {
        return;
    };
    let desc = TextureDescriptor {
        label: None,
        size: SIZE,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba16Float,
        usage: TextureUsages::COPY_SRC | TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    };
    let output = device.create_texture(&desc);
    let mut values = [[0_f32; 4]; 128];
    for (i, value) in values.iter_mut().enumerate() {
        let x = i % 8;
        value[0] = if i < 64 { x as f32 * 0.25 } else { -1. };
        if x == 1 {
            value[3] = -1.;
        }
    }
    let chart = device.create_texture_with_data(
        &queue,
        &TextureDescriptor {
            size: Extent3d {
                width: 8,
                height: 8,
                depth_or_array_layers: 2,
            },
            usage: TextureUsages::TEXTURE_BINDING,
            format: TextureFormat::Rgba32Float,
            ..desc
        },
        util::TextureDataOrder::LayerMajor,
        bytemuck::cast_slice(&values),
    );
    let source = "
    @group(0) @binding(0) var chart:texture_2d_array<f32>;
    @vertex fn triangle(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
        return vec4f(vec2f(f32(i&1u),f32(i>>1u))*4.-1.,0.,1.);
    }
    @fragment fn check(@builtin(position) at:vec4f)->@location(0) vec4f {
        let x=u32(at.x);
        let p=vec3f(select(at.x,4.5,x==0u),10.,4.);
        let pools=array<vec4f,2>(vec4f(0.,0.,0.125,6.),vec4f(0.,0.,0.0625,6.));
        // Cross a texel boundary while refining the tilted surface.
        let oblique=x==20u;
        let start=select(p,vec3f(2.25,10.,4.),oblique);
        let way=select(vec3f(0.,-1.,0.),vec3f(0.6,-0.8,0.),oblique);
        let hit=water_hit(chart,pools,start,way,select(8.,2.,x==0u));
        return vec4f(hit.w,hit.xy,1.);
    }";
    let module = device.create_shader_module(ShaderModuleDescriptor {
        label: None,
        source: ShaderSource::Wgsl([oxel_path::RAY_WATER, source].concat().into()),
    });
    let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: VertexState {
            module: &module,
            entry_point: None,
            buffers: &[],
            compilation_options: Default::default(),
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(FragmentState {
            module: &module,
            entry_point: None,
            targets: &[Some(desc.format.into())],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    });
    let group = device.create_bind_group(&BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[BindGroupEntry {
            binding: 0,
            resource: BindingResource::TextureView(&chart.create_view(&Default::default())),
        }],
    });
    let hits = render(&device, &queue, &output, |pass| {
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    });
    assert_eq!(hits[0], [0.; 3], "a nearer solid wins");
    assert_eq!(hits[1], [0.; 3], "dry land");
    let [distance, nx, ny] = hits[4];
    assert_eq!(distance, 3.);
    assert!((nx / ny + 0.25).abs() < 0.001);
    assert_eq!(hits[10], [5., 0., 1.], "outer chart");
    assert_eq!(hits[19], [0.; 3], "beyond both charts");
    assert_eq!(hits[20][0], 3.75, "oblique ray meets the slope at x=4.5");
}
