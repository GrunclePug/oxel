//! A diffuse reference for a renderer with a ray scene and a G-buffer.
//! The caller owns the meshes and builds the TLAS once for all lighting.
//! Submit one draw per view before changing its inputs.
pub mod upscale;
mod sources;
pub use sources::{Emitter, Sources};
mod filter;
pub use filter::Filter;
mod history;
use history::History;
pub use history::Motion;
mod surfaces;
pub use surfaces::{Span, Surfaces};
mod builds;
pub use builds::Builds;
use bytemuck::{Pod, Zeroable};
use wgpu::*;

/// Shared decoding for renderers reflecting the same packed faces.
/// Requires `Surface` and the `records` storage binding.
pub const RAY_MATERIAL: &str = concat!(include_str!("words.wgsl"), include_str!("record.wgsl"));
/// How long the record of a face is by the key of its [`Span`], for who writes them.
pub const RAY_WORDS: &str = include_str!("words.wgsl");
/// Finest-level cutout test shared by mirrors and the diffuse bounce.
/// Requires `RAY_MATERIAL` and the `leaves` texture array.
pub const RAY_COVERAGE: &str = include_str!("coverage.wgsl");
/// The same chart intersection for reflected and diffuse light.
pub const RAY_WATER: &str = include_str!("water.wgsl");

/// Zero samples disables the pass. Higher counts integrate one frozen draw,
/// even when the simulation and the camera keep moving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub samples: u32,
    /// Maximum number of independently changing patches per draw.
    pub patches: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            samples: 0,
            patches: 512,
        }
    }
}

/// One indivisible group (for instance the seam between two detail levels)
/// has its own fixed bound. Other changed patches take one slot each.
pub struct Budget {
    remaining: usize,
    deferred: usize,
}

impl Budget {
    pub fn new(settings: Settings) -> Self {
        Self {
            remaining: if settings.samples == 0 {
                usize::MAX
            } else {
                settings.patches
            },
            deferred: 0,
        }
    }

    /// On refusal keep the patch dirty. Do not submit its old shape.
    pub fn take(&mut self) -> bool {
        if self.remaining == 0 {
            self.deferred += 1;
            return false;
        }
        self.remaining -= 1;
        true
    }

    /// Skip lighting with an incomplete scene. A missing patch lets light in.
    pub fn complete(&self) -> bool {
        self.deferred == 0
    }
}

/// Column-major matrices, including the current sample offset. Depth is
/// reversed with zero at infinity. Both irradiances are linear RGB.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct View {
    pub clip: [[f32; 4]; 4],
    pub inverse: [[f32; 4]; 4],
    pub eye: [f32; 3],
    pub reach: f32,
    pub sun: [f32; 3],
    pub seed: u32,
    pub direct: [f32; 3],
    pub samples: u32,
    pub diffuse: [f32; 3],
    pub bias: f32,
}

/// All five resources must describe the same instant. Instances carry the
/// renderer's material keys in their custom data. No duplicate geometry.
pub struct Scene<'a> {
    pub instances: &'a Tlas,
    pub materials: &'a Buffer,
    pub depth: &'a TextureView,
    pub normals: &'a TextureView,
    pub albedo: &'a TextureView,
}

/// How the pass shares light with the existing picture.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lighting {
    /// Trace sunlight and indirect light, replacing the loaded RGB.
    Diffuse,
    /// The renderer has already shaded direct light. Add indirect radiance
    /// scaled by the fraction of ambient light it withheld in normal.w.
    Indirect,
    /// The renderer has withheld diffuse sun, local and ambient light.
    Combined,
}

/// Geometry for a renderer that also supplies four coverage samples
/// of opaque actors and a packed material table.
pub struct Guides<'a> {
    pub motion: Option<(&'a TextureView, [u32; 2])>,
    pub paint: &'a Surfaces,
    pub colour: &'a TextureView,
    pub depth: &'a TextureView,
}

