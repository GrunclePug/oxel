//! Terrain drawn to the horizon: a quadtree of square patches
//! over the world, finer near the eye, with heights, normals and material
//! weights morphed toward the next coarser level by distance so levels meet
//! without cracks or popping; a water surface over wet samples; and a sea
//! apron reaching past the world's edge.
//!
//! The renderer knows nothing of how terrain is made: a game hands it a
//! [`TerrainField`] that samples heights, normals, material weights and
//! water on any square grid. Every sample is a pure function of its
//! position, so patches sharing an edge agree on it, and a coarse level's
//! samples are the fine level's at the even positions.
//!
//! Levels: a level-`L` node is `32 * 2^L` metres across with 32 quads a
//! side. A node is drawn at its level where it lies within `RANGE` node
//! sizes of the eye (2D distance over x and z) but outside the finer level's
//! range; its vertices morph toward the coarser level over the last part of
//! that range. At every border between levels `L` and `L + 1` the fine side
//! is fully morphed and the coarse side not at all, so both sides are the
//! same surface (see the tests). Selection depends on the eye's position
//! only, never its direction, so turning never changes what is drawn.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use bytemuck::{Pod, Zeroable};
use oxel_asset::{MaterialId, ModelId};
use oxel_core::glam::{DVec2, DVec3, Mat4, Vec4};
use oxel_water::{WaterLook, WaterScene};

#[cfg(test)]
mod attribute_probe;

use crate::sun::{Basis, Cascade};

/// Terrain materials, in weight order.
pub const TERRAIN_MATERIALS: usize = 14;
/// The terrain materials' names, in weight order: what each weight means.
pub const TERRAIN_SURFACES: [&str; TERRAIN_MATERIALS] = [
    "grass", "forest", "dirt", "rock", "scree", "sand", "snow", "road", "ash", "lava", "moss",
    "mud", "gravel", "redrock",
];
/// Quads along a patch's side.
pub const QUADS: usize = 32;
/// Samples along a patch's side.
const SIDE: usize = QUADS + 1;
/// A level-0 node's side in metres.
pub const BASE_NODE: f64 = 32.0;
/// The coarsest level: 4096 m nodes.
pub const TOP_LEVEL: u8 = 7;
/// A level is drawn out to this many of its node sizes from the eye.
pub const RANGE: f64 = 2.5;
/// Where a level starts morphing toward the next, in node sizes: far enough
/// that a coarse node beside a fine one is not morphing at their border.
const MORPH_START: f64 = RANGE / 2.0 + 0.71;
/// Vertices per patch: the grid, then a skirt along each quadrant's edges.
pub(crate) const PATCH_VERTICES: usize = SIDE * SIDE + 16 * (QUADS / 2 + 1);
/// Surface grid vertices per patch (without skirts), for ray-traced terrain.
pub(crate) const PATCH_SURFACE_VERTICES: u32 = (SIDE * SIDE) as u32;
/// Indices per quadrant: its quads, then its skirts wound both ways.
pub(crate) const QUADRANT_INDICES: u32 = QUADRANT_SURFACE_INDICES + (4 * QUADS / 2 * 12) as u32;
/// Surface quad indices per quadrant (without skirts).
pub(crate) const QUADRANT_SURFACE_INDICES: u32 = (QUADS / 2 * QUADS / 2 * 6) as u32;
/// The instance flag the world pass reads as static (bit 0).
const FLAG_STATIC: u32 = 1;

/// A block of terrain samples: `side` x `side`, row-major (`z` rows, `x`
/// columns), at `origin + (col, row) * spacing`.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainSamples {
    /// Samples per side.
    pub side: usize,
    /// Ground height (m).
    pub heights: Vec<f32>,
    /// Unit ground normals.
    pub normals: Vec<[f32; 3]>,
    /// Material weights in [`TERRAIN_SURFACES`] order, summing to 255.
    pub weights: Vec<[u8; TERRAIN_MATERIALS]>,
    /// The water surface's height over each sample, NaN where dry.
    pub water: Vec<f32>,
}

/// Horizontal coverage of a terrain field's sea, independent of height and LOD.
pub struct OceanDomain {
    /// World XZ lower corner of the domain.
    pub origin: [f64; 2],
    /// Cell width in metres.
    pub spacing: f64,
    /// Cells along X and Z (`[width, height]`). The ocean continues outside this rectangle.
    pub size: [u32; 2],
    /// Grid offset in cells (0 to 1). The first cell extends to the lower corner.
    pub offset: f64,
    /// Row-major cells (Z rows, X columns), zero for excluded, 255 for covered.
    pub cells: Vec<u8>,
}

impl OceanDomain {
    pub(crate) fn coords(&self, p: [f64; 2]) -> [f64; 2] {
        std::array::from_fn(|axis| (p[axis] - self.origin[axis]) / self.spacing)
    }

    pub(crate) fn covers(&self, p: [f64; 2]) -> bool {
        let [x, z] = self.coords(p);
        let [w, h] = self.size.map(f64::from);
        if !(0.0..w).contains(&x) || !(0.0..h).contains(&z) {
            return true;
        }
        let x = (x - self.offset).max(0.0) as usize;
        let z = (z - self.offset).max(0.0) as usize;
        self.cells[z * self.size[0] as usize + x] != 0
    }
}

/// Terrain as the renderer sees it: samples on demand.
///
/// Hooks implemented by `oxel_app::WorldField` are required. A wrapper must
/// forward each of these hooks or explicitly replace its behaviour. New
/// hooks implemented by `WorldField` must also be required.
///
/// ```compile_fail,E0046
/// use oxel_render::{TerrainField, TerrainSamples};
/// struct Wrapper(Box<dyn TerrainField>);
/// impl TerrainField for Wrapper {
///     fn bounds(&self) -> ([f64; 2], [f64; 2]) { self.0.bounds() }
///     fn sea_level(&self) -> Option<f64> { self.0.sea_level() }
///     fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
///         self.0.sample(origin, spacing, side)
///     }
/// }
/// ```
pub trait TerrainField: Send + Sync {
    /// Plants rooted in a half-open 64 metre chunk column within `bounds()`.
    /// Empty by default. This must depend only on the column and the field.
    fn foliage(&self, _cx: i32, _cz: i32) -> Vec<crate::foliage::Plant> {
        Vec::new()
    }
    /// Near-range micro-clutter (pebbles, shells, twigs, moss, lily pads, submerged
    /// bed flora) streamed in a tighter `±2` column ring (128 m) without inflating
    /// far column caches or shadow maps. Empty by default.
    fn clutter(&self, _cx: i32, _cz: i32) -> Vec<crate::foliage::Plant> {
        Vec::new()
    }
    /// Maximum distance from a plant's root to its scaled shadow mesh, in
    /// metres. Override the 32 m default for larger or displaced proxies so
    /// their root columns can be requested before the renderer sees them.
    fn foliage_shadow_radius(&self) -> f64 {
        32.0
    }
    /// Maximum distance from any plant's root to its scaled AO geometry
    /// (`near` or `mid`), in metres. Defaults to [`Self::foliage_shadow_radius`];
    /// override when non-shadow-casting plants extend farther so unloaded
    /// columns are streamed and accounted for in RTAO residency.
    fn foliage_ao_radius(&self) -> f64 {
        self.foliage_shadow_radius()
    }
    /// The world's extent over x and z: (min, max).
    fn bounds(&self) -> ([f64; 2], [f64; 2]);
    /// The sea's height, if the world has a sea: it reaches the horizon.
    fn sea_level(&self) -> Option<f64>;
    /// Sea coverage for fields with dry or fresh-water areas below sea level.
    /// Return `None` to cover the whole plane, clipped by terrain depth.
    fn ocean_domain(&self) -> Option<OceanDomain>;
    /// Optics for the ocean, shared by the coast and the horizon.
    fn sea_look(&self) -> WaterLook;
    /// A field-wide inland surface, when available. It owns the terrain
    /// rivers and lakes across all terrain LODs and simulation residency.
    fn water_geometry(&self) -> Option<WaterScene>;
    /// Samples a `side` x `side` block at `spacing` metres from `origin`
    /// (x, z). Must be a pure function of each sample's position and the
    /// spacing; positions outside the world may return anything plausible
    /// (the sea floor, say).
    fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples;
}

/// Terrain to draw.
#[derive(Clone)]
pub struct Terrain {
    /// Where samples come from.
    pub field: Arc<dyn TerrainField>,
    /// The material drawn for each weight, in [`TERRAIN_SURFACES`] order:
    /// scanned map sets with height in the surface map's alpha channel.
    pub materials: [MaterialId; TERRAIN_MATERIALS],
    /// How far terrain is drawn, in metres (2D, from the eye).
    pub view_distance: f64,
}

/// A quadtree node: its level and grid index at that level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeKey {
    /// 0 is finest.
    pub level: u8,
    /// Index along x: the node spans `ix * size` to `(ix + 1) * size`.
    pub ix: i32,
    /// Index along z.
    pub iz: i32,
}

impl NodeKey {
    /// The node's side in metres.
    pub fn size(self) -> f64 {
        node_size(self.level)
    }

    /// Metres between its samples.
    pub fn spacing(self) -> f64 {
        self.size() / QUADS as f64
    }

    /// World (x, z) of its first sample.
    pub fn origin(self) -> [f64; 2] {
        let s = self.size();
        [f64::from(self.ix) * s, f64::from(self.iz) * s]
    }

    /// Child `q` (bit 0: +x half, bit 1: +z half), one level finer.
    pub fn child(self, q: u8) -> Self {
        Self {
            level: self.level - 1,
            ix: self.ix * 2 + i32::from(q & 1),
            iz: self.iz * 2 + i32::from(q >> 1),
        }
    }

    /// Parent node one level coarser, if below `TOP_LEVEL`.
    pub fn parent(self) -> Option<Self> {
        if self.level >= TOP_LEVEL {
            None
        } else {
            Some(Self {
                level: self.level + 1,
                ix: self.ix.div_euclid(2),
                iz: self.iz.div_euclid(2),
            })
        }
    }

    /// Which quadrant (0..4) this node occupies within its parent.
    pub fn quadrant_in_parent(self) -> u8 {
        let qx = (self.ix.rem_euclid(2)) as u8;
        let qz = (self.iz.rem_euclid(2)) as u8;
        qx | (qz << 1)
    }

    /// The least 2D distance from `eye` (x, z) to the node's square.
    pub fn distance(self, eye: [f64; 2]) -> f64 {
        let [x0, z0] = self.origin();
        let s = self.size();
        let dx = (x0 - eye[0]).max(eye[0] - x0 - s).max(0.0);
        let dz = (z0 - eye[1]).max(eye[1] - z0 - s).max(0.0);
        (dx * dx + dz * dz).sqrt()
    }
}

/// A level's node side in metres.
pub fn node_size(level: u8) -> f64 {
    BASE_NODE * f64::from(1u32 << level)
}

/// How far from the eye level `level` is drawn.
pub fn range(level: u8) -> f64 {
    RANGE * node_size(level)
}

/// Where level `level` starts and finishes morphing toward the next
/// coarser level (2D distance from the eye). The top level never morphs.
pub fn morph_range(level: u8) -> (f64, f64) {
    if level >= TOP_LEVEL {
        (1e30, 2e30)
    } else {
        (MORPH_START * node_size(level), range(level))
    }
}

/// The top-level nodes covering the world.
pub fn roots(bounds: ([f64; 2], [f64; 2])) -> Vec<NodeKey> {
    let s = node_size(TOP_LEVEL);
    let lo = |v: f64| (v / s).floor() as i32;
    let hi = |v: f64| (v / s).ceil() as i32;
    let (min, max) = bounds;
    let mut out = Vec::new();
    for iz in lo(min[1])..hi(max[1]).max(lo(min[1]) + 1) {
        for ix in lo(min[0])..hi(max[0]).max(lo(min[0]) + 1) {
            out.push(NodeKey {
                level: TOP_LEVEL,
                ix,
                iz,
            });
        }
    }
    out
}

/// The nodes drawn from `eye` (x, z), each with the quadrants it draws
/// (bit `q` for child `q`'s quarter), out to `view` metres: the classic
/// CDLOD selection by 2D distance.
pub fn select(eye: [f64; 2], roots: &[NodeKey], view: f64) -> Vec<(NodeKey, u8)> {
    let mut out = Vec::new();
    for &root in roots {
        visit(root, eye, view, &mut out);
    }
    out
}

