//! The live scene while the full renderer compiles. One pipeline for the sky,
//! ground, water and rigid parts. All positions are relative to the current lens.
mod models;
mod terrain;
mod trees;

use crate::stage::Picture;
use anyhow::Result;
use glam::{DQuat, Mat4, Quat, Vec3, Vec4};
use oxel_ground::Location;
use oxel_ground_render::{DEPTH, Gpu, checked, texture};
use wgpu::{util::DeviceExt, *};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Point {
    at: [f32; 3],
    water: f32,
    normal: [f32; 3],
    colour: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    position: Vec4,
    turn: Quat,
    scale: Vec4,
}

impl Instance {
    fn new(position: Vec3, mode: f32) -> Self {
        Self {
            position: position.extend(mode),
            turn: Quat::IDENTITY,
            scale: Vec4::ONE,
        }
    }

    fn placed(anchor: Location, at: Location, turn: [f64; 4]) -> Self {
        Self {
            turn: DQuat::from_array(turn).as_quat(),
            ..Self::new(offset(at, anchor), 0.)
        }
    }
}

fn offset(at: Location, anchor: Location) -> Vec3 {
    Vec3::from_array(at.relative_to(anchor).map(|x| x as f32))
}

fn buffer<T: bytemuck::Pod>(gpu: &Gpu, data: &[T], usage: BufferUsages) -> Buffer {
    gpu.device.create_buffer_init(&util::BufferInitDescriptor {
        label: Some("First picture"),
        contents: bytemuck::cast_slice(data),
        usage,
    })
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Frame {
    projection: Mat4,
    inverse: Mat4,
    eye_time: Vec4,
    sun_gamma: Vec4,
    subject: Vec4,
    forward: Vec4,
    wave_origin: Vec4,
}

pub struct First {
    pub meter: oxel_ground_render::Meter,
    pipeline: RenderPipeline,
    frame: Buffer,
    group: BindGroup,
    gamma: f32,
    depth: Option<([u32; 2], TextureView)>,
    instances: Vec<Instance>,
    placements: Buffer,
    land: terrain::Land,
    models: models::Models,
    trees: trees::Trees,
}

impl First {
    pub fn new(gpu: &Gpu, format: TextureFormat) -> Result<Self> {
        let device = &gpu.device;
        checked(gpu, "First picture", || {
            let shader = Gpu::shader(device, "First picture", &[include_str!("first/light.wgsl")]);
            let pipeline = Gpu::render_pipeline(
                device,
                &RenderPipelineDescriptor {
                    label: Some("First picture"),
                    layout: None,
                    vertex: VertexState {
                        module: &shader,
                        entry_point: Some("place"),
                        buffers: &[
                            Some(VertexBufferLayout {
                                array_stride: size_of::<Point>() as u64,
                                step_mode: VertexStepMode::Vertex,
                                attributes: &vertex_attr_array![0=>Float32x4,1=>Float32x3,2=>Float32x3],
                            }),
                            Some(VertexBufferLayout {
                                array_stride: size_of::<Instance>() as u64,
                                step_mode: VertexStepMode::Instance,
                                attributes: &vertex_attr_array![3=>Float32x4,4=>Float32x4,5=>Float32x4],
                            }),
                        ],
                        compilation_options: Default::default(),
                    },
                    primitive: Default::default(),
                    depth_stencil: Some(DepthStencilState {
                        format: DEPTH,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(CompareFunction::GreaterEqual),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: Default::default(),
                    fragment: Some(FragmentState {
                        module: &shader,
                        entry_point: Some("light"),
                        targets: &[Some(format.into())],
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            );
            let frame = buffer(
                gpu,
                &[0u8; size_of::<Frame>()],
                BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            );
            let group = device.create_bind_group(&BindGroupDescriptor {
                label: Some("First camera"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[BindGroupEntry {
                    binding: 0,
                    resource: frame.as_entire_binding(),
                }],
            });
            Self {
                meter: oxel_ground_render::Meter::live(gpu),
                pipeline,
                frame,
                group,
                gamma: if format.is_srgb() { 1. } else { 1. / 2.2 },
                depth: None,
                instances: Vec::new(),
                placements: buffer(
                    gpu,
                    &[0u8; 256],
                    BufferUsages::VERTEX | BufferUsages::COPY_DST,
                ),
                land: terrain::Land::new(gpu),
                models: Default::default(),
                trees: Default::default(),
            }
        })
    }

    pub fn draw(
        &mut self,
        gpu: &Gpu,
        commands: &mut CommandEncoder,
        view: &TextureView,
        size: [u32; 2],
        picture: Picture<'_>,
    ) -> Result<()> {
        let scene = &picture.scene;
        let lens = scene.lens;
        let sun = if let Some(day) = &picture.sky.day {
            Vec3::from_array(day.sun.map(|x| x as f32))
        } else {
            let sun = picture.report.map.sun;
            let (s, c) = sun.azimuth.to_radians().sin_cos();
            let (y, r) = sun.elevation.to_radians().sin_cos();
            Vec3::new(s * r, y, c * r)
        };
        // A soft contact shadow for the player's craft. The full renderer will
        // replace it with shadows cast by the actual silhouettes.
        let (subject, forward) =
            picture
                .crafts
                .get(picture.report.helm)
                .map_or((Vec4::ZERO, Vec4::ZERO), |craft| {
                    let axis = DQuat::from_array(craft.turn).as_quat() * Vec3::Z;
                    let length = if craft.card.is_person() {
                        0.45
                    } else {
                        0.5 * craft.card.reach as f32
                    };
                    (
                        offset(craft.at, lens.anchor).extend(length),
                        axis.extend(0.),
                    )
                });
        // The mesh anchor follows the player. Keep ripples fixed to the lake.
        let [x, z] = lens
            .anchor
            .cell
            .map(|c| (((c + 16384).rem_euclid(32768) - 16384) as f64 * oxel_ground::CELL) as f32);
        let [dx, _, dz] = lens.anchor.local.map(|d| d as f32);
        let frame = Frame {
            projection: lens.view_proj,
            inverse: lens.inverse.as_mat4(),
            eye_time: lens.eye.extend(scene.settings.time as f32),
            sun_gamma: sun.extend(self.gamma),
            subject,
            forward,
            wave_origin: Vec4::new(x + dx, z + dz, 0., 0.),
        };
        gpu.queue
            .write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        self.instances.clear();
        self.instances.push(Instance::new(Vec3::ZERO, -1.));
        let frustum = oxel_ground_render::View::new(&lens.view_proj);
        self.land
            .prepare(gpu, scene.mesh, lens.anchor, &frustum, &mut self.instances);
        self.models.prepare(gpu, &picture, &mut self.instances)?;
        self.trees
            .prepare(gpu, &picture, &frustum, &mut self.instances);
        let bytes = bytemuck::cast_slice(&self.instances);
        if self.placements.size() < bytes.len() as u64 {
            self.placements = gpu.device.create_buffer(&BufferDescriptor {
                label: Some("First placements"),
                size: bytes.len().next_power_of_two() as u64,
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        gpu.queue.write_buffer(&self.placements, 0, bytes);
        if self.depth.as_ref().is_none_or(|(old, _)| *old != size) {
            let depth = texture(
                &gpu.device,
                "First depth",
                size,
                DEPTH,
                TextureUsages::RENDER_ATTACHMENT,
            );
            self.depth = Some((size, depth.create_view(&Default::default())));
        }
        let mut pass = commands.begin_render_pass(&RenderPassDescriptor {
            label: Some("First picture"),
            timestamp_writes: self.meter.pass("First picture"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: &self.depth.as_ref().expect("sized above").1,
                depth_ops: Some(Operations {
                    load: LoadOp::Clear(0.),
                    store: StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_vertex_buffer(1, self.placements.slice(..));
        self.land.draw(&mut pass);
        self.models.draw(&mut pass);
        self.trees.draw(&mut pass);
        Ok(())
    }
}
