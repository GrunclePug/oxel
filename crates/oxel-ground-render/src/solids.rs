//! Coloured rigid shapes: hulls, crates, props, and whatever else needs no
//! texture. They stand in the light and the shadows of the active style.
use crate::{
    Actors, Caster, Casters, Corners, DEPTH, GBUFFER, Gpu, HDR, Kit, MIRROR, MOTION, SAMPLES,
    Scene, camera::FAR, checked,
};
use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use glam::{Affine3A, Quat, Vec3};
use oxel_ground::Location;
use std::{collections::HashMap, ops::Range};
use wgpu::{util::DeviceExt, *};

/// A corner of a shape, in metres in the shape's own axes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SolidVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// Linear.
    pub colour: [f32; 3],
    /// From 0.06 for polished to 1 for dull.
    pub rough: f32,
    pub metal: f32,
    /// Light of its own, as a multiple of its colour.
    pub glow: f32,
    /// How much of a clear coat lies over it, as over the paint of a car: from 0 up to 1, and
    /// less in the shuts, where it has nothing to mirror.
    pub coat: f32,
}

/// One shape at one place. Several parts may share a shape.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    /// Stable identity across frames for motion vectors, or 0 for unknown.
    pub key: u64,
    /// What [`Solids::shape`] returned.
    pub shape: usize,
    pub at: Location,
    /// Local to world, [x, y, z, w].
    pub turn: [f64; 4],
}

/// Both supports of a wheel, shared with the coat that rides on it.
/// For each, xyz is the outward normal times the rigid rim radius, w the
/// distance from the hub. A zero normal means no contact. Half precision
/// leaves less than 0.25 mm error for a 0.5 m tyre.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct WheelPress([[half::f16; 4]; 2]);

impl WheelPress {
    pub const SHADER: &str = include_str!("../shaders/press.wgsl");
    pub fn new(planes: [[f32; 4]; 2]) -> Self {
        Self(planes.map(|p| p.map(half::f16::from_f32)))
    }
    pub fn planes(self) -> [[f32; 4]; 2] {
        self.0.map(|p| p.map(half::f16::to_f32))
    }
    /// Interpolate a moving plane without changing the radius of the rim.
    pub fn towards(self, next: Self, t: f32) -> Self {
        let (old, now) = (self.planes(), next.planes());
        Self::new([0, 1].map(|i| {
            let a = Vec3::from_slice(&old[i]);
            let b = Vec3::from_slice(&now[i]);
            if a == Vec3::ZERO || b == Vec3::ZERO || a.dot(b) < 0.9 * a.length() * b.length() {
                return now[i];
            }
            let rim = b.length();
            let n = a.lerp(b, t).normalize_or(b / rim);
            let d = old[i][3] + t * (now[i][3] - old[i][3]);
            (n * rim).extend(d).to_array()
        }))
    }
}

type Previous = (usize, Location, [f64; 4], WheelPress);

