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
    let size = output.size();
    let row = (8 * size.width).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&BufferDescriptor {
        label: None,
        size: u64::from(row * size.height),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    cmd.copy_texture_to_buffer(
        output.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        size,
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
        .expect("the picture")
        .chunks(row as usize)
        .flat_map(|line| line[..8 * size.width as usize].as_chunks::<8>().0)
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
    // Isolate the shore reflection from the rest of the tracer.
    const INV_PI=0.318309886;
    struct Sky {pools:array<vec4f,2>,sky_scale:vec4f,sky_across:vec4f}
    struct Eye {sources:Sky,diffuse:vec3f,bias:f32}
    var<private> view:Eye;
    fn sky_light(way:vec3f)->vec3f {return vec3f(0.,0.,1.);}
    fn open(p:vec3f,way:vec3f,what:u32)->bool {return true;}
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
        if x>=21u && x<=23u {
            view.sources.pools=pools;
            view.sources.sky_across.w=1.;
            view.sources.sky_scale.w=f32(x-21u)*0.5;
            view.diffuse=vec3f(1./INV_PI,0.,0.);
            return across_water(vec3f(4.5,10.,4.),way,8.,0u);
        }
        if x==24u || x==25u {
            // The trial is in front of both solids. The corrected
            // crossing at 10.03 m is behind only the first.
            let q=vec3f(4.5,8.003,-5.5);
            let ray=vec3f(0.,-0.1,sqrt(0.99));
            let hit=water_hit_from(heights,pools,q,ray,select(10.02,10.04,x==25u),10.);
            return vec4f(hit.w,hit.xy,1.);
        }
        if x==26u || x==27u {
            // The two wet cells send the correction back and forth
            // across x=4. The ray passes that edge at t=3.875.
            let q=vec3f(1.675,10.,4.);
            let ray=vec3f(0.6,-0.8,0.);
            let hit=water_hit_from(heights,pools,q,ray,select(8.,3.8,x==27u),4.);
            return vec4f(hit.w,hit.xy,1.);
        }
        let hit=water_hit(heights,pools,start,way,select(8.,2.,x==0u));
        return vec4f(hit.w,hit.xy,1.);
    }";
    let module = device.create_shader_module(ShaderModuleDescriptor {
        label: None,
        source: ShaderSource::Wgsl(
            [
                oxel_path::RAY_WATER,
                include_str!("../src/shore.wgsl"),
                source,
            ]
            .concat()
            .into(),
        ),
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
            binding: 16,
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
    assert_eq!(hits[21], [1., 0., 0.], "above the clouds");
    assert_eq!(hits[22], [0.5, 0., 0.5], "halfway through the layer");
    assert_eq!(hits[23], [0., 0., 1.], "below the clouds");
    assert_eq!(hits[24], [0.; 3], "the corrected wave is behind the solid");
    // The readback has half precision. Both adjacent halves lie between the solids.
    assert!(
        hits[25][0] > 10.02 && hits[25][0] < 10.04,
        "the wave is in front"
    );
    assert_eq!(hits[26][0], 3.875, "two wet neighbours meet at their edge");
    assert_eq!(hits[27], [0.; 3], "the solid precedes the edge");
}

/// A cutout canopy with 10% pinhole gaps beside an opaque solid roof:
/// 1) Crown-shaded pixels settle to smooth ~10% sun with tiny temporal variance and no bright spikes.
/// 2) The hard solid roof edge stays 1-pixel crisp (no blur across solid shadows).
/// 3) Moving the canopy out of the way recovers >90% sun within 2 frames (no wind smearing).
#[test]
fn crown_shadows_settle_without_blurring_solids_or_smearing_motion() {
    let Some((device, queue)) = card() else {
        return;
    };
    const W: u32 = 32;
    const H: u32 = 16;
    let extent = Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let mut paint = oxel_path::Surfaces::new(&device);
    let span = paint.reserve(2, true, false).expect("cutout span");
    // 64x64 fine leaf cutout: 10% transparent gaps, 90% opaque leaves (gaps smaller than sun disc).
    let mut texels = vec![[128u8, 128, 128, 255]; 64 * 64 * 2];
    for y in 0..64usize {
        for x in 0..64usize {
            if (x * 7 + y * 13) % 10 == 0 {
                texels[y * 64 + x] = [0, 0, 0, 0];
            }
        }
    }
    let leaves = device
        .create_texture_with_data(
            &queue,
            &TextureDescriptor {
                label: None,
                size: Extent3d {
                    width: 64,
                    height: 64,
                    depth_or_array_layers: 2,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(&texels),
        )
        .create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        });
    let dummy_coats = device.create_buffer(&BufferDescriptor {
        label: None,
        size: 96,
        usage: BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    paint.foliage(&device, &dummy_coats, &leaves);
    let mut cmd = device.create_command_encoder(&Default::default());
    paint.prepare(&device, &mut cmd);
    let pack_uv = |u: f32, v: f32| -> u32 {
        let a = half::f16::from_f32(u).to_bits() as u32;
        let b = half::f16::from_f32(v).to_bits() as u32;
        a | (b << 16)
    };
    let page1 = 1u32 << 24;
    let face0 = [
        0u32,
        page1,
        pack_uv(0., 0.),
        pack_uv(1., 0.),
        pack_uv(1., 1.),
    ];
    let face1 = [
        0u32,
        page1,
        pack_uv(0., 0.),
        pack_uv(1., 1.),
        pack_uv(0., 1.),
    ];
    let mut records = Vec::with_capacity(10);
    records.extend_from_slice(&face0);
    records.extend_from_slice(&face1);
    let offset_bytes = u64::from((span.key() & 0x1fffff) * 4) * 4;
    queue.write_buffer(&paint.faces, offset_bytes, bytemuck::cast_slice(&records));

    let make_blas = |verts: &[[f32; 3]], flags: AccelerationStructureGeometryFlags| {
        let vb = device.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            usage: BufferUsages::BLAS_INPUT,
            contents: bytemuck::cast_slice(verts),
        });
        let desc = BlasTriangleGeometrySizeDescriptor {
            vertex_format: VertexFormat::Float32x3,
            vertex_count: verts.len() as u32,
            index_format: None,
            index_count: None,
            flags,
        };
        let blas = device.create_blas(
            &CreateBlasDescriptor {
                label: None,
                flags: AccelerationStructureFlags::empty(),
                update_mode: AccelerationStructureUpdateMode::Build,
            },
            BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![desc.clone()],
            },
        );
        (blas, vb, desc)
    };
    // Left half [-1.0, 0.0]: cutout canopy at y = 1.0
    let (crown_blas, crown_vb, crown_desc) = make_blas(
        &[
            [-1.5_f32, 1., -1.5],
            [0., 1., -1.5],
            [0., 1., 1.5],
            [-1.5, 1., -1.5],
            [0., 1., 1.5],
            [-1.5, 1., 1.5],
        ],
        AccelerationStructureGeometryFlags::empty(),
    );
    // Right strip [0.375, 1.5]: solid opaque roof at y = 1.0 (sharp edge at x = 0.375 -> pixel x = 22)
    let (solid_blas, solid_vb, solid_desc) = make_blas(
        &[
            [0.375_f32, 1., -1.5],
            [1.5, 1., -1.5],
            [1.5, 1., 1.5],
            [0.375, 1., -1.5],
            [1.5, 1., 1.5],
            [0.375, 1., 1.5],
        ],
        AccelerationStructureGeometryFlags::OPAQUE,
    );
    let mut tlas = device.create_tlas(&CreateTlasDescriptor {
        label: None,
        flags: AccelerationStructureFlags::empty(),
        update_mode: AccelerationStructureUpdateMode::Build,
        max_instances: 2,
    });
    let identity = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.];
    tlas[0] = Some(TlasInstance::new(&crown_blas, identity, span.key(), 255));
    tlas[1] = Some(TlasInstance::new(&solid_blas, identity, 0, 255));
    let b0 = BlasBuildEntry {
        blas: &crown_blas,
        geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
            size: &crown_desc,
            vertex_buffer: &crown_vb,
            first_vertex: 0,
            vertex_stride: 12,
            index_buffer: None,
            first_index: None,
            transform_buffer: None,
            transform_buffer_offset: None,
        }]),
    };
    let b1 = BlasBuildEntry {
        blas: &solid_blas,
        geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
            size: &solid_desc,
            vertex_buffer: &solid_vb,
            first_vertex: 0,
            vertex_stride: 12,
            index_buffer: None,
            first_index: None,
            transform_buffer: None,
            transform_buffer_offset: None,
        }]),
    };
    cmd.build_acceleration_structures([&b0, &b1], [&tlas]);

    let make_tex = |format, sample_count| {
        device.create_texture(&TextureDescriptor {
            label: None,
            size: extent,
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
    let depth = make_tex(TextureFormat::Depth32Float, 1).create_view(&Default::default());
    let normals = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let albedo = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let motion = make_tex(TextureFormat::Rg32Float, 1).create_view(&Default::default());
    let spare = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let cov_c = make_tex(TextureFormat::Rgba16Float, 4).create_view(&Default::default());
    let cov_z = make_tex(TextureFormat::Depth32Float, 4).create_view(&Default::default());
    let output = make_tex(TextureFormat::Rgba16Float, 1);

    let clear_tex = |cmd: &mut CommandEncoder, view: &TextureView, c: Color| {
        drop(cmd.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(c),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
    };
    clear_tex(&mut cmd, &albedo, Color::WHITE);
    clear_tex(&mut cmd, &motion, Color::TRANSPARENT);
    drop(cmd.begin_render_pass(&RenderPassDescriptor {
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
        contents: bytemuck::cast_slice(&[0_f32; 4]),
    });
    let material = "
        @group(0) @binding(5) var<storage,read> colours: array<vec4f>;
        fn surface(hit:RayIntersection,p:vec3f,way:vec3f)->Surface {
            if hit.instance_custom_data==0u {return Surface(-way,colours[0].rgb);}
            return actor(hit,p,way);
        }
        fn mask(dice:f32)->u32 {return 255u;}
        ";
    let mut combined = Bounce::combined(
        &device,
        Scene {
            instances: &tlas,
            materials: &materials,
            depth: &depth,
            normals: &normals,
            albedo: &albedo,
        },
        material,
        oxel_path::Guides {
            motion: Some((&motion, [W, H])),
            paint: &paint,
            colour: &cov_c,
            depth: &cov_z,
        },
        Some(&spare),
        None,
    );
    let clip = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., 0.5, 0., 1.],
    ];
    let inverse = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., -0.5, 0., 1.],
    ];
    let base_view = View {
        clip,
        inverse,
        eye: [0., 2., 0.],
        reach: 16.,
        sun: [0., 1., 0.],
        seed: 0,
        direct: [std::f32::consts::PI; 3],
        samples: 1,
        diffuse: [0.; 3],
        bias: 0.01,
    };
    let read_2d = |mut cmd: CommandEncoder| -> Vec<f32> {
        let buf = device.create_buffer(&BufferDescriptor {
            label: None,
            size: u64::from(W * 8 * H),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        cmd.copy_texture_to_buffer(
            output.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buf,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(W * 8),
                    rows_per_image: Some(H),
                },
            },
            extent,
        );
        queue.submit([cmd.finish()]);
        buf.slice(..)
            .map_async(MapMode::Read, |r| r.expect("read shadow"));
        device.poll(PollType::wait_indefinitely()).expect("poll");
        buf.slice(..)
            .get_mapped_range()
            .expect("mapped")
            .as_chunks::<8>()
            .0
            .iter()
            .map(|p| half::f16::from_le_bytes([p[0], p[1]]).to_f32())
            .collect()
    };
    let run = |combined: &mut Bounce, radius: f32, view: View| -> Vec<f32> {
        let mut cmd = device.create_command_encoder(&Default::default());
        let colour = output.create_view(&Default::default());
        let guide = combined.filter().unwrap().geometry();
        let tag = half::f16::from_bits(1024 + 2047).to_f64();
        clear_tex(&mut cmd, &colour, Color::BLACK);
        clear_tex(
            &mut cmd,
            guide,
            Color {
                r: 0.,
                g: 1.,
                b: 0.5,
                a: tag,
            },
        );
        combined.illuminate(oxel_path::Sources {
            radius,
            clear: 1.,
            ..Default::default()
        });
        let mut pass = combined.filter().unwrap().begin(&mut cmd, &colour, None);
        combined.frame(
            &queue,
            &mut pass,
            view,
            oxel_path::Motion {
                previous: Some(clip),
                jitter: [0.; 2],
                render_per_output: [1.; 2],
            },
        );
        drop(pass);
        for stage in combined.filter().unwrap().stages(&colour) {
            stage.draw(&mut cmd, None);
        }
        read_2d(cmd)
    };

    let mut step_frame = |radius| run(&mut combined, radius, base_view);

    // 32 settled frames under sparse cutout canopy (radius=0.12 spreads sun rays across leaf gaps)
    let mut settled = Vec::new();
    for f in 0..32 {
        let img = step_frame(0.12);
        if f >= 16 {
            settled.push(img);
        }
    }
    // Interior of crown-shaded region: x in 4..12, y in 4..12
    let mut temporal_vars = Vec::new();
    let mut last_vals = Vec::new();
    for y in 4..12usize {
        for x in 4..12usize {
            let idx = y * W as usize + x;
            let series: Vec<f32> = settled.iter().map(|img| img[idx]).collect();
            let mean = series.iter().sum::<f32>() / series.len() as f32;
            let var =
                series.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / series.len() as f32;
            temporal_vars.push(var);
            last_vals.push(*series.last().unwrap());
        }
    }
    let avg_var = temporal_vars.iter().sum::<f32>() / temporal_vars.len() as f32;
    let avg_mean = last_vals.iter().sum::<f32>() / last_vals.len() as f32;
    let max_val = last_vals.iter().copied().fold(0.0_f32, f32::max);
    assert!(
        (0.02..0.25).contains(&avg_mean),
        "crown shadow mean should stay near ~0.10, got {avg_mean:.4}"
    );
    assert!(
        avg_var < 0.002,
        "crown shadow temporal variance must be < 0.002 (unfiltered ~0.045), got {avg_var:.5}"
    );
    assert!(
        max_val < 0.35,
        "no bright 1-pixel speckles (>0.35) under settled crown, got {max_val:.4}"
    );

    // Hard solid roof edge at x = 0.375 (pixel x = 21 sunlit vs x = 22 shaded) with sharp sun disc
    let sharp = step_frame(0.001);
    let mid = 8 * W as usize;
    assert!(
        sharp[mid + 21] > 0.98 && sharp[mid + 22] < 0.02,
        "solid shadow edge must stay 1-pixel hard: sunlit={:.4} shaded={:.4}",
        sharp[mid + 21],
        sharp[mid + 22]
    );

    // Move canopy away on next frame: newly sunlit deck must recover >0.90 within 2 frames (no smearing)
    tlas[0].as_mut().unwrap().transform[3] = 10.;
    let mut cmd = device.create_command_encoder(&Default::default());
    cmd.build_acceleration_structures([], [&tlas]);
    queue.submit([cmd.finish()]);
    let _ = step_frame(0.12);
    let after2 = step_frame(0.12);
    let mut recovered = 1.0_f32;
    for y in 4..12usize {
        for x in 4..12usize {
            recovered = recovered.min(after2[y * W as usize + x]);
        }
    }
    assert!(
        recovered > 0.90,
        "moving canopy must not smear: min recovered sun after 2 frames = {recovered:.4}"
    );

    // Put only the perforated sheet over a white receiver. With the receiver's
    // sun disabled, the only path from the sun is through the back of a leaf.
    tlas[0].as_mut().unwrap().transform = identity;
    tlas[1].as_mut().unwrap().transform[3] = 10.;
    let mut cmd = device.create_command_encoder(&Default::default());
    cmd.build_acceleration_structures([], [&tlas]);
    clear_tex(
        &mut cmd,
        &normals,
        Color {
            r: 0.,
            g: 1.,
            b: 0.,
            a: half::f16::from_bits(1024 + 63).to_f64(),
        },
    );
    queue.submit([cmd.finish()]);
    let mut sheet = Bounce::combined(
        &device,
        Scene {
            instances: &tlas,
            materials: &materials,
            depth: &depth,
            normals: &normals,
            albedo: &albedo,
        },
        material,
        oxel_path::Guides {
            motion: None,
            paint: &paint,
            colour: &cov_c,
            depth: &cov_z,
        },
        None,
        None,
    );
    let mut sample = |tag: i8, gain: f32, sun: bool| {
        for face in records.as_chunks_mut::<5>().0 {
            face[0] = u32::from_le_bytes([0, 129, 0, tag as u8]); // normal -Y
            face[1] = page1 | 0xffffff;
        }
        queue.write_buffer(&paint.faces, offset_bytes, bytemuck::cast_slice(&records));
        sheet.illuminate(oxel_path::Sources {
            clear: 1.,
            leaf_light: [gain, gain, gain, 1.],
            ..Default::default()
        });
        let unit = [std::f32::consts::PI; 3];
        let view = View {
            direct: if sun { unit } else { [0.; 3] },
            diffuse: if sun { [0.; 3] } else { unit },
            samples: 512,
            ..base_view
        };
        let row = draw(&device, &queue, &sheet, &output, &view);
        row.iter().map(|rgb| rgb[0]).sum::<f32>() / row.len() as f32
    };
    // The same cosine samples measure the solid angle the leaves occupy.
    let holes = sample(0, 0., false);
    let cover = 1. - holes;
    assert!(cover > 0.1);
    assert_eq!(sample(-64, 0., false), holes, "a leaf must keep its holes");
    assert_eq!(sample(0, 1., true), 0., "opaque sheet passed sunlight");
    let passed = sample(-64, 1., true) / cover;
    assert!((0.22..0.28).contains(&passed), "leaf transmission {passed}");
    let sky = (sample(-64, 1., false) - holes) / cover;
    assert!((0.22..0.28).contains(&sky), "sky through the leaf {sky}");
    // Half the incident energy is already reflected by this grey leaf.
    let limited = sample(-127, 3., true) / cover;
    assert!((0.47..0.53).contains(&limited), "leaf energy {limited}");

    // The same cutout, now entirely transparent and fourteen metres over
    // the receiver. Every UV points at the hole at (0, 0). A distance
    // threshold must not turn that hole into a dark leaf.
    for face in records.as_chunks_mut::<5>().0 {
        face[2..].fill(pack_uv(0., 0.));
    }
    queue.write_buffer(&paint.faces, offset_bytes, bytemuck::cast_slice(&records));
    tlas[0].as_mut().unwrap().transform = [64., 0., 0., 48., 0., 1., 0., 13., 0., 0., 64., 0.];
    tlas[1].as_mut().unwrap().transform[3] = 140.;
    let mut cmd = device.create_command_encoder(&Default::default());
    cmd.build_acceleration_structures([], [&tlas]);
    queue.submit([cmd.finish()]);
    combined.forget();
    let open = run(
        &mut combined,
        0.001,
        View {
            direct: [0.; 3],
            diffuse: [std::f32::consts::PI; 3],
            reach: 96.,
            ..base_view
        },
    );
    let sky = open.iter().sum::<f32>() / open.len() as f32;
    assert!(
        sky > 0.98,
        "distant holes in the crown returned {sky} of the sky"
    );
}

