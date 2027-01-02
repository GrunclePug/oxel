use super::{
    Layouts,
    gpu::*,
    make::{self, READ, at, buffer_entry, samples_entry, seen_by},
    meter::Meter,
    rays::Shading,
};
use std::collections::BTreeMap;
use wgpu::{BindingResource as Resource, TextureViewDimension as Dim, *};

/// Texels along a side. With 2048 they show as steps in the shade of leaves. A map has 38 MB.
pub const SHADOW_SIZE: u32 = 3072;
pub const CASCADES: usize = 4;

const UNFILTERABLE: TextureSampleType = TextureSampleType::Float { filterable: false };

/// A texture of group 0, by its binding.
#[derive(Clone, Copy)]
pub enum Slot {
    Shadow = 1,
    Packs = 3,
    Reflectance = 5,
    Sky = 8,
    Access = 9,
    Irradiance = 10,
    Noise = 11,
    Imprints = 13,
    Haze = 14,
    Wakes = 15,
    Veils = 16,
    Tracks = 17,
    Chart = 18,
    Net = 19,
    Churns = 20,
    /// The air of the clouds with its light.
    Clouds = 21,
    Weather = 22,
    Sheets = 23,
    Swells = 24,
    Mirror = 26,
    Fields = 27,
    Shroud = 28,
    Marks = 29,
    Afar = 32,
}
/// Airborne matter is lit in compute passes by the same light as solids. So is the ground once
/// for each vertex, for rays that meet it.
const COLOURED: ShaderStages = ShaderStages::FRAGMENT.union(ShaderStages::COMPUTE);
const EVERYWHERE: ShaderStages = COLOURED.union(ShaderStages::VERTEX);
const SAMPLED: [(Slot, Dim, ShaderStages); 21] = [
    (Slot::Packs, Dim::D2Array, COLOURED),
    (Slot::Reflectance, Dim::D2, COLOURED),
    (Slot::Sky, Dim::D2Array, EVERYWHERE),
    (Slot::Access, Dim::D3, EVERYWHERE),
    (Slot::Irradiance, Dim::D2Array, EVERYWHERE),
    (Slot::Noise, Dim::D3, EVERYWHERE),
    (Slot::Imprints, Dim::D2Array, COLOURED),
    (Slot::Haze, Dim::D2Array, EVERYWHERE),
    (Slot::Wakes, Dim::D2Array, EVERYWHERE),
    (Slot::Veils, Dim::D2Array, COLOURED),
    (Slot::Tracks, Dim::D2, COLOURED),
    (Slot::Chart, Dim::D2Array, EVERYWHERE),
    (Slot::Net, Dim::D2Array, EVERYWHERE),
    (Slot::Churns, Dim::D2Array, EVERYWHERE),
    (Slot::Clouds, Dim::D3, EVERYWHERE),
    (Slot::Sheets, Dim::D2Array, COLOURED),
    (Slot::Swells, Dim::D2Array, EVERYWHERE),
    (Slot::Mirror, Dim::D2, EVERYWHERE),
    (Slot::Fields, Dim::D2, EVERYWHERE),
    (Slot::Shroud, Dim::D2Array, COLOURED),
    (Slot::Afar, Dim::D2Array, COLOURED),
];

