use super::{gpu::*, meter::Meter};
use wgpu::*;

/// Texels along a side. With 2048 they show as steps in the shade of leaves. A map has 38 MB.
pub const SHADOW_SIZE: u32 = 3072;
pub const CASCADES: usize = 4;

fn whole(texture: &Texture) -> TextureView {
    texture.create_view(&Default::default())
}

/// The layout of group 0 in every pass that shades a surface.
pub fn scene_layout(gpu: &Gpu, traced: bool) -> BindGroupLayout {
    // Airborne matter is lit in compute passes by the same light.
    let everywhere = |entry| BindGroupLayoutEntry {
        visibility: ShaderStages::VERTEX_FRAGMENT | ShaderStages::COMPUTE,
        ..entry
    };
    // So is the ground once for each vertex, for rays that meet it.
    let coloured = |entry| BindGroupLayoutEntry {
        visibility: ShaderStages::FRAGMENT | ShaderStages::COMPUTE,
        ..entry
    };
    let material = |binding| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT | ShaderStages::COMPUTE,
        ty: BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let rays = BindGroupLayoutEntry {
        binding: 25,
        visibility: ShaderStages::FRAGMENT | ShaderStages::COMPUTE,
        ty: BindingType::AccelerationStructure {
            vertex_return: false,
        },
        count: None,
    };
    let entries = [
        everywhere(uniform_entry(0)),
        everywhere(texture_entry(
            1,
            TextureSampleType::Depth,
            TextureViewDimension::D2Array,
        )),
        everywhere(sampler_entry(2, SamplerBindingType::Comparison)),
        coloured(texture_entry(3, FLOAT, TextureViewDimension::D2Array)),
        everywhere(sampler_entry(4, SamplerBindingType::Filtering)),
        coloured(texture_entry(5, FLOAT, TextureViewDimension::D2)),
        everywhere(sampler_entry(6, SamplerBindingType::Filtering)),
        everywhere(texture_entry(8, FLOAT, TextureViewDimension::D2Array)),
        everywhere(texture_entry(9, FLOAT, TextureViewDimension::D3)),
        everywhere(texture_entry(10, FLOAT, TextureViewDimension::D2Array)),
        everywhere(texture_entry(11, FLOAT, TextureViewDimension::D3)),
        coloured(texture_entry(13, FLOAT, TextureViewDimension::D2Array)),
        everywhere(texture_entry(14, FLOAT, TextureViewDimension::D2Array)),
        everywhere(texture_entry(15, FLOAT, TextureViewDimension::D2Array)),
        coloured(texture_entry(16, FLOAT, TextureViewDimension::D2Array)),
        coloured(texture_entry(17, FLOAT, TextureViewDimension::D2)),
        everywhere(texture_entry(18, FLOAT, TextureViewDimension::D2Array)),
        everywhere(texture_entry(19, FLOAT, TextureViewDimension::D2Array)),
        everywhere(texture_entry(20, FLOAT, TextureViewDimension::D2Array)),
        everywhere(texture_entry(21, FLOAT, TextureViewDimension::D3)),
        super::weathered::entry(22),
        coloured(texture_entry(23, FLOAT, TextureViewDimension::D2Array)),
        everywhere(texture_entry(24, FLOAT, TextureViewDimension::D2Array)),
        everywhere(texture_entry(26, FLOAT, TextureViewDimension::D2)),
        everywhere(texture_entry(27, FLOAT, TextureViewDimension::D2)),
        coloured(texture_entry(28, FLOAT, TextureViewDimension::D2Array)),
        super::marks::entry(29),
        coloured(texture_entry(32, FLOAT, TextureViewDimension::D2Array)),
        rays,
        material(30),
        material(31),
        coloured(texture_entry(33, FLOAT, TextureViewDimension::D2Array)),
        coloured(texture_entry(34, FLOAT, TextureViewDimension::D2)),
    ];
    // The scene, material buffers and coverage maps travel together.
    let entries = &entries[..entries.len() - 5 * usize::from(!traced)];
    gpu.device
        .create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Frame and lighting"),
            entries,
        })
}

