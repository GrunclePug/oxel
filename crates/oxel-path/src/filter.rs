use super::{Scene, composite};
use wgpu::*;

/// One packed geometry attachment, the normal target as scratch and the
/// caller's spare HDR attachment. No allocations while recording draws.
pub struct Filter {
    geometry: TextureView,
    light: TextureView,
    normal: TextureView,
    passes: [(RenderPipeline, BindGroup); 3],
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

    pub(super) fn compile(device: &Device, full: bool) -> [RenderPipeline; 3] {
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
    ) -> [RenderPipeline; 3] {
        let code = format!(
            "const FULL={full};\n{}\n{}",
            include_str!("guide.wgsl"),
            include_str!("wavelet.wgsl")
        );
        let module = shader(device, "Diffuse filter", &code);
        let single = [Some(TextureFormat::Rgba16Float.into())];
        let finish = [
            Some(composite(true)),
            Some(TextureFormat::Rgba16Float.into()),
        ];
        [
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
        })
    }

    pub(super) fn with_pipelines(
        device: &Device,
        pipelines: [RenderPipeline; 3],
        scene: &Scene<'_>,
        light: &TextureView,
        [width, height]: [u32; 2],
    ) -> Self {
        let label = Some("Diffuse filter");
        let geometry = device
            .create_texture(&TextureDescriptor {
                label,
                size: Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba16Float,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let [fine, medium, finish] = pipelines;
        let passes =
            [(fine, light), (medium, scene.normals), (finish, light)].map(|(pipeline, input)| {
                let views = [input, scene.depth, scene.albedo, &geometry];
                let entries: [_; 4] = std::array::from_fn(|i| BindGroupEntry {
                    binding: i as u32,
                    resource: BindingResource::TextureView(views[i]),
                });
                let group = device.create_bind_group(&BindGroupDescriptor {
                    label,
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &entries,
                });
                (pipeline, group)
            });
        Self {
            geometry,
            light: light.clone(),
            normal: scene.normals.clone(),
            passes,
        }
    }

    pub(super) fn new(
        device: &Device,
        scene: &Scene<'_>,
        light: &TextureView,
        size: [u32; 2],
        full: bool,
    ) -> Self {
        Self::with_pipelines(device, Self::compile(device, full), scene, light, size)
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
        let colors = [
            (&self.light, LoadOp::Clear(Color::TRANSPARENT)),
            (colour, LoadOp::Load),
        ]
        .map(|(view, load)| {
            Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load,
                    store: StoreOp::Store,
                },
            })
        });
        cmd.begin_render_pass(&RenderPassDescriptor {
            label: Some("Diffuse bounce"),
            color_attachments: &colors,
            timestamp_writes,
            ..Default::default()
        })
    }

    /// Record the three wavelet scales, blending only the last into colour.
    pub fn stages<'a>(&'a self, colour: &'a TextureView) -> impl Iterator<Item = Stage<'a>> {
        let targets = [
            ("Diffuse fine", &self.normal),
            ("Diffuse medium", &self.light),
            ("Diffuse finish", colour),
        ];
        targets
            .into_iter()
            .zip(&self.passes)
            .map(|((label, target), (pipeline, group))| Stage {
                label,
                target,
                restore: (label == "Diffuse finish").then_some(&self.normal),
                pipeline,
                group,
            })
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