/// What of a shape one sees.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Solid,
    Lid,
    Glass,
}
struct Shape {
    bounds: crate::Ball,
    vertices: Buffer,
    prev_positions: Buffer,
    curr_positions: Vec<[f32; 3]>,
    topology: Vec<u32>,
    prev_vert_valid: bool,
    drawn: Option<(Vec<[f32; 3]>, Vec<u32>)>,
    dirty_prev: bool,
    indices: Buffer,
    count: u32,
    exterior: u32,
    shown: u32,
    sort: Sort,
    single_sided: bool,
    caster: Option<Caster>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    turn: [f32; 4],
    offset: [f32; 3],
    load: WheelPress,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PrevInstance {
    turn: [f32; 4],
    /// xyz in current anchor, w = 1 if known in last frame else 0.
    offset: [f32; 4],
    load: WheelPress,
}

#[derive(Clone)]
struct Pipelines {
    opaque: RenderPipeline,
    opaque_gbuf: RenderPipeline,
    shell: RenderPipeline,
    shell_gbuf: RenderPipeline,
    lid: RenderPipeline,
    lid_gbuf: RenderPipeline,
    shadow: RenderPipeline,
    glass: RenderPipeline,
    glass_motion: RenderPipeline,
}

/// Upload shapes once, then say before each frame where they are. As
/// [`Actors`], or from inside an `Actors` of your own that draws more than this.
#[derive(Default)]
pub struct Solids {
    /// Lights attached to the parts in the current picture.
    pub lights: Vec<crate::Light>,
    path: bool,
    shapes: Vec<Shape>,
    parts: Vec<Part>,
    next_parts: HashMap<u64, Previous>,
    prev_parts: HashMap<u64, Previous>,
    loads: HashMap<u64, WheelPress>,
    /// What of them is near enough, in the order of `draws`.
    placed: Vec<Instance>,
    instances: Option<Buffer>,
    prev_instances: Option<Buffer>,
    /// Shapes in view and their instances.
    draws: Vec<(usize, Range<u32>)>,
    // Slice the instance buffer without renumbering rays or motion history.
    visible: Option<Box<Visible>>,
    counts: crate::Visibility,
    look: Option<Pipelines>,
}

type Draw = (usize, Range<u32>);
#[derive(Default)]
struct Visible {
    eye: Vec<Draw>,
    shadows: [Vec<Draw>; crate::targets::CASCADES],
    mapped: bool,
}

fn keep(list: &mut Vec<Draw>, shape: usize, i: u32) {
    if let Some((last, span)) = list.last_mut()
        && *last == shape
        && span.end == i
    {
        span.end += 1;
    } else {
        list.push((shape, i..i + 1));
    }
}

impl Solids {
    /// Adopt pipelines already compiled for the same device without recompiling.
    pub fn follow_style(&mut self, model: &Self, rays: bool) {
        self.look = model.look.clone();
        if !rays {
            self.path = false;
            for shape in &mut self.shapes {
                shape.caster = None;
            }
        }
    }
    /// Upload coloured primitives as one rigid shape. Each mesh has a local
    /// translation in metres and a colour in linear RGB. For other materials
    /// or different normals use [Self::shape] directly.
    pub fn compound(
        &mut self,
        gpu: &Gpu,
        rough: f32,
        pieces: impl IntoIterator<Item = (crate::Shape, [f32; 3], [f32; 3])>,
    ) -> usize {
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        for (mesh, offset, colour) in pieces {
            let first = vertices.len() as u32;
            indices.extend(mesh.triangles.into_iter().flatten().map(|i| i + first));
            for (point, normal) in mesh.corners.into_iter().zip(mesh.normals) {
                let position = (Vec3::from(point) + Vec3::from(offset)).to_array();
                vertices.push(SolidVertex {
                    position,
                    normal,
                    colour,
                    rough,
                    ..SolidVertex::default()
                });
            }
        }
        self.shape(gpu, &vertices, &indices)
    }