/// A solid railing under a dappled tree crown: pixels where one sun ray hits the solid railing
/// and another hits a leaf must keep solid priority (tag 0.5) so spatial crown passes cannot
/// brighten the railing shadow from sunlit neighbours.
#[test]
fn solid_railing_under_crown_stays_dark() {
    let Some((device, queue)) = card() else {
        return;
    };
    const W: u32 = 32;
    const H: u32 = 16;
    let extent = Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let mut paint = oxel_path::Surfaces::new(&device);
    let span = paint.reserve(2, true, false).expect("cutout span");
    // Canopy spans x in [-1.5, 1.5] (u in [0, 1]).
    // Over x in [-0.25, 0.22] (u in [0.417, 0.573]) leaves are solid so rays missing the railing
    // hit leaves (kind=2); outside that band leaves are sparse (~15%) so neighbours are bright
    // crown-tagged pixels (~0.85 sun).
    let mut texels = vec![[0u8, 0, 0, 0]; 64 * 64 * 2];
    for y in 0..64usize {
        for x in 0..64usize {
            let world_x = -1.5 + 3.0 * (x as f32 + 0.5) / 64.0;
            let dense_band = (-0.25..=0.22).contains(&world_x);
            let sparse_leaf = (x * 7 + y * 13) % 7 == 0;
            if dense_band || sparse_leaf {
                texels[y * 64 + x] = [0, 128, 0, 255];
            }
        }
    }
    let leaves = device
        .create_texture_with_data(
            &queue,
            &TextureDescriptor {
                label: None,
                size: Extent3d {
                    width: 64,
                    height: 64,
                    depth_or_array_layers: 2,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(&texels),
        )
        .create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        });
    let dummy_coats = device.create_buffer(&BufferDescriptor {
        label: None,
        size: 96,
        usage: BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    paint.foliage(&device, &dummy_coats, &leaves);
    let mut cmd = device.create_command_encoder(&Default::default());
    paint.prepare(&device, &mut cmd);
    let pack_uv = |u: f32, v: f32| -> u32 {
        let a = half::f16::from_f32(u).to_bits() as u32;
        let b = half::f16::from_f32(v).to_bits() as u32;
        a | (b << 16)
    };
    let page1 = 1u32 << 24;
    let records = [
        0u32,
        page1,
        pack_uv(0., 0.),
        pack_uv(1., 0.),
        pack_uv(1., 1.),
        0u32,
        page1,
        pack_uv(0., 0.),
        pack_uv(1., 1.),
        pack_uv(0., 1.),
    ];
    let offset_bytes = u64::from((span.key() & 0x1fffff) * 4) * 4;
    queue.write_buffer(&paint.faces, offset_bytes, bytemuck::cast_slice(&records));

    let make_blas = |verts: &[[f32; 3]], flags: AccelerationStructureGeometryFlags| {
        let vb = device.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            usage: BufferUsages::BLAS_INPUT,
            contents: bytemuck::cast_slice(verts),
        });
        let desc = BlasTriangleGeometrySizeDescriptor {
            vertex_format: VertexFormat::Float32x3,
            vertex_count: verts.len() as u32,
            index_format: None,
            index_count: None,
            flags,
        };
        let blas = device.create_blas(
            &CreateBlasDescriptor {
                label: None,
                flags: AccelerationStructureFlags::empty(),
                update_mode: AccelerationStructureUpdateMode::Build,
            },
            BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![desc.clone()],
            },
        );
        (blas, vb, desc)
    };
    // Cutout canopy at y = 1.5 across the whole scene.
    let (crown_blas, crown_vb, crown_desc) = make_blas(
        &[
            [-1.5_f32, 1.5, -1.5],
            [1.5, 1.5, -1.5],
            [1.5, 1.5, 1.5],
            [-1.5, 1.5, -1.5],
            [1.5, 1.5, 1.5],
            [-1.5, 1.5, 1.5],
        ],
        AccelerationStructureGeometryFlags::empty(),
    );
    // Solid railing at y = 1.0 covering x in [-0.25, 0.075]:
    // Pixel x = 16 (center +0.03125) with radius = 0.12 sends at least one ray into the railing
    // (arc > 222.5 deg) and frequently a second ray past +0.075 into the dense leaf band above.
    let (railing_blas, railing_vb, railing_desc) = make_blas(
        &[
            [-0.25_f32, 1., -1.5],
            [0.075, 1., -1.5],
            [0.075, 1., 1.5],
            [-0.25, 1., -1.5],
            [0.075, 1., 1.5],
            [-0.25, 1., 1.5],
        ],
        AccelerationStructureGeometryFlags::OPAQUE,
    );
    let mut tlas = device.create_tlas(&CreateTlasDescriptor {
        label: None,
        flags: AccelerationStructureFlags::empty(),
        update_mode: AccelerationStructureUpdateMode::Build,
        max_instances: 2,
    });
    let identity = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.];
    tlas[0] = Some(TlasInstance::new(&railing_blas, identity, 0, 255));
    tlas[1] = Some(TlasInstance::new(&crown_blas, identity, span.key(), 255));
    let b0 = BlasBuildEntry {
        blas: &crown_blas,
        geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
            size: &crown_desc,
            vertex_buffer: &crown_vb,
            first_vertex: 0,
            vertex_stride: 12,
            index_buffer: None,
            first_index: None,
            transform_buffer: None,
            transform_buffer_offset: None,
        }]),
    };
    let b1 = BlasBuildEntry {
        blas: &railing_blas,
        geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
            size: &railing_desc,
            vertex_buffer: &railing_vb,
            first_vertex: 0,
            vertex_stride: 12,
            index_buffer: None,
            first_index: None,
            transform_buffer: None,
            transform_buffer_offset: None,
        }]),
    };
    cmd.build_acceleration_structures([&b0, &b1], [&tlas]);

    let make_tex = |format, sample_count| {
        device.create_texture(&TextureDescriptor {
            label: None,
            size: extent,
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
    let depth = make_tex(TextureFormat::Depth32Float, 1).create_view(&Default::default());
    let normals = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let albedo = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let motion = make_tex(TextureFormat::Rg32Float, 1).create_view(&Default::default());
    let spare = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let cov_c = make_tex(TextureFormat::Rgba16Float, 4).create_view(&Default::default());
    let cov_z = make_tex(TextureFormat::Depth32Float, 4).create_view(&Default::default());
    let output = make_tex(TextureFormat::Rgba16Float, 1);

    let clear_tex = |cmd: &mut CommandEncoder, view: &TextureView, c: Color| {
        drop(cmd.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(c),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
    };
    clear_tex(&mut cmd, &albedo, Color::WHITE);
    clear_tex(&mut cmd, &motion, Color::TRANSPARENT);
    drop(cmd.begin_render_pass(&RenderPassDescriptor {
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
        contents: bytemuck::cast_slice(&[0_f32; 4]),
    });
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
            motion: Some((&motion, [W, H])),
            paint: &paint,
            colour: &cov_c,
            depth: &cov_z,
        },
        Some(&spare),
        None,
    );
    let clip = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., 0.5, 0., 1.],
    ];
    let inverse = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., -0.5, 0., 1.],
    ];
    let base_view = View {
        clip,
        inverse,
        eye: [0., 2., 0.],
        reach: 16.,
        sun: [0., 1., 0.],
        seed: 0,
        direct: [std::f32::consts::PI; 3],
        samples: 1,
        diffuse: [0.; 3],
        bias: 0.01,
    };
    let read_2d = |mut cmd: CommandEncoder| -> Vec<f32> {
        let buf = device.create_buffer(&BufferDescriptor {
            label: None,
            size: u64::from(W * 8 * H),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        cmd.copy_texture_to_buffer(
            output.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buf,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(W * 8),
                    rows_per_image: Some(H),
                },
            },
            extent,
        );
        queue.submit([cmd.finish()]);
        buf.slice(..)
            .map_async(MapMode::Read, |r| r.expect("read railing"));
        device.poll(PollType::wait_indefinitely()).expect("poll");
        buf.slice(..)
            .get_mapped_range()
            .expect("mapped")
            .as_chunks::<8>()
            .0
            .iter()
            .map(|p| half::f16::from_le_bytes([p[0], p[1]]).to_f32())
            .collect()
    };

    let mut worst_railing = 0.0_f32;
    let mut neighbour_mean = 0.0_f32;
    for _ in 0..8 {
        let mut cmd = device.create_command_encoder(&Default::default());
        let colour = output.create_view(&Default::default());
        let guide = combined.filter().unwrap().geometry();
        let tag = half::f16::from_bits(1024 + 2047).to_f64();
        clear_tex(&mut cmd, &colour, Color::BLACK);
        clear_tex(
            &mut cmd,
            guide,
            Color {
                r: 0.,
                g: 1.,
                b: 0.5,
                a: tag,
            },
        );
        combined.illuminate(oxel_path::Sources {
            radius: 0.12,
            clear: 1.,
            ..Default::default()
        });
        let mut pass = combined.filter().unwrap().begin(&mut cmd, &colour, None);
        combined.frame(
            &queue,
            &mut pass,
            base_view,
            oxel_path::Motion {
                previous: Some(clip),
                jitter: [0.; 2],
                render_per_output: [1.; 2],
            },
        );
        drop(pass);
        for stage in combined.filter().unwrap().stages(&colour) {
            stage.draw(&mut cmd, None);
        }
        let img = read_2d(cmd);
        let mut n_sum = 0.0_f32;
        for y in 2..14usize {
            worst_railing = worst_railing.max(img[y * W as usize + 16]);
            n_sum += img[y * W as usize + 18];
        }
        neighbour_mean = n_sum / 12.0;
    }
    assert!(
        neighbour_mean > 0.3,
        "sunlit crown neighbour must be bright so spatial bleed would show, got {neighbour_mean:.4}"
    );
    assert!(
        worst_railing < 0.005,
        "solid railing under crown must not brighten from sunlit neighbours, got {worst_railing:.4}"
    );
}