#[derive(Clone, Copy)]
struct PipelineSpec {
    lighting: Lighting,
    guided: bool,
    filtered: bool,
    reused: bool,
    charted: bool,
    half: bool,
}

/// Pre-compiled pipelines for [`Bounce`] so shaders can compile off the render
/// thread and bind to live targets without a frame stall.
#[derive(Clone)]
pub struct Compiled {
    pipeline: RenderPipeline,
    direct: Option<RenderPipeline>,
    filter: Option<filter::Compiled>,
    lighting: Lighting,
    guided: bool,
    reused: bool,
    charted: bool,
    half: bool,
}

/// One per view. Recreate on a change of attachments, material buffer or
/// TLAS allocation. Rebuilding the contents needs no new bindings.
pub struct Bounce {
    pipeline: RenderPipeline,
    uniform: Buffer,
    sources: Sources,
    groups: Vec<BindGroup>,
    history: Option<History>,
    filter: Option<Filter>,
    fresh: Option<FreshHalf>,
}

/// Half-resolution incident light for a separate denoiser. Draw the bounce
/// into `light`, then add direct light and the current bounce to the scene.
pub struct FreshHalf {
    pub light: TextureView,
    pipeline: RenderPipeline,
    group: BindGroup,
}

impl FreshHalf {
    /// Load the opaque colour at full resolution. No previous frame is read.
    pub fn combine(&self, pass: &mut RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn composite(indirect: bool) -> ColorTargetState {
    ColorTargetState {
        format: TextureFormat::Rgba16Float,
        blend: indirect.then_some(BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor: BlendFactor::OneMinusSrcAlpha,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent::REPLACE,
        }),
        write_mask: ColorWrites::COLOR,
    }
}

impl Bounce {
    /// Supply WGSL for two functions. `mask(dice: f32) -> u32` selects the
    /// instance mask. `surface(hit: RayIntersection, p: vec3f, incoming: vec3f)
    /// -> Surface` returns world normal and diffuse reflectance. Binding 5 of
    /// group 0 is the caller's read-only storage buffer. `visible_surface`
    /// can recover a material from the G-buffer when it is visible.
    pub fn new(
        device: &Device,
        scene: Scene<'_>,
        material_shader: &str,
        lighting: Lighting,
    ) -> Self {
        Self::create(device, scene, material_shader, lighting, None, None, None)
    }

    pub fn guided(
        device: &Device,
        scene: Scene<'_>,
        material_shader: &str,
        guides: Guides<'_>,
    ) -> Self {
        Self::create(
            device,
            scene,
            material_shader,
            Lighting::Indirect,
            Some(guides),
            None,
            None,
        )
    }

    /// Reuse one sample per pixel and filter it before applying albedo.
    /// The spare linear RGBA16F target is only live during this pass.
    pub fn filtered(
        device: &Device,
        scene: Scene<'_>,
        material_shader: &str,
        guides: Guides<'_>,
        spare: &TextureView,
    ) -> Self {
        let _ = guides.motion.expect("filtered bounce requires motion");
        let filter = Filter::compile(device, false, false);
        Self::create(
            device,
            scene,
            material_shader,
            Lighting::Indirect,
            Some(guides),
            Some((filter, spare)),
            None,
        )
    }
    /// Compile the [`Bounce::combined`] and optional [`Filter`] pipelines without
    /// binding any view attachments. Pass the result to [`Bounce::combined_with`].
    pub fn compile_combined(
        device: &Device,
        material_shader: &str,
        reused: bool,
        filtered: bool,
        charted: bool,
    ) -> Compiled {
        Self::compile_combined_with(
            device,
            material_shader,
            reused,
            filtered,
            charted,
            |device, label, source| {
                device.create_shader_module(ShaderModuleDescriptor {
                    label: Some(label),
                    source: ShaderSource::Wgsl(source.into()),
                })
            },
            |device, desc| device.create_render_pipeline(desc),
        )
    }