/// Selects `key` or its children; false when `key` is out of its level's
/// range, so its parent draws that quarter itself.
fn visit(key: NodeKey, eye: [f64; 2], view: f64, out: &mut Vec<(NodeKey, u8)>) -> bool {
    let d = key.distance(eye);
    if d > view {
        // Past the view distance: covered, with nothing drawn.
        return true;
    }
    if key.level < TOP_LEVEL && d > range(key.level) {
        return false;
    }
    if key.level == 0 || d > range(key.level - 1) {
        out.push((key, 0b1111));
        return true;
    }
    let mut mask = 0;
    for q in 0..4 {
        if !visit(key.child(q), eye, view, out) {
            mask |= 1 << q;
        }
    }
    if mask != 0 {
        out.push((key, mask));
    }
    true
}

/// Selects nodes using hierarchical fallback: when a finer child patch is not
/// yet resident in GPU memory (as indicated by `is_ready`), the enclosing
/// coarser parent node draws that quadrant instead, eliminating visual holes.
pub fn select_available(
    eye: [f64; 2],
    roots: &[NodeKey],
    view: f64,
    is_ready: impl Fn(NodeKey) -> bool,
) -> Vec<(NodeKey, u8)> {
    let mut out = Vec::new();
    for &root in roots {
        visit_available(root, eye, view, &is_ready, &mut out);
    }
    out
}

fn visit_available(
    key: NodeKey,
    eye: [f64; 2],
    view: f64,
    is_ready: &impl Fn(NodeKey) -> bool,
    out: &mut Vec<(NodeKey, u8)>,
) -> bool {
    let d = key.distance(eye);
    if d > view {
        return true;
    }
    if key.level < TOP_LEVEL && d > range(key.level) {
        return false;
    }
    if key.level == 0 || d > range(key.level - 1) {
        out.push((key, 0b1111));
        return true;
    }
    let mut mask = 0;
    for q in 0..4 {
        let child = key.child(q);
        let cd = child.distance(eye);
        if cd > view {
            continue;
        }
        if child.level < TOP_LEVEL && cd > range(child.level) {
            mask |= 1 << q;
            continue;
        }
        if is_ready(child) {
            if !visit_available(child, eye, view, is_ready, out) {
                mask |= 1 << q;
            }
        } else {
            // Child is not ready yet: fallback to parent drawing this quarter!
            mask |= 1 << q;
        }
    }
    if mask != 0 {
        out.push((key, mask));
    }
    true
}

// Matches `TerrainVertexIn` in shaders/terrain.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct TerrainVertex {
    /// x and z from the patch's origin; y the world height.
    pub pos: [f32; 3],
    /// The height when fully morphed to the coarser level.
    pub target: f32,
    /// xyz the normal; w the macro variation, -1 to 1.
    pub normal: [i16; 4],
    /// The normal (and macro variation) fully morphed.
    pub normal_target: [i16; 4],
    /// The fourteen material weights, then a water receiver weight and padding.
    pub weights: [u8; 16],
    /// The weights fully morphed.
    pub weights_target: [u8; 16],
}

// Byte layout of terrain.wgsl TerrainVertexIn.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<TerrainVertex>() == 64);
    assert!(offset_of!(TerrainVertex, pos) == 0);
    assert!(offset_of!(TerrainVertex, target) == 12);
    assert!(offset_of!(TerrainVertex, normal) == 16);
    assert!(offset_of!(TerrainVertex, normal_target) == 24);
    assert!(offset_of!(TerrainVertex, weights) == 32);
    assert!(offset_of!(TerrainVertex, weights_target) == 48);
};

/// `TerrainVertex`'s attributes, at offsets 0, 12, 16, 24, 32, 36, 40, 44,
/// 48, 52, 56 and 60 bytes.
pub(crate) const TERRAIN_ATTRIBUTES: [wgpu::VertexAttribute; 12] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32, 2 => Snorm16x4, 3 => Snorm16x4, 4 => Unorm8x4,
    5 => Unorm8x4, 6 => Unorm8x4, 7 => Unorm8x4, 8 => Unorm8x4, 9 => Unorm8x4,
    10 => Unorm8x4, 11 => Unorm8x4
];

// Matches `WaterVertexIn` in shaders/terrain.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct WaterVertex {
    /// x and z from the patch's origin; y the water's height.
    pub pos: [f32; 3],
    /// Water depth over the ground there (m).
    pub depth: f32,
    /// Horizontal course tangent (xy) and current speed in m/s (z).
    pub course_flow: [f32; 3],
    pub course_uv: [f32; 2],
    pub scatter: [f32; 3],
    pub absorption: [f32; 3],
    pub foam: [f32; 2],
    pub course_normal: [f32; 3],
    pub wave_kind_flow: [u32; 2],
    pub wave_amplitude: f32,
    /// One-based body index, or zero for sampled water and the ocean apron.
    pub body_id: u32,
}

// Byte layout of terrain.wgsl WaterVertexIn.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<WaterVertex>() == 96);
    assert!(offset_of!(WaterVertex, pos) == 0);
    assert!(offset_of!(WaterVertex, depth) == 12);
    assert!(offset_of!(WaterVertex, course_flow) == 16);
    assert!(offset_of!(WaterVertex, course_uv) == 28);
    assert!(offset_of!(WaterVertex, scatter) == 36);
    assert!(offset_of!(WaterVertex, absorption) == 48);
    assert!(offset_of!(WaterVertex, foam) == 60);
    assert!(offset_of!(WaterVertex, course_normal) == 68);
    assert!(offset_of!(WaterVertex, wave_kind_flow) == 80);
    assert!(offset_of!(WaterVertex, wave_amplitude) == 88);
    assert!(offset_of!(WaterVertex, body_id) == 92);
};

/// `WaterVertex`'s attributes.
pub(crate) const WATER_ATTRIBUTES: [wgpu::VertexAttribute; 11] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32, 2 => Float32x3,
        3 => Float32x2, 4 => Float32x3, 5 => Float32x3, 6 => Float32x2, 7 => Float32x3, 8 => Uint32x2, 9 => Float32, 10 => Uint32];

/// A patch's meshes, built on the CPU.
pub(crate) struct PatchMesh {
    pub vertices: Vec<TerrainVertex>,
    /// Lowest and highest vertex, skirts included.
    pub min_h: f32,
    pub max_h: f32,
    pub water: Vec<WaterVertex>,
    /// Water quads grouped by quadrant, so a parent draws only the
    /// quadrants its children leave to it, like the ground.
    pub water_indices: Vec<u32>,
    /// Where each quadrant's water indices start; the last is their total.
    pub water_quadrants: [u32; 5],
}

