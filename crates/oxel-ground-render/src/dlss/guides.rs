//! Pack the five low-resolution guide textures in one pass before the mirror
//! scratch buffer is reused for transparencies. No additional rays are cast.
use crate::{
    Gpu, HDR, Meter,
    gpu::{Pipeline, group, texture, texture_entry, uniform_entry},
};
use bytemuck::{Pod, Zeroable};
use wgpu::*;

const FORMATS: [TextureFormat; 5] = [
    HDR,
    HDR,
    HDR,
    TextureFormat::R16Float,
    TextureFormat::Rg16Float,
];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct View {
    pub inverse: [f32; 16],
    pub jitter: [f32; 2],
    pub traced: u32,
    /// Whether the surfaces were drawn for the combined pass, with packed finishes.
    pub combined: u32,
}

pub(super) struct Guides {
    pipeline: RenderPipeline,
    uniform: Buffer,
    pub targets: [TextureView; 5],
}

impl Guides {
    pub fn new(device: &Device, size: [u32; 2]) -> Self {
        let label = "DLSS guides";
        let uniform = device.create_buffer(&BufferDescriptor {
            label: Some(label),
            size: size_of::<View>() as u64,
            usage: BufferUsages::COPY_DST | BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        let input = |slot| {
            texture_entry(
                slot,
                TextureSampleType::Float { filterable: false },
                TextureViewDimension::D2,
            )
        };
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &[
                uniform_entry(0),
                texture_entry(1, TextureSampleType::Depth, TextureViewDimension::D2),
                input(2),
                input(3),
                input(4),
                input(5),
                input(6),
                input(7),
            ],
        });
        let shader = Gpu::shader(device, label, &[include_str!("../../shaders/dlss.wgsl")]);
        let pipeline = Pipeline {
            label,
            shader: &shader,
            layouts: &[Some(&layout)],
            buffers: &[],
            vertex: "full",
            fragment: Some("guides"),
            format: HDR,
            depth: None,
            blend: None,
            cull: None,
            samples: 1,
        }
        .create_for(device, &FORMATS.map(|f| (f, None)));
        // Only tests read them back.
        let read = if cfg!(test) {
            TextureUsages::COPY_SRC
        } else {
            TextureUsages::empty()
        };
        let targets = FORMATS.map(|format| {
            texture(
                device,
                label,
                size,
                format,
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING | read,
            )
            .create_view(&Default::default())
        });
        Self {
            pipeline,
            uniform,
            targets,
        }
    }

    /// `surfaces` in the order of the bindings in the shader, from the depth on.
    pub fn draw(
        &self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        view: View,
        surfaces: [&TextureView; 7],
    ) {
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&view));
        let [a, b, c, d, e, f, g] = surfaces.map(BindingResource::TextureView);
        let bindings = group(
            &gpu.device,
            &self.pipeline.get_bind_group_layout(0),
            &[self.uniform.as_entire_binding(), a, b, c, d, e, f, g],
        );
        let colors = self.targets.each_ref().map(|target| {
            Some(RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::TRANSPARENT),
                    store: StoreOp::Store,
                },
            })
        });
        let mut pass = cmd.begin_render_pass(&RenderPassDescriptor {
            label: Some("DLSS guides"),
            color_attachments: &colors,
            timestamp_writes: meter.pass("DLSS guides"),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.draw(0..3, 0..1);
    }
}