/// The layout of group 0 in every pass that shades a surface.
pub fn scene_layout(gpu: &Gpu, traced: bool) -> BindGroupLayout {
    let shadow = texture_entry(Slot::Shadow as u32, TextureSampleType::Depth, Dim::D2Array);
    let mut entries = vec![
        seen_by(EVERYWHERE, uniform_entry(0)),
        seen_by(EVERYWHERE, shadow),
        seen_by(EVERYWHERE, sampler_entry(2, SamplerBindingType::Comparison)),
        seen_by(EVERYWHERE, sampler_entry(4, SamplerBindingType::Filtering)),
        seen_by(EVERYWHERE, sampler_entry(6, SamplerBindingType::Filtering)),
        super::weathered::entry(Slot::Weather as u32),
        super::marks::entry(Slot::Marks as u32),
    ];
    let sampled =
        SAMPLED.map(|(slot, dim, by)| seen_by(by, texture_entry(slot as u32, FLOAT, dim)));
    entries.extend(sampled);
    if traced {
        // The scene, material buffers and coverage maps travel together.
        let scene = BindingType::AccelerationStructure {
            vertex_return: false,
        };
        entries.extend([
            make::entry(25, COLOURED, scene),
            buffer_entry(30, COLOURED, READ),
            buffer_entry(31, COLOURED, READ),
            seen_by(COLOURED, texture_entry(33, FLOAT, Dim::D2Array)),
            seen_by(COLOURED, texture_entry(34, FLOAT, Dim::D2)),
        ]);
    }
    make::layout(&gpu.device, "Frame and lighting", &entries)
}

/// The layout of group 0 in the passes that only write heights or depths.
pub fn cascade_layout(device: &Device) -> BindGroupLayout {
    let solid = ShaderStages::VERTEX_FRAGMENT;
    let layers = |slot: Slot| texture_entry(slot as u32, FLOAT, Dim::D2Array);
    make::layout(
        device,
        "Sunlight pass",
        &[
            uniform_entry(0),
            seen_by(solid, sampler_entry(6, SamplerBindingType::Filtering)),
            uniform_entry(12),
            // The water that bends the light, see `shadow_clip`.
            seen_by(solid, layers(Slot::Chart)),
            sampler_entry(4, SamplerBindingType::Filtering),
            layers(Slot::Imprints),
            layers(Slot::Veils),
            seen_by(EVERYWHERE, super::weathered::entry(Slot::Weather as u32)),
        ],
    )
}

/// Everything group 0 of a shaded pass reads. The tables for the sun and the
/// style change on their own, so the group is rebuilt from its parts.
pub struct Tables {
    frame: Buffer,
    compare: Sampler,
    pub repeat: Sampler,
    lookup: Sampler,
    pub views: BTreeMap<u32, TextureView>,
}

pub struct Shadows {
    pub views: [TextureView; CASCADES],
    /// The same with crowns alone, on a card that follows rays, see [`Actors::crowns`](crate::Actors::crowns).
    pub crowns: Vec<TextureView>,
    pub groups: [BindGroup; CASCADES],
}

impl Shadows {
    pub fn new(device: &Device, tables: &mut Tables, cascade: &BindGroupLayout) -> Self {
        let (views, crowns) = Self::maps(device, tables, false);
        Self {
            views,
            crowns,
            groups: tables.cascade_groups(device, cascade),
        }
    }
    fn maps(
        device: &Device,
        tables: &mut Tables,
        rays: bool,
    ) -> ([TextureView; CASCADES], Vec<TextureView>) {
        let layers = if rays { 2 * CASCADES } else { CASCADES };
        let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
        let size = [SHADOW_SIZE, layers as u32, 1];
        let map = make::layered(device, "Solar visibility", size, DEPTH, usage);
        tables.put(Slot::Shadow, map.create_view(&Default::default()));
        let view = |layer| make::layer_view(&map, layer as u32);
        (
            std::array::from_fn(view),
            (CASCADES..layers).map(view).collect(),
        )
    }

    pub fn trace(&mut self, device: &Device, tables: &mut Tables, rays: bool) {
        (self.views, self.crowns) = Self::maps(device, tables, rays);
    }
}

