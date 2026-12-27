//! A small map of how bright wide areas of the picture are. With it the last step holds back
//! clouds in the sun while the eye is used to the shade, see `dodge.wgsl`.
use crate::{gpu::*, meter::Meter, targets::Layer, targets::pass};
use wgpu::*;

/// Pixels of the picture for one of the map, as in the shader.
const CELL: u32 = 8;

pub struct Pipelines {
    gather: RenderPipeline,
    across: RenderPipeline,
    solve: RenderPipeline,
    down: RenderPipeline,
}
impl Pipelines {
    pub fn new(
        device: &Device,
        module: &ShaderModule,
        [scene, behind]: [&BindGroupLayout; 2],
    ) -> Self {
        let make = |label, fragment| {
            Pipeline {
                label,
                shader: module,
                layouts: &[Some(scene), Some(behind)],
                buffers: &[],
                vertex: "full_vs",
                fragment: Some(fragment),
                format: HDR,
                depth: None,
                blend: None,
                cull: None,
                samples: 1,
            }
            .create(device)
        };
        Self {
            gather: make("Light of small areas", "dodge_gather_fs"),
            across: make("Light of areas, across", "dodge_across_fs"),
            solve: make("Light of areas, down", "dodge_solve_fs"),
            down: make("Edges of areas, down", "dodge_down_fs"),
        }
    }
}

pub struct Dodge {
    pub maps: [TextureView; 2],
    /// The whole picture, with the clouds beside it.
    lit: BindGroup,
    /// Each map as the picture behind the next step.
    groups: [BindGroup; 2],
    /// The whole picture, with the finished map beside it.
    pub shown: BindGroup,
}
impl Dodge {
    /// `clouds` are those before the sky.
    pub fn new(
        device: &Device,
        behind: &BindGroupLayout,
        size: [u32; 2],
        whole: &Layer,
        clouds: &TextureView,
    ) -> Self {
        let maps = [(); 2].map(|()| {
            texture(
                device,
                "Light of areas",
                size.map(|v| v.div_ceil(CELL)),
                HDR,
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            )
            .create_view(&Default::default())
        });
        Self {
            groups: maps
                .each_ref()
                .map(|map| Layer::seen(device, behind, [map, &whole.z, clouds])),
            lit: Layer::seen(device, behind, [&whole.view, &whole.z, clouds]),
            shown: Layer::seen(device, behind, [&whole.view, &whole.z, &maps[0]]),
            maps,
        }
    }
    pub fn survey(
        &self,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        look: &Pipelines,
        scene: &BindGroup,
    ) {
        let [first, second] = &self.groups;
        let steps = [
            ("Light of small areas", &look.gather, &self.lit, 0),
            ("Light of areas, across", &look.across, first, 1),
            ("Light of areas, down", &look.solve, second, 0),
            ("Edges of areas, across", &look.across, first, 1),
            ("Edges of areas, down", &look.down, second, 0),
        ];
        for (label, pipeline, behind, to) in steps {
            let mut p = pass(cmd, meter, label, Some(&self.maps[to]), None, true);
            p.set_pipeline(pipeline);
            p.set_bind_group(0, scene, &[]);
            p.set_bind_group(1, behind, &[]);
            p.draw(0..3, 0..1);
        }
    }
}