fn snorm(v: f32) -> i16 {
    // In range by the clamp.
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

fn pack_normal(n: [f32; 3], extra: f32) -> [i16; 4] {
    [snorm(n[0]), snorm(n[1]), snorm(n[2]), snorm(extra)]
}

fn pack_weights(w: &[u8; TERRAIN_MATERIALS]) -> [u8; 16] {
    let mut out = [0; 16];
    out[..TERRAIN_MATERIALS].copy_from_slice(w);
    out
}

/// A lattice value in -1 to 1.
fn lattice(ix: i64, iz: i64, seed: u64) -> f64 {
    let mut h = (ix as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (iz as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ seed.wrapping_mul(0x1656_67b1_9e37_79f9);
    h ^= h >> 31;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 29;
    (h >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// Smooth value noise of wavelength `wl` metres, -1 to 1.
fn value_noise(x: f64, z: f64, wl: f64, seed: u64) -> f64 {
    let (fx, fz) = (x / wl, z / wl);
    let (x0, z0) = (fx.floor(), fz.floor());
    let s = |t: f64| t * t * (3.0 - 2.0 * t);
    let (tx, tz) = (s(fx - x0), s(fz - z0));
    let (ix, iz) = (x0 as i64, z0 as i64);
    let a = lattice(ix, iz, seed) + (lattice(ix + 1, iz, seed) - lattice(ix, iz, seed)) * tx;
    let b = lattice(ix, iz + 1, seed)
        + (lattice(ix + 1, iz + 1, seed) - lattice(ix, iz + 1, seed)) * tx;
    a + (b - a) * tz
}

/// The macro variation at a world point for samples `spacing` apart: two
/// octaves of value noise (160 m and 37 m), each fading out where the
/// samples are too sparse to carry it, so far levels don't alias.
pub(crate) fn macro_variation(x: f64, z: f64, spacing: f64) -> f32 {
    let mut v = 0.0;
    for (wl, amp, seed) in [(160.0, 0.6, 1), (37.0, 0.4, 2)] {
        let keep = ((wl / spacing - 4.0) / 4.0).clamp(0.0, 1.0);
        if keep > 0.0 {
            v += amp * keep * value_noise(x, z, wl, seed);
        }
    }
    v as f32
}

/// The coarse-level vertices a fine vertex at (`i`, `j`) morphs between:
/// itself at even positions, the ends of its coarse edge on odd ones, and
/// the ends of the coarse quad's (0,0)-(1,1) diagonal at its centre (every
/// quad splits on that diagonal), so a fully morphed patch lies exactly on
/// the coarse level's triangles.
fn morph_ends(i: usize, j: usize) -> ((usize, usize), (usize, usize)) {
    match (i % 2, j % 2) {
        (0, 0) => ((i, j), (i, j)),
        (1, 0) => ((i - 1, j), (i + 1, j)),
        (0, _) => ((i, j - 1), (i, j + 1)),
        _ => ((i - 1, j - 1), (i + 1, j + 1)),
    }
}

/// A skirt's depth below its edge at `spacing`: deeper than any rounding
/// gap between neighbours.
fn skirt_depth(spacing: f64) -> f32 {
    (2.0 * spacing + 1.0) as f32
}

/// The grid vertices along quadrant `q`'s edge `e` (0: -z, 1: +z, 2: -x,
/// 3: +x), in order.
fn quadrant_edge(q: usize, e: usize) -> [usize; QUADS / 2 + 1] {
    let h = QUADS / 2;
    let (i0, j0) = ((q & 1) * h, (q >> 1) * h);
    std::array::from_fn(|k| match e {
        0 => j0 * SIDE + i0 + k,
        1 => (j0 + h) * SIDE + i0 + k,
        2 => (j0 + k) * SIDE + i0,
        _ => (j0 + k) * SIDE + i0 + h,
    })
}

/// Builds node `key`'s patch from `field`.
pub(crate) fn build_patch(field: &dyn TerrainField, key: NodeKey) -> PatchMesh {
    let s = key.spacing();
    let origin = key.origin();
    let fine = field.sample(origin, s, SIDE);
    let half = QUADS / 2 + 1;
    let coarse = field.sample(origin, 2.0 * s, half);
    let sea = field.sea_level().map(|level| level as f32);
    // Interpolate from dry to submerged, with a separate interval for inland
    // beds below sea level. The sea floor keeps the ordinary water filter.
    let water_receiver = |samples: &TerrainSamples, i: usize| {
        let height = samples.heights[i];
        let water = samples.water[i];
        if water <= height || water.is_nan() {
            0u8
        } else if sea.is_none_or(|level| height < level && water != level) {
            255
        } else {
            127
        }
    };
    let mut vertices = Vec::with_capacity(PATCH_VERTICES);
    let (mut min_h, mut max_h) = (f32::MAX, f32::MIN);
    for j in 0..SIDE {
        for i in 0..SIDE {
            let k = j * SIDE + i;
            let h = fine.heights[k];
            let (a, b) = morph_ends(i, j);
            let (fa, fb) = (a.1 * SIDE + a.0, b.1 * SIDE + b.0);
            let target = 0.5 * (fine.heights[fa] + fine.heights[fb]);
            let (ca, cb) = (a.1 / 2 * half + a.0 / 2, b.1 / 2 * half + b.0 / 2);
            let (na, nb) = (coarse.normals[ca], coarse.normals[cb]);
            let sum = [na[0] + nb[0], na[1] + nb[1], na[2] + nb[2]];
            let len = (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2])
                .sqrt()
                .max(1e-6);
            let nt = sum.map(|c| c / len);
            let mut wt = [0u8; TERRAIN_MATERIALS];
            for (m, w) in wt.iter_mut().enumerate() {
                let total = u16::from(coarse.weights[ca][m]) + u16::from(coarse.weights[cb][m]);
                *w = u8::try_from(total.div_ceil(2)).expect("the mean of two bytes is a byte");
            }
            let x = origin[0] + i as f64 * s;
            let z = origin[1] + j as f64 * s;
            let variation = macro_variation(x, z, s);
            // The coarse level's variation, along its edge like the height.
            let coarse_at = |(ci, cj): (usize, usize)| {
                macro_variation(
                    origin[0] + ci as f64 * s,
                    origin[1] + cj as f64 * s,
                    2.0 * s,
                )
            };
            let variation_target = 0.5 * (coarse_at(a) + coarse_at(b));
            let mut weights = pack_weights(&fine.weights[k]);
            weights[14] = water_receiver(&fine, k);
            let mut weights_target = pack_weights(&wt);
            weights_target[14] = water_receiver(&coarse, ca).midpoint(water_receiver(&coarse, cb));
            vertices.push(TerrainVertex {
                pos: [(i as f64 * s) as f32, h, (j as f64 * s) as f32],
                target,
                normal: pack_normal(fine.normals[k], variation),
                normal_target: pack_normal(nt, variation_target),
                weights,
                weights_target,
            });
            min_h = min_h.min(h.min(target));
            max_h = max_h.max(h.max(target));
        }
    }
    let depth = skirt_depth(s);
    for q in 0..4 {
        for e in 0..4 {
            for g in quadrant_edge(q, e) {
                let mut v = vertices[g];
                v.pos[1] -= depth;
                v.target -= depth;
                vertices.push(v);
            }
        }
    }
    min_h -= depth;

    let mut water = Vec::new();
    let mut water_indices = Vec::new();
    let mut water_quadrants = [0u32; 5];
    let h = QUADS / 2;
    for (q, start) in water_quadrants.iter_mut().take(4).enumerate() {
        *start = u32::try_from(water_indices.len()).expect("a patch's water fits in u32");
        let (i0, j0) = ((q & 1) * h, (q >> 1) * h);
        for (j, i) in (j0..j0 + h).flat_map(|j| (i0..i0 + h).map(move |i| (j, i))) {
            let corners = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
            let levels = corners.map(|(ci, cj)| {
                let level = fine.water[cj * SIDE + ci];
                if sea == Some(level) { f32::NAN } else { level }
            });
            let wet: Vec<f32> = levels.iter().copied().filter(|l| !l.is_nan()).collect();
            if wet.is_empty() {
                continue;
            }
            let mean = wet.iter().sum::<f32>() / wet.len() as f32;
            let base = u32::try_from(water.len()).expect("a patch's water fits in u32");
            for ((ci, cj), level) in corners.into_iter().zip(levels) {
                let level = if level.is_nan() { mean } else { level };
                water.push(WaterVertex {
                    pos: [(ci as f64 * s) as f32, level, (cj as f64 * s) as f32],
                    depth: (level - fine.heights[cj * SIDE + ci]).max(0.0),
                    course_flow: [1.0, 0.0, 0.0],
                    course_uv: [0.0; 2],
                    course_normal: [0.0, 1.0, 0.0],
                    wave_kind_flow: [0; 2],
                    wave_amplitude: 0.0,
                    body_id: 0,
                    scatter: oxel_water::WaterLook::default().scatter,
                    absorption: oxel_water::WaterLook::default().absorption,
                    foam: [
                        oxel_water::WaterLook::default().foam_depth,
                        oxel_water::WaterLook::default().foam_strength,
                    ],
                });
                max_h = max_h.max(level);
            }
            // Corners a, b, c, d = (i,j), (i+1,j), (i+1,j+1), (i,j+1):
            // the (0,0)-(1,1) diagonal, wound counter-clockwise from above.
            water_indices.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
        }
    }
    water_quadrants[4] = u32::try_from(water_indices.len()).expect("a patch's water fits in u32");
    PatchMesh {
        vertices,
        min_h,
        max_h,
        water,
        water_indices,
        water_quadrants,
    }
}

/// The shared patch index list: four quadrants of [`QUADRANT_INDICES`]
/// each (child 0's quarter first), each its quads then skirts along its four
/// edges wound both ways.
pub(crate) fn patch_indices() -> Vec<u32> {
    let h = QUADS / 2;
    let idx = |k: usize| u32::try_from(k).expect("a patch's vertices fit in u32");
    let mut out = Vec::with_capacity(4 * QUADRANT_INDICES as usize);
    for q in 0..4 {
        let (i0, j0) = ((q & 1) * h, (q >> 1) * h);
        for j in j0..j0 + h {
            for i in i0..i0 + h {
                let a = j * SIDE + i;
                let (b, c, d) = (a + 1, a + SIDE + 1, a + SIDE);
                // Counter-clockwise seen from +y, split on a-c.
                out.extend([a, c, b, a, d, c].map(idx));
            }
        }
        for e in 0..4 {
            let edge = quadrant_edge(q, e);
            let skirt = SIDE * SIDE + (q * 4 + e) * (h + 1);
            for k in 0..h {
                let (a, b) = (edge[k], edge[k + 1]);
                let (sa, sb) = (skirt + k, skirt + k + 1);
                out.extend([a, b, sb, a, sb, sa, a, sb, b, a, sa, sb].map(idx));
            }
        }
    }
    out
}

/// The shared surface-only patch index list: four quadrants of
/// [`QUADRANT_SURFACE_INDICES`] each (quads only, no skirts), for ray-traced
/// terrain bottom-level acceleration structures.
pub(crate) fn surface_quad_indices() -> Vec<u32> {
    let h = QUADS / 2;
    let idx = |k: usize| u32::try_from(k).expect("a patch's vertices fit in u32");
    let mut out = Vec::with_capacity(4 * QUADRANT_SURFACE_INDICES as usize);
    for q in 0..4 {
        let (i0, j0) = ((q & 1) * h, (q >> 1) * h);
        for j in j0..j0 + h {
            for i in i0..i0 + h {
                let a = j * SIDE + i;
                let (b, c, d) = (a + 1, a + SIDE + 1, a + SIDE);
                out.extend([a, c, b, a, d, c].map(idx));
            }
        }
    }
    out
}

/// The index ranges drawing the quadrants in `mask`, adjacent ones joined.
pub(crate) fn quadrant_ranges(mask: u8) -> Vec<std::ops::Range<u32>> {
    let starts: [u32; 5] = std::array::from_fn(|q| q as u32 * QUADRANT_INDICES);
    split_ranges(mask, &starts)
}

/// The index ranges of the quadrants in `mask`, where quadrant `q` spans
/// `starts[q]..starts[q + 1]`; adjacent ones joined, empty ones skipped.
pub(crate) fn split_ranges(mask: u8, starts: &[u32; 5]) -> Vec<std::ops::Range<u32>> {
    let mut out: Vec<std::ops::Range<u32>> = Vec::new();
    for q in 0..4 {
        if mask & (1 << q) == 0 || starts[q] == starts[q + 1] {
            continue;
        }
        let r = starts[q]..starts[q + 1];
        match out.last_mut() {
            Some(last) if last.end == r.start => last.end = r.end,
            _ => out.push(r),
        }
    }
    out
}

/// A single sea surface from the coast to the horizon. The terrain depth
/// buffer cuts the shore out of this plane even where a patch changes LOD.
/// A patch on the GPU.
pub(crate) struct GpuPatch {
    pub vertices: wgpu::Buffer,
    /// Unmorphed positions retained for compact sun-caster batches.
    shadow_positions: Vec<[f32; 3]>,
    /// Water vertices, indices and each quadrant's first index (the last
    /// entry the total), if any sample is wet.
    pub water: Option<(wgpu::Buffer, wgpu::Buffer, [u32; 5])>,
    /// Bounding sphere, world.
    pub center: DVec3,
    pub radius: f64,
    /// Half the height the patch spans, skirts and water included.
    pub half_height: f64,
    /// The frame it was last used in.
    last_used: u64,
}

/// What a worker sends back for a requested patch.
enum Built {
    /// The patch's mesh, ready to upload.
    Mesh(PatchMesh),
    /// The patch was no longer wanted when a worker took it, so it wasn't built.
    Stale,
    /// Building it panicked (a bug in the field).
    Panicked,
}

/// Reports a worker's panic for `key` to the render thread, so it never
/// waits for a patch that won't come.
struct PanicReport {
    key: NodeKey,
    tx: mpsc::Sender<(NodeKey, Built)>,
    armed: bool,
}

impl Drop for PanicReport {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.tx.send((self.key, Built::Panicked));
        }
    }
}

/// At most this many finished patches are uploaded in one asynchronous frame,
/// so a burst of completions spreads over several frames.
const UPLOADS_PER_FRAME: usize = 8;

/// Requests shared by terrain mesh and foliage placement jobs.
enum Work {
    Patch(NodeKey),
    Foliage((i32, i32)),
    Clutter((i32, i32)),
}

type FoliageResult = ((i32, i32), Result<Option<Vec<crate::foliage::Plant>>, ()>);

/// Worker pool for terrain patch meshes, foliage columns and near clutter columns.
struct TerrainWorkers {
    req_tx: Option<mpsc::Sender<Work>>,
    res_rx: mpsc::Receiver<(NodeKey, Built)>,
    foliage_rx: mpsc::Receiver<FoliageResult>,
    foliage_wanted: Arc<Mutex<crate::foliage::ColumnKeys>>,
    clutter_rx: mpsc::Receiver<FoliageResult>,
    clutter_wanted: Arc<Mutex<crate::foliage::ColumnKeys>>,
    /// The patches the render thread still wants. A worker skips a request
    /// not in it, so requests the view has moved past cost no build.
    wanted: Arc<Mutex<BTreeSet<NodeKey>>>,
    threads: Vec<JoinHandle<()>>,
}

impl TerrainWorkers {
    fn new(field: Arc<dyn TerrainField>) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<Work>();
        let (res_tx, res_rx) = mpsc::channel();
        let (foliage_tx, foliage_rx) = mpsc::channel();
        let foliage_wanted = Arc::new(Mutex::new(Arc::new(BTreeSet::new())));
        let (clutter_tx, clutter_rx) = mpsc::channel();
        let clutter_wanted = Arc::new(Mutex::new(Arc::new(BTreeSet::new())));
        let req_rx = Arc::new(Mutex::new(req_rx));
        let wanted = Arc::new(Mutex::new(BTreeSet::new()));
        let count = std::thread::available_parallelism()
            .map_or(2, std::num::NonZero::get)
            .clamp(2, 16);
        let mut threads = Vec::with_capacity(count);
        for _ in 0..count {
            let field = Arc::clone(&field);
            let req_rx = Arc::clone(&req_rx);
            let wanted = Arc::clone(&wanted);
            let res_tx = res_tx.clone();
            let foliage_tx = foliage_tx.clone();
            let foliage_wanted = Arc::clone(&foliage_wanted);
            let clutter_tx = clutter_tx.clone();
            let clutter_wanted = Arc::clone(&clutter_wanted);
            threads.push(std::thread::spawn(move || {
                loop {
                    let key = {
                        let Ok(rx) = req_rx.lock() else { break };
                        match rx.recv() {
                            Ok(k) => k,
                            Err(_) => break,
                        }
                    };
                    let key = match key {
                        Work::Patch(key) => key,
                        Work::Foliage(key) => {
                            let live = foliage_wanted.lock().is_ok_and(|w| w.contains(&key));
                            let plants = if live {
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    Some(field.foliage(key.0, key.1))
                                }))
                                .map_err(|_| ())
                            } else {
                                Ok(None)
                            };
                            if foliage_tx.send((key, plants)).is_err() {
                                break;
                            }
                            continue;
                        }
                        Work::Clutter(key) => {
                            let live = clutter_wanted.lock().is_ok_and(|w| w.contains(&key));
                            let plants = if live {
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    Some(field.clutter(key.0, key.1))
                                }))
                                .map_err(|_| ())
                            } else {
                                Ok(None)
                            };
                            if clutter_tx.send((key, plants)).is_err() {
                                break;
                            }
                            continue;
                        }
                    };
                    let live = wanted.lock().is_ok_and(|w| w.contains(&key));
                    if !live {
                        if res_tx.send((key, Built::Stale)).is_err() {
                            break;
                        }
                        continue;
                    }
                    let mut report = PanicReport {
                        key,
                        tx: res_tx.clone(),
                        armed: true,
                    };
                    let mesh = build_patch(field.as_ref(), key);
                    report.armed = false;
                    if res_tx.send((key, Built::Mesh(mesh))).is_err() {
                        break;
                    }
                }
            }));
        }
        Self {
            req_tx: Some(req_tx),
            res_rx,
            foliage_rx,
            foliage_wanted,
            clutter_rx,
            clutter_wanted,
            wanted,
            threads,
        }
    }

    /// Replaces the set of wanted patches.
    fn set_wanted(&self, keys: BTreeSet<NodeKey>) {
        if let Ok(mut w) = self.wanted.lock() {
            *w = keys;
        }
    }

    /// Adds `keys` to the set of wanted patches.
    fn add_wanted(&self, keys: impl IntoIterator<Item = NodeKey>) {
        if let Ok(mut w) = self.wanted.lock() {
            w.extend(keys);
        }
    }
}

