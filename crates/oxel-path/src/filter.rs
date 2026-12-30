use super::{History, Scene, composite};
use wgpu::*;

const SUN_NONE: &str = "
fn sun_finish(pixel:vec2i,guide:vec4f,seam_a:f32)->vec3f { return vec3f(0.); }
";

const SUN_FINISH: &str = include_str!("sun_finish.wgsl");

#[derive(Clone)]
pub(super) struct Compiled {
    passes: [RenderPipeline; 3],
    shadow: Option<[RenderPipeline; 2]>,
}

struct SunFilter {
    raw: TextureView,
    history: [TextureView; 2],
    smooth: TextureView,
    shadow_pipeline: RenderPipeline,
    smooth_pipeline: RenderPipeline,
    shadow_groups: [BindGroup; 2],
    smooth_groups: [BindGroup; 2],
}

/// One packed geometry attachment, the normal target as scratch and the
/// caller's spare HDR attachment. No allocations while recording draws.
pub struct Filter {
    geometry: TextureView,
    light: TextureView,
    normal: TextureView,
    passes: [(RenderPipeline, BindGroup); 3],
    sun: Option<SunFilter>,
    parity: usize,
}

impl Filter {
    /// Each full-resolution history binding uses 12 bytes per pixel.
    /// Larger outputs can still use the quarter-resolution reuse path.
    pub fn fits(device: &Device, [width, height]: [u32; 2]) -> bool {
        let limits = device.limits();
        let pixels = u64::from(width) * u64::from(height);
        pixels
            <= limits
                .max_buffer_size
                .min(limits.max_storage_buffer_binding_size)
                / 12
    }

    pub(super) fn compile(device: &Device, full: bool) -> Compiled {
        Self::compile_with(
            device,
            full,
            |device, label, source| {
                device.create_shader_module(ShaderModuleDescriptor {
                    label: Some(label),
                    source: ShaderSource::Wgsl(source.into()),
                })
            },
            |device, desc| device.create_render_pipeline(desc),
        )
    }