#[test]
fn half_res_indirect_preserves_contact_shade_and_hard_shadows() {
    let Some((device, queue)) = card() else {
        return;
    };
    // Odd dimensions exercise non-multiple-of-2 clamping and both rep_pixel parities.
    const W: u32 = 33;
    const H: u32 = 17;
    const ROW_BYTES: u32 = (W * 8).div_ceil(256) * 256;
    let extent = Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let mut paint = oxel_path::Surfaces::new(&device);
    let mut cmd = device.create_command_encoder(&Default::default());
    paint.prepare(&device, &mut cmd);

    // Low dark shelf covering x in [0.0, 1.5] at y = 0.08 (tight contact shade under truck/tyre)
    // and casting a sharp 1-pixel direct sun shadow edge at x = 0.0 (pixel x = 15 lit vs x = 16 dark).
    let verts: [[f32; 3]; 6] = [
        [0., 0.08, -1.5],
        [1.5, 0.08, -1.5],
        [1.5, 0.08, 1.5],
        [0., 0.08, -1.5],
        [1.5, 0.08, 1.5],
        [0., 0.08, 1.5],
    ];
    let vb = device.create_buffer_init(&util::BufferInitDescriptor {
        label: None,
        usage: BufferUsages::BLAS_INPUT,
        contents: bytemuck::cast_slice(&verts),
    });
    let desc = BlasTriangleGeometrySizeDescriptor {
        vertex_format: VertexFormat::Float32x3,
        vertex_count: verts.len() as u32,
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
            descriptors: vec![desc.clone()],
        },
    );
    let mut tlas = device.create_tlas(&CreateTlasDescriptor {
        label: None,
        flags: AccelerationStructureFlags::empty(),
        update_mode: AccelerationStructureUpdateMode::Build,
        max_instances: 1,
    });
    let identity = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.];
    tlas[0] = Some(TlasInstance::new(&blas, identity, 0, 255));
    let entry = BlasBuildEntry {
        blas: &blas,
        geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
            size: &desc,
            vertex_buffer: &vb,
            first_vertex: 0,
            vertex_stride: 12,
            index_buffer: None,
            first_index: None,
            transform_buffer: None,
            transform_buffer_offset: None,
        }]),
    };
    cmd.build_acceleration_structures([&entry], [&tlas]);

    let make_tex = |format, sample_count| {
        device.create_texture(&TextureDescriptor {
            label: None,
            size: extent,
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
    let depth = make_tex(TextureFormat::Depth32Float, 1).create_view(&Default::default());
    let normals = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let albedo = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let motion = make_tex(TextureFormat::Rg32Float, 1).create_view(&Default::default());
    let spare = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let cov_c = make_tex(TextureFormat::Rgba16Float, 4).create_view(&Default::default());
    let cov_z = make_tex(TextureFormat::Depth32Float, 4).create_view(&Default::default());
    let output = make_tex(TextureFormat::Rgba16Float, 1);

    let clear_tex = |cmd: &mut CommandEncoder, view: &TextureView, c: Color| {
        drop(cmd.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(c),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
    };
    // The low four bits leave the sky open on a ground receiver.
    let white = Color {
        a: 2047. / 2048.,
        ..Color::WHITE
    };
    clear_tex(&mut cmd, &albedo, white);
    clear_tex(&mut cmd, &motion, Color::TRANSPARENT);
    drop(cmd.begin_render_pass(&RenderPassDescriptor {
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
        contents: bytemuck::cast_slice(&[0_f32; 4]),
    });
    let mut half_bounce = Bounce::combined_half(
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
            motion: Some((&motion, [W, H])),
            paint: &paint,
            colour: &cov_c,
            depth: &cov_z,
        },
        &spare,
        None,
    );
    assert!(half_bounce.half());
    let clip = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., 0.5, 0., 1.],
    ];
    let inverse = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., -0.5, 0., 1.],
    ];
    let run_frames = |bounce: &mut Bounce,
                      direct: f32,
                      diffuse: f32,
                      actor_depth: Option<f32>,
                      skies: Option<[&Buffer; 2]>|
     -> Vec<f32> {
        let mut last = Vec::new();
        for frame in 0..16 {
            let mut cmd = device.create_command_encoder(&Default::default());
            let colour = output.create_view(&Default::default());
            let guide = bounce.filter().unwrap().geometry();
            let tag = if actor_depth.is_some() {
                -half::f16::from_bits(1024 + 2047).to_f64()
            } else {
                // Ground slot 11, unit direct light, full diffuse share.
                half::f16::from_bits(1024 + 10 * 2048 + 18 * 64 + 63).to_f64()
            };
            clear_tex(&mut cmd, &colour, Color::BLACK);
            clear_tex(
                &mut cmd,
                guide,
                Color {
                    r: 0.,
                    g: 1.,
                    b: 0.5,
                    a: tag,
                },
            );
            if let Some(z) = actor_depth {
                // The four coverage samples carry a distinct raster colour. A depth
                // discontinuity can bring it in front of the ray-lit centre.
                clear_tex(
                    &mut cmd,
                    &cov_c,
                    Color {
                        r: 0.5,
                        g: 0.,
                        b: 0.,
                        a: 1.,
                    },
                );
                drop(cmd.begin_render_pass(&RenderPassDescriptor {
                    depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                        view: &cov_z,
                        depth_ops: Some(Operations {
                            load: LoadOp::Clear(z),
                            store: StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                }));
            }
            bounce.illuminate_sky(
                &mut cmd,
                oxel_path::Sources {
                    radius: 0.001,
                    clear: 1.,
                    ..Default::default()
                },
                skies.map(|pair| pair[usize::from(frame == 15)]),
            );
            let mut pass = bounce.filter().unwrap().begin(&mut cmd, &colour, None);
            bounce.frame(
                &queue,
                &mut pass,
                View {
                    clip,
                    inverse,
                    eye: [0., 2., 0.],
                    reach: 16.,
                    sun: [0., 1., 0.],
                    seed: 0,
                    direct: [direct; 3],
                    samples: 1,
                    diffuse: [diffuse; 3],
                    bias: 0.01,
                },
                oxel_path::Motion {
                    previous: Some(clip),
                    jitter: [0.; 2],
                    render_per_output: [1.; 2],
                },
            );
            drop(pass);
            for stage in bounce.filter().unwrap().stages(&colour) {
                stage.draw(&mut cmd, None);
            }
            let buf = device.create_buffer(&BufferDescriptor {
                label: None,
                size: u64::from(ROW_BYTES * H),
                usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            cmd.copy_texture_to_buffer(
                output.as_image_copy(),
                TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(ROW_BYTES),
                        rows_per_image: Some(H),
                    },
                },
                extent,
            );
            queue.submit([cmd.finish()]);
            buf.slice(..)
                .map_async(MapMode::Read, |r| r.expect("read half bounce"));
            device.poll(PollType::wait_indefinitely()).expect("poll");
            let mapped = buf.slice(..).get_mapped_range().expect("mapped");
            let mut pixels = Vec::with_capacity((W * H) as usize);
            for row in 0..H as usize {
                let start = row * ROW_BYTES as usize;
                let line = &mapped[start..start + (W as usize) * 8];
                for p in line.as_chunks::<8>().0 {
                    pixels.push(half::f16::from_le_bytes([p[0], p[1]]).to_f32());
                }
            }
            last = pixels;
        }
        last
    };

    // 1. Pure sky ambient (no direct sun): contact shade directly under the shelf stays dark,
    // while open floor stays bright on both even (y=8, hp.y=4) and odd (y=10, hp.y=5) half-res rows.
    let sky = run_frames(&mut half_bounce, 0., std::f32::consts::PI, None, None);
    for row in [8usize, 10usize] {
        let off = row * W as usize;
        assert!(
            sky[off + 8] > 0.70 && sky[off + 21] < 0.15,
            "half-res indirect row {row} must keep contact shade under overhang: open={:.4} under={:.4}",
            sky[off + 8],
            sky[off + 21]
        );
    }

    // 2. Direct sun only: hard solid edge at x = 0.0 (pixel 15 lit vs 17 dark; pixel 16 straddles 0)
    // stays sharp across both even and odd rows.
    half_bounce.forget();
    let sun = run_frames(&mut half_bounce, std::f32::consts::PI, 0., None, None);
    for row in [8usize, 10usize] {
        let off = row * W as usize;
        assert!(
            sun[off + 15] > 0.98 && sun[off + 17] < 0.02,
            "half-res mode row {row} must keep direct solid shadows hard: lit={:.4} dark={:.4}",
            sun[off + 15],
            sun[off + 17]
        );
    }

    // 3. Full MSAA seam (tag < 0, seam.a = 1.0): direct_light writes seam.rgb = 0.5 and
    // smooth_shadow -> finish propagates seam_a = 1.0 without adding indirect or sun light.
    half_bounce.forget();
    let seam = run_frames(
        &mut half_bounce,
        std::f32::consts::PI,
        std::f32::consts::PI,
        Some(0.8),
        None,
    );
    let mid = 8 * W as usize;
    assert!(
        (seam[mid + 8] - 0.5).abs() < 0.02,
        "full MSAA seam must keep exact seam colour (0.5) without double-lighting, got {:.4}",
        seam[mid + 8]
    );

    // A fold in cloth can put all the samples a millimetre or two ahead
    // of the centre at three metres. The same cloth still fills the pixel.
    half_bounce.forget();
    let fold = run_frames(
        &mut half_bounce,
        std::f32::consts::PI,
        0.,
        Some(0.5002),
        None,
    );
    assert!(
        fold[mid + 15] > 0.98 && fold[mid + 17] < 0.02,
        "a cloth fold replaced traced sun and shade with coverage colour: {} {}",
        fold[mid + 15],
        fold[mid + 17]
    );

    // The CPU estimate stays fixed. A change in the measured sky alone
    // must clear even a converged tile on the first frame of the darker sky.
    let measured = |energy: f32, age: f32| {
        let mut values = [[0_f32; 4]; 9];
        values[0] = [energy * std::f32::consts::PI; 4];
        values[5] = [1.; 4];
        values[8][3] = age;
        device.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            usage: BufferUsages::COPY_SRC,
            contents: bytemuck::cast_slice(&values),
        })
    };
    let bright = measured(1., 1.);
    let dark = measured(0.2, 2.);
    let cut = run_frames(
        &mut half_bounce,
        0.,
        std::f32::consts::PI,
        None,
        Some([&bright, &dark]),
    );
    let open = cut[mid + 8];
    assert!((0.13..=0.21).contains(&open), "first shaded frame {open}");
}