/// The layout of group 0 in the passes that only write heights or depths.
pub fn cascade_layout(device: &Device) -> BindGroupLayout {
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Sunlight pass"),
        entries: &[
            uniform_entry(0),
            BindGroupLayoutEntry {
                visibility: ShaderStages::VERTEX_FRAGMENT,
                ..sampler_entry(6, SamplerBindingType::Filtering)
            },
            uniform_entry(12),
            // The water that bends the light, see `shadow_clip`.
            BindGroupLayoutEntry {
                visibility: ShaderStages::VERTEX_FRAGMENT,
                ..texture_entry(18, FLOAT, TextureViewDimension::D2Array)
            },
            sampler_entry(4, SamplerBindingType::Filtering),
            texture_entry(13, FLOAT, TextureViewDimension::D2Array),
            texture_entry(16, FLOAT, TextureViewDimension::D2Array),
            BindGroupLayoutEntry {
                visibility: ShaderStages::VERTEX_FRAGMENT | ShaderStages::COMPUTE,
                ..super::weathered::entry(22)
            },
        ],
    })
}

/// Everything group 0 of a shaded pass reads. The tables for the sun and the
/// style change on their own, so the group is rebuilt from its parts.
pub struct Tables {
    frame: Buffer,
    shadow: TextureView,
    compare: Sampler,
    pub packs: TextureView,
    repeat: Sampler,
    pub(super) reflectance: TextureView,
    lookup: Sampler,
    pub sky: TextureView,
    access: TextureView,
    pub irradiance: TextureView,
    noise: TextureView,
    imprints: TextureView,
    veils: TextureView,
    tracks: TextureView,
    haze: TextureView,
    wakes: TextureView,
    pub chart: TextureView,
    net: TextureView,
    churns: TextureView,
    sheets: TextureView,
    swells: TextureView,
    pub marks: TextureView,
    /// Their air with its light, and its rain.
    pub clouds: Option<[TextureView; 3]>,
    pub shroud: Option<TextureView>,
    weather: TextureView,
    pub afar: TextureView,
}

pub struct Shadows {
    pub views: [TextureView; CASCADES],
    /// The same with crowns alone, on a card that follows rays, see [`Actors::crowns`](crate::Actors::crowns).
    pub crowns: Vec<TextureView>,
    pub groups: [BindGroup; CASCADES],
}

