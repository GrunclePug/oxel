//! How much of the light of the sky gets to each place that shows, and what comes back from the
//! ground and from things, found by rays. What the solid things have from the sky changes by that
//! as their samples become one, see `shelter.wgsl`.
use super::{gpu::*, meter::Meter, rays::MOVES, style::Style, targets::Coverage};
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use wgpu::*;

/// So many frames count together where a place stays in view. More would show the shade of
/// something that has long gone.
const KEEP: f32 = 24.;
/// Factor and count of frames, and the place that they are of, see `packed`.
const LIGHT: TextureFormat = TextureFormat::Rgba16Float;
const PLACE: TextureFormat = TextureFormat::Rg32Uint;
/// Passes that smooth it, each with neighbours twice as far away as the one before.
const SOFT: [&str; 3] = ["shelter_soft_1", "shelter_soft_2", "shelter_soft_4"];

/// `Shelter` in `shelter.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Block {
    inv_prev_view_proj: Mat4,
    carried: Mat4,
    beat: u32,
    keep: f32,
    known: f32,
    pixel: f32,
}

/// What one frame has beside the picture.
pub struct Moment {
    /// From the last picture back to the places then, in the axes of this frame. Nothing
    /// if there is none.
    pub back: Option<Mat4>,
    /// From here to where it was then, for all that goes with the first occluder.
    pub carried: Mat4,
    /// Metres that a pixel covers a metre away.
    pub pixel: f32,
}

pub struct Shelter {
    layout: BindGroupLayout,
    ground: BindGroupLayout,
    /// The vertices of the ground, and the group that has them.
    laid: Option<(Buffer, BindGroup)>,
    find: RenderPipeline,
    soft: [RenderPipeline; SOFT.len()],
    resolve: RenderPipeline,
    block: Buffer,
    moves: Buffer,
    beat: u32,
}

/// The pictures of it for one size of window.
pub struct Kept {
    light: [TextureView; 2],
    place: [TextureView; 2],
    smooth: [TextureView; 2],
    /// For each of the two that take turns: what finds it reads the other, then each that
    /// smooths, then what brings it into the picture.
    groups: [[BindGroup; 2 + SOFT.len()]; 2],
    /// The frame that it is of.
    beat: Option<u32>,
    /// So many frames until each place has seen enough rays.
    wants: u32,
    measured: bool,
}