impl Drop for TerrainWorkers {
    fn drop(&mut self) {
        // Nothing is wanted any more: the queued requests are skipped rather
        // than built, so the render thread waits for at most one patch per worker.
        self.set_wanted(BTreeSet::new());
        if let Ok(mut w) = self.foliage_wanted.lock() {
            *w = Arc::default();
        }
        if let Ok(mut w) = self.clutter_wanted.lock() {
            *w = Arc::default();
        }
        drop(self.req_tx.take());
        for h in self.threads.drain(..) {
            let _ = h.join();
        }
    }
}

/// What the renderer keeps for terrain.
pub(crate) struct TerrainState {
    pub shadow_vertices: wgpu::Buffer,
    pub shadow_indices: wgpu::Buffer,
    shadow_positions: Vec<[f32; 3]>,
    shadow_index_staging: Vec<u32>,
    shadow_skirt_staging: Vec<u32>,
    pub foliage: crate::foliage::Cache,
    pub clutter: crate::foliage::Cache,
    pub terrain: Terrain,
    /// Each material's map set layer, as floats for the shader.
    pub layers: [f32; TERRAIN_MATERIALS],
    roots: Vec<NodeKey>,
    pub patches: BTreeMap<NodeKey, GpuPatch>,
    pub indices: wgpu::Buffer,
    patch_indices: Vec<u32>,
    /// The sea apron's vertices, indices and index count.
    pub apron: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
    pub water_scene: Option<WaterScene>,
    pub inland_water: Option<(wgpu::Buffer, u32)>,
    inland_center: Option<DVec2>,
    frame: u64,
    workers: TerrainWorkers,
    in_flight: BTreeSet<NodeKey>,
    foliage_in_flight: BTreeSet<(i32, i32)>,
    clutter_in_flight: BTreeSet<(i32, i32)>,
    sync_mode: bool,
    /// Whether patch vertex buffers carry `BLAS_INPUT` for the RT tier.
    rt: bool,
}

/// One frame's terrain: what the world pass and the cascades draw.
#[derive(Default)]
pub(crate) struct TerrainFrame {
    /// Drawn nodes and their quadrants, frustum-culled.
    pub view: Vec<(NodeKey, u8)>,
    /// Drawn nodes and their quadrants before frustum culling, for the RT tier.
    pub selected_nodes: Vec<(NodeKey, u8)>,
    /// Each cascade's casters, all at the cascade's level.
    pub casts: Vec<Vec<NodeKey>>,
    /// Nodes selected before culling, for the stats.
    pub selected: usize,
}

/// The patch level each cascade's terrain casters are drawn at, by
/// cascade: fixed per cascade so cached cascades never depend on the eye.
pub(crate) const CAST_LEVELS: [u8; crate::sun::CASCADES] = [0, 1, 2, 3];

impl TerrainState {
    /// Streams near-field micro-clutter columns within a `±2` column ring around
    /// `eye` (or wider in `Tier::Rt` when `foliage_ao_radius` exceeds the default
    /// window).
    pub fn update_clutter(
        &mut self,
        eye: DVec3,
        model_radius: impl Fn(oxel_asset::ModelId) -> f64,
    ) {
        self.clutter.margin = self
            .clutter
            .margin
            .max(self.terrain.field.foliage_shadow_radius());
        if self.rt {
            self.clutter.ao_margin = self
                .clutter
                .ao_margin
                .max(self.terrain.field.foliage_ao_radius());
        }
        loop {
            let ao_margin = self.clutter.ao_margin;
            let radius = if self.rt {
                (((f64::from(crate::rt::RING) + ao_margin) / oxel_core::chunk::CHUNK_SIZE).ceil()
                    as i32)
                    .max(2)
            } else {
                2
            };
            let wanted = self.clutter.wanted_radius(eye, radius);
            self.stream_clutter(wanted, &model_radius);
            if !self.sync_mode || !self.rt || self.clutter.ao_margin == ao_margin {
                break;
            }
        }
    }

    fn stream_clutter(
        &mut self,
        wanted: crate::foliage::ColumnKeys,
        model_radius: &impl Fn(oxel_asset::ModelId) -> f64,
    ) {
        {
            let mut current = self
                .workers
                .clutter_wanted
                .lock()
                .expect("clutter wanted lock");
            if Arc::ptr_eq(&current, &wanted) && self.clutter_in_flight.is_empty() {
                return;
            }
            *current = Arc::clone(&wanted);
        }
        while let Ok((key, result)) = self.workers.clutter_rx.try_recv() {
            self.clutter_in_flight.remove(&key);
            if wanted.contains(&key)
                && let Some(plants) = result.expect("clutter worker panicked")
            {
                self.clutter.insert(key, plants, model_radius);
            }
        }
        for &key in wanted.iter() {
            if !self.clutter.columns.contains_key(&key) && self.clutter_in_flight.insert(key) {
                self.workers
                    .req_tx
                    .as_ref()
                    .expect("terrain worker sender")
                    .send(Work::Clutter(key))
                    .expect("terrain workers remain alive");
            }
        }
        if self.sync_mode {
            while wanted
                .iter()
                .any(|key| !self.clutter.columns.contains_key(key))
            {
                let (key, result) = self
                    .workers
                    .clutter_rx
                    .recv()
                    .expect("terrain workers remain alive");
                self.clutter_in_flight.remove(&key);
                if wanted.contains(&key) {
                    if let Some(plants) = result.expect("clutter worker panicked") {
                        self.clutter.insert(key, plants, model_radius);
                    } else {
                        self.clutter_in_flight.insert(key);
                        self.workers
                            .req_tx
                            .as_ref()
                            .expect("terrain worker sender")
                            .send(Work::Clutter(key))
                            .expect("terrain workers remain alive");
                    }
                }
            }
        }
    }

    /// Requests missing columns without doing placement work on this thread.
    /// Deterministic headless frames wait for all wanted columns.
    pub fn update_foliage(
        &mut self,
        eye: DVec3,
        sun: &[(Basis, Cascade)],
        model_radius: impl Fn(ModelId) -> f64,
    ) {
        loop {
            let wanted = self.foliage.wanted(eye, &*self.terrain.field, sun);
            let margin = self.foliage.margin;
            let ao_margin = self.foliage.ao_margin;
            self.stream_foliage(wanted, &model_radius);
            if !self.sync_mode
                || ((sun.is_empty() || self.foliage.margin == margin)
                    && (!self.rt || self.foliage.ao_margin == ao_margin))
            {
                break;
            }
        }
    }

    fn stream_foliage(
        &mut self,
        wanted: crate::foliage::ColumnKeys,
        model_radius: &impl Fn(ModelId) -> f64,
    ) {
        {
            let mut current = self
                .workers
                .foliage_wanted
                .lock()
                .expect("foliage wanted lock");
            if Arc::ptr_eq(&current, &wanted) && self.foliage_in_flight.is_empty() {
                return;
            }
            *current = Arc::clone(&wanted);
        }
        // Drain old completions before requesting: a skipped column from a
        // previous view must be requested again when returning to that view.
        while let Ok((key, result)) = self.workers.foliage_rx.try_recv() {
            self.foliage_in_flight.remove(&key);
            if wanted.contains(&key)
                && let Some(plants) = result.expect("foliage worker panicked")
            {
                self.foliage.insert(key, plants, model_radius);
            }
        }
        for &key in wanted.iter() {
            if !self.foliage.columns.contains_key(&key) && self.foliage_in_flight.insert(key) {
                self.workers
                    .req_tx
                    .as_ref()
                    .expect("terrain worker sender")
                    .send(Work::Foliage(key))
                    .expect("terrain workers remain alive");
            }
        }
        if self.sync_mode {
            while wanted
                .iter()
                .any(|key| !self.foliage.columns.contains_key(key))
            {
                let (key, result) = self
                    .workers
                    .foliage_rx
                    .recv()
                    .expect("terrain workers remain alive");
                self.foliage_in_flight.remove(&key);
                if wanted.contains(&key) {
                    if let Some(plants) = result.expect("foliage worker panicked") {
                        self.foliage.insert(key, plants, model_radius);
                    } else {
                        self.foliage_in_flight.insert(key);
                        self.workers
                            .req_tx
                            .as_ref()
                            .expect("terrain worker sender")
                            .send(Work::Foliage(key))
                            .expect("terrain workers remain alive");
                    }
                }
            }
        }
    }