impl Shadows {
    fn maps(
        device: &Device,
        rays: bool,
    ) -> (TextureView, [TextureView; CASCADES], Vec<TextureView>) {
        let map = device.create_texture(&TextureDescriptor {
            label: Some("Solar visibility"),
            size: Extent3d {
                width: SHADOW_SIZE,
                height: SHADOW_SIZE,
                depth_or_array_layers: (CASCADES * if rays { 2 } else { 1 }) as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: DEPTH,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = |layer| {
            map.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2),
                base_array_layer: layer as u32,
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        let views = std::array::from_fn(view);
        let crowns = (CASCADES..map.depth_or_array_layers() as usize)
            .map(view)
            .collect();
        (whole(&map), views, crowns)
    }

    pub fn trace(&mut self, device: &Device, tables: &mut Tables, rays: bool) {
        (tables.shadow, self.views, self.crowns) = Self::maps(device, rays);
    }
}

impl Tables {
    pub fn new(
        gpu: &Gpu,
        frame: &Buffer,
        cascade: &BindGroupLayout,
        packs: TextureView,
        (survey, standing): (&super::daylight::Survey, &super::irradiance::Standing),
        access: Option<&[u8]>,
        [
            imprints,
            veils,
            tracks,
            haze,
            wakes,
            chart,
            net,
            churns,
            sheets,
            swells,
            noise,
            weather,
        ]: [TextureView; 12],
    ) -> anyhow::Result<(Self, Shadows)> {
        let device = &gpu.device;
        let (shadow, views, crowns) = Shadows::maps(device, false);
        let linear = SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        };
        let lookup = device.create_sampler(&SamplerDescriptor {
            mipmap_filter: MipmapFilterMode::Linear,
            ..linear.clone()
        });
        let repeat = super::pack::sampler(device);
        let groups = std::array::from_fn(|layer| {
            let index = util::DeviceExt::create_buffer_init(
                device,
                &util::BufferInitDescriptor {
                    label: Some("Cascade index"),
                    contents: bytemuck::cast_slice(&[layer as u32, 0, 0, 0]),
                    usage: BufferUsages::UNIFORM,
                },
            );
            device.create_bind_group(&BindGroupDescriptor {
                label: Some("Sunlight pass"),
                layout: cascade,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: frame.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 4,
                        resource: BindingResource::Sampler(&repeat),
                    },
                    BindGroupEntry {
                        binding: 6,
                        resource: BindingResource::Sampler(&lookup),
                    },
                    BindGroupEntry {
                        binding: 13,
                        resource: BindingResource::TextureView(&imprints),
                    },
                    BindGroupEntry {
                        binding: 16,
                        resource: BindingResource::TextureView(&veils),
                    },
                    BindGroupEntry {
                        binding: 12,
                        resource: index.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 22,
                        resource: BindingResource::TextureView(&weather),
                    },
                    BindGroupEntry {
                        binding: 18,
                        resource: BindingResource::TextureView(&chart),
                    },
                ],
            })
        });
        let tables = Self {
            frame: frame.clone(),
            shadow,
            compare: device.create_sampler(&SamplerDescriptor {
                compare: Some(CompareFunction::LessEqual),
                ..linear
            }),
            packs,
            repeat,
            reflectance: super::reflectance::table(gpu),
            lookup,
            sky: super::daylight::table(gpu, survey),
            access: super::access::table(gpu, access)?,
            irradiance: standing.view(),
            noise,
            imprints,
            veils,
            tracks,
            haze,
            wakes,
            chart,
            net,
            churns,
            sheets,
            swells,
            clouds: None,
            shroud: None,
            marks: super::marks::upload(gpu, &[]),
            weather,
            afar: super::afar::nothing(device),
        };
        Ok((
            tables,
            Shadows {
                views,
                crowns,
                groups,
            },
        ))
    }

    /// Swap the six water texture views (`wakes`, `chart`, `net`, `churns`, `sheets`, `swells`)
    /// when lazily creating or releasing water GPU resources.
    pub fn set_water(&mut self, [wakes, chart, net, churns, sheets, swells]: [TextureView; 6]) {
        (
            self.wakes,
            self.chart,
            self.net,
            self.churns,
            self.sheets,
            self.swells,
        ) = (wakes, chart, net, churns, sheets, swells);
    }

    pub fn water_inputs(&self) -> (&TextureView, &Sampler) {
        (&self.noise, &self.repeat)
    }

