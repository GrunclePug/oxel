//! A diffuse reference for a renderer with a ray scene and a G-buffer.
//! The caller owns the meshes and builds the TLAS once for all lighting.
//! Submit one draw per view before changing its inputs. There is no history.
use bytemuck::{Pod, Zeroable};
use wgpu::*;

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
}

/// One per view. Recreate on a change of attachments, material buffer or
/// TLAS allocation. Rebuilding the contents needs no new bindings.
pub struct Bounce {
    pipeline: RenderPipeline,
    uniform: Buffer,
    group: BindGroup,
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
        let indirect = lighting == Lighting::Indirect;
        let label = Some("Diffuse bounce");
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label,
            source: ShaderSource::Wgsl(
                [
                    include_str!("bounce.wgsl"),
                    material_shader,
                    if indirect {
                        "const INDIRECT_ONLY = true;"
                    } else {
                        "const INDIRECT_ONLY = false;"
                    },
                ]
                .join("\n")
                .into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label,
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
                targets: &[Some(ColorTargetState {
                    format: TextureFormat::Rgba16Float,
                    blend: indirect.then_some(BlendState {
                        color: BlendComponent {
                            src_factor: BlendFactor::One,
                            dst_factor: BlendFactor::One,
                            operation: BlendOperation::Add,
                        },
                        alpha: BlendComponent::REPLACE,
                    }),
                    write_mask: ColorWrites::COLOR,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&BufferDescriptor {
            label,
            size: size_of::<View>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let resources = [
            uniform.as_entire_binding(),
            scene.instances.as_binding(),
            BindingResource::TextureView(scene.depth),
            BindingResource::TextureView(scene.normals),
            BindingResource::TextureView(scene.albedo),
            scene.materials.as_entire_binding(),
        ];
        let mut binding = 0..;
        let entries = resources.map(|resource| BindGroupEntry {
            binding: binding.next().expect("six bindings"),
            resource,
        });
        let group = device.create_bind_group(&BindGroupDescriptor {
            label,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Self {
            pipeline,
            uniform,
            group,
        }
    }

    /// Draw into loaded linear RGBA16F. Keep sky, distant surfaces and alpha.
    pub fn draw(&self, queue: &Queue, pass: &mut RenderPass<'_>, view: &View) {
        if view.samples == 0 {
            return;
        }
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(view));
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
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