    /// Keeps the triangles on the graphics card. Both sides of them show.
    pub fn shape(&mut self, gpu: &Gpu, vertices: &[SolidVertex], indices: &[u32]) -> usize {
        self.shapes
            .push(upload(gpu, vertices, indices, Sort::Solid, None));
        self.shapes.len() - 1
    }
    /// A shell whose triangles wind outwards. Looking through an opening
    /// must show the world behind the shell, not the back of its skin.
    pub fn shell(&mut self, gpu: &Gpu, vertices: &[SolidVertex], indices: &[u32]) -> usize {
        let shape = self.shape(gpu, vertices, indices);
        self.shapes[shape].single_sided = true;
        shape
    }
    /// A shape that is not seen itself but hides the ground and the water behind
    /// it, though no solid. Laid over an open hull, it keeps the lake out.
    pub fn lid(&mut self, gpu: &Gpu, vertices: &[SolidVertex], indices: &[u32]) -> usize {
        self.shapes
            .push(upload(gpu, vertices, indices, Sort::Lid, None));
        self.shapes.len() - 1
    }
    /// Panes that one looks through from both sides, a single sheet each. The mean of their
    /// colour is the share of the light behind them that they let through. They throw no shadow.
    pub fn glass(&mut self, gpu: &Gpu, vertices: &[SolidVertex], indices: &[u32]) -> usize {
        self.shapes
            .push(upload(gpu, vertices, indices, Sort::Glass, None));
        self.shapes.len() - 1
    }
    /// Gives a shape other triangles, for one that changes now and then.
    pub fn reshape(&mut self, gpu: &Gpu, shape: usize, vertices: &[SolidVertex], indices: &[u32]) {
        let old = &mut self.shapes[shape];
        let drawn = old.drawn.take().unwrap_or_else(|| {
            (
                std::mem::take(&mut old.curr_positions),
                std::mem::take(&mut old.topology),
            )
        });
        let same_topology =
            !vertices.is_empty() && vertices.len() == drawn.0.len() && indices == drawn.1;
        let prev = same_topology.then_some(drawn.0.as_slice());
        let mut next = upload(gpu, vertices, indices, old.sort, prev);
        next.single_sided = old.single_sided;
        next.prev_vert_valid = same_topology;
        next.drawn = Some(drawn);
        next.dirty_prev = true;
        self.shapes[shape] = next;
    }
    /// Forget previous-frame transforms after a world reset.
    pub fn reset(&mut self) {
        self.prev_parts.clear();
    }
    /// What the next frames show, instead of what they showed before.
    pub fn show(&mut self, parts: impl IntoIterator<Item = Part>) {
        self.loads.clear();
        self.parts.clear();
        self.parts.extend(parts);
        // One draw per shape.
        self.parts.sort_by_key(|p| p.shape);
    }
    /// After [Self::show], give the wheel with this [Part::key] its support.
    pub fn press(&mut self, key: u64, load: WheelPress) {
        self.loads.insert(key, load);
    }
    fn draw(
        &self,
        pass: &mut RenderPass<'_>,
        mut indirect: Option<&mut crate::Indirect<'_>>,
        list: &[Draw],
        camera: Option<Sort>,
        gbuf: bool,
        pipeline: impl Fn(&Pipelines) -> &RenderPipeline,
    ) {
        let (Some(look), Some(instances)) = (&self.look, &self.instances) else {
            return;
        };
        if gbuf && self.prev_instances.is_none() {
            return;
        }
        let sort = camera.unwrap_or(Sort::Solid);
        let mut wanted = list
            .iter()
            .filter(|d| self.shapes[d.0].sort == sort)
            .peekable();
        if wanted.peek().is_none() {
            return;
        }
        // Keep the order of the indirect commands. Only change pipeline
        // between batches with different winding requirements.
        let mut shell = None;
        pass.set_vertex_buffer(1, instances.slice(..));
        if gbuf && let Some(prev) = &self.prev_instances {
            pass.set_vertex_buffer(3, prev.slice(..));
        }
        for (shape, range) in wanted {
            let shape = &self.shapes[*shape];
            let outside = camera.is_some() && shape.single_sided;
            if shell != Some(outside) {
                pass.set_pipeline(if !outside {
                    pipeline(look)
                } else if gbuf {
                    &look.shell_gbuf
                } else {
                    &look.shell
                });
                shell = Some(outside);
            }
            pass.set_vertex_buffer(0, shape.vertices.slice(..));
            if gbuf {
                pass.set_vertex_buffer(2, shape.prev_positions.slice(..));
            }
            pass.set_index_buffer(shape.indices.slice(..), IndexFormat::Uint32);
            if let Some(draws) = &mut indirect {
                draws.draw(pass, range.len());
            } else {
                let count = if camera.is_some() {
                    shape.shown
                } else {
                    shape.count
                };
                pass.draw_indexed(0..count, 0, range.clone());
            }
        }
    }
}

fn upload(
    gpu: &Gpu,
    vertices: &[SolidVertex],
    indices: &[u32],
    sort: Sort,
    prev: Option<&[[f32; 3]]>,
) -> Shape {
    let make = |label, usage, contents: &[u8]| {
        gpu.device.create_buffer_init(&util::BufferInitDescriptor {
            label: Some(label),
            usage,
            contents,
        })
    };
    let curr_positions: Vec<[f32; 3]> = vertices.iter().map(|v| v.position).collect();
    let prev_positions = make(
        "Previous solid corners",
        BufferUsages::VERTEX | BufferUsages::COPY_DST,
        match prev.unwrap_or(&curr_positions) {
            [] => &[0; 12],
            some => bytemuck::cast_slice(some),
        },
    );
    let topology = indices.to_vec();
    let grouped;
    let (indices, exterior) = if sort == Sort::Solid {
        let (all, n) = crate::enclosed::partition(vertices, indices);
        grouped = all;
        (grouped.as_slice(), n)
    } else {
        (indices, indices.len() as u32)
    };
    Shape {
        exterior,
        shown: indices.len() as u32,
        // An empty shape draws nothing, but a buffer has to hold something.
        vertices: make(
            "Solid corners",
            BufferUsages::VERTEX | gpu.traced(),
            match vertices {
                [] => &[0; size_of::<SolidVertex>()],
                some => bytemuck::cast_slice(some),
            },
        ),
        prev_positions,
        bounds: crate::Ball::enclosing(&curr_positions),
        curr_positions,
        topology,
        prev_vert_valid: true,
        drawn: None,
        dirty_prev: false,
        indices: make(
            "Solid triangles",
            BufferUsages::INDEX | (gpu.traced() & BufferUsages::STORAGE),
            match indices {
                [] => &[0; 4],
                some => bytemuck::cast_slice(some),
            },
        ),
        count: indices.len() as u32,
        sort,
        single_sided: false,
        caster: None,
    }
}

impl Instance {
    fn ball(&self, mesh: &Shape) -> crate::Ball {
        mesh.bounds
            .placed(Quat::from_array(self.turn), self.offset.into())
    }
}

impl Solids {
    // A depth-only lid conceals water and terrain, but it must be drawn
    // after all solids inside the hull. Keep that batch together.
    fn lidded(&self) -> bool {
        self.eye()
            .iter()
            .any(|(k, _)| self.shapes[*k].sort == Sort::Lid)
    }
    fn eye(&self) -> &[Draw] {
        self.visible.as_ref().map_or(&self.draws, |v| &v.eye)
    }
}

impl Actors for Solids {
    fn lights(&self, out: &mut Vec<crate::Light>) {
        out.extend_from_slice(&self.lights);
    }
    fn restyle(&mut self, kit: &Kit<'_>) -> Result<()> {
        let device = &kit.gpu.device;
        let occluders = format!("const OCCLUDERS={}u;", crate::OCCLUDERS);
        let code = [
            kit.prelude,
            &occluders,
            WheelPress::SHADER,
            include_str!("../shaders/solids.wgsl"),
        ]
        .join("\n");
        let module = checked(kit.gpu, "Solids", || {
            Gpu::shader(device, "Solids", &[&code])
        })?;
        let make = |label,
                    group,
                    vertex,
                    fragment: Option<&str>,
                    mask,
                    samples,
                    compare,
                    bias,
                    gbuf: bool,
                    cull_mode| {
            // Glass covers a part of what is behind it and does not hide what comes after it.
            let glass = fragment == Some("solid_glass_fs");
            let motion = fragment == Some("solid_motion_fs");
            let one = [Some(ColorTargetState {
                format: if motion { MOTION } else { HDR },
                blend: glass.then_some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: mask,
            })];
            let five = [
                Some(ColorTargetState {
                    format: HDR,
                    blend: None,
                    write_mask: mask,
                }),
                Some(ColorTargetState {
                    format: MOTION,
                    blend: None,
                    write_mask: mask,
                }),
                Some(ColorTargetState {
                    format: GBUFFER,
                    blend: None,
                    write_mask: mask,
                }),
                Some(ColorTargetState {
                    format: GBUFFER,
                    blend: None,
                    write_mask: mask,
                }),
                Some(ColorTargetState {
                    format: MIRROR,
                    blend: None,
                    write_mask: mask,
                }),
            ];
            let base_buffers = [
                Some(VertexBufferLayout {
                    array_stride: size_of::<SolidVertex>() as u64,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3,3=>Float32x4],
                }),
                Some(VertexBufferLayout {
                    array_stride: size_of::<Instance>() as u64,
                    step_mode: VertexStepMode::Instance,
                    attributes: &vertex_attr_array![4=>Float32x4,5=>Float32x3,9=>Uint32x4],
                }),
            ];
            let gbuf_buffers = [
                base_buffers[0].clone(),
                base_buffers[1].clone(),
                Some(VertexBufferLayout {
                    array_stride: 12,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &vertex_attr_array![6=>Float32x3],
                }),
                Some(VertexBufferLayout {
                    array_stride: size_of::<PrevInstance>() as u64,
                    step_mode: VertexStepMode::Instance,
                    attributes: &vertex_attr_array![7=>Float32x4,8=>Float32x4,10=>Uint32x4],
                }),
            ];
            Gpu::render_pipeline(
                device,
                &RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&device.create_pipeline_layout(&PipelineLayoutDescriptor {
                        label: Some(label),
                        bind_group_layouts: &[Some(group)],
                        immediate_size: 0,
                    })),
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some(vertex),
                        buffers: if gbuf { &gbuf_buffers } else { &base_buffers },
                        compilation_options: Default::default(),
                    },
                    primitive: PrimitiveState {
                        cull_mode,
                        ..Default::default()
                    },
                    depth_stencil: Some(DepthStencilState {
                        format: DEPTH,
                        depth_write_enabled: Some(!glass),
                        depth_compare: Some(compare),
                        stencil: Default::default(),
                        bias,
                    }),
                    multisample: MultisampleState {
                        count: samples,
                        ..Default::default()
                    },
                    fragment: fragment.map(|entry| FragmentState {
                        module: &module,
                        entry_point: Some(entry),
                        targets: if gbuf && !motion { &five } else { &one },
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            )
        };
        let raised = DepthBiasState {
            constant: 2,
            slope_scale: 1.6,
            clamp: 0.,
        };
        let level = DepthBiasState::default();
        let shade = Some("solid_fs");
        let shade_gbuf = Some("solid_gbuf_fs");
        use CompareFunction::{GreaterEqual, LessEqual};
        let opaque = |label, gbuf: bool, cull| {
            make(
                label,
                kit.scene,
                if gbuf { "solid_gbuf_vs" } else { "solid_vs" },
                if gbuf { shade_gbuf } else { shade },
                ColorWrites::ALL,
                if gbuf { 1 } else { SAMPLES },
                GreaterEqual,
                level,
                gbuf,
                cull,
            )
        };
        self.look = Some(checked(kit.gpu, "Solids", || Pipelines {
            opaque: opaque("Solids", false, None),
            opaque_gbuf: opaque("Solids (G-buffer)", true, None),
            shell: opaque("Shells", false, Some(Face::Back)),
            shell_gbuf: opaque("Shells (G-buffer)", true, Some(Face::Back)),
            lid: make(
                "Lids",
                kit.scene,
                "solid_vs",
                shade,
                ColorWrites::empty(),
                SAMPLES,
                GreaterEqual,
                level,
                false,
                None,
            ),
            lid_gbuf: make(
                "Lids (G-buffer)",
                kit.scene,
                "solid_gbuf_vs",
                shade_gbuf,
                ColorWrites::empty(),
                1,
                GreaterEqual,
                level,
                true,
                None,
            ),
            shadow: make(
                "Shadows of solids",
                kit.cascade,
                "solid_shadow",
                None,
                ColorWrites::empty(),
                1,
                LessEqual,
                raised,
                false,
                None,
            ),
            glass_motion: make(
                "Pane motion",
                kit.scene,
                "solid_gbuf_vs",
                Some("solid_motion_fs"),
                ColorWrites::ALL,
                1,
                GreaterEqual,
                level,
                true,
                None,
            ),
            glass: make(
                "Panes",
                kit.scene,
                "solid_vs",
                Some("solid_glass_fs"),
                ColorWrites::ALL,
                1,
                GreaterEqual,
                level,
                false,
                None,
            ),
        })?);
        if !kit.rays {
            self.path = false;
            for shape in &mut self.shapes {
                shape.caster = None;
            }
        }
        Ok(())
    }

