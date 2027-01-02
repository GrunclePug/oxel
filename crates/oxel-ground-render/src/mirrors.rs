//! Compute pass that traces deferred glossy, clearcoat and glazing reflections
//! for visible opaque pixels only, then additively blends only active 8x8 tiles
//! onto the compressed opaque colour target.
use super::{
    gpu::{Gpu, HDR, checked, compute, group, texture_entry},
    make::{self, READ, Raster, SUM, WRITE, buffer_entry, seen_by},
    meter::Meter,
    style::Style,
    targets::{Gbuffer, Layer, pass},
};
use anyhow::Result;
use wgpu::{BindingResource as Resource, *};

const APPLY_WGSL: &str = "
@group(0) @binding(0) var delta_in: texture_2d<f32>;
@group(0) @binding(1) var<storage, read> tiles: array<u32>;

@vertex fn apply_vs(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32,
) -> @builtin(position) vec4f {
    let packed = tiles[ii];
    let tile = vec2f(f32(packed & 0xffffu), f32(packed >> 16u));
    let corners = array<vec2f, 6>(
        vec2f(0., 0.), vec2f(1., 0.), vec2f(0., 1.),
        vec2f(1., 0.), vec2f(1., 1.), vec2f(0., 1.),
    );
    let dims = vec2f(textureDimensions(delta_in));
    let px = min((tile + corners[vi]) * 8., dims);
    let uv = px / dims;
    return vec4f(uv.x * 2. - 1., 1. - uv.y * 2., 0., 1.);
}

@fragment fn apply_fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    return vec4f(textureLoad(delta_in, vec2i(pos.xy), 0).rgb, 0.);
}
";

pub(crate) struct Mirrors {
    trace_layout: BindGroupLayout,
    trace_pipeline: ComputePipeline,
    apply_layout: BindGroupLayout,
    apply_pipeline: RenderPipeline,
    indirect: Buffer,
    tiles: Buffer,
}

pub(crate) struct Draw<'a> {
    pub scene: &'a BindGroup,
    pub terrain: &'a BindGroup,
    pub opaque: &'a Layer,
    pub resolved: &'a Layer,
    pub gbuf: &'a Gbuffer,
    pub normal: &'a TextureView,
    pub size: [u32; 2],
}

impl Mirrors {
    pub fn new(
        gpu: &Gpu,
        style: &Style,
        scene: &BindGroupLayout,
        terrain: &BindGroupLayout,
    ) -> Result<Self> {
        let unfilterable = TextureSampleType::Float { filterable: false };
        let device = &gpu.device;
        let flat =
            |binding, by, kind| seen_by(by, texture_entry(binding, kind, TextureViewDimension::D2));
        let by = ShaderStages::COMPUTE;
        let trace_layout = make::layout(
            device,
            "Glossy mirrors",
            &[
                flat(0, by, TextureSampleType::Depth),
                flat(1, by, unfilterable),
                flat(2, by, unfilterable),
                BindGroupLayoutEntry {
                    binding: 3,
                    visibility: by,
                    ty: BindingType::StorageTexture {
                        access: StorageTextureAccess::WriteOnly,
                        format: HDR,
                        view_dimension: TextureViewDimension::D2,
                    },
                    count: None,
                },
                buffer_entry(4, by, WRITE),
                buffer_entry(5, by, WRITE),
            ],
        );
        let apply_layout = make::layout(
            device,
            "Apply mirrors",
            &[
                flat(0, ShaderStages::VERTEX_FRAGMENT, unfilterable),
                buffer_entry(1, ShaderStages::VERTEX, READ),
            ],
        );
        let source = style.mirror_compute();
        let (trace_pipeline, apply_pipeline) = checked(gpu, "Glossy mirrors", || {
            let trace = compute(
                device,
                &Gpu::shader(device, "Glossy mirrors", &[&source]),
                "Glossy mirrors",
                "trace_mirrors",
                &[Some(scene), Some(&trace_layout), None, Some(terrain)],
            );
            let add = BlendState {
                color: SUM,
                alpha: BlendComponent {
                    src_factor: BlendFactor::Zero,
                    ..SUM
                },
            };
            let apply = Raster {
                module: &Gpu::shader(device, "Apply mirrors", &[APPLY_WGSL]),
                label: "Apply mirrors",
                layouts: &[Some(&apply_layout)],
                vertex: "apply_vs",
                buffers: &[],
                fragment: Some("apply_fs"),
                targets: &[make::target(HDR, Some(add), ColorWrites::COLOR)],
                samples: 1,
                compare: CompareFunction::Always,
                writes: false,
                cull: None,
            }
            .over(device, None, PrimitiveTopology::TriangleList);
            (trace, apply)
        })?;
        let indirect = make::filled(
            device,
            "Mirror tile draw",
            bytemuck::cast_slice(&[6u32, 0, 0, 0]),
            BufferUsages::INDIRECT | BufferUsages::STORAGE | BufferUsages::COPY_DST,
        );
        Ok(Self {
            trace_layout,
            trace_pipeline,
            apply_layout,
            apply_pipeline,
            indirect,
            tiles: Self::tile_buffer(device, 1),
        })
    }

    fn tile_buffer(device: &Device, count: u32) -> Buffer {
        make::buffer(
            device,
            "Mirror tiles",
            u64::from(count) * 4,
            BufferUsages::STORAGE,
        )
    }

    pub fn draw(
        &mut self,
        device: &Device,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        draw: Draw<'_>,
    ) {
        let gx = draw.size[0].div_ceil(8);
        let gy = draw.size[1].div_ceil(8);
        let needed = gx.saturating_mul(gy).max(1);
        if u64::from(needed) * 4 > self.tiles.size() {
            self.tiles = Self::tile_buffer(device, needed);
        }
        cmd.clear_buffer(&self.indirect, 4, Some(4));
        let view = Resource::TextureView;
        let trace = [
            view(&draw.opaque.z),
            view(draw.normal),
            view(&draw.gbuf.mirror_view),
            view(&draw.resolved.view),
            self.indirect.as_entire_binding(),
            self.tiles.as_entire_binding(),
        ];
        let trace = group(device, &self.trace_layout, &trace);
        const TRACE: &str = "Glossy mirrors";
        let mut p = make::compute_pass(cmd, TRACE, meter.compute(TRACE));
        p.set_pipeline(&self.trace_pipeline);
        p.set_bind_group(0, draw.scene, &[]);
        p.set_bind_group(1, &trace, &[]);
        p.set_bind_group(3, draw.terrain, &[]);
        p.dispatch_workgroups(gx, gy, 1);
        drop(p);
        let apply = [view(&draw.resolved.view), self.tiles.as_entire_binding()];
        let apply = group(device, &self.apply_layout, &apply);
        let mut p = pass(cmd, meter, "Apply mirrors", &draw.opaque.view, false);
        p.set_pipeline(&self.apply_pipeline);
        p.set_bind_group(0, &apply, &[]);
        p.draw_indirect(&self.indirect, 0);
    }
}