#[test]
fn odd_row_rail_does_not_leak_background_indirect_light() {
    let Some((device, queue)) = card() else {
        return;
    };
    const W: u32 = 17;
    const H: u32 = 15;
    const ROW_BYTES: u32 = (W * 8).div_ceil(256) * 256;
    let extent = Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let mut paint = oxel_path::Surfaces::new(&device);
    let mut cmd = device.create_command_encoder(&Default::default());
    paint.prepare(&device, &mut cmd);
    let tlas = device.create_tlas(&CreateTlasDescriptor {
        label: None,
        flags: AccelerationStructureFlags::empty(),
        update_mode: AccelerationStructureUpdateMode::Build,
        max_instances: 1,
    });
    cmd.build_acceleration_structures([], [&tlas]);

    let make_tex = |format, sample_count| {
        device.create_texture(&TextureDescriptor {
            label: None,
            size: extent,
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
    let depth = make_tex(TextureFormat::Depth32Float, 1).create_view(&Default::default());
    let normals = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let albedo = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let motion = make_tex(TextureFormat::Rg32Float, 1).create_view(&Default::default());
    let spare = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let cov_c = make_tex(TextureFormat::Rgba16Float, 4).create_view(&Default::default());
    let cov_z = make_tex(TextureFormat::Depth32Float, 4).create_view(&Default::default());
    let output = make_tex(TextureFormat::Rgba16Float, 1);

    let materials = device.create_buffer_init(&util::BufferInitDescriptor {
        label: None,
        usage: BufferUsages::STORAGE,
        contents: bytemuck::cast_slice(&[0_f32; 4]),
    });
    let scene = Scene {
        instances: &tlas,
        materials: &materials,
        depth: &depth,
        normals: &normals,
        albedo: &albedo,
    };
    let guides = oxel_path::Guides {
        motion: Some((&motion, [W, H])),
        paint: &paint,
        colour: &cov_c,
        depth: &cov_z,
    };
    let mut bounce = Bounce::combined_half(&device, scene, MATERIAL, guides, &spare, None);
    let bg_tag = half::f16::from_bits(1024 + 2047).to_f32();
    let rail_tag = half::f16::from_bits(2048 + 2047).to_f32();
    let gap_tag = half::f16::from_bits(1024 + 10 * 2048 + 63).to_f32();
    let [rail_z, bg_z] = [0.5, 0.05];
    let init_src = format!(
        "
        @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{
            return vec4f(vec2f(f32(i & 1u), f32(i >> 1u)) * 4. - 1., 0., 1.);
        }}
        struct Out {{ @location(0) geom: vec4f, @builtin(frag_depth) z: f32 }}
        @fragment fn fs(@builtin(position) xy: vec4f) -> Out {{
            if i32(xy.y) == 5 {{
                // Odd-row 1-px rail: owner 2, opposite normal (0,-1,0 -> oct (0,-1)), near z=0.5.
                return Out(vec4f(0., -1., {rail_z:?}, {rail_tag:?}), 0.5);
            }}
            // A pixel of ground in a gap between blades. The blades already
            // have their light and request no samples of the diffuse field.
            if all(vec2i(xy.xy) == vec2i(1,11)) {{
                return Out(vec4f(0., 1., {bg_z:?}, {gap_tag:?}), 0.05);
            }}
            if xy.x < 8. && xy.y >= 8. {{
                return Out(vec4f(0.), 0.1);
            }}
            // Far bright background: owner 1, up normal (0,1,0 -> oct (0,1)), far z=0.05.
            return Out(vec4f(0., 1., {bg_z:?}, {bg_tag:?}), 0.05);
        }}
        "
    );
    let init_mod = device.create_shader_module(ShaderModuleDescriptor {
        label: None,
        source: ShaderSource::Wgsl(init_src.into()),
    });
    let init_pipe = device.create_render_pipeline(&RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: VertexState {
            module: &init_mod,
            entry_point: Some("vs"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        primitive: Default::default(),
        depth_stencil: Some(DepthStencilState {
            format: TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(FragmentState {
            module: &init_mod,
            entry_point: Some("fs"),
            targets: &[Some(TextureFormat::Rgba16Float.into())],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    });

    let clear_tex = |cmd: &mut CommandEncoder, view: &TextureView, c: Color| {
        drop(cmd.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(c),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
    };
    let colour = output.create_view(&Default::default());
    let white = Color {
        a: 2047. / 2048.,
        ..Color::WHITE
    };
    clear_tex(&mut cmd, &albedo, white);
    clear_tex(&mut cmd, &motion, Color::TRANSPARENT);
    clear_tex(&mut cmd, &colour, Color::BLACK);
    {
        let guide = bounce.filter().expect("filtered").geometry();
        let mut p = cmd.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view: guide,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::TRANSPARENT),
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: &depth,
                depth_ops: Some(Operations {
                    load: LoadOp::Clear(0.),
                    store: StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        p.set_pipeline(&init_pipe);
        p.draw(0..3, 0..1);
    }
    let clip = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., 0.5, 0., 1.],
    ];
    let inverse = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., -0.5, 0., 1.],
    ];
    bounce.illuminate(oxel_path::Sources {
        radius: 0.001,
        clear: 1.,
        ..Default::default()
    });
    let mut pass = bounce
        .filter()
        .expect("filtered")
        .begin(&mut cmd, &colour, None);
    bounce.frame(
        &queue,
        &mut pass,
        View {
            clip,
            inverse,
            eye: [0., 2., 0.],
            reach: 16.,
            sun: [0., 1., 0.],
            seed: 0,
            direct: [0.; 3],
            samples: 1,
            diffuse: [4. * std::f32::consts::PI; 3],
            bias: 0.01,
        },
        oxel_path::Motion {
            previous: None,
            jitter: [0.; 2],
            render_per_output: [1.; 2],
        },
    );
    drop(pass);
    for stage in bounce.filter().expect("filtered").stages(&colour) {
        stage.draw(&mut cmd, None);
    }
    let buf = device.create_buffer(&BufferDescriptor {
        label: None,
        size: u64::from(ROW_BYTES * H),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    cmd.copy_texture_to_buffer(
        output.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buf,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(ROW_BYTES),
                rows_per_image: Some(H),
            },
        },
        extent,
    );
    queue.submit([cmd.finish()]);
    buf.slice(..)
        .map_async(MapMode::Read, |r| r.expect("read rail"));
    device.poll(PollType::wait_indefinitely()).expect("poll");
    let mapped = buf.slice(..).get_mapped_range().expect("mapped");
    let red_at = |x: usize, y: usize| {
        let start = y * ROW_BYTES as usize + x * 8;
        half::f16::from_le_bytes([mapped[start], mapped[start + 1]]).to_f32()
    };
    let bg = red_at(8, 4);
    let rail = red_at(8, 5);
    let gap = red_at(1, 11);
    assert!(
        (gap - 4.).abs() < 0.02,
        "ground in a gap lost its sky: {gap}"
    );
    assert!(
        bg > 1.0 && rail < 0.05,
        "odd-row rail must not leak bright background indirect light: bg={bg:.4} rail={rail:.4}"
    );
}

#[test]
fn half_res_reprojection_interpolates_staggered_rows_and_last_column() {
    let Some((device, queue)) = card() else {
        return;
    };
    // Odd width exercises both staggered half-res rows and the clamped last column (x = 16).
    const W: u32 = 17;
    const H: u32 = 16;
    const ROW_BYTES: u32 = (W * 8).div_ceil(256) * 256;
    let extent = Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let run_case = |roof_x_max: f32, target_px: [i32; 2], motion_px: [f32; 2]| -> f32 {
        let mut paint = oxel_path::Surfaces::new(&device);
        let mut cmd = device.create_command_encoder(&Default::default());
        paint.prepare(&device, &mut cmd);
        // Dark ceiling covering x <= roof_x_max at y = 0.004 so pixels left of the edge stay dark.
        let verts: [[f32; 3]; 6] = [
            [-2., 0.004, -2.],
            [roof_x_max, 0.004, -2.],
            [roof_x_max, 0.004, 2.],
            [-2., 0.004, -2.],
            [roof_x_max, 0.004, 2.],
            [-2., 0.004, 2.],
        ];
        let vb = device.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            usage: BufferUsages::BLAS_INPUT,
            contents: bytemuck::cast_slice(&verts),
        });
        let desc = BlasTriangleGeometrySizeDescriptor {
            vertex_format: VertexFormat::Float32x3,
            vertex_count: verts.len() as u32,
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
                descriptors: vec![desc.clone()],
            },
        );
        let mut tlas = device.create_tlas(&CreateTlasDescriptor {
            label: None,
            flags: AccelerationStructureFlags::empty(),
            update_mode: AccelerationStructureUpdateMode::Build,
            max_instances: 2,
        });
        let identity = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.];
        tlas[0] = Some(TlasInstance::new(&blas, identity, 0, 255));
        let entry = BlasBuildEntry {
            blas: &blas,
            geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
                size: &desc,
                vertex_buffer: &vb,
                first_vertex: 0,
                vertex_stride: 12,
                index_buffer: None,
                first_index: None,
                transform_buffer: None,
                transform_buffer_offset: None,
            }]),
        };
        cmd.build_acceleration_structures([&entry], [&tlas]);

        let make_tex = |format, sample_count| {
            device.create_texture(&TextureDescriptor {
                label: None,
                size: extent,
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
        let depth = make_tex(TextureFormat::Depth32Float, 1).create_view(&Default::default());
        let normals = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
        let albedo = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
        let motion = make_tex(TextureFormat::Rg32Float, 1).create_view(&Default::default());
        let spare = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
        let cov_c = make_tex(TextureFormat::Rgba16Float, 4).create_view(&Default::default());
        let cov_z = make_tex(TextureFormat::Depth32Float, 4).create_view(&Default::default());
        let output = make_tex(TextureFormat::Rgba16Float, 1);

        let clear_tex = |cmd: &mut CommandEncoder, view: &TextureView, c: Color| {
            drop(cmd.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(c),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            }));
        };
        clear_tex(&mut cmd, &albedo, Color::WHITE);
        drop(cmd.begin_render_pass(&RenderPassDescriptor {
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
            contents: bytemuck::cast_slice(&[0_f32; 4]),
        });
        let mut bounce = Bounce::combined_half(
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
                motion: Some((&motion, [W, H])),
                paint: &paint,
                colour: &cov_c,
                depth: &cov_z,
            },
            &spare,
            None,
        );
        let tag1 = half::f16::from_bits(1024 + 2047).to_f32();
        let tag2 = half::f16::from_bits(2048 + 2047).to_f32();
        let [tx, ty] = target_px;
        let iso_src = format!(
            "
            @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{
                return vec4f(vec2f(f32(i & 1u), f32(i >> 1u)) * 4. - 1., 0., 1.);
            }}
            @fragment fn fs(@builtin(position) xy: vec4f) -> @location(0) vec4f {{
                let p = vec2i(xy.xy);
                let tag = select({tag2:?}, {tag1:?}, p.x == {tx} && p.y == {ty});
                return vec4f(0., 1., 0.5, tag);
            }}
            "
        );
        let iso_mod = device.create_shader_module(ShaderModuleDescriptor {
            label: None,
            source: ShaderSource::Wgsl(iso_src.into()),
        });
        let iso_pipe = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: VertexState {
                module: &iso_mod,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &iso_mod,
                entry_point: Some("fs"),
                targets: &[Some(TextureFormat::Rgba16Float.into())],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let clip = [
            [1., 0., 0., 0.],
            [0., 0., 1., 0.],
            [0., 1., 0., 0.],
            [0., 0.5, 0., 1.],
        ];
        let inverse = [
            [1., 0., 0., 0.],
            [0., 0., 1., 0.],
            [0., 1., 0., 0.],
            [0., -0.5, 0., 1.],
        ];
        let colour = output.create_view(&Default::default());
        for frame_i in 0..17 {
            let mut cmd = device.create_command_encoder(&Default::default());
            let probe_frame = frame_i == 16;
            if probe_frame {
                // Close the sky overhead without changing `view.diffuse`, so history stays valid
                // and the fresh sample contributes zero.
                tlas[1] = Some(TlasInstance::new(
                    &blas,
                    [1., 0., 0., 2., 0., 1., 0., 0., 0., 0., 1., 0.],
                    0,
                    255,
                ));
                cmd.build_acceleration_structures([], [&tlas]);
            }
            clear_tex(&mut cmd, &colour, Color::BLACK);
            clear_tex(
                &mut cmd,
                &motion,
                if probe_frame {
                    Color {
                        r: f64::from(motion_px[0]),
                        g: f64::from(motion_px[1]),
                        b: 0.,
                        a: 0.,
                    }
                } else {
                    Color::TRANSPARENT
                },
            );
            let guide = bounce.filter().unwrap().geometry();
            if probe_frame {
                // Isolate the target pixel as owner 1 so wavelet passes do not mix neighbours.
                let mut p = cmd.begin_render_pass(&RenderPassDescriptor {
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: guide,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Clear(Color::TRANSPARENT),
                            store: StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                p.set_pipeline(&iso_pipe);
                p.draw(0..3, 0..1);
            } else {
                clear_tex(
                    &mut cmd,
                    guide,
                    Color {
                        r: 0.,
                        g: 1.,
                        b: 0.5,
                        a: f64::from(tag1),
                    },
                );
            }
            bounce.illuminate(oxel_path::Sources {
                radius: 0.001,
                clear: 1.,
                ..Default::default()
            });
            let mut pass = bounce.filter().unwrap().begin(&mut cmd, &colour, None);
            bounce.frame(
                &queue,
                &mut pass,
                View {
                    clip,
                    inverse,
                    eye: [0., 2., 0.],
                    reach: 16.,
                    sun: [0., 1., 0.],
                    seed: 0,
                    direct: [0.; 3],
                    samples: 1,
                    diffuse: [std::f32::consts::PI; 3],
                    bias: 0.001,
                },
                oxel_path::Motion {
                    previous: Some(clip),
                    jitter: [0.; 2],
                    render_per_output: [1.; 2],
                },
            );
            drop(pass);
            for stage in bounce.filter().unwrap().stages(&colour) {
                stage.draw(&mut cmd, None);
            }
            if probe_frame {
                let buf = device.create_buffer(&BufferDescriptor {
                    label: None,
                    size: u64::from(ROW_BYTES * H),
                    usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                cmd.copy_texture_to_buffer(
                    output.as_image_copy(),
                    TexelCopyBufferInfo {
                        buffer: &buf,
                        layout: TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(ROW_BYTES),
                            rows_per_image: Some(H),
                        },
                    },
                    extent,
                );
                queue.submit([cmd.finish()]);
                buf.slice(..)
                    .map_async(MapMode::Read, |r| r.expect("read reproject"));
                device.poll(PollType::wait_indefinitely()).expect("poll");
                let mapped = buf.slice(..).get_mapped_range().expect("mapped");
                let start = ty as usize * ROW_BYTES as usize + tx as usize * 8;
                return half::f16::from_le_bytes([mapped[start], mapped[start + 1]]).to_f32();
            }
            queue.submit([cmd.finish()]);
        }
        unreachable!()
    };

    // Case 1: vertical velocity (0, 2) maps (8, 4) onto (8, 2), midpoint between staggered
    // odd-row samples (7, 2) (dark) and (9, 2) (bright). Rectangular reprojection gives ~100%
    // weight to (9, 2) (~0.94); staggered row interpolation gives 50/50 (~0.47).
    let staggered = run_case(0.0, [8, 4], [0., 2.]);
    assert!(
        (0.30..0.62).contains(&staggered),
        "staggered row reprojection must blend (7,2) and (9,2) equally, got {staggered:.4}"
    );

    // Case 2: clamped last column on odd width 17. On odd row y=2, qx=7 is at x=15 and qx=8
    // clamps to x=16 (1 px apart, not 2 px). Velocity (0.5, 0) puts at_full.x=16.0 halfway
    // between 15.5 (dark) and 16.5 (bright): exact 50/50 (~0.47) vs rectangular 75% (~0.71).
    let last_col_edge = 2. * 16. / 17. - 1.;
    let clamped = run_case(last_col_edge, [16, 2], [0.5, 0.]);
    assert!(
        (0.30..0.60).contains(&clamped),
        "clamped last column reprojection must weight by real 1 px spacing, got {clamped:.4}"
    );
}

#[test]
fn half_res_caster_change_uses_strongest_accepted_tap() {
    let Some((device, queue)) = card() else {
        return;
    };
    // Exact boundary from PR #140 round 2 P3: 64x32 (hsize 32x16), frame 11, pixel (8, 8)
    // (half texel (4, 4)) moving by (0, 0.75) reprojects to (8.5, 7.75). Half row 3 (y < 8)
    // belongs to another owner, so only (4, 4) contributes (weight 0.625). On frame 10,
    // probe((4, 4), 10) = (6, 7) sees a dark caster while probe((4, 3), 10) = (7, 2) does not.
    const W: u32 = 64;
    const H: u32 = 32;
    const ROW_BYTES: u32 = (W * 8).div_ceil(256) * 256;
    let extent = Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let mut paint = oxel_path::Surfaces::new(&device);
    let mut cmd = device.create_command_encoder(&Default::default());
    paint.prepare(&device, &mut cmd);

    let make_blas = |z_max: f32| {
        let verts: [[f32; 3]; 6] = [
            [-2., 0.003, -2.],
            [2., 0.003, -2.],
            [2., 0.003, z_max],
            [-2., 0.003, -2.],
            [2., 0.003, z_max],
            [-2., 0.003, z_max],
        ];
        let vb = device.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            usage: BufferUsages::BLAS_INPUT,
            contents: bytemuck::cast_slice(&verts),
        });
        let desc = BlasTriangleGeometrySizeDescriptor {
            vertex_format: VertexFormat::Float32x3,
            vertex_count: verts.len() as u32,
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
                descriptors: vec![desc.clone()],
            },
        );
        (vb, desc, blas)
    };
    // Partial ceiling covers probe (6, 7) -> rep_pixel (13, 14) (z = +0.09375) while leaving
    // (4, 4) -> rep_pixel (8, 8) (z = +0.46875) open to the sky.
    let (vb_partial, desc_partial, blas_partial) = make_blas(0.20);
    let (vb_full, desc_full, blas_full) = make_blas(2.0);
    let mut tlas = device.create_tlas(&CreateTlasDescriptor {
        label: None,
        flags: AccelerationStructureFlags::empty(),
        update_mode: AccelerationStructureUpdateMode::Build,
        max_instances: 1,
    });
    let identity = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.];
    let entry_partial = BlasBuildEntry {
        blas: &blas_partial,
        geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
            size: &desc_partial,
            vertex_buffer: &vb_partial,
            first_vertex: 0,
            vertex_stride: 12,
            index_buffer: None,
            first_index: None,
            transform_buffer: None,
            transform_buffer_offset: None,
        }]),
    };
    let entry_full = BlasBuildEntry {
        blas: &blas_full,
        geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
            size: &desc_full,
            vertex_buffer: &vb_full,
            first_vertex: 0,
            vertex_stride: 12,
            index_buffer: None,
            first_index: None,
            transform_buffer: None,
            transform_buffer_offset: None,
        }]),
    };
    cmd.build_acceleration_structures([&entry_partial, &entry_full], [&tlas]);

    let make_tex = |format, sample_count| {
        device.create_texture(&TextureDescriptor {
            label: None,
            size: extent,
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
    let depth = make_tex(TextureFormat::Depth32Float, 1).create_view(&Default::default());
    let normals = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let albedo = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let motion = make_tex(TextureFormat::Rg32Float, 1).create_view(&Default::default());
    let spare = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let cov_c = make_tex(TextureFormat::Rgba16Float, 4).create_view(&Default::default());
    let cov_z = make_tex(TextureFormat::Depth32Float, 4).create_view(&Default::default());
    let output = make_tex(TextureFormat::Rgba16Float, 1);

    let clear_tex = |cmd: &mut CommandEncoder, view: &TextureView, c: Color| {
        drop(cmd.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(c),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
    };
    clear_tex(&mut cmd, &albedo, Color::WHITE);
    drop(cmd.begin_render_pass(&RenderPassDescriptor {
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
        contents: bytemuck::cast_slice(&[0_f32; 4]),
    });
    let mut bounce = Bounce::combined_half(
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
            motion: Some((&motion, [W, H])),
            paint: &paint,
            colour: &cov_c,
            depth: &cov_z,
        },
        &spare,
        None,
    );
    let tag1 = half::f16::from_bits(1024 + 2047).to_f32();
    let tag2 = half::f16::from_bits(2048 + 2047).to_f32();
    let make_owner_pipe = |cond: &str| {
        let src = format!(
            "
            @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{
                return vec4f(vec2f(f32(i & 1u), f32(i >> 1u)) * 4. - 1., 0., 1.);
            }}
            @fragment fn fs(@builtin(position) xy: vec4f) -> @location(0) vec4f {{
                let p = vec2i(xy.xy);
                let tag = select({tag2:?}, {tag1:?}, {cond});
                return vec4f(0., 1., 0.5, tag);
            }}
            "
        );
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: None,
            source: ShaderSource::Wgsl(src.into()),
        });
        device.create_render_pipeline(&RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: VertexState {
                module: &module,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &module,
                entry_point: Some("fs"),
                targets: &[Some(TextureFormat::Rgba16Float.into())],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    };
    let split_pipe = make_owner_pipe("p.y >= 8");
    let iso_pipe = make_owner_pipe("p.x == 8 && p.y == 8");
    let clip = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., 0., 0.5, 1.],
    ];
    let inverse = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., -0.5, 0., 1.],
    ];
    let colour = output.create_view(&Default::default());
    for frame_i in 0..=11 {
        let mut cmd = device.create_command_encoder(&Default::default());
        if frame_i == 10 {
            tlas[0] = Some(TlasInstance::new(&blas_partial, identity, 0, 255));
            cmd.build_acceleration_structures([], [&tlas]);
        } else if frame_i == 11 {
            tlas[0] = Some(TlasInstance::new(&blas_full, identity, 0, 255));
            cmd.build_acceleration_structures([], [&tlas]);
        }
        clear_tex(&mut cmd, &colour, Color::BLACK);
        clear_tex(
            &mut cmd,
            &motion,
            if frame_i == 11 {
                Color {
                    r: 0.,
                    g: 0.75,
                    b: 0.,
                    a: 0.,
                }
            } else {
                Color::TRANSPARENT
            },
        );
        let guide = bounce.filter().unwrap().geometry();
        {
            let mut p = cmd.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: guide,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            p.set_pipeline(if frame_i == 11 {
                &iso_pipe
            } else {
                &split_pipe
            });
            p.draw(0..3, 0..1);
        }
        bounce.illuminate(oxel_path::Sources {
            radius: 0.001,
            clear: 1.,
            ..Default::default()
        });
        let mut pass = bounce.filter().unwrap().begin(&mut cmd, &colour, None);
        bounce.frame(
            &queue,
            &mut pass,
            View {
                clip,
                inverse,
                eye: [0., 2., 0.],
                reach: 16.,
                sun: [0., 1., 0.],
                seed: 0,
                direct: [0.; 3],
                samples: 1,
                diffuse: [std::f32::consts::PI; 3],
                bias: 0.001,
            },
            oxel_path::Motion {
                previous: Some(clip),
                jitter: [0.; 2],
                render_per_output: [1.; 2],
            },
        );
        drop(pass);
        for stage in bounce.filter().unwrap().stages(&colour) {
            stage.draw(&mut cmd, None);
        }
        if frame_i == 11 {
            let buf = device.create_buffer(&BufferDescriptor {
                label: None,
                size: u64::from(ROW_BYTES * H),
                usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            cmd.copy_texture_to_buffer(
                output.as_image_copy(),
                TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(ROW_BYTES),
                        rows_per_image: Some(H),
                    },
                },
                extent,
            );
            queue.submit([cmd.finish()]);
            buf.slice(..)
                .map_async(MapMode::Read, |r| r.expect("read caster change"));
            device.poll(PollType::wait_indefinitely()).expect("poll");
            let mapped = buf.slice(..).get_mapped_range().expect("mapped");
            let start = 8usize * ROW_BYTES as usize + 8usize * 8;
            let got = half::f16::from_le_bytes([mapped[start], mapped[start + 1]]).to_f32();
            // With changed_near queried at the strongest accepted tap (4, 4), reactive cap=4
            // drops the accumulated white history to ~0.75 (3/4). Querying the rejected (4, 3)
            // misses probe (6, 7), keeping cap=16 and leaving ~0.91 (10/11) stale light.
            assert!(
                (0.68..0.82).contains(&got),
                "changed_near must query strongest accepted tap (4, 4) (~0.75), got {got:.4}"
            );
            return;
        }
        queue.submit([cmd.finish()]);
    }
    unreachable!()
}