    /// Rebuild cascade bind groups after swapping the water chart view.
    pub fn cascade_groups(
        &self,
        device: &Device,
        cascade: &BindGroupLayout,
    ) -> [BindGroup; CASCADES] {
        std::array::from_fn(|layer| {
            let index = util::DeviceExt::create_buffer_init(
                device,
                &util::BufferInitDescriptor {
                    label: Some("Cascade index"),
                    contents: bytemuck::cast_slice(&[layer as u32, 0, 0, 0]),
                    usage: BufferUsages::UNIFORM,
                },
            );
            device.create_bind_group(&BindGroupDescriptor {
                label: Some("Sunlight pass"),
                layout: cascade,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: self.frame.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 4,
                        resource: BindingResource::Sampler(&self.repeat),
                    },
                    BindGroupEntry {
                        binding: 13,
                        resource: BindingResource::TextureView(&self.imprints),
                    },
                    BindGroupEntry {
                        binding: 16,
                        resource: BindingResource::TextureView(&self.veils),
                    },
                    BindGroupEntry {
                        binding: 6,
                        resource: BindingResource::Sampler(&self.lookup),
                    },
                    BindGroupEntry {
                        binding: 12,
                        resource: index.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 22,
                        resource: BindingResource::TextureView(&self.weather),
                    },
                    BindGroupEntry {
                        binding: 18,
                        resource: BindingResource::TextureView(&self.chart),
                    },
                ],
            })
        })
    }

    /// Group 0 of a pass that writes heights or depths by a frame of its own.
    pub fn below(&self, device: &Device, cascade: &BindGroupLayout, frame: &Buffer) -> BindGroup {
        let index = util::DeviceExt::create_buffer_init(
            device,
            &util::BufferInitDescriptor {
                label: Some("Cascade index"),
                contents: &[0; 16],
                usage: BufferUsages::UNIFORM,
            },
        );
        let entry = |binding, resource| BindGroupEntry { binding, resource };
        device.create_bind_group(&BindGroupDescriptor {
            label: Some("Pass below the ground"),
            layout: cascade,
            entries: &[
                entry(0, frame.as_entire_binding()),
                entry(4, BindingResource::Sampler(&self.repeat)),
                entry(6, BindingResource::Sampler(&self.lookup)),
                entry(13, BindingResource::TextureView(&self.imprints)),
                entry(16, BindingResource::TextureView(&self.veils)),
                entry(12, index.as_entire_binding()),
                entry(18, BindingResource::TextureView(&self.chart)),
                entry(22, BindingResource::TextureView(&self.weather)),
            ],
        })
    }

    /// `casters` is what rays may meet, on a card that has them.
    pub fn group(
        &self,
        device: &Device,
        layout: &BindGroupLayout,
        casters: Option<super::rays::Shading<'_>>,
        mirror: Option<&TextureView>,
    ) -> BindGroup {
        let view = BindingResource::TextureView;
        // In clear weather the shader skips these. Share compatible bindings.
        let [air, _, fields] = self
            .clouds
            .as_ref()
            .map_or([&self.noise, &self.noise, &self.reflectance], |views| {
                views.each_ref()
            });
        let mut entries = vec![
            (0, self.frame.as_entire_binding()),
            (1, view(&self.shadow)),
            (2, BindingResource::Sampler(&self.compare)),
            (3, view(&self.packs)),
            (4, BindingResource::Sampler(&self.repeat)),
            (5, view(&self.reflectance)),
            (6, BindingResource::Sampler(&self.lookup)),
            (8, view(&self.sky)),
            (9, view(&self.access)),
            (10, view(&self.irradiance)),
            (11, view(&self.noise)),
            (13, view(&self.imprints)),
            (14, view(&self.haze)),
            (15, view(&self.wakes)),
            (16, view(&self.veils)),
            (17, view(&self.tracks)),
            (18, view(&self.chart)),
            (19, view(&self.net)),
            (20, view(&self.churns)),
            (21, view(air)),
            (26, view(mirror.unwrap_or(&self.reflectance))),
            (27, view(fields)),
            (28, view(self.shroud.as_ref().unwrap_or(&self.packs))),
            (22, view(&self.weather)),
            (23, view(&self.sheets)),
            (24, view(&self.swells)),
            (29, view(&self.marks)),
            (32, view(&self.afar)),
        ];
        if let Some(super::rays::Shading {
            scene,
            ground,
            paint,
            leaves,
            grass,
        }) = casters
        {
            entries.extend([
                (25, scene.as_binding()),
                (30, ground.as_entire_binding()),
                (31, paint.as_entire_binding()),
                (33, view(leaves)),
                (34, view(grass.unwrap_or(&self.reflectance))),
            ]);
        }
        let entries: Vec<_> = entries
            .into_iter()
            .map(|(binding, resource)| BindGroupEntry { binding, resource })
            .collect();
        device.create_bind_group(&BindGroupDescriptor {
            label: Some("Frame and lighting"),
            layout,
            entries: &entries,
        })
    }
}

/// A linear HDR picture and its successively wider reflections.
/// Sampling a single level while drawing the next keeps the two disjoint.
pub(crate) struct Filtered {
    pub view: TextureView,
    levels: Vec<(TextureView, BindGroup)>,
}