impl Tables {
    pub fn new<const N: usize>(
        device: &Device,
        frame: &Buffer,
        views: [(Slot, TextureView); N],
    ) -> Self {
        Self {
            frame: frame.clone(),
            compare: device.create_sampler(&SamplerDescriptor {
                mag_filter: FilterMode::Linear,
                min_filter: FilterMode::Linear,
                compare: Some(CompareFunction::LessEqual),
                ..Default::default()
            }),
            repeat: super::pack::sampler(device),
            lookup: make::smooth(device, MipmapFilterMode::Linear),
            views: views.map(|(slot, view)| (slot as u32, view)).into(),
        }
    }
    pub fn put(&mut self, slot: Slot, view: TextureView) {
        self.views.insert(slot as u32, view);
    }
    pub fn extend<const N: usize>(&mut self, views: [(Slot, TextureView); N]) {
        self.views
            .extend(views.map(|(slot, view)| (slot as u32, view)));
    }
    pub fn take(&mut self, slot: Slot) {
        self.views.remove(&(slot as u32));
    }
    /// What lies in a slot. In clear weather the shader skips the others. They share
    /// compatible bindings.
    pub fn view(&self, slot: Slot) -> &TextureView {
        let instead = match slot {
            Slot::Clouds => Slot::Noise,
            Slot::Shroud => Slot::Packs,
            _ => Slot::Reflectance,
        };
        let get = |slot: Slot| self.views.get(&(slot as u32));
        get(slot).unwrap_or_else(|| get(instead).expect("made with the renderer"))
    }

    /// For each map of shadows. They read the chart of the water, so they change with it.
    pub fn cascade_groups(
        &self,
        device: &Device,
        cascade: &BindGroupLayout,
    ) -> [BindGroup; CASCADES] {
        std::array::from_fn(|layer| self.below(device, cascade, &self.frame, layer as u32))
    }

    /// Group 0 of a pass that writes heights or depths by a frame of its own.
    pub fn below(
        &self,
        device: &Device,
        cascade: &BindGroupLayout,
        frame: &Buffer,
        layer: u32,
    ) -> BindGroup {
        let index = make::index(device, layer);
        let mut items = vec![
            at(0, frame.as_entire_binding()),
            at(4, Resource::Sampler(&self.repeat)),
            at(6, Resource::Sampler(&self.lookup)),
            at(12, index.as_entire_binding()),
        ];
        let slots = [Slot::Imprints, Slot::Veils, Slot::Chart, Slot::Weather];
        items.extend(slots.map(|slot| at(slot as u32, Resource::TextureView(self.view(slot)))));
        make::bound(device, Some("Sunlight pass"), cascade, &items)
    }