#[test]
fn pixels_beyond_reach_keep_loaded_colour_in_half_res() {
    let Some((device, queue)) = card() else {
        return;
    };
    const W: u32 = 16;
    const H: u32 = 16;
    const ROW_BYTES: u32 = (W * 8).div_ceil(256) * 256;
    let extent = Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let mut paint = oxel_path::Surfaces::new(&device);
    let mut cmd = device.create_command_encoder(&Default::default());
    paint.prepare(&device, &mut cmd);
    let tlas = device.create_tlas(&CreateTlasDescriptor {
        label: None,
        flags: AccelerationStructureFlags::empty(),
        update_mode: AccelerationStructureUpdateMode::Build,
        max_instances: 1,
    });
    cmd.build_acceleration_structures([], [&tlas]);

    let make_tex = |format, sample_count| {
        device.create_texture(&TextureDescriptor {
            label: None,
            size: extent,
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
    let depth = make_tex(TextureFormat::Depth32Float, 1).create_view(&Default::default());
    let normals = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let albedo = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let motion = make_tex(TextureFormat::Rg32Float, 1).create_view(&Default::default());
    let spare = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let cov_c = make_tex(TextureFormat::Rgba16Float, 4).create_view(&Default::default());
    let cov_z = make_tex(TextureFormat::Depth32Float, 4).create_view(&Default::default());
    let output = make_tex(TextureFormat::Rgba16Float, 1);

    let materials = device.create_buffer_init(&util::BufferInitDescriptor {
        label: None,
        usage: BufferUsages::STORAGE,
        contents: bytemuck::cast_slice(&[0_f32; 4]),
    });
    let mut bounce = Bounce::combined_half(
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
            motion: Some((&motion, [W, H])),
            paint: &paint,
            colour: &cov_c,
            depth: &cov_z,
        },
        &spare,
        None,
    );
    let clear_tex = |cmd: &mut CommandEncoder, view: &TextureView, c: Color| {
        drop(cmd.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(c),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
    };
    let colour = output.create_view(&Default::default());
    let tag = half::f16::from_bits(1024 + 2047).to_f64();
    clear_tex(&mut cmd, &albedo, Color::WHITE);
    clear_tex(&mut cmd, &motion, Color::TRANSPARENT);
    clear_tex(
        &mut cmd,
        &colour,
        Color {
            r: 0.2,
            g: 0.3,
            b: 0.4,
            a: 1.0,
        },
    );
    clear_tex(
        &mut cmd,
        bounce.filter().unwrap().geometry(),
        Color {
            r: 0.,
            g: 1.,
            b: 0.5,
            a: tag,
        },
    );
    drop(cmd.begin_render_pass(&RenderPassDescriptor {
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
    // Eye at (-1, 0, 0) with reach 1.0: pixels x < 8 (world x < 0) are in range; x >= 8 are beyond reach.
    let clip = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., 0.5, 0., 1.],
    ];
    let inverse = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., -0.5, 0., 1.],
    ];
    bounce.illuminate(oxel_path::Sources {
        radius: 0.001,
        clear: 1.,
        ..Default::default()
    });
    let mut pass = bounce.filter().unwrap().begin(&mut cmd, &colour, None);
    bounce.frame(
        &queue,
        &mut pass,
        View {
            clip,
            inverse,
            eye: [-1., 0., 0.],
            reach: 1.0,
            sun: [0., 1., 0.],
            seed: 0,
            direct: [0.; 3],
            samples: 1,
            diffuse: [4. * std::f32::consts::PI; 3],
            bias: 0.01,
        },
        oxel_path::Motion {
            previous: None,
            jitter: [0.; 2],
            render_per_output: [1.; 2],
        },
    );
    drop(pass);
    for stage in bounce.filter().unwrap().stages(&colour) {
        stage.draw(&mut cmd, None);
    }
    let buf = device.create_buffer(&BufferDescriptor {
        label: None,
        size: u64::from(ROW_BYTES * H),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    cmd.copy_texture_to_buffer(
        output.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buf,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(ROW_BYTES),
                rows_per_image: Some(H),
            },
        },
        extent,
    );
    queue.submit([cmd.finish()]);
    buf.slice(..)
        .map_async(MapMode::Read, |r| r.expect("read reach"));
    device.poll(PollType::wait_indefinitely()).expect("poll");
    let mapped = buf.slice(..).get_mapped_range().expect("mapped");
    let rgb_at = |x: usize, y: usize| {
        let start = y * ROW_BYTES as usize + x * 8;
        [
            half::f16::from_le_bytes([mapped[start], mapped[start + 1]]).to_f32(),
            half::f16::from_le_bytes([mapped[start + 2], mapped[start + 3]]).to_f32(),
            half::f16::from_le_bytes([mapped[start + 4], mapped[start + 5]]).to_f32(),
        ]
    };
    let in_range = rgb_at(4, 4);
    let beyond = rgb_at(8, 4);
    assert!(
        in_range[0] > 1.0,
        "in-range pixel should receive bright indirect light, got {in_range:?}"
    );
    assert!(
        (beyond[0] - 0.2).abs() < 0.01
            && (beyond[1] - 0.3).abs() < 0.01
            && (beyond[2] - 0.4).abs() < 0.01,
        "pixel beyond view.reach must preserve loaded distant colour (0.2, 0.3, 0.4), got {beyond:?}"
    );
}

#[test]
fn half_res_direct_binds_caller_material_buffer_for_mask() {
    let Some((device, queue)) = card() else {
        return;
    };
    const W: u32 = 8;
    const H: u32 = 8;
    const MASK_USES_MATERIALS: &str = "
@group(0) @binding(5) var<storage, read> colours: array<vec4f>;
fn surface(hit: RayIntersection, p: vec3f, incoming: vec3f) -> Surface {
    return Surface(vec3f(0., 1., 0.), colours[hit.instance_custom_data].rgb);
}
fn mask(dice: f32) -> u32 { return u32(colours[0].x); }
";
    let extent = Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let mut paint = oxel_path::Surfaces::new(&device);
    let mut cmd = device.create_command_encoder(&Default::default());
    paint.prepare(&device, &mut cmd);
    let tlas = device.create_tlas(&CreateTlasDescriptor {
        label: None,
        flags: AccelerationStructureFlags::empty(),
        update_mode: AccelerationStructureUpdateMode::Build,
        max_instances: 1,
    });
    cmd.build_acceleration_structures([], [&tlas]);
    let make_tex = |format, sample_count| {
        device.create_texture(&TextureDescriptor {
            label: None,
            size: extent,
            mip_level_count: 1,
            sample_count,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
    };
    let depth = make_tex(TextureFormat::Depth32Float, 1).create_view(&Default::default());
    let normals = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let albedo = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let motion = make_tex(TextureFormat::Rg32Float, 1).create_view(&Default::default());
    let spare = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let cov_c = make_tex(TextureFormat::Rgba16Float, 4).create_view(&Default::default());
    let cov_z = make_tex(TextureFormat::Depth32Float, 4).create_view(&Default::default());
    let output = make_tex(TextureFormat::Rgba16Float, 1).create_view(&Default::default());
    let materials = device.create_buffer_init(&util::BufferInitDescriptor {
        label: None,
        usage: BufferUsages::STORAGE,
        contents: bytemuck::cast_slice(&[255_f32, 0., 0., 0.]),
    });
    queue.submit([cmd.finish()]);
    // Creating Bounce::combined_half and running two frames (both parities) must validate
    // when the caller's `mask()` reads binding 5 (`colours`).
    let mut bounce = Bounce::combined_half(
        &device,
        Scene {
            instances: &tlas,
            materials: &materials,
            depth: &depth,
            normals: &normals,
            albedo: &albedo,
        },
        MASK_USES_MATERIALS,
        oxel_path::Guides {
            motion: Some((&motion, [W, H])),
            paint: &paint,
            colour: &cov_c,
            depth: &cov_z,
        },
        &spare,
        None,
    );
    let clip = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., 0.5, 0., 1.],
    ];
    let inverse = [
        [1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [0., -0.5, 0., 1.],
    ];
    for _ in 0..2 {
        let mut cmd = device.create_command_encoder(&Default::default());
        let mut pass = bounce.filter().unwrap().begin(&mut cmd, &output, None);
        bounce.frame(
            &queue,
            &mut pass,
            View {
                clip,
                inverse,
                eye: [0., 2., 0.],
                reach: 16.,
                sun: [0., 1., 0.],
                seed: 0,
                direct: [std::f32::consts::PI; 3],
                samples: 1,
                diffuse: [std::f32::consts::PI; 3],
                bias: 0.01,
            },
            oxel_path::Motion {
                previous: Some(clip),
                jitter: [0.; 2],
                render_per_output: [1.; 2],
            },
        );
        drop(pass);
        for stage in bounce.filter().unwrap().stages(&output) {
            stage.draw(&mut cmd, None);
        }
        queue.submit([cmd.finish()]);
    }
    device.poll(PollType::wait_indefinitely()).expect("poll");
}

/// Ray Reconstruction takes whatever neighbours or pictures have in common for a part of the
/// scene. One ray for four pixels and a fixed slice of the sky for each pixel of a tile drew a
/// grid on cliffs and made bare soil in the woods flash.
#[test]
fn each_pixel_and_picture_has_noise_of_its_own() {
    const W: u32 = 128;
    const H: u32 = 96;
    let Some((device, queue)) = card() else {
        return;
    };
    let mut cmd = device.create_command_encoder(&Default::default());
    let mut paint = oxel_path::Surfaces::new(&device);
    paint.prepare(&device, &mut cmd);
    let tlas = wall(&device, &mut cmd);
    let make = |format, sample_count| {
        device.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d {
                width: W,
                height: H,
                depth_or_array_layers: 1,
            },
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
    let hdr = TextureFormat::Rgba16Float;
    let [normals, albedo] = [(); 2].map(|()| make(hdr, 1).create_view(&Default::default()));
    let [depth, covered_z] =
        [1, 4].map(|n| make(TextureFormat::Depth32Float, n).create_view(&Default::default()));
    let covered = make(hdr, 4).create_view(&Default::default());
    let output = make(hdr, 1);
    let materials = device.create_buffer_init(&util::BufferInitDescriptor {
        label: None,
        usage: BufferUsages::STORAGE,
        contents: bytemuck::cast_slice(&[0.2_f32; 4]),
    });
    let compiled = Bounce::compile_combined_mode_with(
        &device,
        MATERIAL,
        false,
        false,
        false,
        // Also where the game would like to save rays.
        true,
        |d, name, code| {
            d.create_shader_module(ShaderModuleDescriptor {
                label: Some(name),
                source: ShaderSource::Wgsl(code.into()),
            })
        },
        |d, desc| d.create_render_pipeline(desc),
    );
    let scene = Scene {
        instances: &tlas,
        materials: &materials,
        depth: &depth,
        normals: &normals,
        albedo: &albedo,
    };
    let guides = oxel_path::Guides {
        motion: None,
        paint: &paint,
        colour: &covered,
        depth: &covered_z,
    };
    let bounce = Bounce::combined_with(&device, &compiled, scene, guides, None, None);
    queue.submit([cmd.finish()]);

    let ground = f64::from(half::f16::from_bits(1024 + 10 * 2048 + 63).to_f32());
    for steep in [0_f64, 0.8] {
        let clear = |cmd: &mut CommandEncoder, view, c, depth| {
            let ops = |load| Operations {
                load,
                store: StoreOp::Store,
            };
            drop(cmd.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: ops(LoadOp::Clear(c)),
                })],
                depth_stencil_attachment: Option::map(depth, |view| {
                    RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(Operations {
                            load: LoadOp::Clear(0.5),
                            store: StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }
                }),
                ..Default::default()
            }));
        };
        let mut cmd = device.create_command_encoder(&Default::default());
        let normal = Color {
            r: steep,
            g: (1. - steep * steep).sqrt(),
            b: 0.,
            a: ground,
        };
        clear(&mut cmd, &normals, normal, Some(&depth));
        let white = Color {
            a: 2047. / 2048.,
            ..Color::WHITE
        };
        clear(&mut cmd, &albedo, white, None);
        queue.submit([cmd.finish()]);
        // What is left of each picture without the mean of its columns, each at a distance of its
        // own from the wall.
        let noise = [1_u32, 2].map(|picture| {
            let view = View {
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
                sun: [0., 1., 0.],
                seed: picture.wrapping_mul(0x9e37_79b9),
                direct: [0.; 3],
                samples: 1,
                diffuse: [std::f32::consts::PI; 3],
                bias: 0.001,
            };
            let light = render(&device, &queue, &output, |pass| {
                bounce.draw(&queue, pass, &view);
            });
            let mut light: Vec<_> = light.iter().map(|p| f64::from(p[1])).collect();
            assert_eq!(light.len(), (W * H) as usize);
            for x in 0..W as usize {
                let column = || (0..H as usize).map(|y| y * W as usize + x);
                let mean = column().map(|i| light[i]).sum::<f64>() / f64::from(H);
                column().for_each(|i| light[i] -= mean);
            }
            light
        });
        // The correlation at an offset, in deviations of independent draws.
        let common = |a: &[f64], b: &[f64], [dx, dy]: [i32; 2]| {
            let [w, h] = [W, H].map(|n| n as i32);
            let (mut both, mut each) = (0., 0.);
            for y in 0..h - dy {
                for x in (-dx).max(0)..w - dx.max(0) {
                    let p = a[(y * w + x) as usize];
                    let q = b[((y + dy) * w + x + dx) as usize];
                    both += p * q;
                    each += 0.5 * (p * p + q * q);
                }
            }
            assert!(each > 1., "no noise to speak of: {each}");
            both / each * f64::from((w - dx.abs()) * (h - dy)).sqrt()
        };
        let [a, b] = &noise;
        for lag in (0..15).flat_map(|dy| (-14..15).map(move |dx| [dx, dy])) {
            let pictures = common(a, b, lag);
            assert!(
                pictures.abs() < 5.,
                "{steep} {lag:?} in the next: {pictures}"
            );
            if lag != [0, 0] {
                let pixels = common(a, a, lag);
                assert!(pixels.abs() < 5., "{steep} {lag:?} in one: {pixels}");
            }
        }
    }
}