impl Filtered {
    pub fn new(
        device: &Device,
        layout: &BindGroupLayout,
        size: [u32; 2],
        count: u32,
        label: &str,
    ) -> Self {
        let image = device.create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: count,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: HDR,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let linear = device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let levels = (0..count)
            .map(|level| {
                let view = image.create_view(&TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                });
                let read = group(
                    device,
                    layout,
                    &[
                        BindingResource::TextureView(&view),
                        BindingResource::Sampler(&linear),
                    ],
                );
                (view, read)
            })
            .collect();
        Self {
            view: image.create_view(&Default::default()),
            levels,
        }
    }
    pub fn level(&self, index: usize) -> &TextureView {
        &self.levels[index].0
    }
    pub fn filter_from(
        &self,
        first: usize,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        pipeline: &RenderPipeline,
        label: &'static str,
    ) {
        let levels = self.levels[first..].windows(2);
        let count = levels.len();
        if count == 0 {
            return;
        }
        // A replay records one duration per name. Measure the full
        // filter from the first pass through the last one.
        let span = meter.pass(label);
        for (i, pair) in levels.enumerate() {
            let stamps = span.as_ref().filter(|_| i == 0 || i + 1 == count).map(|s| {
                RenderPassTimestampWrites {
                    query_set: s.query_set,
                    beginning_of_pass_write_index: s
                        .beginning_of_pass_write_index
                        .filter(|_| i == 0),
                    end_of_pass_write_index: s.end_of_pass_write_index.filter(|_| i + 1 == count),
                }
            });
            let mut p = timed_pass(cmd, label, Some(&pair[1].0), None, true, stamps);
            p.set_pipeline(pipeline);
            p.set_bind_group(1, &pair[0].1, &[]);
            p.draw(0..3, 0..1);
        }
    }
}

/// Multisampled colour and depth of the opaque pass.
pub struct Coverage {
    pub color: TextureView,
    pub depth: TextureView,
    pub group: BindGroup,
}
impl Coverage {
    pub fn layout(device: &Device) -> BindGroupLayout {
        let entry = |binding, sample_type| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type,
                view_dimension: TextureViewDimension::D2,
                multisampled: true,
            },
            count: None,
        };
        device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Covered samples"),
            entries: &[
                entry(0, TextureSampleType::Float { filterable: false }),
                entry(1, TextureSampleType::Depth),
            ],
        })
    }
    pub fn new(device: &Device, layout: &BindGroupLayout, size: [u32; 2]) -> Self {
        let make = |label, format| {
            whole(&device.create_texture(&TextureDescriptor {
                label: Some(label),
                size: Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: SAMPLES,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            }))
        };
        let color = make("Covered radiance", HDR);
        let depth = make("Covered depth", DEPTH);
        let group = group(
            device,
            layout,
            &[
                BindingResource::TextureView(&color),
                BindingResource::TextureView(&depth),
            ],
        );
        Self {
            color,
            depth,
            group,
        }
    }
}

pub struct Layer {
    pub(crate) color: Texture,
    pub(crate) depth: Texture,
    pub view: TextureView,
    pub z: TextureView,
    sampler: Sampler,
    pub group: BindGroup,
}