impl Shelter {
    /// For a card that follows rays.
    pub fn new(gpu: &Gpu, at: &crate::Layouts) -> Self {
        let scene = &at.scene;
        let device = &gpu.device;
        let covered = |binding, sample_type| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type,
                view_dimension: TextureViewDimension::D2,
                multisampled: true,
            },
            count: None,
        };
        let list = |binding| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Shelter from the sky"),
            entries: &[
                covered(0, TextureSampleType::Float { filterable: false }),
                covered(1, TextureSampleType::Depth),
                texture_entry(2, FLOAT, TextureViewDimension::D2),
                texture_entry(3, TextureSampleType::Uint, TextureViewDimension::D2),
                BindGroupLayoutEntry {
                    visibility: ShaderStages::FRAGMENT,
                    ..uniform_entry(4)
                },
                list(5),
            ],
        });
        let ground = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Ground that rays meet"),
            entries: &[list(0)],
        });
        let module = shader(
            device,
            "Shelter from the sky",
            &[
                &Style::natural().prelude(true),
                include_str!("../shaders/centre.wgsl"),
                include_str!("../shaders/samples.wgsl"),
                include_str!("../shaders/shelter.wgsl"),
            ],
        );
        let spec = Pipeline {
            label: "Shelter from the sky",
            shader: &module,
            layouts: &[Some(scene), Some(&layout)],
            buffers: &[],
            vertex: "shelter_vs",
            fragment: Some("shelter_fs"),
            format: LIGHT,
            depth: None,
            blend: None,
            cull: None,
            samples: 1,
        };
        let buffer = |label, size, usage| {
            device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            find: Pipeline {
                layouts: &[Some(scene), Some(&layout), Some(&ground)],
                ..spec
            }
            .create_for(device, &[(LIGHT, None), (PLACE, None)]),
            soft: SOFT.map(|entry| {
                Pipeline {
                    label: "Smooth shelter",
                    fragment: Some(entry),
                    ..spec
                }
                .create(device)
            }),
            resolve: Pipeline {
                label: "Sample resolve with shelter",
                layouts: &[Some(&at.frame), Some(&layout), Some(&at.behind)],
                fragment: Some("shelter_resolve_fs"),
                format: HDR,
                depth: Some(CompareFunction::Always),
                ..spec
            }
            .create(device),
            layout,
            ground,
            laid: None,
            block: buffer(
                "Shelter from the sky",
                size_of::<Block>() as u64,
                BufferUsages::UNIFORM,
            ),
            moves: buffer(
                "Moves of things",
                (MOVES * size_of::<Mat4>()) as u64,
                BufferUsages::STORAGE,
            ),
            beat: 0,
        }
    }
    pub fn kept(&self, device: &Device, size: [u32; 2], covered: &Coverage) -> Kept {
        let half = size.map(|n| n.div_ceil(2));
        let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
        let make = |label, format| {
            texture(device, label, half, format, usage).create_view(&Default::default())
        };
        let light = [0; 2].map(|_| make("Shelter from the sky", LIGHT));
        let place = [0; 2].map(|_| make("Places of shelter", PLACE));
        let smooth = [0; 2].map(|_| make("Smooth shelter", LIGHT));
        let of = |light: &TextureView, place: &TextureView| {
            let view = BindingResource::TextureView;
            let entries = [
                view(&covered.color),
                view(&covered.depth),
                view(light),
                view(place),
                self.block.as_entire_binding(),
                self.moves.as_entire_binding(),
            ];
            group(device, &self.layout, &entries)
        };
        let groups = [0, 1].map(|now| {
            let here = &place[now];
            [
                of(&light[1 - now], &place[1 - now]),
                of(&light[now], here),
                of(&smooth[0], here),
                of(&smooth[1], here),
                of(&smooth[0], here),
            ]
        });
        Kept {
            light,
            place,
            smooth,
            groups,
            beat: None,
            wants: KEEP as u32,
            measured: false,
        }
    }
    /// Hand it what moved, the ground as rays meet it, and where the last picture was.
    pub fn follow(
        &mut self,
        gpu: &Gpu,
        kept: &mut Kept,
        moves: &[Mat4],
        ground: &Buffer,
        moment: &Moment,
    ) {
        if self.laid.as_ref().is_none_or(|(had, _)| had != ground) {
            self.laid = Some((
                ground.clone(),
                group(&gpu.device, &self.ground, &[ground.as_entire_binding()]),
            ));
        }
        let known = moment.back.filter(|_| kept.beat == Some(self.beat));
        self.beat = self.beat.wrapping_add(1);
        kept.beat = Some(self.beat);
        let block = Block {
            inv_prev_view_proj: known.unwrap_or_default(),
            carried: moment.carried,
            beat: self.beat,
            keep: KEEP,
            known: f32::from(u8::from(known.is_some())),
            pixel: moment.pixel,
        };
        gpu.queue
            .write_buffer(&self.block, 0, bytemuck::bytes_of(&block));
        gpu.queue
            .write_buffer(&self.moves, 0, bytemuck::cast_slice(moves));
    }
    /// Find it for the picture in `covered`. `lit` has what is in the way of rays.
    pub fn find(
        &self,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        kept: &Kept,
        lit: &BindGroup,
        plain: &BindGroup,
    ) {
        let now = kept.now();
        let (_, laid) = self.laid.as_ref().expect("followed before");
        let mut run = |label, pipeline, targets: &[&TextureView], scene, own| {
            let colors: Vec<_> = targets
                .iter()
                .map(|view| {
                    let ops = Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    };
                    Some(RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops,
                    })
                })
                .collect();
            let mut p = cmd.begin_render_pass(&RenderPassDescriptor {
                label: Some(label),
                color_attachments: &colors,
                timestamp_writes: meter.pass(label),
                ..Default::default()
            });
            p.set_pipeline(pipeline);
            p.set_bind_group(0, scene, &[]);
            p.set_bind_group(1, own, &[]);
            p.set_bind_group(2, laid, &[]);
            p.draw(0..3, 0..1);
        };
        let groups = &kept.groups[now];
        run(
            "Shelter from the sky",
            &self.find,
            &[&kept.light[now], &kept.place[now]],
            lit,
            &groups[0],
        );
        const LABELS: [&str; SOFT.len()] =
            ["Smooth shelter 1", "Smooth shelter 2", "Smooth shelter 3"];
        for (i, (label, pipeline)) in LABELS.into_iter().zip(&self.soft).enumerate() {
            run(
                label,
                pipeline,
                &[&kept.smooth[i % 2]],
                plain,
                &groups[1 + i],
            );
        }
    }
    /// Make one of the four samples of each pixel, with the light of the sky that gets there.
    pub fn resolve(&self, p: &mut RenderPass<'_>, kept: &Kept) {
        p.set_pipeline(&self.resolve);
        p.set_bind_group(1, &kept.groups[kept.now()][1 + SOFT.len()], &[]);
        p.draw(0..3, 0..1);
    }
}
impl Kept {
    /// Whether the next frame looks for more. While the game is `paused` the picture stands
    /// still, but first it may see enough rays where that `rests` which showed a frame ago
    /// something else.
    pub fn finds(&mut self, paused: bool, rests: bool, measured: bool) -> bool {
        if self.measured != measured {
            self.measured = measured;
            self.beat = None;
            self.wants = KEEP as u32;
        }
        if paused && !rests {
            self.wants = KEEP as u32;
        }
        let finds = !paused || self.wants > 0;
        self.wants = self.wants.saturating_sub(1);
        finds
    }
    fn now(&self) -> usize {
        self.beat.unwrap_or(0) as usize & 1
    }
}