    /// `casters` is what rays may meet, on a card that has them.
    pub fn group(
        &self,
        device: &Device,
        layout: &BindGroupLayout,
        casters: Option<Shading<'_>>,
        mirror: Option<&TextureView>,
    ) -> BindGroup {
        let view = Resource::TextureView;
        let mut items = vec![
            at(0, self.frame.as_entire_binding()),
            at(2, Resource::Sampler(&self.compare)),
            at(4, Resource::Sampler(&self.repeat)),
            at(6, Resource::Sampler(&self.lookup)),
        ];
        let others = [Slot::Shadow, Slot::Weather, Slot::Marks].into_iter();
        items.extend(others.chain(SAMPLED.map(|s| s.0)).map(|slot| {
            let shown = mirror.filter(|_| matches!(slot, Slot::Mirror));
            at(slot as u32, view(shown.unwrap_or_else(|| self.view(slot))))
        }));
        if let Some(rays) = casters {
            let grass = rays.grass.unwrap_or_else(|| self.view(Slot::Reflectance));
            items.extend([
                at(25, rays.scene.as_binding()),
                at(30, rays.ground.as_entire_binding()),
                at(31, rays.paint.as_entire_binding()),
                at(33, view(rays.leaves)),
                at(34, view(grass)),
            ]);
        }
        make::bound(device, Some("Frame and lighting"), layout, &items)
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
        let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT;
        let image = make::image(device, label, [size[0], size[1], 1], [count, 1], HDR, usage);
        let linear = make::smooth(device, MipmapFilterMode::Nearest);
        let levels = (0..count)
            .map(|level| {
                let view = image.create_view(&TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                });
                let read = [Resource::TextureView(&view), Resource::Sampler(&linear)];
                let read = group(device, layout, &read);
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
            let onto = Onto::from(&pair[1].0);
            let mut p = onto.begin(cmd, label, true, stamps);
            p.set_bind_group(1, &pair[0].1, &[]);
            cover(&mut p, pipeline);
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
        make::layout(
            device,
            "Covered samples",
            &[
                samples_entry(0, UNFILTERABLE),
                samples_entry(1, TextureSampleType::Depth),
            ],
        )
    }
    pub fn new(device: &Device, layout: &BindGroupLayout, [w, h]: [u32; 2]) -> Self {
        let make = |label, format| {
            let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
            make::image(device, label, [w, h, 1], [1, SAMPLES], format, usage)
                .create_view(&Default::default())
        };
        let (color, depth) = (make("Covered radiance", HDR), make("Covered depth", DEPTH));
        let group = group(device, layout, &[&color, &depth].map(Resource::TextureView));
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
    pub group: BindGroup,
}

impl Layer {
    pub fn new(
        device: &Device,
        at: &Layouts,
        size: [u32; 2],
        usage: TextureUsages,
        clouds: &TextureView,
    ) -> Self {
        let usage = usage | TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT;
        let color = texture(device, "Radiance", size, HDR, usage);
        let usage = usage & !TextureUsages::STORAGE_BINDING;
        let depth = texture(device, "Occlusion", size, DEPTH, usage);
        let [view, z] = [&color, &depth].map(|t| t.create_view(&Default::default()));
        Self {
            group: at.seen(device, [&view, &z, clouds]),
            color,
            depth,
            view,
            z,
        }
    }
    pub fn copy_to(&self, encoder: &mut CommandEncoder, dst: &Self) {
        copy(encoder, &self.color, &dst.color);
        copy(encoder, &self.depth, &dst.depth);
    }
}
pub fn copy(encoder: &mut CommandEncoder, from: &Texture, to: &Texture) {
    encoder.copy_texture_to_texture(from.as_image_copy(), to.as_image_copy(), from.size());
}

impl Layouts {
    /// What a pass sees behind it: a picture, its depths, and a coarser one of soft
    /// things before it.
    pub fn seen(&self, device: &Device, views: [&TextureView; 3]) -> BindGroup {
        let [view, z, soft] = views.map(Resource::TextureView);
        let smooth = Resource::Sampler(&self.smooth);
        group(device, &self.behind, &[view, z, smooth, soft])
    }
    /// The same for water, with the reflections found at half the size.
    pub fn seen_by_water(
        &self,
        device: &Device,
        views: [&TextureView; 3],
        half: &Buffer,
    ) -> BindGroup {
        let [view, z, soft] = views.map(Resource::TextureView);
        let smooth = Resource::Sampler(&self.smooth);
        let items = [view, z, smooth, soft, half.as_entire_binding()];
        group(device, &self.water_behind, &items)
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
        make::layout(
            device,
            "G-buffer debug",
            &[
                texture_entry(0, UNFILTERABLE, Dim::D2),
                texture_entry(1, UNFILTERABLE, Dim::D2),
                texture_entry(2, UNFILTERABLE, Dim::D2),
                texture_entry(3, TextureSampleType::Depth, Dim::D2),
                uniform_entry(4),
            ],
        )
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
        let [motion, normal, albedo, mirror] = [
            ("Motion vectors", MOTION),
            ("World normals", GBUFFER),
            ("Base colour and roughness", GBUFFER),
            ("Mirror weight and mode", MIRROR),
        ]
        .map(|(label, format)| texture(device, label, size, format, usage));
        let [motion_view, normal_view, albedo_view, mirror_view] =
            [&motion, &normal, &albedo, &mirror].map(|t| t.create_view(&Default::default()));
        let usage = BufferUsages::UNIFORM | BufferUsages::COPY_DST;
        let debug_params = make::buffer(device, "Debug view parameters", 16, usage);
        let [a, b, c, d] =
            [&motion_view, &normal_view, &albedo_view, depth].map(Resource::TextureView);
        let debug_group = group(
            device,
            layout,
            &[a, b, c, d, debug_params.as_entire_binding()],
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

/// What a pass draws into: a picture, or that and the [`Gbuffer`], and the depth.
#[derive(Clone, Copy)]
pub struct Onto<'a> {
    pub colours: [Option<&'a TextureView>; 5],
    pub depth: Option<&'a TextureView>,
}
impl<'a> Onto<'a> {
    /// A map of depths from the sun.
    pub fn depth(view: &'a TextureView) -> Self {
        Self {
            colours: [None; 5],
            depth: Some(view),
        }
    }
    fn begin<'p>(
        self,
        cmd: &'p mut CommandEncoder,
        label: &str,
        clear: bool,
        stamps: Option<RenderPassTimestampWrites<'_>>,
    ) -> RenderPass<'p> {
        let unknown = Color {
            r: f64::from(MOTION_UNKNOWN),
            g: f64::from(MOTION_UNKNOWN),
            ..Color::TRANSPARENT
        };
        let clears = [
            Color::BLACK,
            unknown,
            Color::TRANSPARENT,
            Color::TRANSPARENT,
            Color::TRANSPARENT,
        ];
        let colours: [_; 5] = std::array::from_fn(|i| {
            let load = if clear {
                LoadOp::Clear(clears[i])
            } else {
                LoadOp::Load
            };
            self.colours[i].and_then(|view| colour(view, load))
        });
        let count = self.colours.iter().flatten().count();
        let far = if count == 0 { 1. } else { 0. };
        let load = if clear {
            LoadOp::Clear(far)
        } else {
            LoadOp::Load
        };
        let depth = self.depth.map(|view| (view, Some(load)));
        begin(cmd, label, &colours[..count], depth, stamps)
    }
}
impl<'a> From<&'a TextureView> for Onto<'a> {
    fn from(view: &'a TextureView) -> Self {
        Self {
            colours: [Some(view), None, None, None, None],
            depth: None,
        }
    }
}
impl<'a> From<[&'a TextureView; 2]> for Onto<'a> {
    fn from([colour, depth]: [&'a TextureView; 2]) -> Self {
        Self {
            depth: Some(depth),
            ..colour.into()
        }
    }
}
impl<'a> From<&'a Layer> for Onto<'a> {
    fn from(layer: &'a Layer) -> Self {
        [&layer.view, &layer.z].into()
    }
}
impl<'a> From<&'a Coverage> for Onto<'a> {
    fn from(covered: &'a Coverage) -> Self {
        [&covered.color, &covered.depth].into()
    }
}