impl Layer {
    pub fn new(
        device: &Device,
        layout: &BindGroupLayout,
        size: [u32; 2],
        usage: TextureUsages,
        clouds: &TextureView,
    ) -> Self {
        let usage = usage | TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT;
        let color = texture(device, "Radiance", size, HDR, usage);
        let depth = texture(
            device,
            "Occlusion",
            size,
            DEPTH,
            usage & !TextureUsages::STORAGE_BINDING,
        );
        let view = color.create_view(&Default::default());
        let z = depth.create_view(&Default::default());
        let sampler = Self::sampler(device);
        let group = Self::bind(device, layout, [&view, &z, clouds], &sampler);
        Self {
            color,
            depth,
            view,
            z,
            sampler,
            group,
        }
    }
    /// What a pass sees behind it: a picture, its depths, and a coarser one of soft
    /// things before it.
    pub fn seen(
        device: &Device,
        layout: &BindGroupLayout,
        [view, z, soft]: [&TextureView; 3],
    ) -> BindGroup {
        Self::bind(device, layout, [view, z, soft], &Self::sampler(device))
    }
    fn sampler(device: &Device) -> Sampler {
        device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        })
    }
    pub fn with_colour(
        &self,
        device: &Device,
        layout: &BindGroupLayout,
        colour: &TextureView,
        soft: &TextureView,
    ) -> BindGroup {
        Self::bind(device, layout, [colour, &self.z, soft], &self.sampler)
    }
    pub fn with_water(
        &self,
        device: &Device,
        layout: &BindGroupLayout,
        colour: &TextureView,
        soft: &TextureView,
        half: &Buffer,
    ) -> BindGroup {
        let texture = BindingResource::TextureView;
        group(
            device,
            layout,
            &[
                texture(colour),
                texture(&self.z),
                BindingResource::Sampler(&self.sampler),
                texture(soft),
                half.as_entire_binding(),
            ],
        )
    }
    fn bind(
        device: &Device,
        layout: &BindGroupLayout,
        [view, z, soft]: [&TextureView; 3],
        sampler: &Sampler,
    ) -> BindGroup {
        let texture = BindingResource::TextureView;
        group(
            device,
            layout,
            &[
                texture(view),
                texture(z),
                BindingResource::Sampler(sampler),
                texture(soft),
            ],
        )
    }
    pub fn copy_to(&self, encoder: &mut CommandEncoder, dst: &Self) {
        self.copy_color_to(encoder, dst);
        self.copy_depth_to(encoder, dst);
    }
    pub fn copy_color_to(&self, encoder: &mut CommandEncoder, dst: &Self) {
        encoder.copy_texture_to_texture(
            self.color.as_image_copy(),
            dst.color.as_image_copy(),
            self.color.size(),
        );
    }
    pub fn copy_depth_to(&self, encoder: &mut CommandEncoder, dst: &Self) {
        encoder.copy_texture_to_texture(
            self.depth.as_image_copy(),
            dst.depth.as_image_copy(),
            self.depth.size(),
        );
    }
}

/// Optional 1-sample motion, normal, base colour + roughness and mirror targets.
pub struct Gbuffer {
    pub motion: Texture,
    pub normal: Texture,
    pub albedo: Texture,
    pub motion_view: TextureView,
    pub normal_view: TextureView,
    pub albedo_view: TextureView,
    pub mirror_view: TextureView,
    pub debug_params: Buffer,
    pub debug_group: BindGroup,
}

