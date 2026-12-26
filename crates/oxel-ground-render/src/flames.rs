//! Burning jets, marched as the glowing gas that they are. Whoever knows a jet
//! says how long and wide it is, where its shocks stand and how bright its parts
//! are. The light only adds: the gas itself is clear.
use crate::{Gpu, gpu::*};
use bytemuck::{Pod, Zeroable};
use oxel_ground::Location;
use wgpu::*;

/// One jet. Lengths in metres from the nozzle along the jet. Light in
/// W/(m² sr) as it leaves the side, linear red, green and blue.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flame {
    /// The middle of the end of the nozzle, and the way the gas goes, of length 1.
    pub at: Location,
    pub way: [f64; 3],
    /// Width at the nozzle, and once its pressure is that of the air.
    pub exit: f32,
    pub width: f32,
    /// Where the last of it stops to glow.
    pub length: f32,
    /// Radians by which its edge leaves the axis at the nozzle.
    pub opens: f32,
    /// Length of the first shock cell, 0 without any, and how strong they are:
    /// above 0 the jet bulges, below 0 the air pinches it.
    pub cell: f32,
    pub uneven: f32,
    /// Way along it to the ground, which it meets square and which turns it outwards,
    /// or 0 where there is none.
    pub ground: f32,
    /// Radius of the shock that it begins at, m, or 0 at a nozzle.
    pub bow: f32,
    /// Of the gas right at the nozzle, before it widens and cools.
    pub mouth: [f32; 3],
    /// Of the jet, of the spots behind its shocks, and of its end.
    pub body: [f32; 3],
    pub spots: [f32; 3],
    pub tail: [f32; 3],
}
impl Flame {
    /// The moment at `t` from here to `next`, but for its place and its way, which
    /// belong to whatever it burns on.
    pub fn towards(&self, next: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let light = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|i| mix(a[i], b[i]));
        Self {
            exit: mix(self.exit, next.exit),
            width: mix(self.width, next.width),
            length: mix(self.length, next.length),
            opens: mix(self.opens, next.opens),
            cell: mix(self.cell, next.cell),
            uneven: mix(self.uneven, next.uneven),
            ground: if self.ground > 0. && next.ground > 0. {
                mix(self.ground, next.ground)
            } else {
                next.ground
            },
            bow: mix(self.bow, next.bow),
            mouth: light(self.mouth, next.mouth),
            body: light(self.body, next.body),
            spots: light(self.spots, next.spots),
            tail: light(self.tail, next.tail),
            ..*next
        }
    }
    /// With this share of its light.
    pub fn dimmed(self, share: f32) -> Self {
        let dim = |light: [f32; 3]| light.map(|v| v * share);
        Self {
            mouth: dim(self.mouth),
            body: dim(self.body),
            spots: dim(self.spots),
            tail: dim(self.tail),
            ..self
        }
    }
}
/// W/(m² sr) that nobody sees. High up a jet goes on for kilometres, but all of its
/// light comes from close to the nozzle, within so many widths of that.
const DARK: f32 = 0.02;
const NEAR: f32 = 8.;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    at: [f32; 3],
    exit: f32,
    way: [f32; 3],
    width: f32,
    /// Length, opening, cell, unevenness.
    shape: [f32; 4],
    body: [f32; 3],
    ground: f32,
    spots: [f32; 3],
    seed: f32,
    tail: [f32; 4],
    mouth: [f32; 4],
}
const ATTRIBUTES: [VertexAttribute; 7] = vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4,4=>Float32x4,5=>Float32x4,6=>Float32x4];

pub(crate) fn pipeline(
    device: &Device,
    module: &ShaderModule,
    layouts: &[Option<&BindGroupLayout>],
) -> RenderPipeline {
    let add = BlendComponent {
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::One,
        operation: BlendOperation::Add,
    };
    Pipeline {
        label: "Flames",
        shader: module,
        layouts,
        buffers: &[Some(VertexBufferLayout {
            array_stride: size_of::<Instance>() as u64,
            step_mode: VertexStepMode::Instance,
            attributes: &ATTRIBUTES,
        })],
        vertex: "flame_vs",
        fragment: Some("flame_fs"),
        format: HDR,
        // It looks up by itself how far it can be seen.
        depth: Some(CompareFunction::Always),
        blend: Some(BlendState {
            color: add,
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        }),
        // The far side of its box, so that it stays when the eye is inside.
        cull: Some(Face::Front),
        samples: 1,
    }
    .create(device)
}

pub(crate) struct Flames {
    instances: Stream,
    count: u32,
}
impl Flames {
    pub fn new(device: &Device) -> Self {
        Self {
            instances: Stream::new(device, "Flames", BufferUsages::VERTEX),
            count: 0,
        }
    }
    pub fn upload(&mut self, gpu: &Gpu, flames: &[Flame], anchor: Location) {
        let all: Vec<Instance> = flames
            .iter()
            .enumerate()
            .filter(|(_, f)| f.length > 0. && f.exit > 0.)
            .map(|(i, f)| {
                let dark = [f.body, f.spots, f.tail]
                    .as_flattened()
                    .iter()
                    .all(|v| *v < DARK);
                (
                    i,
                    Flame {
                        length: if dark {
                            f.length.min(NEAR * f.exit)
                        } else {
                            f.length
                        },
                        ..*f
                    },
                )
            })
            .map(|(i, f)| Instance {
                at: f.at.relative_to(anchor).map(|v| v as f32),
                exit: f.exit,
                way: f.way.map(|v| v as f32),
                width: f.width,
                shape: [f.length, f.opens, f.cell, f.uneven.clamp(-2., 4.)],
                body: f.body,
                ground: f.ground,
                spots: f.spots,
                seed: i as f32,
                tail: [f.tail[0], f.tail[1], f.tail[2], 0.],
                mouth: [f.mouth[0], f.mouth[1], f.mouth[2], f.bow],
            })
            .collect();
        self.count = all.len() as u32;
        self.instances.write(gpu, bytemuck::cast_slice(&all));
    }
    /// Into a pass that has the scene and the image behind bound.
    pub fn draw<'a>(&'a self, pass: &mut RenderPass<'a>, look: &'a RenderPipeline) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(look);
        pass.set_vertex_buffer(0, self.instances.buffer.slice(..));
        pass.draw(0..36, 0..self.count);
    }
}