    pub(super) fn compile_with(
        device: &Device,
        full: bool,
        mut shader: impl FnMut(&Device, &str, &str) -> ShaderModule,
        mut pipeline: impl FnMut(&Device, &RenderPipelineDescriptor<'_>) -> RenderPipeline,
    ) -> Compiled {
        let code = format!(
            "const FULL={full};\n{}\n{}\n{}",
            include_str!("guide.wgsl"),
            if full { SUN_FINISH } else { SUN_NONE },
            include_str!("wavelet.wgsl")
        );
        let module = shader(device, "Diffuse filter", &code);
        let single = [Some(TextureFormat::Rgba16Float.into())];
        let finish = [
            Some(composite(true)),
            Some(TextureFormat::Rgba16Float.into()),
        ];
        let passes = [
            ("Diffuse filter fine", "fine"),
            ("Diffuse filter medium", "medium"),
            ("Diffuse filter finish", "finish"),
        ]
        .map(|(label, name)| {
            pipeline(
                device,
                &RenderPipelineDescriptor {
                    label: Some(label),
                    layout: None,
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some("triangle"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(FragmentState {
                        module: &module,
                        entry_point: Some(name),
                        targets: if name == "finish" { &finish } else { &single },
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            )
        });
        let shadow = full.then(|| {
            let shadow_code = format!(
                "const FULL=true;\n{}\n{}",
                include_str!("guide.wgsl"),
                include_str!("shadow.wgsl"),
            );
            let shadow_module = shader(device, "Sun shadow", &shadow_code);
            let smooth_target = [Some(TextureFormat::Rg16Float.into())];
            let temporal = pipeline(
                device,
                &RenderPipelineDescriptor {
                    label: Some("Sun shadow"),
                    layout: None,
                    vertex: VertexState {
                        module: &shadow_module,
                        entry_point: Some("triangle"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(FragmentState {
                        module: &shadow_module,
                        entry_point: Some("shadow"),
                        targets: &single,
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            );
            let smooth = pipeline(
                device,
                &RenderPipelineDescriptor {
                    label: Some("Sun shadow smooth"),
                    layout: None,
                    vertex: VertexState {
                        module: &shadow_module,
                        entry_point: Some("triangle"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(FragmentState {
                        module: &shadow_module,
                        entry_point: Some("smooth_shadow"),
                        targets: &smooth_target,
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            );
            [temporal, smooth]
        });
        Compiled { passes, shadow }
    }

    pub(super) fn with_pipelines(
        device: &Device,
        compiled: Compiled,
        scene: &Scene<'_>,
        light: &TextureView,
        [width, height]: [u32; 2],
        sun_ctx: Option<(&TextureView, &History, &Buffer)>,
    ) -> Self {
        let label = Some("Diffuse filter");
        let make_tex = |name, format| {
            device
                .create_texture(&TextureDescriptor {
                    label: Some(name),
                    size: Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format,
                    usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let geometry = make_tex("Diffuse filter", TextureFormat::Rgba16Float);
        let [fine, medium, finish] = compiled.passes;
        let bind_wave = |pipeline: &RenderPipeline, input: &TextureView| {
            let views = [input, scene.depth, scene.albedo, &geometry];
            let entries: [_; 4] = std::array::from_fn(|i| BindGroupEntry {
                binding: i as u32,
                resource: BindingResource::TextureView(views[i]),
            });
            device.create_bind_group(&BindGroupDescriptor {
                label,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        let fine_group = bind_wave(&fine, light);
        let medium_group = bind_wave(&medium, scene.normals);
        let (finish_group, sun) =
            if let (Some([shadow_pipeline, smooth_pipeline]), Some((motion, history, uniform))) =
                (compiled.shadow, sun_ctx)
            {
                let raw = make_tex("Sun shadow raw", TextureFormat::Rg8Unorm);
                let hist = [
                    make_tex("Sun shadow history 0", TextureFormat::Rgba16Float),
                    make_tex("Sun shadow history 1", TextureFormat::Rgba16Float),
                ];
                let smooth = make_tex("Sun shadow smooth", TextureFormat::Rg16Float);
                let shadow_groups: [BindGroup; 2] = std::array::from_fn(|i| {
                    let entries = [
                        BindGroupEntry {
                            binding: 0,
                            resource: BindingResource::TextureView(&raw),
                        },
                        BindGroupEntry {
                            binding: 1,
                            resource: BindingResource::TextureView(&hist[i]),
                        },
                        BindGroupEntry {
                            binding: 2,
                            resource: BindingResource::TextureView(scene.depth),
                        },
                        BindGroupEntry {
                            binding: 3,
                            resource: BindingResource::TextureView(&geometry),
                        },
                        BindGroupEntry {
                            binding: 4,
                            resource: BindingResource::TextureView(motion),
                        },
                        BindGroupEntry {
                            binding: 5,
                            resource: history.params.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 6,
                            resource: history.tiles[i].as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 7,
                            resource: uniform.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 8,
                            resource: BindingResource::TextureView(scene.albedo),
                        },
                    ];
                    device.create_bind_group(&BindGroupDescriptor {
                        label: Some("Sun shadow"),
                        layout: &shadow_pipeline.get_bind_group_layout(0),
                        entries: &entries,
                    })
                });
                let smooth_groups: [BindGroup; 2] = std::array::from_fn(|i| {
                    let entries = [
                        BindGroupEntry {
                            binding: 1,
                            resource: BindingResource::TextureView(&hist[1 - i]),
                        },
                        BindGroupEntry {
                            binding: 2,
                            resource: BindingResource::TextureView(scene.depth),
                        },
                        BindGroupEntry {
                            binding: 3,
                            resource: BindingResource::TextureView(&geometry),
                        },
                    ];
                    device.create_bind_group(&BindGroupDescriptor {
                        label: Some("Sun shadow smooth"),
                        layout: &smooth_pipeline.get_bind_group_layout(0),
                        entries: &entries,
                    })
                });
                let finish_entries = [
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(light),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::TextureView(scene.depth),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: BindingResource::TextureView(scene.albedo),
                    },
                    BindGroupEntry {
                        binding: 3,
                        resource: BindingResource::TextureView(&geometry),
                    },
                    BindGroupEntry {
                        binding: 4,
                        resource: BindingResource::TextureView(&smooth),
                    },
                    BindGroupEntry {
                        binding: 5,
                        resource: uniform.as_entire_binding(),
                    },
                ];
                let finish_group = device.create_bind_group(&BindGroupDescriptor {
                    label: Some("Diffuse finish"),
                    layout: &finish.get_bind_group_layout(0),
                    entries: &finish_entries,
                });
                (
                    finish_group,
                    Some(SunFilter {
                        raw,
                        history: hist,
                        smooth,
                        shadow_pipeline,
                        smooth_pipeline,
                        shadow_groups,
                        smooth_groups,
                    }),
                )
            } else {
                (bind_wave(&finish, light), None)
            };
        Self {
            geometry,
            light: light.clone(),
            normal: scene.normals.clone(),
            passes: [
                (fine, fine_group),
                (medium, medium_group),
                (finish, finish_group),
            ],
            sun,
            parity: 0,
        }
    }

    pub(super) fn set_parity(&mut self, parity: usize) {
        self.parity = parity;
    }

    /// Use in place of the world normal for the opaque draw. Write the
    /// octahedral normal, previous reverse depth and signed tag. See the
    /// crate README for the combined and indirect tag layouts.
    /// Use slots 1..=15, negative for four-sample coverage. Zero marks sky.
    pub fn geometry(&self) -> &TextureView {
        &self.geometry
    }

    /// Direct light blends into colour. The last stage restores normal.xyz and previous depth.
    /// Only begin when tracing one sample. For a skipped draw, call
    /// [`crate::Bounce::forget`] without recording this pass or its stages.
    pub fn begin<'a>(
        &self,
        cmd: &'a mut CommandEncoder,
        colour: &TextureView,
        timestamp_writes: Option<RenderPassTimestampWrites<'_>>,
    ) -> RenderPass<'a> {
        let attach = |view, load| {
            Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load,
                    store: StoreOp::Store,
                },
            })
        };
        let colors = [
            attach(&self.light, LoadOp::Clear(Color::TRANSPARENT)),
            attach(colour, LoadOp::Load),
            self.sun
                .as_ref()
                .and_then(|s| attach(&s.raw, LoadOp::Clear(Color::TRANSPARENT))),
        ];
        let count = 2 + usize::from(self.sun.is_some());
        cmd.begin_render_pass(&RenderPassDescriptor {
            label: Some("Diffuse bounce"),
            color_attachments: &colors[..count],
            timestamp_writes,
            ..Default::default()
        })
    }

    /// Record the shadow temporal and step-1 spatial stages (for combined lighting)
    /// and the three wavelet scales, blending only the last into colour.
    pub fn stages<'a>(&'a self, colour: &'a TextureView) -> impl Iterator<Item = Stage<'a>> {
        let shadow = self.sun.as_ref().map(|sun| Stage {
            label: "Sun shadow",
            target: &sun.history[1 - self.parity],
            restore: None,
            pipeline: &sun.shadow_pipeline,
            group: &sun.shadow_groups[self.parity],
        });
        let smooth = self.sun.as_ref().map(|sun| Stage {
            label: "Sun shadow smooth",
            target: &sun.smooth,
            restore: None,
            pipeline: &sun.smooth_pipeline,
            group: &sun.smooth_groups[self.parity],
        });
        [
            shadow,
            smooth,
            Some(Stage {
                label: "Diffuse fine",
                target: &self.normal,
                restore: None,
                pipeline: &self.passes[0].0,
                group: &self.passes[0].1,
            }),
            Some(Stage {
                label: "Diffuse medium",
                target: &self.light,
                restore: None,
                pipeline: &self.passes[1].0,
                group: &self.passes[1].1,
            }),
            Some(Stage {
                label: "Diffuse finish",
                target: colour,
                restore: Some(&self.normal),
                pipeline: &self.passes[2].0,
                group: &self.passes[2].1,
            }),
        ]
        .into_iter()
        .flatten()
    }
}

pub struct Stage<'a> {
    pub label: &'static str,
    target: &'a TextureView,
    restore: Option<&'a TextureView>,
    pipeline: &'a RenderPipeline,
    group: &'a BindGroup,
}
impl Stage<'_> {
    pub fn draw(
        self,
        cmd: &mut CommandEncoder,
        timestamp_writes: Option<RenderPassTimestampWrites<'_>>,
    ) {
        let attach = |view, load| {
            Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load,
                    store: StoreOp::Store,
                },
            })
        };
        let clear = LoadOp::Clear(Color::TRANSPARENT);
        let output = attach(
            self.target,
            if self.restore.is_some() {
                LoadOp::Load
            } else {
                clear
            },
        );
        let colors = [output, self.restore.and_then(|v| attach(v, clear))];
        let mut pass = cmd.begin_render_pass(&RenderPassDescriptor {
            label: Some(self.label),
            color_attachments: &colors[..1 + usize::from(self.restore.is_some())],
            timestamp_writes,
            ..Default::default()
        });
        pass.set_pipeline(self.pipeline);
        pass.set_bind_group(0, self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}