    /// Packs the same patch triangles relative to each cascade centre. The
    /// f32 addition matches the former vertex shader, preserving positions.
    /// Quadrants wholly outside the cascade are omitted, retaining the
    /// original triangles for every surviving quadrant. The caster view
    /// batches skirts separately to give them their own category.
    pub fn shadow_mesh(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        casts: &[Vec<NodeKey>],
        origins: &[Vec<[f32; 3]>],
        cascades: &[crate::shadow::SunCascade],
        categories: bool,
    ) -> Vec<crate::shadow::TerrainShadowDraw> {
        self.shadow_positions.clear();
        self.shadow_index_staging.clear();
        self.shadow_skirt_staging.clear();
        let mut draws = Vec::with_capacity(casts.len());
        for ((keys, origins), cascade) in casts.iter().zip(origins).zip(cascades) {
            assert_eq!(
                keys.len(),
                origins.len(),
                "every shadow patch has an origin"
            );
            let base = i32::try_from(self.shadow_positions.len()).expect("shadow vertices fit i32");
            let first =
                u32::try_from(self.shadow_index_staging.len()).expect("shadow indices fit u32");
            for (node, (key, o)) in keys.iter().zip(origins).enumerate() {
                self.shadow_positions.extend(
                    self.patches[key]
                        .shadow_positions
                        .iter()
                        .map(|p| [p[0] + o[0], p[1] + o[1], p[2] + o[2]]),
                );
                let mask =
                    shadow_quadrants(*key, &self.patches[key], &cascade.basis, &cascade.cascade);
                let offset = u32::try_from(node * PATCH_VERTICES).expect("shadow vertices fit u32");
                let indices = |range: std::ops::Range<u32>| {
                    self.patch_indices[range.start as usize..range.end as usize]
                        .iter()
                        .map(move |&index| {
                            offset.checked_add(index).expect("shadow indices fit u32")
                        })
                };
                if categories {
                    for q in 0..4 {
                        if mask & (1 << q) == 0 {
                            continue;
                        }
                        let start = q * QUADRANT_INDICES;
                        let skirt = start + QUADRANT_SURFACE_INDICES;
                        self.shadow_index_staging.extend(indices(start..skirt));
                        self.shadow_skirt_staging
                            .extend(indices(skirt..start + QUADRANT_INDICES));
                    }
                } else {
                    for range in quadrant_ranges(mask) {
                        self.shadow_index_staging.extend(indices(range));
                    }
                }
            }
            let skirt =
                u32::try_from(self.shadow_index_staging.len()).expect("shadow indices fit u32");
            self.shadow_index_staging
                .append(&mut self.shadow_skirt_staging);
            let end =
                u32::try_from(self.shadow_index_staging.len()).expect("shadow indices fit u32");
            draws.push(crate::shadow::TerrainShadowDraw {
                surface: first..skirt,
                skirts: skirt..end,
                base,
            });
        }
        write_batch_buffer(
            device,
            queue,
            &mut self.shadow_indices,
            bytemuck::cast_slice(&self.shadow_index_staging),
        );
        let bytes = bytemuck::cast_slice(&self.shadow_positions);
        if !bytes.is_empty() {
            if u64::try_from(bytes.len()).expect("buffer size fits u64")
                > self.shadow_vertices.size()
            {
                self.shadow_vertices = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("terrain shadow positions"),
                    size: u64::try_from(bytes.len().next_power_of_two())
                        .expect("buffer size fits u64"),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            queue.write_buffer(&self.shadow_vertices, 0, bytes);
        }
        draws
    }

    /// Terrain for `device`, its materials at map set `layers`.
    pub fn new(
        device: &wgpu::Device,
        terrain: Terrain,
        layers: [f32; TERRAIN_MATERIALS],
        sync_mode: bool,
        rt: bool,
    ) -> Self {
        let bounds = terrain.field.bounds();
        let roots = roots(bounds);
        let indices = crate::renderer::buffer_init(
            device,
            "terrain indices",
            bytemuck::cast_slice(&patch_indices()),
            wgpu::BufferUsages::INDEX,
        );
        let apron = terrain.field.sea_level().map(|level| {
            let (v, i) = crate::water::ocean_grid(level, terrain.field.sea_look());
            (
                crate::renderer::buffer_init(
                    device,
                    "sea apron",
                    bytemuck::cast_slice(&v),
                    wgpu::BufferUsages::VERTEX,
                ),
                crate::renderer::buffer_init(
                    device,
                    "sea apron indices",
                    bytemuck::cast_slice(&i),
                    wgpu::BufferUsages::INDEX,
                ),
                u32::try_from(i.len()).expect("a few indices"),
            )
        });
        let water_scene = terrain.field.water_geometry();
        let workers = TerrainWorkers::new(Arc::clone(&terrain.field));
        let mut state = Self {
            shadow_vertices: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("terrain shadow positions"),
                size: 12,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            shadow_indices: crate::renderer::buffer_init(
                device,
                "terrain shadow indices",
                bytemuck::cast_slice(&[0u32]),
                wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            ),
            shadow_positions: Vec::new(),
            shadow_index_staging: Vec::new(),
            shadow_skirt_staging: Vec::new(),
            foliage: crate::foliage::Cache::new(rt),
            clutter: crate::foliage::Cache::new(rt),
            terrain,
            layers,
            roots: roots.clone(),
            patches: BTreeMap::new(),
            indices,
            patch_indices: patch_indices(),
            apron,
            water_scene,
            inland_water: None,
            inland_center: None,
            frame: 0,
            workers,
            in_flight: BTreeSet::new(),
            foliage_in_flight: BTreeSet::new(),
            clutter_in_flight: BTreeSet::new(),
            sync_mode,
            rt,
        };
        // Roots are always pre-built and pinned so resident ancestors always exist.
        state.sync_keys(device, &roots);
        state
    }

    /// Sets whether patch generation operates in synchronous barrier mode.
    pub fn set_sync_mode(&mut self, sync: bool) {
        self.sync_mode = sync;
    }

    /// Uploads a built CPU mesh to GPU memory.
    fn upload_patch(&mut self, device: &wgpu::Device, key: NodeKey, mesh: PatchMesh) {
        let [x0, z0] = key.origin();
        let half = key.size() / 2.0;
        let mid = 0.5 * (f64::from(mesh.min_h) + f64::from(mesh.max_h));
        let dy = 0.5 * (f64::from(mesh.max_h) - f64::from(mesh.min_h));
        let traced = if self.rt {
            wgpu::BufferUsages::BLAS_INPUT
        } else {
            wgpu::BufferUsages::empty()
        };
        let vertices = crate::renderer::buffer_init(
            device,
            "terrain patch",
            bytemuck::cast_slice(&mesh.vertices),
            wgpu::BufferUsages::VERTEX | traced,
        );
        let shadow_positions = mesh.vertices.iter().map(|v| v.pos).collect();
        let water = (!mesh.water.is_empty()).then(|| {
            (
                crate::renderer::buffer_init(
                    device,
                    "water",
                    bytemuck::cast_slice(&mesh.water),
                    wgpu::BufferUsages::VERTEX,
                ),
                crate::renderer::buffer_init(
                    device,
                    "water indices",
                    bytemuck::cast_slice(&mesh.water_indices),
                    wgpu::BufferUsages::INDEX,
                ),
                mesh.water_quadrants,
            )
        });
        self.patches.insert(
            key,
            GpuPatch {
                vertices,
                shadow_positions,
                water,
                center: DVec3::new(x0 + half, mid, z0 + half),
                radius: (2.0 * half * half + dy * dy).sqrt(),
                half_height: dy,
                last_used: self.frame,
            },
        );
    }

    /// Takes one worker result, uploading its mesh; true when it was a mesh.
    ///
    /// # Panics
    ///
    /// If the worker building the patch panicked, which is a bug in the field.
    fn receive(&mut self, device: &wgpu::Device, key: NodeKey, built: Built) -> bool {
        self.in_flight.remove(&key);
        match built {
            Built::Mesh(mesh) => {
                self.upload_patch(device, key, mesh);
                true
            }
            Built::Stale => false,
            Built::Panicked => panic!("the terrain worker building patch {key:?} panicked"),
        }
    }

    /// Uploads at most `limit` of the patches the workers have finished,
    /// without waiting for any.
    fn poll_completed(&mut self, device: &wgpu::Device, limit: usize) {
        let mut uploaded = 0;
        while uploaded < limit {
            let Ok((key, built)) = self.workers.res_rx.try_recv() else {
                break;
            };
            if self.receive(device, key, built) {
                uploaded += 1;
            }
        }
    }

    /// Waits for the next worker result.
    fn wait_result(&self) -> (NodeKey, Built) {
        self.workers
            .res_rx
            .recv()
            .expect("terrain workers run until the terrain state drops them")
    }

    /// Sends `key` to the workers unless it is resident or already in flight.
    fn request(&mut self, key: NodeKey) {
        if !self.patches.contains_key(&key)
            && self.in_flight.insert(key)
            && let Some(tx) = &self.workers.req_tx
        {
            let _ = tx.send(Work::Patch(key));
        }
    }

    /// Waits until every request in flight has come back, uploading what was built.
    pub fn sync_in_flight(&mut self, device: &wgpu::Device) {
        while !self.in_flight.is_empty() {
            let (key, built) = self.wait_result();
            self.receive(device, key, built);
        }
    }

    /// Builds `keys`' patches that aren't resident and waits until all of
    /// them are uploaded, then marks every one used this frame.
    pub fn sync_keys(&mut self, device: &wgpu::Device, keys: &[NodeKey]) {
        let mut needed: BTreeSet<NodeKey> = keys
            .iter()
            .copied()
            .filter(|k| !self.patches.contains_key(k))
            .collect();
        self.workers.add_wanted(needed.iter().copied());
        for &k in &needed {
            self.request(k);
        }
        while !needed.is_empty() {
            let (key, built) = self.wait_result();
            if self.receive(device, key, built) {
                needed.remove(&key);
            } else if needed.contains(&key) {
                // A request from an earlier frame, skipped before it was wanted again.
                self.request(key);
            }
        }
        for k in keys {
            if let Some(p) = self.patches.get_mut(k) {
                p.last_used = self.frame;
            }
        }
    }

    /// The nodes at `level` whose patches can cast into `cascade`, found
    /// coarse to fine: a node is kept while its patch's bounds (widened by
    /// what finer samples could add) reach the cascade.
    ///
    /// Synchronous, every node is built before it is tested. Asynchronous,
    /// the walk goes down only through resident nodes, a node whose children
    /// aren't all resident casts in their place, and the missing children are
    /// added to `want`.
    fn cascade_nodes(
        &mut self,
        device: &wgpu::Device,
        basis: &Basis,
        cascade: &Cascade,
        level: u8,
        want: &mut BTreeSet<NodeKey>,
    ) -> Vec<NodeKey> {
        let margin = |k: NodeKey| {
            if k.level > level {
                2.0 * k.spacing() + 2.0
            } else {
                0.0
            }
        };
        if self.sync_mode {
            let mut current = self.roots.clone();
            loop {
                self.sync_keys(device, &current);
                let lvl = current.first().map_or(level, |k| k.level);
                let keep: Vec<NodeKey> = current
                    .into_iter()
                    .filter(|&k| {
                        let p = &self.patches[&k];
                        cascade.reaches(basis, p.center, p.radius + margin(k))
                    })
                    .collect();
                if lvl <= level || keep.is_empty() {
                    return keep;
                }
                current = keep
                    .iter()
                    .flat_map(|k| (0..4).map(move |q| k.child(q)))
                    .collect();
            }
        }
        let frame = self.frame;
        let mut casters = Vec::new();
        let mut stack = self.roots.clone();
        while let Some(k) = stack.pop() {
            let Some(p) = self.patches.get_mut(&k) else {
                continue;
            };
            p.last_used = frame;
            if !cascade.reaches(basis, p.center, p.radius + margin(k)) {
                continue;
            }
            if k.level <= level {
                casters.push(k);
                continue;
            }
            let children: [NodeKey; 4] = std::array::from_fn(|q| k.child(q as u8));
            let mut all_ready = true;
            for c in children {
                if !self.patches.contains_key(&c) {
                    want.insert(c);
                    all_ready = false;
                }
            }
            if all_ready {
                stack.extend(children);
            } else {
                casters.push(k);
            }
        }
        casters.sort();
        casters
    }

    /// Selects this frame's patches about `eye`: the view's, culled to
    /// `clip_from_rel`'s frustum, and each cascade's casters.
    ///
    /// Synchronous, every selected patch is built before this returns, so
    /// what is drawn depends on the eye alone. Asynchronous, it never waits:
    /// it uploads what the workers have finished, draws resident ancestors
    /// in place of patches still building, and requests what is missing,
    /// coarse levels first.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        eye: DVec3,
        clip_from_rel: Mat4,
        cascades: &[(Basis, Cascade)],
    ) -> TerrainFrame {
        self.frame += 1;
        let eye2 = [eye.x, eye.z];
        let view_distance = self.terrain.view_distance;
        let planes = frustum_planes(clip_from_rel);
        let mut want = BTreeSet::new();

        let selected: Vec<(NodeKey, u8)> = if self.sync_mode {
            self.workers.set_wanted(BTreeSet::new());
            self.poll_completed(device, usize::MAX);
            let ideal = select(eye2, &self.roots, view_distance);
            let keys: Vec<NodeKey> = ideal.iter().map(|(k, _)| *k).collect();
            self.sync_keys(device, &keys);
            ideal
        } else {
            self.poll_completed(device, UPLOADS_PER_FRAME);
            // Each selected node and every coarser ancestor: the fallback
            // walk reaches a node only through resident ancestors.
            for (k, _) in select(eye2, &self.roots, view_distance) {
                let mut node = Some(k);
                while let Some(n) = node {
                    if !want.insert(n) {
                        break;
                    }
                    node = n.parent();
                }
            }
            select_available(eye2, &self.roots, view_distance, |k| {
                self.patches.contains_key(&k)
            })
        };

        for (k, _) in &selected {
            if let Some(p) = self.patches.get_mut(k) {
                p.last_used = self.frame;
            }
        }

        // Each drawn quadrant culled too: a coarse patch is a kilometre or
        // more across, and its quadrants behind the eye are only vertex work.
        // A patch whose quadrants are all culled stays listed, drawing nothing.
        let view: Vec<(NodeKey, u8)> = selected
            .iter()
            .copied()
            .filter(|(k, _)| {
                let p = &self.patches[k];
                sphere_visible(&planes, (p.center - eye).as_vec3().extend(p.radius as f32))
            })
            .map(|(k, mask)| {
                (
                    k,
                    mask & visible_quadrants(&planes, &self.patches[&k], k, eye),
                )
            })
            .collect();

        let casts: Vec<Vec<NodeKey>> = cascades
            .iter()
            .zip(CAST_LEVELS)
            .map(|((basis, cascade), level)| {
                self.cascade_nodes(device, basis, cascade, level, &mut want)
            })
            .collect();

        for list in &casts {
            for k in list {
                if let Some(p) = self.patches.get_mut(k) {
                    p.last_used = self.frame;
                }
            }
        }

        if !self.sync_mode {
            let frame = self.frame;
            let mut missing = Vec::new();
            for k in &want {
                match self.patches.get_mut(k) {
                    Some(p) => p.last_used = frame,
                    None if !self.in_flight.contains(k) => missing.push(*k),
                    None => {}
                }
            }
            // Coarse levels first, then nearest first: a coarse patch
            // unlocks the walk down to its children.
            missing.sort_by(|a, b| {
                b.level
                    .cmp(&a.level)
                    .then(a.distance(eye2).total_cmp(&b.distance(eye2)))
                    .then(a.cmp(b))
            });
            self.workers.set_wanted(want);
            for k in missing {
                self.request(k);
            }
        }

        // Keep a minute's worth of unused patches for when the eye comes back,
        // but never evict the top-level roots so ancestors always remain resident.
        let frame = self.frame;
        self.patches
            .retain(|k, p| k.level == TOP_LEVEL || p.last_used + 3600 >= frame);

        let selected_count = selected.len();
        TerrainFrame {
            view,
            selected_nodes: selected,
            casts,
            selected: selected_count,
        }
    }

