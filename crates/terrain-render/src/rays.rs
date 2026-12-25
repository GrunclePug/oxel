//! What throws a shadow, as rays on the graphics card find it: every shape once, and for
//! each frame where it stands. Only a card that follows rays by itself has this.
use super::{
    gpu::*,
    ground::{Changes, Last, View},
};
use glam::{Affine3A, Mat4, Vec3};
use terrain::{Mesh, POSTS, QUADS, Vertex};
use wgpu::*;

/// Rays find the shadows up to so many metres from the eye. Farther off a texel of the shadow
/// maps is no wider than a pixel, and a forest up to the horizon would cost more than it shows.
pub(crate) const REACH: f32 = 250.;

/// Corners of a shape in a buffer that has [`Gpu::traced`] among its usages.
#[derive(Clone, Copy)]
pub struct Corners<'a> {
    pub buffer: &'a Buffer,
    /// Bytes from one to the next. Each begins with its place, three `f32`.
    pub stride: usize,
    pub first: u32,
    pub count: u32,
}

/// A shape for rays, made by [`Casters::shape`]. A copy of it is the same shape.
#[derive(Clone)]
pub struct Caster {
    blas: Blas,
    size: BlasTriangleGeometrySizeDescriptor,
    corners: Buffer,
    stride: u64,
    first: u32,
    /// Which corners belong together, or else every three in a row.
    faces: Option<Buffer>,
}
impl Caster {
    fn new(
        device: &Device,
        label: &str,
        corners: Corners<'_>,
        faces: Option<(Buffer, IndexFormat, u32)>,
        flags: AccelerationStructureFlags,
    ) -> Self {
        let size = BlasTriangleGeometrySizeDescriptor {
            vertex_format: VertexFormat::Float32x3,
            vertex_count: corners.count,
            index_format: faces.as_ref().map(|f| f.1),
            index_count: faces.as_ref().map(|f| f.2),
            flags: AccelerationStructureGeometryFlags::OPAQUE,
        };
        let blas = device.create_blas(
            &CreateBlasDescriptor {
                label: Some(label),
                flags,
                update_mode: AccelerationStructureUpdateMode::Build,
            },
            BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![size.clone()],
            },
        );
        Self {
            blas,
            size,
            corners: corners.buffer.clone(),
            stride: corners.stride as u64,
            first: corners.first,
            faces: faces.map(|f| f.0),
        }
    }
    /// Triangles of three corners in a row each, that turn their front to the outside. There
    /// is room for so many of them. Tell with [`Self::span`] which there are.
    pub(crate) fn loose(gpu: &Gpu, label: &str, corners: Corners<'_>) -> Self {
        Self::new(
            &gpu.device,
            label,
            corners,
            None,
            AccelerationStructureFlags::PREFER_FAST_BUILD,
        )
    }
    pub(crate) fn span(&mut self, corners: std::ops::Range<u32>) {
        self.first = corners.start;
        self.size.vertex_count = corners.len() as u32;
    }
    pub(crate) fn corners(&self) -> &Buffer {
        &self.corners
    }
}