/// Begin a pass. With `clear` its targets are empty at first.
pub fn pass<'p, 'a>(
    cmd: &'p mut CommandEncoder,
    meter: &mut Meter,
    label: &'static str,
    onto: impl Into<Onto<'a>>,
    clear: bool,
) -> RenderPass<'p> {
    onto.into().begin(cmd, label, clear, meter.pass(label))
}

pub fn colour(view: &TextureView, load: LoadOp<Color>) -> Option<RenderPassColorAttachment<'_>> {
    Some(RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: Operations {
            load,
            store: StoreOp::Store,
        },
    })
}
/// Begin a pass that loads each target in its own way. Without one the depth is only read.
pub fn begin<'p>(
    cmd: &'p mut CommandEncoder,
    label: &str,
    colours: &[Option<RenderPassColorAttachment<'_>>],
    depth: Option<(&TextureView, Option<LoadOp<f32>>)>,
    timestamp_writes: Option<RenderPassTimestampWrites<'_>>,
) -> RenderPass<'p> {
    cmd.begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: colours,
        depth_stencil_attachment: depth.map(|(view, load)| RenderPassDepthStencilAttachment {
            view,
            depth_ops: load.map(|load| Operations {
                load,
                store: StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes,
        ..Default::default()
    })
}
/// Draw one triangle over all of the picture.
pub fn cover(p: &mut RenderPass<'_>, pipeline: &RenderPipeline) {
    p.set_pipeline(pipeline);
    p.draw(0..3, 0..1);
}
/// Set the first groups.
pub fn bind(p: &mut RenderPass<'_>, groups: &[&BindGroup]) {
    for (i, group) in (0..).zip(groups) {
        p.set_bind_group(i, *group, &[]);
    }
}