    /// The instance a patch of `key` is drawn with about `eye` (the view's eye,
    /// or a cascade's centre for its casters): its origin relative to it, and
    /// its level's morph range; `consts` is the
    /// index of the frame's terrain constants record.
    pub fn instance(key: NodeKey, eye: DVec3, consts: u32) -> ([[f32; 4]; 4], [u32; 4]) {
        let [x, z] = key.origin();
        let t = (DVec3::new(x, 0.0, z) - eye).as_vec3();
        let (start, end) = morph_range(key.level);
        (
            Mat4::from_translation(t).to_cols_array_2d(),
            [
                FLAG_STATIC,
                (start as f32).to_bits(),
                (end as f32).to_bits(),
                consts,
            ],
        )
    }

    /// The terrain constants record: each material's layer, read by the
    /// terrain shader through the instance array.
    pub fn constants(&self) -> ([[f32; 4]; 4], [u32; 4]) {
        let l = self.layers;
        (
            [
                [l[0], l[1], l[2], l[3]],
                [l[4], l[5], l[6], l[7]],
                [l[8], l[9], l[10], l[11]],
                [l[12], l[13], 0.0, 0.0],
            ],
            [0; 4],
        )
    }

    /// Prepare generated river and lake tessellation for the current world tile.
    pub fn prepare_inland_water(&mut self, device: &wgpu::Device, eye: DVec3) {
        let Some(scene) = &self.water_scene else {
            return;
        };
        let center = crate::water::mesh_center(eye);
        if self.inland_center == Some(center) {
            return;
        }
        self.inland_center = Some(center);
        let mut vertices = Vec::new();
        crate::water::append_mesh(
            &mut vertices,
            &scene.water,
            &scene.looks,
            DVec3::ZERO,
            center,
            None,
        );
        for v in &mut vertices {
            // World-origin positions use the shared terrain instance.
            v.depth = if v.depth == -2.0 { -3.0 } else { 0.0 };
        }
        self.inland_water = (!vertices.is_empty()).then(|| {
            (
                crate::renderer::buffer_init(
                    device,
                    "inland water",
                    bytemuck::cast_slice(&vertices),
                    wgpu::BufferUsages::VERTEX,
                ),
                u32::try_from(vertices.len()).expect("terrain water fits u32"),
            )
        });
    }

    /// The apron's instance about `eye`.
    pub fn apron_instance(eye: DVec3, consts: u32) -> ([[f32; 4]; 4], [u32; 4]) {
        (
            Mat4::from_translation((-eye).as_vec3()).to_cols_array_2d(),
            [FLAG_STATIC, 0, 0, consts],
        )
    }
}

/// The four side planes of a frustum (near and far are open: reverse Z to
/// infinity), from its clip matrix.
pub(crate) fn frustum_planes(clip: Mat4) -> [Vec4; 4] {
    let r = |i: usize| clip.row(i);
    [r(3) + r(0), r(3) - r(0), r(3) + r(1), r(3) - r(1)]
}

/// The quadrants of `key`'s patch whose bounding spheres can be inside the
/// frustum, as a mask: bit `q` for quadrant `q` (x half `q & 1`, z half `q >> 1`).
fn visible_quadrants(planes: &[Vec4; 4], patch: &GpuPatch, key: NodeKey, eye: DVec3) -> u8 {
    let quarter = key.size() / 4.0;
    let radius = (2.0 * quarter * quarter + patch.half_height * patch.half_height).sqrt();
    let [x0, z0] = key.origin();
    let mut mask = 0;
    for q in 0..4u8 {
        let x = x0 + f64::from(1 + 2 * (q & 1)) * quarter;
        let z = z0 + f64::from(1 + 2 * (q >> 1)) * quarter;
        let center = DVec3::new(x, patch.center.y, z) - eye;
        if sphere_visible(planes, center.as_vec3().extend(radius as f32)) {
            mask |= 1 << q;
        }
    }
    mask
}

fn shadow_quadrants(key: NodeKey, patch: &GpuPatch, basis: &Basis, cascade: &Cascade) -> u8 {
    let quarter = key.size() / 4.0;
    let half = DVec3::new(quarter, patch.half_height, quarter);
    // The box encloses fine/target heights, skirts and water. Two centimetres
    // of additional slack covers f32 vertex addition and projection rounding.
    let support = DVec3::new(
        basis.right.abs().dot(half),
        basis.up.abs().dot(half),
        basis.dir.abs().dot(half),
    ) + DVec3::splat(0.02);
    let [x0, z0] = key.origin();
    let mut mask = 0;
    for q in 0..4u8 {
        let center = DVec3::new(
            x0 + f64::from(1 + 2 * (q & 1)) * quarter,
            patch.center.y,
            z0 + f64::from(1 + 2 * (q >> 1)) * quarter,
        );
        let p = basis.to_light(center - cascade.center);
        if p.x.abs() <= cascade.radius + support.x
            && p.y.abs() <= cascade.radius + support.y
            && p.z >= -crate::sun::REACH - support.z
            && p.z <= crate::sun::RECEIVER_REACH + support.z
        {
            mask |= 1 << q;
        }
    }
    mask
}

/// Grow a retained batch buffer when needed, then upload its used prefix.
pub(crate) fn write_batch_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &mut wgpu::Buffer,
    bytes: &[u8],
) {
    if bytes.is_empty() {
        return;
    }
    let size = u64::try_from(bytes.len()).expect("batch buffer size fits u64");
    if size > buffer.size() {
        *buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrain batch"),
            size: size.next_power_of_two(),
            usage: buffer.usage(),
            mapped_at_creation: false,
        });
    }
    queue.write_buffer(buffer, 0, bytes);
}