/// Where actors put what throws a shadow.
pub struct Casters {
    scene: Option<BindGroup>,
    builds: Vec<(Caster, u32)>,
    places: Vec<TlasInstance>,
}
impl Casters {
    /// Bind group 0 as passes have it that shade solids, see [`Kit::scene`](crate::Kit::scene).
    pub fn scene(&self) -> &BindGroup {
        self.scene.as_ref().expect("no frame yet")
    }
    /// A shape that stays as it is. Keep it and [`place`](Self::place) it in every frame.
    pub fn shape(
        &mut self,
        gpu: &Gpu,
        label: &str,
        corners: Corners<'_>,
        triangles: &[u32],
    ) -> Caster {
        let caster = Self::sheet(
            gpu,
            label,
            corners,
            triangles,
            AccelerationStructureFlags::PREFER_FAST_TRACE,
        );
        self.builds.push((caster.clone(), 0));
        caster
    }
    /// A shape whose corners the card moves. [`Self::again`] takes them as they are then.
    pub fn moving(gpu: &Gpu, label: &str, corners: Corners<'_>, triangles: &[u32]) -> Caster {
        Self::sheet(
            gpu,
            label,
            corners,
            triangles,
            AccelerationStructureFlags::PREFER_FAST_BUILD,
        )
    }
    /// Rays pass through the back of a triangle, see `rays.wgsl`. Things may be sheets, or
    /// wound either way, so they have each of theirs twice.
    fn sheet(
        gpu: &Gpu,
        label: &str,
        corners: Corners<'_>,
        triangles: &[u32],
        flags: AccelerationStructureFlags,
    ) -> Caster {
        let both = triangles
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[a, b, c]| [a, b, c, a, c, b]);
        let mut both: Vec<u32> = both.collect();
        if both.is_empty() {
            both = vec![0; 3];
        }
        let faces = util::DeviceExt::create_buffer_init(
            &gpu.device,
            &util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(&both),
                usage: BufferUsages::BLAS_INPUT,
            },
        );
        Caster::new(
            &gpu.device,
            label,
            corners,
            Some((faces, IndexFormat::Uint32, both.len() as u32)),
            flags,
        )
    }
    /// Take the corners of a [`moving`](Self::moving) shape as they are when the commands of
    /// this frame have come so far.
    pub fn again(&mut self, shape: &Caster) {
        self.builds.push((shape.clone(), 0));
    }
    /// A shape throws a shadow in this frame, `at` from its own axes to those of the scene.
    pub fn place(&mut self, shape: &Caster, at: &Affine3A) {
        self.put(shape, at, THINGS);
    }
    fn put(&mut self, shape: &Caster, at: &Affine3A, mask: u8) {
        let [x, y, z] = [0, 1, 2].map(|k| Mat4::from(*at).row(k).to_array());
        let rows = std::array::from_fn(|i| [x, y, z][i / 4][i % 4]);
        self.places
            .push(TlasInstance::new(&shape.blas, rows, 0, mask));
    }
}

/// What a ray may ask for, as in `rays.wgsl`.
const GROUND: u8 = 1;
const THINGS: u8 = 2;
/// Corners of the triangles of a piece.
const FACES: usize = 6 * QUADS * QUADS;

/// A piece of the ground, and which of its quarters rays find.
struct Laid {
    caster: Caster,
    quarters: Option<u32>,
}

/// All shapes of the ground and of the actors.
pub(crate) struct Rays {
    casters: Casters,
    tlas: Tlas,
    nothing: Tlas,
    /// How many places it had last.
    filled: usize,
    ground: Vec<Laid>,
    faces: Buffer,
    /// Which ground it has.
    last: Last,
}