    /// Like [`Bounce::compile_combined`], routing shader and pipeline creation
    /// through caller-supplied builders (for example disk caching and telemetry).
    pub fn compile_combined_with(
        device: &Device,
        material_shader: &str,
        reused: bool,
        filtered: bool,
        charted: bool,
        shader: impl FnMut(&Device, &str, &str) -> ShaderModule,
        pipeline: impl FnMut(&Device, &RenderPipelineDescriptor<'_>) -> RenderPipeline,
    ) -> Compiled {
        Self::compile_combined_mode_with(
            device,
            material_shader,
            reused,
            filtered,
            charted,
            false,
            shader,
            pipeline,
        )
    }

    /// Like [`Bounce::compile_combined_with`], selecting full- or half-resolution indirect bounce.
    /// With both reuse and filtering off, half resolution is for a jittered
    /// input to an external denoiser. See [`Bounce::fresh_half`].
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors compile_combined_with plus half-resolution flag"
    )]
    pub fn compile_combined_mode_with(
        device: &Device,
        material_shader: &str,
        reused: bool,
        filtered: bool,
        charted: bool,
        half: bool,
        mut shader: impl FnMut(&Device, &str, &str) -> ShaderModule,
        mut pipeline: impl FnMut(&Device, &RenderPipelineDescriptor<'_>) -> RenderPipeline,
    ) -> Compiled {
        let half = half && filtered == reused;
        let filter =
            filtered.then(|| Filter::compile_with(device, true, half, &mut shader, &mut pipeline));
        let (bounce, direct) = Self::compile_pipeline_with(
            device,
            material_shader,
            PipelineSpec {
                lighting: Lighting::Combined,
                guided: true,
                filtered,
                reused,
                charted,
                half,
            },
            &mut shader,
            &mut pipeline,
        );
        Compiled {
            pipeline: bounce,
            direct,
            filter,
            lighting: Lighting::Combined,
            guided: true,
            reused,
            charted,
            half,
        }
    }

    /// Bind pre-compiled [`Bounce::compile_combined`] pipelines to live attachments
    /// without compiling any shaders on the calling thread.
    pub fn combined_with(
        device: &Device,
        compiled: &Compiled,
        scene: Scene<'_>,
        guides: Guides<'_>,
        spare: Option<&TextureView>,
        chart: Option<&TextureView>,
    ) -> Self {
        assert!(
            compiled.lighting == Lighting::Combined
                && compiled.guided
                && compiled.reused == guides.motion.is_some()
                && compiled.filter.is_some() == spare.is_some()
                && compiled.charted == chart.is_some(),
            "precompiled bounce pipelines do not match the requested attachments"
        );
        let filter = compiled
            .filter
            .as_ref()
            .zip(spare)
            .map(|(pipes, target)| (pipes.clone(), target));
        Self::bind(
            device,
            (compiled.pipeline.clone(), compiled.direct.clone()),
            scene,
            Some(guides),
            filter,
            chart,
            compiled.half,
        )
    }

    /// Combined diffuse lighting with half-resolution indirect bounce and bilateral upsampling.
    pub fn combined_half(
        device: &Device,
        scene: Scene<'_>,
        material_shader: &str,
        guides: Guides<'_>,
        spare: &TextureView,
        chart: Option<&TextureView>,
    ) -> Self {
        let compiled = Self::compile_combined_mode_with(
            device,
            material_shader,
            guides.motion.is_some(),
            true,
            chart.is_some(),
            true,
            |device, label, source| {
                device.create_shader_module(ShaderModuleDescriptor {
                    label: Some(label),
                    source: ShaderSource::Wgsl(source.into()),
                })
            },
            |device, desc| device.create_render_pipeline(desc),
        );
        Self::combined_with(device, &compiled, scene, guides, Some(spare), chart)
    }

    /// Add diffuse direct and indirect light. Use the packed shares described
    /// in the README. Pass a spare target for filtered one-sample draws.
    /// An optional two-layer water chart uses the coordinates in [Sources].
    pub fn combined(
        device: &Device,
        scene: Scene<'_>,
        material_shader: &str,
        guides: Guides<'_>,
        spare: Option<&TextureView>,
        chart: Option<&TextureView>,
    ) -> Self {
        let compiled = Self::compile_combined(
            device,
            material_shader,
            guides.motion.is_some(),
            spare.is_some(),
            chart.is_some(),
        );
        Self::combined_with(device, &compiled, scene, guides, spare, chart)
    }

    /// Reevaluate lamp positions on every draw. Small movements, including
    /// the suspension of an idling truck, should not reset the entire view.
    pub fn illuminate(&mut self, sources: Sources) {
        if self.sources.discontinuous(&sources) {
            self.forget();
        }
        self.sources = sources;
    }

    pub fn filter(&self) -> Option<&Filter> {
        self.filter.as_ref()
    }

    pub fn fresh_half(&self) -> Option<&FreshHalf> {
        self.fresh.as_ref()
    }

    /// Assemble the WGSL source of a [`Bounce`] pass from the same flags
    /// used at pipeline creation.
    pub fn shader_source(
        material_shader: &str,
        combined: bool,
        indirect: bool,
        has_guides: bool,
        has_history: bool,
        filtered: bool,
        has_chart: bool,
    ) -> String {
        Self::shader_source_mode(
            material_shader,
            PipelineSpec {
                lighting: if combined {
                    Lighting::Combined
                } else if indirect {
                    Lighting::Indirect
                } else {
                    Lighting::Diffuse
                },
                guided: has_guides,
                filtered,
                reused: has_history,
                charted: has_chart,
                half: false,
            },
        )
    }

    /// Assemble the WGSL source of the half-resolution combined [`Bounce`] pass.
    pub fn shader_source_half(material_shader: &str, has_chart: bool) -> String {
        Self::shader_source_half_mode(material_shader, has_chart, true)
    }

    /// Like [`Self::shader_source_half`] with a choice of native or external filtering.
    pub fn shader_source_half_mode(
        material_shader: &str,
        has_chart: bool,
        filtered: bool,
    ) -> String {
        Self::shader_source_mode(
            material_shader,
            PipelineSpec {
                lighting: Lighting::Combined,
                guided: true,
                filtered,
                reused: filtered,
                charted: has_chart,
                half: true,
            },
        )
    }

    fn shader_source_mode(material_shader: &str, spec: PipelineSpec) -> String {
        let combined = spec.lighting == Lighting::Combined;
        let indirect = spec.lighting != Lighting::Diffuse;
        let has_guides = spec.guided;
        let has_history = spec.reused;
        let filtered = spec.filtered;
        let has_chart = spec.charted;
        let half = spec.half;
        let full = if combined {
            "const FULL=true;"
        } else {
            "const FULL=false;"
        };
        let half_const = if half {
            "const HALF=true;"
        } else {
            "const HALF=false;"
        };
        [
            include_str!("bounce.wgsl"),
            include_str!("sources.wgsl"),
            include_str!("guide.wgsl"),
            full,
            half_const,
            material_shader,
            if material_shader.contains("fn ground_underside(") {
                ""
            } else {
                "fn ground_underside(hit:RayIntersection)->bool { return false; }"
            },
            if has_guides { RAY_MATERIAL } else { "" },
            if has_guides { RAY_COVERAGE } else { "" },
            if has_chart { RAY_WATER } else { "" },
            if has_chart {
                include_str!("shore.wgsl")
            } else {
                "fn across_water(p:vec3f,way:vec3f,end:f32,what:u32)->vec4f{return vec4f(0.);}"
            },
            if has_history {
                include_str!("previous.wgsl")
            } else {
                ""
            },
            if filtered {
                if half {
                    concat!(
                        "const FILTERED=true;\n",
                        "struct Estimate { @location(0) light: vec4f, @location(1) direct: vec4f, @location(2) sun: vec4f }\n",
                        "fn finish_estimate(light:vec4f,direct:vec4f,sun:vec4f)->Estimate { return Estimate(light,direct,sun); }\n",
                        include_str!("estimate.wgsl"),
                        include_str!("reservoir.wgsl"),
                        include_str!("temporal.wgsl"),
                        include_str!("half_bounce.wgsl")
                    )
                } else if combined {
                    concat!(
                        "const FILTERED=true;\n",
                        "struct Estimate { @location(0) light: vec4f, @location(1) direct: vec4f, @location(2) sun: vec4f }\n",
                        "fn finish_estimate(light:vec4f,direct:vec4f,sun:vec4f)->Estimate { return Estimate(light,direct,sun); }\n",
                        include_str!("estimate.wgsl"),
                        include_str!("reservoir.wgsl"),
                        include_str!("temporal.wgsl")
                    )
                } else {
                    concat!(
                        "const FILTERED=true;\n",
                        "struct Estimate { @location(0) light: vec4f, @location(1) direct: vec4f }\n",
                        "fn finish_estimate(light:vec4f,direct:vec4f,sun:vec4f)->Estimate { return Estimate(light,direct); }\n",
                        include_str!("estimate.wgsl"),
                        include_str!("reservoir.wgsl"),
                        include_str!("temporal.wgsl")
                    )
                }
            } else if half {
                include_str!("fresh_half.wgsl")
            } else {
                concat!(
                    "const FILTERED=false; fn cached(p:vec3f,n:vec3f,light:vec3f)->vec3f{return light;}\n",
                    include_str!("raw.wgsl")
                )
            },
            if filtered {
                ""
            } else if has_history {
                include_str!("reuse.wgsl")
            } else {
                "fn clear_sample(pixel:vec2i) {}
                fn collect(pixel:vec2i,p:vec3f,n:vec3f,fresh:vec3f)->vec3f {return fresh;}"
            },
            if has_guides {
                concat!(include_str!("hits.wgsl"), include_str!("edges.wgsl"))
            } else {
                "fn accept(h:RayIntersection)->bool {return true;}
                 fn leaf_ratio(h:RayIntersection)->f32 {return 0.;}
                 fn edge(p:vec2i,z:f32,t:f32)->vec4f{return vec4f(0.);}"
            },
            if indirect {
                "const INDIRECT_ONLY = true;"
            } else {
                "const INDIRECT_ONLY = false;"
            },
        ]
        .join("\n")
    }

    fn compile_pipeline(
        device: &Device,
        material_shader: &str,
        lighting: Lighting,
        guided: bool,
        filtered: bool,
        reused: bool,
        charted: bool,
    ) -> RenderPipeline {
        Self::compile_pipeline_with(
            device,
            material_shader,
            PipelineSpec {
                lighting,
                guided,
                filtered,
                reused,
                charted,
                half: false,
            },
            |device, label, source| {
                device.create_shader_module(ShaderModuleDescriptor {
                    label: Some(label),
                    source: ShaderSource::Wgsl(source.into()),
                })
            },
            |device, desc| device.create_render_pipeline(desc),
        )
        .0
    }

    fn compile_pipeline_with(
        device: &Device,
        material_shader: &str,
        spec: PipelineSpec,
        mut shader: impl FnMut(&Device, &str, &str) -> ShaderModule,
        mut pipeline: impl FnMut(&Device, &RenderPipelineDescriptor<'_>) -> RenderPipeline,
    ) -> (RenderPipeline, Option<RenderPipeline>) {
        let indirect = spec.lighting != Lighting::Diffuse;
        let label = if spec.half {
            "Diffuse bounce half"
        } else {
            "Diffuse bounce"
        };
        let source = Self::shader_source_mode(material_shader, spec);
        let module = shader(device, label, &source);
        if spec.half {
            // A material can ignore the visible albedo or the material table.
            // Keep their bindings even when the compiler drops those reads.
            let incoming_layout = (!spec.filtered).then(|| Self::split_layout(device, spec, false));
            let indirect_targets = [Some(TextureFormat::Rgba16Float.into())];
            let bounce_pipe = pipeline(
                device,
                &RenderPipelineDescriptor {
                    label: Some(label),
                    layout: incoming_layout.as_ref(),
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
                        entry_point: Some("bounce_half"),
                        targets: &indirect_targets,
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            );
            let direct_targets = [
                Some(composite(true)),
                Some(TextureFormat::Rgba8Unorm.into()),
            ];
            let direct_layout = Self::split_layout(device, spec, true);
            let direct_pipe = pipeline(
                device,
                &RenderPipelineDescriptor {
                    label: Some("Diffuse direct"),
                    layout: Some(&direct_layout),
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
                        entry_point: Some("direct_light"),
                        targets: &direct_targets[..1 + usize::from(spec.filtered)],
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            );
            return (bounce_pipe, Some(direct_pipe));
        }
        let targets = if spec.filtered {
            if spec.lighting == Lighting::Combined {
                vec![
                    Some(TextureFormat::Rgba16Float.into()),
                    Some(composite(true)),
                    Some(TextureFormat::Rgba8Unorm.into()),
                ]
            } else {
                vec![
                    Some(TextureFormat::Rgba16Float.into()),
                    Some(composite(true)),
                ]
            }
        } else {
            vec![Some(composite(indirect))]
        };
        let bounce_pipe = pipeline(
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
                    entry_point: Some("bounce"),
                    targets: &targets,
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            },
        );
        (bounce_pipe, None)
    }

    fn split_layout(device: &Device, spec: PipelineSpec, direct: bool) -> PipelineLayout {
        let entry = |binding, ty| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let uniform = BindingType::Buffer {
            ty: BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let storage_ro = BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let storage_rw = BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only: false },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let tex_2d = |sample_type, multisampled| BindingType::Texture {
            sample_type,
            view_dimension: TextureViewDimension::D2,
            multisampled,
        };
        let float = TextureSampleType::Float { filterable: false };
        let mut entries = vec![
            entry(0, uniform),
            entry(
                1,
                BindingType::AccelerationStructure {
                    vertex_return: false,
                },
            ),
            entry(2, tex_2d(TextureSampleType::Depth, false)),
            entry(3, tex_2d(float, false)),
            entry(4, tex_2d(float, false)),
            // Binding 5 is the caller's material storage buffer, which `mask()` may read.
            entry(5, storage_ro),
        ];
        let array = BindingType::Texture {
            sample_type: float,
            view_dimension: TextureViewDimension::D2Array,
            multisampled: false,
        };
        entries.extend([entry(6, storage_ro), entry(7, array)]);
        if direct {
            entries.push(entry(10, tex_2d(float, false)));
        } else if spec.charted {
            entries.push(entry(16, array));
        }
        if spec.filtered {
            entries.extend([
                entry(8, tex_2d(float, true)),
                entry(9, tex_2d(TextureSampleType::Depth, true)),
                entry(11, uniform),
                entry(12, storage_ro),
                entry(14, storage_ro),
                entry(15, storage_rw),
            ]);
        }
        let label = Some(if direct {
            "Diffuse direct"
        } else {
            "Diffuse bounce half"
        });
        let group = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label,
            entries: &entries,
        });
        device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label,
            bind_group_layouts: &[Some(&group)],
            immediate_size: 0,
        })
    }

    fn create(
        device: &Device,
        scene: Scene<'_>,
        material_shader: &str,
        lighting: Lighting,
        guides: Option<Guides<'_>>,
        filter: Option<(filter::Compiled, &TextureView)>,
        chart: Option<&TextureView>,
    ) -> Self {
        let pipeline = Self::compile_pipeline(
            device,
            material_shader,
            lighting,
            guides.is_some(),
            filter.is_some(),
            guides.as_ref().and_then(|g| g.motion).is_some(),
            chart.is_some(),
        );
        Self::bind(
            device,
            (pipeline, None),
            scene,
            guides,
            filter,
            chart,
            false,
        )
    }

    fn bind(
        device: &Device,
        (pipeline, direct_pipeline): (RenderPipeline, Option<RenderPipeline>),
        scene: Scene<'_>,
        guides: Option<Guides<'_>>,
        filter: Option<(filter::Compiled, &TextureView)>,
        chart: Option<&TextureView>,
        half: bool,
    ) -> Self {
        let label = Some("Diffuse bounce");
        let tracking = guides.as_ref().and_then(|g| g.motion);
        let filtered = filter.is_some();
        let stride = if filtered && !half { 1 } else { 2 };
        let history = tracking.map(|(_, size)| History::new(device, size, stride, filtered));
        let uniform = device.create_buffer(&BufferDescriptor {
            label,
            size: (size_of::<View>() + size_of::<Sources>()) as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut filter_out = None;
        let geom_view = if let Some((compiled, target)) = filter {
            let (motion, size) = tracking.expect("filtered lighting requires motion");
            let sun_ctx = history.as_ref().map(|h| (motion, h, &uniform));
            let f = Filter::with_pipelines(device, compiled, &scene, target, size, sun_ctx);
            let geom = f.geometry().clone();
            filter_out = Some((f, motion, size));
            geom
        } else {
            scene.normals.clone()
        };
        let mut resources = vec![
            uniform.as_entire_binding(),
            scene.instances.as_binding(),
            BindingResource::TextureView(scene.depth),
            BindingResource::TextureView(&geom_view),
            BindingResource::TextureView(scene.albedo),
            scene.materials.as_entire_binding(),
        ];
        if let Some(g) = guides {
            resources.extend([
                g.paint.faces.as_entire_binding(),
                BindingResource::TextureView(&g.paint.leaves),
                BindingResource::TextureView(g.colour),
                BindingResource::TextureView(g.depth),
            ]);
        }
        let make_subset = |pipe: &RenderPipeline,
                           name: Option<&str>,
                           resources: &[BindingResource<'_>],
                           skip: &[usize],
                           include_chart: bool| {
            let mut entries: Vec<_> = resources
                .iter()
                .enumerate()
                .filter(|(i, _)| !skip.contains(i))
                .map(|(i, r)| BindGroupEntry {
                    binding: i as u32,
                    resource: r.clone(),
                })
                .collect();
            if include_chart && let Some(chart) = chart {
                entries.push(BindGroupEntry {
                    binding: 16,
                    resource: BindingResource::TextureView(chart),
                });
            }
            device.create_bind_group(&BindGroupDescriptor {
                label: name,
                layout: &pipe.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        let mut direct_stage = None;
        let mut fresh = None;
        let groups = if let (Some(h), Some((motion, _))) = (&history, tracking) {
            resources.extend([
                BindingResource::TextureView(motion),
                h.params.as_entire_binding(),
                h.tiles[0].as_entire_binding(),
                h.tiles[1].as_entire_binding(),
            ]);
            if let Some(world) = &h.world {
                resources.extend(world.iter().map(Buffer::as_entire_binding));
            }
            // Half-res indirect (`bounce_half`) omits MSAA coverage (8, 9);
            // full-res direct (`direct_light`) omits next_samples (13) and chart (16).
            let bounce_skip: &[usize] = if half { &[8, 9] } else { &[] };
            let first = make_subset(&pipeline, label, &resources, bounce_skip, true);
            let direct_first = direct_pipeline
                .as_ref()
                .map(|dp| make_subset(dp, Some("Diffuse direct"), &resources, &[13], false));
            if h.world.is_some() {
                resources.swap(14, 15);
            }
            resources.swap(12, 13);
            let second = make_subset(&pipeline, label, &resources, bounce_skip, true);
            if let (Some(dp), Some(df)) = (direct_pipeline, direct_first) {
                let ds = make_subset(&dp, Some("Diffuse direct"), &resources, &[13], false);
                direct_stage = Some((dp, [df, ds]));
            }
            vec![first, second]
        } else if half {
            let size = scene.depth.texture().size();
            let light = filter::attachment(
                device,
                "Fresh diffuse bounce",
                TextureFormat::Rgba16Float,
                [size.width.div_ceil(2), size.height.div_ceil(2)],
            );
            let first = make_subset(&pipeline, label, &resources, &[8, 9], true);
            let direct = direct_pipeline.expect("half resolution needs a direct pass");
            resources.push(BindingResource::TextureView(&light));
            let group = make_subset(&direct, Some("Diffuse direct"), &resources, &[8, 9], false);
            fresh = Some(FreshHalf {
                light,
                pipeline: direct,
                group,
            });
            vec![first]
        } else {
            vec![make_subset(&pipeline, label, &resources, &[], true)]
        };
        let filter = filter_out.map(|(mut f, _, _)| {
            if let Some(ds) = direct_stage {
                f.attach_direct(ds);
            }
            f
        });
        Self {
            pipeline,
            uniform,
            sources: Sources::default(),
            groups,
            history,
            filter,
            fresh,
        }
    }

    pub fn reuses(&self) -> bool {
        self.history.is_some()
    }

    pub fn half(&self) -> bool {
        self.fresh.is_some() || self.filter.as_ref().is_some_and(Filter::is_half)
    }

    pub fn forget(&mut self) {
        if let Some(h) = &mut self.history {
            h.forget();
        }
    }

    /// As in [`Self::illuminate`], replacing the sky from a GPU buffer holding
    /// five RGBA cosine integrals (level first), then scale, along, up and
    /// across as in [`Sources`]. Record before opening the pass. Queue writes
    /// in `frame` precede all commands in the submission.
    pub fn illuminate_sky(
        &mut self,
        cmd: &mut CommandEncoder,
        mut sources: Sources,
        sky: Option<&Buffer>,
    ) {
        sources.sky_across[3] = if sky.is_some() { 1. } else { 0. };
        self.illuminate(sources);
        let Some(sky) = sky else {
            return;
        };
        cmd.copy_buffer_to_buffer(
            sky,
            0,
            &self.uniform,
            std::mem::offset_of!(View, diffuse) as u64,
            12,
        );
        cmd.copy_buffer_to_buffer(
            sky,
            5 * 16,
            &self.uniform,
            (size_of::<View>() + std::mem::offset_of!(Sources, sky_scale)) as u64,
            4 * 16,
        );
    }

    pub fn frame(
        &mut self,
        queue: &Queue,
        pass: &mut RenderPass<'_>,
        mut view: View,
        motion: Motion,
    ) {
        if view.samples == 0 {
            self.forget();
            return;
        }
        let i = self
            .history
            .as_mut()
            .map_or(0, |h| h.update(queue, &mut view, motion));
        if let Some(filter) = &mut self.filter {
            filter.set_parity(i);
        }
        self.record(queue, pass, &view, i);
    }

    /// Draw into loaded linear RGBA16F. Keep sky, distant surfaces and alpha.
    pub fn draw(&self, queue: &Queue, pass: &mut RenderPass<'_>, view: &View) {
        assert!(!self.reuses(), "use frame() with motion for temporal reuse");
        self.record(queue, pass, view, 0);
    }

    fn record(&self, queue: &Queue, pass: &mut RenderPass<'_>, view: &View, index: usize) {
        if view.samples == 0 {
            return;
        }
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(view));
        queue.write_buffer(
            &self.uniform,
            size_of::<View>() as u64,
            bytemuck::bytes_of(&self.sources),
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.groups[index], &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_over_budget_are_deferred_not_forgotten() {
        let settings = Settings {
            samples: 1,
            patches: 2,
        };
        let mut dirty = [true, false, true, true];
        for ready in [false, true] {
            let mut budget = Budget::new(settings);
            for changed in &mut dirty {
                if *changed && budget.take() {
                    *changed = false;
                }
            }
            assert_eq!(budget.complete(), ready);
        }
        assert_eq!(dirty, [false; 4]);
    }

    #[test]
    fn disabled_does_not_limit_other_lighting() {
        let off = Settings::default();
        assert_eq!(off.samples, 0);
        let mut budget = Budget::new(off);
        assert!((0..=off.patches).all(|_| budget.take()));
        assert!(budget.complete());
    }
}
