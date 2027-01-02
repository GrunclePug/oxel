//! Raised corners for rays use the same filtered depth and lift as the raster passes.
use super::*;

const LABEL: &str = "Raised coats for rays";

#[derive(Clone)]
pub(super) struct Lift {
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
}

pub(super) struct Raised {
    corners: BindGroup,
    caster: Caster,
    pub dirty: bool,
}

impl Lift {
    pub fn new(device: &Device, maps: &BindGroupLayout) -> Self {
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some(LABEL),
            entries: &[0, 1, 2].map(|binding| BindGroupLayoutEntry {
                binding,
                visibility: ShaderStages::COMPUTE,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage {
                        read_only: binding != 1,
                    },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }),
        });
        let module = Gpu::shader(
            device,
            LABEL,
            &[
                oxel_ground_render::skin::WGSL,
                include_str!("lift.wgsl"),
                include_str!("rays.wgsl"),
            ],
        );
        let pipeline = Gpu::compute_pipeline(
            device,
            &ComputePipelineDescriptor {
                label: Some(LABEL),
                layout: Some(&device.create_pipeline_layout(&PipelineLayoutDescriptor {
                    label: Some(LABEL),
                    bind_group_layouts: &[Some(&layout), Some(maps)],
                    immediate_size: 0,
                })),
                module: &module,
                entry_point: Some("coat_rays"),
                compilation_options: Default::default(),
                cache: None,
            },
        );
        Self { layout, pipeline }
    }

    pub fn caster<'a>(
        &self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        casters: &mut Casters,
        shape: &'a mut Shape,
        thing: &'a mut Thing,
    ) -> Option<&'a Caster> {
        let count = shape.count;
        if count == 0 {
            return None;
        }
        if thing.lift == 0. && (thing.over || shape.anchors.is_none()) {
            // The body below a clean overlay casts its own shadow.
            if thing.over {
                return None;
            }
            return Some(shape.caster.get_or_insert_with(|| {
                let corners = Corners {
                    buffer: &shape.corners,
                    stride: size_of::<Corner>(),
                    first: 0,
                    count: shape.vertices,
                };
                casters.indexed(gpu, "Coated", corners, &shape.indices, count)
            }));
        }
        let raised = thing.raised.get_or_insert_with(|| {
            let stride = size_of::<[f32; 4]>();
            let buffer = gpu.device.create_buffer(&BufferDescriptor {
                label: Some(LABEL),
                usage: gpu.traced(),
                size: u64::from(count) * stride as u64,
                mapped_at_creation: false,
            });
            let corners = gpu.device.create_bind_group(&BindGroupDescriptor {
                label: Some(LABEL),
                layout: &self.layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: shape.corners.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: buffer.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: shape.indices.as_entire_binding(),
                    },
                ],
            });
            let caster = Casters::moving(
                gpu,
                LABEL,
                Corners {
                    buffer: &buffer,
                    stride,
                    first: 0,
                    count,
                },
                &(0..count).collect::<Vec<_>>(),
            );
            Raised {
                corners,
                caster,
                dirty: true,
            }
        });
        if std::mem::take(&mut raised.dirty) {
            let mut pass = cmd.begin_compute_pass(&ComputePassDescriptor {
                label: Some(LABEL),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &raised.corners, &[]);
            pass.set_bind_group(1, &thing.group, &[]);
            pass.dispatch_workgroups((count / 3).div_ceil(64), 1, 1);
            casters.again(&raised.caster);
        }
        Some(&raised.caster)
    }
}