impl Gbuffer {
    pub fn debug_layout(device: &Device) -> BindGroupLayout {
        let unfilterable = TextureSampleType::Float { filterable: false };
        device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("G-buffer debug"),
            entries: &[
                texture_entry(0, unfilterable, TextureViewDimension::D2),
                texture_entry(1, unfilterable, TextureViewDimension::D2),
                texture_entry(2, unfilterable, TextureViewDimension::D2),
                texture_entry(3, TextureSampleType::Depth, TextureViewDimension::D2),
                uniform_entry(4),
            ],
        })
    }

    pub fn new(
        device: &Device,
        layout: &BindGroupLayout,
        size: [u32; 2],
        depth: &TextureView,
    ) -> Self {
        let usage = TextureUsages::RENDER_ATTACHMENT
            | TextureUsages::TEXTURE_BINDING
            | TextureUsages::COPY_SRC;
        let motion = texture(device, "Motion vectors", size, MOTION, usage);
        let normal = texture(device, "World normals", size, GBUFFER, usage);
        let albedo = texture(device, "Base colour and roughness", size, GBUFFER, usage);
        let mirror = texture(device, "Mirror weight and mode", size, MIRROR, usage);
        let motion_view = whole(&motion);
        let normal_view = whole(&normal);
        let albedo_view = whole(&albedo);
        let mirror_view = whole(&mirror);
        let debug_params = device.create_buffer(&BufferDescriptor {
            label: Some("Debug view parameters"),
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let debug_group = group(
            device,
            layout,
            &[
                BindingResource::TextureView(&motion_view),
                BindingResource::TextureView(&normal_view),
                BindingResource::TextureView(&albedo_view),
                BindingResource::TextureView(depth),
                debug_params.as_entire_binding(),
            ],
        );
        Self {
            motion,
            normal,
            albedo,
            motion_view,
            normal_view,
            albedo_view,
            mirror_view,
            debug_params,
            debug_group,
        }
    }
}

pub fn pass_gbuffer<'a>(
    cmd: &'a mut CommandEncoder,
    meter: &mut Meter,
    label: &'static str,
    targets: [&TextureView; 5],
    depth: &TextureView,
    clear: bool,
) -> RenderPass<'a> {
    let clears = [
        Color::BLACK,
        Color {
            r: f64::from(MOTION_UNKNOWN),
            g: f64::from(MOTION_UNKNOWN),
            b: 0.,
            a: 0.,
        },
        Color::TRANSPARENT,
        Color::TRANSPARENT,
        Color::TRANSPARENT,
    ];
    let colors: [Option<RenderPassColorAttachment<'_>>; 5] = std::array::from_fn(|i| {
        Some(RenderPassColorAttachment {
            view: targets[i],
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: if clear {
                    LoadOp::Clear(clears[i])
                } else {
                    LoadOp::Load
                },
                store: StoreOp::Store,
            },
        })
    });
    cmd.begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: &colors,
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(Operations {
                load: if clear {
                    LoadOp::Clear(0.)
                } else {
                    LoadOp::Load
                },
                store: StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: meter.pass(label),
        ..Default::default()
    })
}

pub fn pass<'a>(
    cmd: &'a mut CommandEncoder,
    meter: &mut Meter,
    label: &'static str,
    target: Option<&TextureView>,
    depth: Option<&TextureView>,
    clear: bool,
) -> RenderPass<'a> {
    timed_pass(cmd, label, target, depth, clear, meter.pass(label))
}

fn timed_pass<'a>(
    cmd: &'a mut CommandEncoder,
    label: &'static str,
    target: Option<&TextureView>,
    depth: Option<&TextureView>,
    clear: bool,
    timestamp_writes: Option<RenderPassTimestampWrites<'_>>,
) -> RenderPass<'a> {
    let attachment = target.map(|v| RenderPassColorAttachment {
        view: v,
        depth_slice: None,
        resolve_target: None,
        ops: Operations {
            load: if clear {
                LoadOp::Clear(Color::BLACK)
            } else {
                LoadOp::Load
            },
            store: StoreOp::Store,
        },
    });
    let colors = [attachment];
    cmd.begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: if target.is_some() { &colors } else { &[] },
        depth_stencil_attachment: depth.map(|v| RenderPassDepthStencilAttachment {
            view: v,
            depth_ops: Some(Operations {
                load: if clear {
                    LoadOp::Clear(if target.is_some() { 0. } else { 1. })
                } else {
                    LoadOp::Load
                },
                store: StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes,
        ..Default::default()
    })
}

/// Mix light over the finished opaque scene and accumulate the fraction
/// hidden by foliage, without changing the depth used by later sheets.
pub(crate) fn leaf_light<'a>(
    cmd: &'a mut CommandEncoder,
    meter: &mut Meter,
    light: &TextureView,
    cover: &TextureView,
    depth: &TextureView,
) -> RenderPass<'a> {
    let colors = [
        (light, LoadOp::Load),
        (cover, LoadOp::Clear(Color::TRANSPARENT)),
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
        label: Some("Leaf edges"),
        color_attachments: &colors,
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: None,
            stencil_ops: None,
        }),
        timestamp_writes: meter.pass("Leaf edges"),
        ..Default::default()
    })
}