/// Whether a sphere (xyz centre, w radius) can be inside the frustum.
pub(crate) fn sphere_visible(planes: &[Vec4; 4], s: Vec4) -> bool {
    planes
        .iter()
        .all(|p| p.truncate().dot(s.truncate()) + p.w >= -s.w * p.truncate().length())
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_core::glam::Vec3;
    use oxel_core::libm;

    /// A smooth analytic field: hills, a slope, and water below 3 m.
    struct Hills;

    fn height(x: f64, z: f64) -> f64 {
        40.0 * libm::sin(x / 97.0) * libm::cos(z / 131.0) + 0.05 * x + 7.0 * libm::sin(z / 13.0)
    }

    impl TerrainField for Hills {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            ([-2048.0, -2048.0], [2048.0, 2048.0])
        }
        fn sea_level(&self) -> Option<f64> {
            None
        }
        fn ocean_domain(&self) -> Option<OceanDomain> {
            None
        }
        fn sea_look(&self) -> WaterLook {
            Default::default()
        }
        fn water_geometry(&self) -> Option<WaterScene> {
            None
        }
        fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
            let n = side * side;
            let mut out = TerrainSamples {
                side,
                heights: Vec::with_capacity(n),
                normals: Vec::with_capacity(n),
                weights: Vec::with_capacity(n),
                water: Vec::with_capacity(n),
            };
            for j in 0..side {
                for i in 0..side {
                    let x = origin[0] + i as f64 * spacing;
                    let z = origin[1] + j as f64 * spacing;
                    let h = height(x, z);
                    out.heights.push(h as f32);
                    out.normals.push([0.0, 1.0, 0.0]);
                    let mut w = [0u8; TERRAIN_MATERIALS];
                    w[0] = 255;
                    out.weights.push(w);
                    out.water.push(if h < 3.0 { 3.0 } else { f32::NAN });
                }
            }
            out
        }
    }

    /// The morphed height of a patch's grid vertex, as the vertex shader
    /// computes it.
    fn morph_k(key: NodeKey, v: &TerrainVertex, eye: [f64; 2]) -> f64 {
        let [x0, z0] = key.origin();
        let x = x0 + f64::from(v.pos[0]);
        let z = z0 + f64::from(v.pos[2]);
        let (dx, dz) = (x - eye[0], z - eye[1]);
        let d = (dx * dx + dz * dz).sqrt();
        let (start, end) = morph_range(key.level);
        ((d - start) / (end - start)).clamp(0.0, 1.0)
    }

    fn morphed(key: NodeKey, v: &TerrainVertex, eye: [f64; 2]) -> f64 {
        let k = morph_k(key, v, eye);
        f64::from(v.pos[1]) + (f64::from(v.target) - f64::from(v.pos[1])) * k
    }

    /// The morphed macro variation, as the vertex shader mixes it.
    fn morphed_variation(key: NodeKey, v: &TerrainVertex, eye: [f64; 2]) -> f64 {
        let k = morph_k(key, v, eye);
        let (a, b) = (f64::from(v.normal[3]), f64::from(v.normal_target[3]));
        (a + (b - a) * k) / 32767.0
    }

    /// Drawn quarter squares: (level, x0, z0, side, node, quadrant).
    fn quarters(sel: &[(NodeKey, u8)]) -> Vec<(NodeKey, u8, [f64; 2], f64)> {
        let mut out = Vec::new();
        for &(k, mask) in sel {
            let [x0, z0] = k.origin();
            let h = k.size() / 2.0;
            for q in 0..4u8 {
                if mask & (1 << q) != 0 {
                    let o = [x0 + f64::from(q & 1) * h, z0 + f64::from(q >> 1) * h];
                    out.push((k, q, o, h));
                }
            }
        }
        out
    }

    /// Checks every point where two drawn quarters of different levels meet:
    /// the fine side's morphed edge vertices must lie on the coarse side's
    /// edge (linear between its vertices). Returns the largest gap (m) and
    /// how many edge vertices were checked.
    fn border_gap(
        sel: &[(NodeKey, u8)],
        eye: [f64; 2],
        meshes: &BTreeMap<NodeKey, PatchMesh>,
    ) -> (f64, usize) {
        border_gap_of(sel, eye, meshes, morphed)
    }

    /// [`border_gap`] for any morphed vertex quantity `value`.
    fn border_gap_of(
        sel: &[(NodeKey, u8)],
        eye: [f64; 2],
        meshes: &BTreeMap<NodeKey, PatchMesh>,
        value: fn(NodeKey, &TerrainVertex, [f64; 2]) -> f64,
    ) -> (f64, usize) {
        let quarters = quarters(sel);
        // The morphed value of a quarter's patch along its edge.
        let edge_height = |k: NodeKey, x: f64, z: f64| -> Option<f64> {
            let [x0, z0] = k.origin();
            let s = k.spacing();
            let (fi, fj) = ((x - x0) / s, (z - z0) / s);
            let m = &meshes[&k];
            let at = |i: usize, j: usize| value(k, &m.vertices[j * SIDE + i], eye);
            let (i0, j0) = (fi.floor() as usize, fj.floor() as usize);
            let (ti, tj) = (fi - fi.floor(), fj - fj.floor());
            if tj.abs() < 1e-9 {
                let i1 = (i0 + 1).min(QUADS);
                Some(at(i0, j0) + (at(i1, j0) - at(i0, j0)) * ti)
            } else if ti.abs() < 1e-9 {
                let j1 = (j0 + 1).min(QUADS);
                Some(at(i0, j0) + (at(i0, j1) - at(i0, j0)) * tj)
            } else {
                None
            }
        };
        let (mut worst, mut checked) = (0.0f64, 0);
        for &(fk, _, fo, fh) in &quarters {
            for &(ck, _, co, ch) in &quarters {
                if ck.level <= fk.level {
                    continue;
                }
                // Shared edge segments: fine quarter's four sides on the
                // coarse quarter's boundary.
                let s = fk.spacing();
                let steps = (fh / s).round() as usize;
                for side in 0..4 {
                    for t in 0..=steps {
                        let u = t as f64 * s;
                        let (x, z) = match side {
                            0 => (fo[0] + u, fo[1]),
                            1 => (fo[0] + u, fo[1] + fh),
                            2 => (fo[0], fo[1] + u),
                            _ => (fo[0] + fh, fo[1] + u),
                        };
                        let inside = |o: [f64; 2], h: f64| {
                            x >= o[0] - 1e-9
                                && x <= o[0] + h + 1e-9
                                && z >= o[1] - 1e-9
                                && z <= o[1] + h + 1e-9
                        };
                        let on_coarse_edge = inside(co, ch)
                            && ((x - co[0]).abs() < 1e-9
                                || (x - co[0] - ch).abs() < 1e-9
                                || (z - co[1]).abs() < 1e-9
                                || (z - co[1] - ch).abs() < 1e-9);
                        if !on_coarse_edge {
                            continue;
                        }
                        let (Some(a), Some(b)) = (edge_height(fk, x, z), edge_height(ck, x, z))
                        else {
                            continue;
                        };
                        worst = worst.max((a - b).abs());
                        checked += 1;
                    }
                }
            }
        }
        (worst, checked)
    }

    fn eyes() -> [[f64; 2]; 4] {
        [
            [0.0, 0.0],
            [113.7, -41.2],
            [-900.3, 511.9],
            [1500.0, 1499.0],
        ]
    }

    #[test]
    fn levels_meet_without_cracks() {
        let roots = roots(Hills.bounds());
        for eye in eyes() {
            let sel = select(eye, &roots, 1e9);
            let mut meshes = BTreeMap::new();
            for &(k, _) in &sel {
                meshes.insert(k, build_patch(&Hills, k));
            }
            let (gap, checked) = border_gap(&sel, eye, &meshes);
            assert!(checked > 100, "eye {eye:?}: only {checked} border vertices");
            assert!(gap < 1e-3, "eye {eye:?}: levels part by {gap} m");
        }
    }

    /// The macro variation tint meets across level borders too, so no tint
    /// ring pops as nodes change level. It fades octaves by spacing, so a
    /// target left at the fine spacing (the old code) parts by up to 0.3.
    #[test]
    fn macro_variation_meets_across_levels() {
        let roots = roots(Hills.bounds());
        for eye in eyes() {
            let sel = select(eye, &roots, 1e9);
            let mut meshes = BTreeMap::new();
            for &(k, _) in &sel {
                meshes.insert(k, build_patch(&Hills, k));
            }
            let (gap, checked) = border_gap_of(&sel, eye, &meshes, morphed_variation);
            assert!(checked > 100, "eye {eye:?}: only {checked} border vertices");
            // Two snorm roundings.
            assert!(gap < 1e-4, "eye {eye:?}: variation parts by {gap}");
            let mut unmorphed = meshes;
            for m in unmorphed.values_mut() {
                for v in &mut m.vertices {
                    v.normal_target[3] = v.normal[3];
                }
            }
            let (old, _) = border_gap_of(&sel, eye, &unmorphed, morphed_variation);
            assert!(
                old > 0.01,
                "eye {eye:?}: the check misses an unmorphed tint: {old}"
            );
        }
    }

    #[test]
    fn the_crack_check_catches_an_unmorphed_border() {
        // With morphing off (k = 0 everywhere), fine edge vertices sit on
        // their own samples, off the coarse edge: the check must see it.
        let roots = roots(Hills.bounds());
        let eye = eyes()[1];
        let sel = select(eye, &roots, 1e9);
        let mut meshes = BTreeMap::new();
        for &(k, _) in &sel {
            let mut m = build_patch(&Hills, k);
            for v in &mut m.vertices {
                v.target = v.pos[1];
            }
            meshes.insert(k, m);
        }
        let (gap, _) = border_gap(&sel, eye, &meshes);
        assert!(gap > 0.05, "an unmorphed border went unnoticed: {gap}");
    }

    #[test]
    fn selection_covers_the_world_once_and_steps_one_level() {
        let roots = roots(Hills.bounds());
        for eye in eyes() {
            let sel = select(eye, &roots, 1e9);
            let q = quarters(&sel);
            // Area: the roots' squares exactly.
            let area: f64 = q.iter().map(|(_, _, _, h)| h * h).sum();
            let want = roots.len() as f64 * node_size(TOP_LEVEL) * node_size(TOP_LEVEL);
            assert!(
                (area - want).abs() < 1e-6,
                "eye {eye:?}: area {area} of {want}"
            );
            // Neighbouring quarters differ by at most one level.
            for a in &q {
                for b in &q {
                    let touch = a.2[0] <= b.2[0] + b.3
                        && b.2[0] <= a.2[0] + a.3
                        && a.2[1] <= b.2[1] + b.3
                        && b.2[1] <= a.2[1] + a.3;
                    if touch {
                        assert!(
                            a.0.level.abs_diff(b.0.level) <= 1,
                            "eye {eye:?}: {a:?} beside {b:?}"
                        );
                    }
                }
            }
            // The eye is at full detail.
            assert!(q.iter().any(|(k, _, o, h)| k.level == 0
                && eye[0] >= o[0]
                && eye[0] <= o[0] + h
                && eye[1] >= o[1]
                && eye[1] <= o[1] + h));
        }
    }

    #[test]
    fn selection_ignores_the_view_direction_and_tracks_the_view_distance() {
        let roots = roots(Hills.bounds());
        let near = select([10.0, 10.0], &roots, 500.0);
        let far = select([10.0, 10.0], &roots, 1e9);
        assert!(near.len() < far.len());
        assert!(near.iter().all(|(k, _)| k.distance([10.0, 10.0]) <= 500.0));
    }

    #[test]
    fn index_ranges_join_adjacent_quadrants() {
        let q = QUADRANT_INDICES;
        assert_eq!(quadrant_ranges(0b1111), vec![0..4 * q]);
        assert_eq!(quadrant_ranges(0b1011), vec![0..2 * q, 3 * q..4 * q]);
        assert_eq!(quadrant_ranges(0b0100), vec![2 * q..3 * q]);
        let indices = patch_indices();
        assert_eq!(indices.len(), 4 * q as usize);
        assert!(indices.iter().all(|&i| (i as usize) < PATCH_VERTICES));
    }

    #[test]
    fn sampled_inland_water_and_the_ocean_face_up() {
        let up = |v: &[WaterVertex], i: &[u32]| {
            i.chunks(3).all(|t| {
                let p = |k: usize| Vec3::from_array(v[t[k] as usize].pos);
                (p(1) - p(0)).cross(p(2) - p(0)).y > 0.0
            })
        };
        let (v, i) = crate::water::ocean_grid(0.0, WaterLook::default());
        assert_eq!((v.len(), i.len()), (4, 6));
        assert!(up(&v, &i), "the ocean plane faces up");
        let m = build_patch(
            &Hills,
            NodeKey {
                level: 0,
                ix: -40,
                iz: 3,
            },
        );
        assert!(!m.water.is_empty());
        assert!(up(&m.water, &m.water_indices));
    }

    #[test]
    fn water_vertex_attributes_match_the_buffer_layout() {
        use std::mem::offset_of;
        let offsets = [
            offset_of!(WaterVertex, pos),
            offset_of!(WaterVertex, depth),
            offset_of!(WaterVertex, course_flow),
            offset_of!(WaterVertex, course_uv),
            offset_of!(WaterVertex, scatter),
            offset_of!(WaterVertex, absorption),
            offset_of!(WaterVertex, foam),
            offset_of!(WaterVertex, course_normal),
            offset_of!(WaterVertex, wave_kind_flow),
            offset_of!(WaterVertex, wave_amplitude),
            offset_of!(WaterVertex, body_id),
        ];
        assert_eq!(
            WATER_ATTRIBUTES.map(|a| a.offset),
            offsets.map(|o| o as u64)
        );
    }

    #[test]
    fn water_covers_wet_quads_at_the_level() {
        let key = NodeKey {
            level: 0,
            ix: -40,
            iz: 3,
        };
        let m = build_patch(&Hills, key);
        let s = Hills.sample(key.origin(), key.spacing(), SIDE);
        let wet = s.water.iter().filter(|w| !w.is_nan()).count();
        assert!(wet > 0, "pick a wet patch for this test");
        assert!(
            !m.water.is_empty(),
            "the patch draws its sampled inland water"
        );
        assert!(m.water.iter().all(|v| v.pos[1] == 3.0 && v.depth >= 0.0));
        assert_eq!(m.water.len() % 4, 0);
        assert_eq!(m.water_indices.len(), m.water.len() / 4 * 6);
    }

    /// Each quadrant's water range holds only that quadrant's quads, so a
    /// parent drawing the quadrants in its mask draws no water under a child.
    #[test]
    fn water_is_grouped_by_quadrant() {
        let m = build_patch(
            &Hills,
            NodeKey {
                level: 0,
                ix: -40,
                iz: 3,
            },
        );
        let w = m.water_quadrants;
        assert_eq!(w[0], 0);
        assert_eq!(w[4] as usize, m.water_indices.len());
        let half = (QUADS / 2) as f32
            * NodeKey {
                level: 0,
                ix: 0,
                iz: 0,
            }
            .spacing() as f32;
        let mut wet_quadrants = 0;
        for q in 0..4 {
            assert!(w[q] <= w[q + 1] && w[q].is_multiple_of(6));
            wet_quadrants += usize::from(w[q] < w[q + 1]);
            for &i in &m.water_indices[w[q] as usize..w[q + 1] as usize] {
                let [x, _, z] = m.water[i as usize].pos;
                let (qx, qz) = (usize::from(x > half), usize::from(z > half));
                let on_x = x == half && qx != q & 1;
                let on_z = z == half && qz != q >> 1;
                assert!(
                    (qx == q & 1 || on_x) && (qz == q >> 1 || on_z),
                    "quadrant {q} holds water at ({x}, {z})"
                );
            }
        }
        assert!(wet_quadrants > 1, "pick a patch wet in several quadrants");
        assert_eq!(split_ranges(0b1111, &w), vec![0..w[4]]);
        let skipped = split_ranges(0b0110, &w);
        assert!(skipped.iter().all(|r| r.start >= w[1] && r.end <= w[3]));
        assert_eq!(split_ranges(0, &w), vec![]);
        assert_eq!(split_ranges(0b0001, &[0, 0, 6, 6, 6]), vec![]);
        assert_eq!(split_ranges(0b0101, &[0, 6, 6, 12, 12]), vec![0..12]);
        assert_eq!(split_ranges(0b1001, &[0, 6, 6, 12, 18]), vec![0..6, 12..18]);
    }

    #[test]
    fn macro_variation_fades_out_at_coarse_spacing() {
        let fine = macro_variation(123.0, 456.0, 1.0);
        let coarse = macro_variation(123.0, 456.0, 128.0);
        assert!(fine.abs() <= 1.0 && fine != 0.0);
        assert_eq!(coarse, 0.0);
    }

    #[test]
    fn frustum_culls_behind_the_eye() {
        let proj = oxel_core::glam::camera::rh::proj::directx::perspective_infinite_reverse(
            1.0, 1.5, 0.05,
        );
        let planes = frustum_planes(proj);
        assert!(sphere_visible(&planes, Vec4::new(0.0, 0.0, -50.0, 1.0)));
        assert!(!sphere_visible(&planes, Vec4::new(0.0, 0.0, 50.0, 1.0)));
        assert!(sphere_visible(&planes, Vec4::new(0.0, 0.0, 50.0, 60.0)));
    }

    #[test]
    fn node_key_parent_and_quadrant() {
        for level in 0..TOP_LEVEL {
            for ix in -10..10 {
                for iz in -10..10 {
                    let k = NodeKey { level, ix, iz };
                    let parent = k.parent().expect("below TOP_LEVEL has parent");
                    assert_eq!(parent.level, level + 1);
                    let q = k.quadrant_in_parent();
                    assert!(q < 4);
                    assert_eq!(parent.child(q), k);
                }
            }
        }
        let top = NodeKey {
            level: TOP_LEVEL,
            ix: 0,
            iz: 0,
        };
        assert!(top.parent().is_none());
    }

    #[test]
    fn select_available_matches_select_when_all_ready() {
        let roots = roots(Hills.bounds());
        for eye in eyes() {
            let sel = select(eye, &roots, 1000.0);
            let sel_avail = select_available(eye, &roots, 1000.0, |_| true);
            assert_eq!(sel, sel_avail, "eye {eye:?}");
        }
    }

    #[test]
    fn select_available_falls_back_to_parent_when_child_missing() {
        let roots = roots(Hills.bounds());
        let eye = [0.0, 0.0];
        let full = select(eye, &roots, 500.0);
        // Find a level-0 node that was selected
        let level0 = full.iter().find(|(k, _)| k.level == 0).map(|(k, _)| *k);
        let Some(missing_key) = level0 else {
            return;
        };

        // When missing_key is not ready, select_available should select its parent for that quadrant
        let fallback = select_available(eye, &roots, 500.0, |k| k != missing_key);
        // missing_key must not be in fallback
        assert!(!fallback.iter().any(|(k, _)| *k == missing_key));

        let parent = missing_key.parent().unwrap();
        let q = missing_key.quadrant_in_parent();
        let parent_entry = fallback.iter().find(|(k, _)| *k == parent);
        assert!(
            parent_entry.is_some(),
            "parent must be selected as fallback"
        );
        assert!(
            parent_entry.unwrap().1 & (1 << q) != 0,
            "parent must draw quadrant {q}"
        );
    }

    #[test]
    fn select_available_covers_area_during_fallback() {
        let roots = roots(Hills.bounds());
        let eye = [50.0, 50.0];
        // Simulate level 0 and 1 missing (only level 2 and up ready)
        let sel = select_available(eye, &roots, 1e9, |k| k.level >= 2);
        let q = quarters(&sel);
        let area: f64 = q.iter().map(|(_, _, _, h)| h * h).sum();
        let want = roots.len() as f64 * node_size(TOP_LEVEL) * node_size(TOP_LEVEL);
        assert!(
            (area - want).abs() < 1e-6,
            "fallback total area {area} must match world area {want}"
        );
    }

    #[test]
    fn workers_build_patches_in_background() {
        let workers = TerrainWorkers::new(Arc::new(Hills));
        let key = NodeKey {
            level: 0,
            ix: 0,
            iz: 0,
        };
        // Not wanted: skipped without a build.
        workers
            .req_tx
            .as_ref()
            .unwrap()
            .send(Work::Patch(key))
            .unwrap();
        let (k, built) = workers.res_rx.recv().unwrap();
        assert_eq!(k, key);
        assert!(matches!(built, Built::Stale));
        // Wanted: built.
        workers.add_wanted([key]);
        workers
            .req_tx
            .as_ref()
            .unwrap()
            .send(Work::Patch(key))
            .unwrap();
        let (k, built) = workers.res_rx.recv().unwrap();
        assert_eq!(k, key);
        let Built::Mesh(mesh) = built else {
            panic!("a wanted patch is built");
        };
        assert_eq!(mesh.vertices.len(), PATCH_VERTICES);
    }

    #[test]
    fn a_panicking_field_is_reported_not_awaited() {
        struct Broken;
        impl TerrainField for Broken {
            fn bounds(&self) -> ([f64; 2], [f64; 2]) {
                Hills.bounds()
            }
            fn sea_level(&self) -> Option<f64> {
                None
            }
            fn ocean_domain(&self) -> Option<OceanDomain> {
                None
            }
            fn sea_look(&self) -> WaterLook {
                Default::default()
            }
            fn water_geometry(&self) -> Option<WaterScene> {
                None
            }
            fn sample(&self, _: [f64; 2], _: f64, _: usize) -> TerrainSamples {
                panic!("broken field");
            }
        }
        let workers = TerrainWorkers::new(Arc::new(Broken));
        let key = NodeKey {
            level: 0,
            ix: 0,
            iz: 0,
        };
        workers.add_wanted([key]);
        workers
            .req_tx
            .as_ref()
            .unwrap()
            .send(Work::Patch(key))
            .unwrap();
        let (k, built) = workers.res_rx.recv().unwrap();
        assert_eq!(k, key);
        assert!(matches!(built, Built::Panicked));
    }

    /// Hills whose patches finer than the roots wait until the gate opens
    /// (or a minute passes), so a test can tell whether a frame waited.
    struct Gated {
        open: Mutex<bool>,
        opened: std::sync::Condvar,
    }

    impl Gated {
        fn new() -> Self {
            Self {
                open: Mutex::new(false),
                opened: std::sync::Condvar::new(),
            }
        }
        fn open(&self) {
            *self.open.lock().unwrap() = true;
            self.opened.notify_all();
        }
    }

    impl TerrainField for Gated {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            Hills.bounds()
        }
        fn sea_level(&self) -> Option<f64> {
            Hills.sea_level()
        }
        fn ocean_domain(&self) -> Option<OceanDomain> {
            None
        }
        fn sea_look(&self) -> WaterLook {
            Default::default()
        }
        fn water_geometry(&self) -> Option<WaterScene> {
            None
        }
        fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
            if spacing < 0.75 * node_size(TOP_LEVEL) / QUADS as f64 {
                let open = self.open.lock().unwrap();
                let _ = self
                    .opened
                    .wait_timeout_while(open, std::time::Duration::from_secs(60), |o| !*o)
                    .unwrap();
            }
            Hills.sample(origin, spacing, side)
        }
    }

    fn terrain_state(field: Arc<dyn TerrainField>, sync: bool) -> (crate::Gpu, TerrainState) {
        let gpu = crate::Gpu::new(&crate::AdapterChoice::Software).expect("lavapipe");
        let terrain = Terrain {
            field,
            materials: [MaterialId(0); TERRAIN_MATERIALS],
            view_distance: 3000.0,
        };
        let state = TerrainState::new(&gpu.device, terrain, [0.0; TERRAIN_MATERIALS], sync, false);
        (gpu, state)
    }

    #[test]
    fn culled_shadow_quadrants_have_every_vertex_outside_one_clip_plane() {
        let (gpu, mut state) = terrain_state(Arc::new(Hills), true);
        let keys: Vec<_> = (0..4)
            .flat_map(|level| {
                (-2..2).flat_map(move |ix| (-2..2).map(move |iz| NodeKey { level, ix, iz }))
            })
            .collect();
        state.sync_keys(&gpu.device, &keys);
        let indices = patch_indices();
        let (mut culled, mut retained) = (0, 0);
        for direction in [DVec3::Y, DVec3::new(0.3, 1.0, -0.4).normalize()] {
            let basis = Basis::toward(direction);
            for eye in [DVec3::ZERO, DVec3::new(47.0, 9.0, -19.0)] {
                for &key in &keys {
                    let cascade =
                        crate::sun::cascade(&basis, eye, crate::sun::RADII[usize::from(key.level)]);
                    let patch = &state.patches[&key];
                    let mask = shadow_quadrants(key, patch, &basis, &cascade);
                    let (transform, _) = TerrainState::instance(key, cascade.center, 0);
                    let origin = transform[3];
                    let clip = cascade.clip_from_light(&basis);
                    for q in 0..4usize {
                        if mask & (1 << q) != 0 {
                            retained += 1;
                            continue;
                        }
                        culled += 1;
                        let mut outside = [true; 6];
                        let first = q * QUADRANT_INDICES as usize;
                        for &index in &indices[first..first + QUADRANT_INDICES as usize] {
                            let p = patch.shadow_positions[index as usize];
                            // Match the original f32 packed vertex addition and projection.
                            let p = clip
                                * Vec4::new(
                                    p[0] + origin[0],
                                    p[1] + origin[1],
                                    p[2] + origin[2],
                                    1.0,
                                );
                            let planes =
                                [p.w + p.x, p.w - p.x, p.w + p.y, p.w - p.y, p.z, p.w - p.z];
                            for (all_outside, distance) in outside.iter_mut().zip(planes) {
                                *all_outside &= distance < 0.0;
                            }
                        }
                        assert!(
                            outside.into_iter().any(|p| p),
                            "culled visible quadrant {key:?}/{q}"
                        );
                    }
                }
            }
        }
        assert!(
            culled > 8 && retained > 4,
            "exercise both culling and retention"
        );
    }

    #[test]
    fn foliage_columns_are_built_only_on_workers_and_reused_at_crossings() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Checked {
            render_thread: std::thread::ThreadId,
            calls: AtomicUsize,
        }
        impl TerrainField for Checked {
            fn bounds(&self) -> ([f64; 2], [f64; 2]) {
                Hills.bounds()
            }
            fn sea_level(&self) -> Option<f64> {
                None
            }
            fn ocean_domain(&self) -> Option<OceanDomain> {
                None
            }
            fn sea_look(&self) -> WaterLook {
                Default::default()
            }
            fn water_geometry(&self) -> Option<WaterScene> {
                None
            }
            fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
                Hills.sample(origin, spacing, side)
            }
            fn foliage(&self, _: i32, _: i32) -> Vec<crate::foliage::Plant> {
                assert_ne!(std::thread::current().id(), self.render_thread);
                self.calls.fetch_add(1, Ordering::Relaxed);
                Vec::new()
            }
        }
        let field = Arc::new(Checked {
            render_thread: std::thread::current().id(),
            calls: AtomicUsize::new(0),
        });
        let (_gpu, mut state) = terrain_state(field.clone(), true);
        state.update_foliage(DVec3::ZERO, &[], |_| 0.0);
        assert_eq!(field.calls.load(Ordering::Relaxed), 225);
        state.update_foliage(DVec3::new(63.99, 0.0, 0.0), &[], |_| 0.0);
        assert_eq!(field.calls.load(Ordering::Relaxed), 225);
        state.update_foliage(DVec3::new(64.0, 0.0, 0.0), &[], |_| 0.0);
        assert_eq!(field.calls.load(Ordering::Relaxed), 240);
        assert_eq!(state.foliage.columns.len(), 225);
        assert!(state.foliage_in_flight.is_empty());
    }

    /// An asynchronous frame never waits for a patch build.
    /// The field blocks every fine patch until the gate opens (or a minute
    /// passes); the frame returns with none of them built, drawing the roots
    /// in their place. A frame that waited would come back with fine patches
    /// resident.
    #[test]
    fn an_async_frame_never_waits_for_a_build() {
        let field = Arc::new(Gated::new());
        let (gpu, mut state) = terrain_state(field.clone(), false);
        let eye = DVec3::new(10.0, 50.0, 10.0);
        let frame = state.prepare(&gpu.device, eye, Mat4::IDENTITY, &[]);
        let sel = select_available([eye.x, eye.z], &state.roots, 3000.0, |k| {
            state.patches.contains_key(&k)
        });
        let fine_resident = state.patches.keys().any(|k| k.level < TOP_LEVEL);
        field.open();
        assert!(!fine_resident, "the frame waited for a fine patch");
        assert!(
            !sel.is_empty() && sel.iter().all(|(k, _)| k.level == TOP_LEVEL),
            "the roots stand in: {sel:?}"
        );
        assert_eq!(frame.selected, sel.len());
        assert!(
            !state.in_flight.is_empty(),
            "the missing patches are requested"
        );
    }

    /// With no cascades, stepping asynchronous frames at a
    /// still eye builds every level down to the selection, and then draws
    /// exactly what the synchronous selection draws.
    #[test]
    fn async_frames_converge_on_the_full_selection() {
        let (gpu, mut state) = terrain_state(Arc::new(Hills), false);
        for eye in eyes() {
            let eye3 = DVec3::new(eye[0], 50.0, eye[1]);
            let want = select(eye, &state.roots, 3000.0);
            let mut drawn = Vec::new();
            for _ in 0..2000 {
                state.prepare(&gpu.device, eye3, Mat4::IDENTITY, &[]);
                drawn = select_available(eye, &state.roots, 3000.0, |k| {
                    state.patches.contains_key(&k)
                });
                if drawn == want {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert_eq!(drawn, want, "eye {eye:?}");
        }
    }
}