impl Rays {
    /// Nothing on a card that cannot follow them.
    pub fn new(gpu: &Gpu) -> Option<Self> {
        if !gpu.rays {
            return None;
        }
        // The triangles of a piece for each choice of quarters. What does not show is in one point.
        let mut faces: Vec<u16> = Vec::with_capacity(16 * FACES);
        for quarters in 0..16 {
            for (x, z) in (0..QUADS).flat_map(|z| (0..QUADS).map(move |x| (x, z))) {
                let quarter = x / (QUADS / 2) + 2 * (z / (QUADS / 2));
                let shows = quarters >> quarter & 1 != 0;
                let at = |i: usize, j: usize| {
                    if shows {
                        ((z + j) * (QUADS + 1) + x + i) as u16
                    } else {
                        0
                    }
                };
                faces.extend([at(0, 0), at(0, 1), at(1, 1), at(0, 0), at(1, 1), at(1, 0)]);
            }
        }
        let faces = util::DeviceExt::create_buffer_init(
            &gpu.device,
            &util::BufferInitDescriptor {
                label: Some("Triangles of a piece for rays"),
                contents: bytemuck::cast_slice(&faces),
                usage: BufferUsages::BLAS_INPUT,
            },
        );
        let mut rays = Self {
            casters: Casters {
                scene: None,
                builds: Vec::new(),
                places: Vec::new(),
            },
            tlas: room(&gpu.device, 1024),
            nothing: room(&gpu.device, 1),
            filled: 0,
            ground: Vec::new(),
            faces,
            last: Last::default(),
        };
        // A shader may not even look at one that was never built.
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        rays.build(gpu, &mut cmd);
        cmd.build_acceleration_structures([], [&rays.nothing]);
        gpu.queue.submit([cmd.finish()]);
        Some(rays)
    }
    /// `scene` is a group 0 without any of them.
    pub fn casters(&mut self, scene: &BindGroup) -> &mut Casters {
        self.casters.scene = Some(scene.clone());
        &mut self.casters
    }
    /// What shaders ask. It is another one after [`Self::build`] has said so.
    pub fn tlas(&self) -> &Tlas {
        &self.tlas
    }
    /// The same without anything in it.
    pub fn nothing(&self) -> &Tlas {
        &self.nothing
    }
    /// The ground as it is drawn, but that no piece turns into a coarser one here. Only what
    /// shows or throws a shadow on something that does, when the light goes `down`.
    pub fn lay(&mut self, gpu: &Gpu, posts: &Buffer, mesh: &Mesh, eyes: &View, down: Vec3) {
        let count = mesh.vertices.len() / POSTS;
        let changes = self.last.step(mesh);
        if self.ground.len() != count
            || self
                .ground
                .first()
                .is_some_and(|laid| laid.caster.corners != *posts)
        {
            self.ground.clear();
            self.ground.extend((0..count).map(|slot| {
                let corners = Corners {
                    buffer: posts,
                    stride: size_of::<Vertex>(),
                    first: (slot * POSTS) as u32,
                    count: POSTS as u32,
                };
                let faces = Some((self.faces.clone(), IndexFormat::Uint16, FACES as u32));
                Laid {
                    caster: Caster::new(
                        &gpu.device,
                        "Piece of the ground",
                        corners,
                        faces,
                        AccelerationStructureFlags::PREFER_FAST_BUILD,
                    ),
                    quarters: None,
                }
            }));
        }
        match changes {
            Changes::Nothing => {}
            Changes::Some => mesh
                .renewed()
                .for_each(|slot| self.ground[slot as usize].quarters = None),
            Changes::All => self.ground.iter_mut().for_each(|laid| laid.quarters = None),
        }
        let low = mesh
            .pieces
            .iter()
            .filter(|p| eyes.shows(p, 0.))
            .map(|p| p.reach[0])
            .fold(f32::INFINITY, f32::min);
        for piece in mesh
            .pieces
            .iter()
            .filter(|p| p.quarters != 0 && eyes.shaded_by(p, down, low))
        {
            let laid = &mut self.ground[piece.slot as usize];
            if laid.quarters != Some(piece.quarters) {
                laid.quarters = Some(piece.quarters);
                self.casters
                    .builds
                    .push((laid.caster.clone(), piece.quarters * FACES as u32));
            }
            let [x, z] = piece.corner;
            self.casters.put(
                &laid.caster,
                &Affine3A::from_translation(Vec3::new(x, 0., z)),
                GROUND,
            );
        }
    }
    /// Build what is new and put all in its place. Tells whether the shaders need another group.
    pub fn build(&mut self, gpu: &Gpu, cmd: &mut CommandEncoder) -> bool {
        let Casters { builds, places, .. } = &mut self.casters;
        let count = places.len();
        let grown = count > self.tlas.get().len();
        if grown {
            self.tlas = room(&gpu.device, count.next_power_of_two() as u32);
            self.filled = 0;
        }
        let slots = self
            .tlas
            .get_mut_slice(0..count.max(self.filled))
            .expect("room for all places");
        let mut places = places.drain(..);
        slots.iter_mut().for_each(|slot| *slot = places.next());
        self.filled = count;
        let entries: Vec<_> = builds
            .iter()
            .map(|(c, first)| BlasBuildEntry {
                blas: &c.blas,
                geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
                    size: &c.size,
                    vertex_buffer: &c.corners,
                    first_vertex: c.first,
                    vertex_stride: c.stride,
                    index_buffer: c.faces.as_ref(),
                    first_index: c.faces.is_some().then_some(*first),
                    transform_buffer: None,
                    transform_buffer_offset: None,
                }]),
            })
            .collect();
        cmd.build_acceleration_structures(&entries, [&self.tlas]);
        drop(entries);
        builds.clear();
        grown
    }
}

fn room(device: &Device, places: u32) -> Tlas {
    device.create_tlas(&CreateTlasDescriptor {
        label: Some("What throws a shadow"),
        max_instances: places,
        flags: AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: AccelerationStructureUpdateMode::Build,
    })
}