    fn finish_picture(&mut self, _: &mut CommandEncoder) {
        std::mem::swap(&mut self.prev_parts, &mut self.next_parts);
        for shape in &mut self.shapes {
            shape.drawn = None;
        }
    }

    fn prepare(&mut self, gpu: &Gpu, scene: &Scene<'_>) {
        for shape in &mut self.shapes {
            shape.shown = if scene.settings.culling.faces {
                shape.exterior
            } else {
                shape.count
            };
            if shape.drawn.is_none() && shape.dirty_prev {
                if !shape.curr_positions.is_empty() {
                    gpu.queue.write_buffer(
                        &shape.prev_positions,
                        0,
                        bytemuck::cast_slice(&shape.curr_positions),
                    );
                }
                shape.prev_vert_valid = true;
                shape.dirty_prev = false;
            }
        }
        let wants_targets = scene.settings.wants_targets();
        let mut instances = std::mem::take(&mut self.placed);
        instances.clear();
        let mut prev_out = if wants_targets {
            Vec::with_capacity(self.parts.len())
        } else {
            Vec::new()
        };
        self.next_parts.clear();
        let view = crate::View::new(&scene.lens.view_proj);
        self.draws.clear();
        for part in &self.parts {
            let at = part.at.relative_to(scene.mesh.anchor);
            if !at.into_iter().all(|v| v.abs() < FAR) {
                continue;
            }
            let i = instances.len() as u32;
            match self.draws.last_mut() {
                Some((shape, range)) if *shape == part.shape => range.end = i + 1,
                _ => self.draws.push((part.shape, i..i + 1)),
            }
            let load = if self.shapes[part.shape].single_sided {
                self.loads.get(&part.key).copied().unwrap_or_default()
            } else {
                WheelPress::default()
            };
            instances.push(Instance {
                turn: Quat::from_array(part.turn.map(|v| v as f32))
                    .normalize()
                    .to_array(),
                offset: at.map(|v| v as f32),
                load,
            });
            if wants_targets {
                let prev = if part.key != 0
                    && self.shapes[part.shape].prev_vert_valid
                    && let Some(&(prev_shape, prev_at, prev_turn, prev_load)) =
                        self.prev_parts.get(&part.key)
                    && prev_shape == part.shape
                {
                    let p = prev_at.relative_to(scene.mesh.anchor);
                    PrevInstance {
                        turn: Quat::from_array(prev_turn.map(|v| v as f32))
                            .normalize()
                            .to_array(),
                        offset: [p[0] as f32, p[1] as f32, p[2] as f32, 1.],
                        load: prev_load,
                    }
                } else {
                    PrevInstance {
                        turn: [0., 0., 0., 1.],
                        offset: [0., 0., 0., 0.],
                        load: WheelPress::default(),
                    }
                };
                prev_out.push(prev);
            }
            if part.key != 0
                && (!scene.settings.culling.view
                    || view.sees(instances[i as usize].ball(&self.shapes[part.shape])))
            {
                self.next_parts
                    .insert(part.key, (part.shape, part.at, part.turn, load));
            }
        }
        let bytes: &[u8] = bytemuck::cast_slice(&instances);
        if self
            .instances
            .as_ref()
            .is_none_or(|b| b.size() < bytes.len() as u64)
        {
            self.instances = Some(gpu.device.create_buffer(&BufferDescriptor {
                label: Some("Places of solids"),
                size: (bytes.len() as u64).next_power_of_two().max(1024),
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(buffer) = &self.instances {
            gpu.queue.write_buffer(buffer, 0, bytes);
        }
        self.placed = instances;
        self.counts = crate::Visibility::default();
        // Keep the interior for every copy sharing a draw if the near plane
        // may cut one open. Shadow maps, contact maps and rays use all faces.
        if scene.settings.culling.faces {
            let w = scene.lens.view_proj.row(3);
            for (k, range) in &self.draws {
                let shape = &mut self.shapes[*k];
                if shape.shown != shape.count
                    && range.clone().any(|i| {
                        let ball = self.placed[i as usize].ball(shape);
                        (w.dot(ball.centre.extend(1.)) - crate::camera::NEAR as f32).abs()
                            <= ball.radius
                    })
                {
                    shape.shown = shape.count;
                }
            }
        }
        if scene.settings.culling.view || scene.settings.culling.near_first {
            let v = self.visible.get_or_insert_with(Default::default);
            v.eye.clear();
            v.mapped = false;
            for &(shape, ref range) in &self.draws {
                let mesh = &self.shapes[shape];
                for i in range.clone() {
                    let seen = !scene.settings.culling.view
                        || view.sees(self.placed[i as usize].ball(mesh));
                    self.counts.eye.record(seen, 1, u64::from(mesh.count / 3));
                    if seen {
                        keep(&mut v.eye, shape, i);
                    }
                }
            }
            // Keep each range batched and the original relative order of glass and lids.
            if scene.settings.culling.near_first {
                v.eye.sort_unstable_by_key(|(k, r)| {
                    let shape = &self.shapes[*k];
                    let distance = if shape.sort == Sort::Solid {
                        let ball = self.placed[r.start as usize].ball(shape);
                        (scene.lens.eye.distance(ball.centre) - ball.radius).max(0.)
                    } else {
                        f32::INFINITY
                    };
                    (distance.to_bits(), r.start)
                });
            }
        } else {
            self.visible = None;
            for (shape, range) in &self.draws {
                let n = range.len() as u64;
                self.counts
                    .eye
                    .record(true, n, n * u64::from(self.shapes[*shape].count / 3));
            }
        }
        if scene.settings.culling.faces {
            let enclosed = self
                .eye()
                .iter()
                .map(|(k, r)| {
                    let m = &self.shapes[*k];
                    u64::from((m.count - m.shown) / 3) * r.len() as u64
                })
                .sum::<u64>();
            self.counts.eye.enclosed = enclosed;
            self.counts.eye.drawn.triangles -= enclosed;
        }
        if wants_targets {
            let pbytes: &[u8] = bytemuck::cast_slice(&prev_out);
            if self
                .prev_instances
                .as_ref()
                .is_none_or(|b| b.size() < pbytes.len() as u64)
            {
                self.prev_instances = Some(gpu.device.create_buffer(&BufferDescriptor {
                    label: Some("Previous places of solids"),
                    size: (pbytes.len() as u64).next_power_of_two().max(1024),
                    usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            if let Some(buffer) = &self.prev_instances {
                gpu.queue.write_buffer(buffer, 0, pbytes);
            }
        }
    }

    fn counts(&self) -> crate::Visibility {
        self.counts
    }

    fn light(&mut self, _: &Gpu, scene: &Scene<'_>, maps: &[glam::Mat4; 4]) {
        self.counts.shadow = Default::default();
        let wet = scene.mesh.pieces.iter().any(|p| p.wet != 0);
        let views = maps.each_ref().map(crate::View::new);
        let mut visible = self
            .visible
            .as_mut()
            .filter(|_| scene.settings.culling.view);
        if let Some(v) = &mut visible {
            v.mapped = true;
            v.shadows.iter_mut().for_each(Vec::clear);
        }
        for (shape, range) in &self.draws {
            let mesh = &self.shapes[*shape];
            if mesh.sort != Sort::Solid {
                continue;
            }
            let triangles = u64::from(mesh.count / 3);
            if let Some(v) = &mut visible {
                for i in range.clone() {
                    let ball = self.placed[i as usize].ball(mesh);
                    for (view, list) in views.iter().zip(&mut v.shadows) {
                        let lit = view.lit(ball, wet);
                        self.counts.shadow.record(lit, 1, triangles);
                        if lit {
                            keep(list, *shape, i);
                        }
                    }
                }
            } else {
                let n = (range.len() * maps.len()) as u64;
                self.counts.shadow.record(true, n, n * triangles);
            }
        }
    }

    fn cast(&mut self, gpu: &Gpu, _: &mut CommandEncoder, _: &Scene<'_>, casters: &mut Casters) {
        if self.path != casters.path {
            self.path = casters.path;
            for shape in &mut self.shapes {
                shape.caster = None;
            }
        }
        for (shape, range) in &self.draws {
            let shape = &mut self.shapes[*shape];
            if shape.sort != Sort::Solid || shape.count == 0 {
                continue;
            }
            if shape.caster.is_none() && !casters.queue.admit(1) {
                continue;
            }
            let caster = shape.caster.get_or_insert_with(|| {
                let corners = Corners {
                    buffer: &shape.vertices,
                    stride: size_of::<SolidVertex>(),
                    first: 0,
                    count: shape.curr_positions.len() as u32,
                };
                casters.solid(gpu, corners, &shape.indices, shape.count)
            });
            for part in &self.placed[range.start as usize..range.end as usize] {
                casters.place(
                    caster,
                    &Affine3A::from_rotation_translation(
                        Quat::from_array(part.turn),
                        Vec3::from(part.offset),
                    ),
                );
            }
        }
    }

    fn touch(&self, pass: &mut RenderPass<'_>, _: bool) {
        self.draw(pass, None, &self.draws, None, false, |look| &look.shadow);
    }
    fn shadow(&self, pass: &mut RenderPass<'_>, cascade: usize) {
        let list = self
            .visible
            .as_ref()
            .filter(|v| v.mapped)
            .map_or(&self.draws, |v| &v.shadows[cascade]);
        self.draw(pass, None, list, None, false, |look| &look.shadow);
    }

    fn opaque(&self, pass: &mut RenderPass<'_>) {
        self.draw(pass, None, self.eye(), Some(Sort::Solid), false, |look| {
            &look.opaque
        });
        self.draw(pass, None, self.eye(), Some(Sort::Lid), false, |look| {
            &look.lid
        });
    }

    fn opaque_gbuffer(&self, pass: &mut RenderPass<'_>) {
        self.draw(pass, None, self.eye(), Some(Sort::Solid), true, |look| {
            &look.opaque_gbuf
        });
        self.draw(pass, None, self.eye(), Some(Sort::Lid), true, |look| {
            &look.lid_gbuf
        });
    }

    fn candidates(&self, list: &mut crate::Candidates) {
        if self.look.is_none() || self.lidded() {
            return;
        }
        for (k, range) in self.eye() {
            let shape = &self.shapes[*k];
            if shape.sort != Sort::Solid {
                continue;
            }
            for i in range.clone() {
                list.push(self.placed[i as usize].ball(shape), 0..shape.shown, 0, i);
            }
        }
    }
    fn selected(&self, pass: &mut RenderPass<'_>, draws: &mut crate::Indirect<'_>, gbuf: bool) {
        if self.lidded() {
            if !draws.late {
                if gbuf {
                    self.opaque_gbuffer(pass)
                } else {
                    self.opaque(pass)
                }
            }
            return;
        }
        self.draw(
            pass,
            Some(draws),
            self.eye(),
            Some(Sort::Solid),
            gbuf,
            |l| {
                if gbuf { &l.opaque_gbuf } else { &l.opaque }
            },
        );
    }
    fn transparent_motion(&self, pass: &mut RenderPass<'_>) {
        self.draw(pass, None, self.eye(), Some(Sort::Glass), true, |look| {
            &look.glass_motion
        });
    }
    fn transparent(&self, pass: &mut RenderPass<'_>) {
        self.draw(pass, None, self.eye(), Some(Sort::Glass), false, |look| {
            &look.glass
        });
    }
}
