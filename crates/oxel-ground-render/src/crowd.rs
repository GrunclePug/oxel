//! Thousands of copies of a few shapes: trees, reeds, a fence, stones on a
//! slope. A shape comes in levels of detail made of small pieces. Between two
//! levels the pieces of one shrink away while those of the other grow, one by
//! one and always in the same place, so nothing jumps and nothing swims when
//! the camera moves. A copy may bend in the wind or hang on joints.
use crate::{
    Actors, Caster, Casters, Corners, DEPTH, GBUFFER_TARGETS, Gpu, HDR, Kit, SAMPLES, Scene,
    camera::{FAR, Lens},
    checked,
    gpu::{FLOAT, Stream, sampler_entry, texture_entry},
    rays::{BESIDE, Build, GROUPS, REACH},
    targets::{CASCADES, SHADOW_SIZE},
};
mod far;
mod pictures;
pub use far::FarTree;
pub use pictures::{Picture, Pictures, SurfaceMean};

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use glam::{Affine3A, Mat3A, Mat4, Quat, Vec3, Vec4};
use half::f16;
use oxel_ground::{
    Location,
    systems::{params, params::unit},
};
use std::{collections::HashMap, ops::Range, sync::Arc};
use wgpu::{util::DeviceExt, *};

pub(super) fn constants() -> String {
    format!("const OCCLUDERS={}u;", crate::OCCLUDERS)
}

/// What a piece looks like. Colours are linear, and with a [`Skin`] they dye its pictures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coat {
    /// By the [`tone`](Corner::tone) of the piece, or from the first of the heights in `turns`
    /// to the second, in metres.
    pub colours: [[f32; 3]; 2],
    pub turns: Option<[f32; 2]>,
    pub rough: f32,
    /// Sheets such as leaves: how bright they are deep inside, where [`Corner::open`] is 0,
    /// and the light they let through over the light that they send back.
    pub sheet: Option<[f32; 2]>,
    pub skin: Option<Skin>,
}
/// Which of the [`Pictures`] that a crowd [`wears`](Crowd::wear) a coat shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Skin {
    /// Linear pigment at each corner: red and green in its unused texture
    /// coordinates and blue in its tone. All colours share one coat.
    Pigment,
    /// Bark. `uv` is metres around and along.
    Bark {
        /// Below the first of the heights in `turns` and above the second. In between the
        /// highest places of the second show first.
        tiles: [Tile; 2],
        /// Share of its foot that moss covers.
        moss: f32,
    },
    /// One of the tiles, once, such as the sawn end of a log.
    Once(Tile),
    /// Cut out of a page, on which `uv` is a place.
    Page(u8),
}
/// One of the tiles, how many metres it is wide, and how deep its cracks are, m.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub number: u8,
    pub wide: f32,
    pub deep: f32,
}
/// A corner of a shape, in metres in its own axes, Y up from its foot.
#[derive(Clone, Copy, Debug, Default)]
pub struct Corner {
    pub position: [f32; 3],
    /// From the middle of its piece, to which it shrinks. Zero stays.
    pub arm: [f32; 3],
    /// From 0 to 1, the same for a whole piece. The highest go first.
    pub rank: f32,
    /// Whether it grows to cover for those that went.
    pub grows: bool,
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// From 0 to 1, the same for a whole piece: which of its colours it has.
    pub tone: f32,
    /// How far out in a crown it hangs, 0 deep inside to 1.
    pub open: f32,
    /// Its coat is a [`Skin::Page`].
    pub cut: bool,
    /// Height at which it hangs on the core. That carries it when it bends.
    pub hangs: f32,
    /// How far the wind moves it, from 0 to 1.
    pub flutter: f32,
    /// From 0 to 1, the same for all that breaks off together.
    pub limb: f32,
    /// What [`Crowd::coat`] returned.
    pub coat: u8,
    /// Part of the stem, already cut to the ends of its joints. With
    /// [`Settings::rays`](crate::Settings::rays) it has its shadow by rays, and all else of a
    /// plant, its crown, by maps, see [`Actors::crowns`]. A shape without any `core` that
    /// [`grows`](Self::grows) nowhere is no plant, and rays find all of it.
    pub core: bool,
    /// Whether it belongs to the second leader of a stem that forks. Its `arm` is the way from
    /// the middle of its stem at that height, as with all of the core.
    pub second: bool,
    /// The wind does not move it, though it is no part of the core, such as roots.
    pub firm: bool,
    /// Snow or whatever else lies on it, as much as [`Copy::laden`] says.
    pub lies: bool,
}
pub struct Level {
    pub corners: Vec<Corner>,
    pub indices: Vec<u32>,
    /// Metres on it that a pixel covers where the next level takes over.
    pub until: f32,
    /// From how many it loses pieces, and the share it keeps at least.
    pub whole: f32,
    pub least: f32,
}
/// A level as the graphics card takes it.
struct Ready {
    corners: Vec<Packed>,
    /// What is whole, then what is cut out of pages, both by rank.
    triangles: Vec<[u32; 3]>,
    cuts: [[u32; CUTS + 1]; 2],
    until: f32,
    whole: f32,
    least: f32,
    faces: [u32; 3],
    crowned: bool,
}
/// A shape that waits for [`Crowd::add`]. To make one of a large tree takes over a
/// millisecond, so other threads than the one that draws may do that.
pub struct Model {
    levels: Vec<Ready>,
    middle: f32,
    radius: f32,
    motion: MotionBounds,
    high: f32,
}
/// Extremes over the source mesh, including leaves shrinking to their roots.
#[derive(Clone, Copy, Default)]
struct MotionBounds {
    arm: f32,
    hang: f32,
}
impl MotionBounds {
    fn around(self, shape: &Shape, at: &Instance) -> Option<crate::Ball> {
        // Joints may have fallen or been pressed any distance from the foot.
        if at.more[1] > 0. || at.shoot.foot[3] > 0. {
            return None;
        }
        let up = at.offset[3];
        let scale = up.max(at.show[0]);
        let middle = shape.middle * up;
        let centre = Vec3::from_slice(&at.offset) + Quat::from_array(at.turn) * (Vec3::Y * middle);
        let size_delta = (at.show[2] - 1.).max(1.);
        let mut radius = (shape.radius + self.arm * size_delta) * scale;
        let sway = at.sway[0].hypot(at.sway[1]);
        if sway > 0. {
            let inv = at.sway[2];
            let power = at.sway[3].max(1.);
            let t = (self.hang * up * inv).max(1.);
            let bend = sway * t.powf(power);
            // Bound the cross product with the arm, bend and vertical drop
            // in crowd_place_at. An arbitrarily tilted core may also lean.
            radius += bend * inv * power * (radius + middle + self.hang * up)
                + bend
                + sway * sway * inv * t * t * t;
        }
        let wind = at.breeze[0].hypot(at.breeze[1]);
        if wind > 0. {
            let out = shape.radius * scale + middle + self.hang * up;
            // Bound the shader's yield by w²/(w²+200): its numerator
            // factor is below one and its denominator uses 290. Flutter
            // and limb motion together stay below 0.011 m per m/s.
            let w = wind / 10.;
            radius += w * w / (w * w + 2.) * out + std::f32::consts::SQRT_2 * 0.01 * wind;
        }
        radius.is_finite().then_some(crate::Ball {
            centre,
            radius: radius * (1. + f16::EPSILON.to_f32()) + 0.01,
        })
    }
}
impl Model {
    /// Use the same bend per metre as the tree from which a piece was cut.
    pub fn along(mut self, crowd: &Crowd, tree: usize) -> Self {
        self.high = crowd.shapes[tree].high;
        self
    }
    /// Of its levels, finest first. With `rays` for a card that follows them, see [`Gpu::rays`].
    pub fn new(levels: &[Level], rays: bool) -> Self {
        assert!(
            (1..=LEVELS).contains(&levels.len()),
            "a shape has at most {LEVELS} levels of detail"
        );
        let all = || {
            levels
                .iter()
                .flat_map(|l| &l.corners)
                .map(|c| Vec3::from(c.position))
        };
        let high = all().map(|p| p.y).fold(0.1, f32::max);
        let middle = 0.5 * high;
        let radius = all()
            .map(|p| (p - middle * Vec3::Y).length())
            .fold(0., f32::max);
        let mut motion = MotionBounds::default();
        for c in levels.iter().flat_map(|level| &level.corners) {
            motion.arm = motion
                .arm
                .max(Vec3::from(c.arm.map(|x| f16::from_f32(x).to_f32())).length());
            motion.hang = motion.hang.max(c.hangs.abs());
        }
        let plant = levels
            .iter()
            .flat_map(|l| &l.corners)
            .any(|c| c.core || c.grows);
        Self {
            levels: levels.iter().map(|l| ready(l, plant, rays)).collect(),
            motion,
            middle,
            radius,
            high,
        }
    }
}
/// One of them.
#[derive(Clone, Debug)]
pub struct Copy {
    /// What [`Crowd::shape`] or [`Crowd::add`] returned.
    pub shape: usize,
    /// Its foot, in metres from its [`Plot`].
    pub at: [f32; 3],
    /// Local to world, [x, y, z, w].
    pub turn: [f32; 4],
    /// Across and along Y, over the size of the shape.
    pub size: [f32; 2],
    /// Metres along X and Z that its top is away from where it grew.
    pub bend: [f32; 2],
    /// A place on it goes along by its share of the height to this power, 1 at least.
    pub bows: f32,
    /// Wind around it along X and Z, m/s, in which its limbs thrash.
    pub breeze: [f32; 2],
    pub laden: f32,
    /// From 0 to 1, a little of its colour.
    pub tint: f32,
    /// Share of the sky that others leave open to it.
    pub sky: f32,
    /// Which joints of its plot hold it, from its foot up. They count from the
    /// foot, and `turn` says nothing then.
    pub joints: Range<u32>,
}
impl Default for Copy {
    fn default() -> Self {
        Self {
            shape: 0,
            at: [0.; 3],
            turn: [0., 0., 0., 1.],
            size: [1.; 2],
            bend: [0.; 2],
            bows: 2.,
            breeze: [0.; 2],
            laden: 0.,
            tint: 0.5,
            sky: 1.,
            joints: 0..0,
        }
    }
}
/// A stiff piece of a copy.
#[derive(Clone, Copy, Debug)]
pub struct Joint {
    /// Heights on the copy that it holds, in metres.
    pub span: [f32; 2],
    /// Where the lower one is, and how it turned since it stood upright.
    pub at: [f32; 3],
    pub turn: [f32; 4],
    /// Share of the limbs on it that did not break off.
    pub keeps: f32,
    /// Metres along X and Z that a crooked core is set back at the lower height,
    /// and how much more with each metre.
    pub bow: [[f32; 2]; 2],
    /// Only the crown of the shared shape is wanted. A separate mesh
    /// supplies the actual stem and roots when the saw has entered them.
    pub branches_only: bool,
    /// How far its limbs reach, m, and by how much their tips are pushed aside in the axes of
    /// the plot, m, on eight sides that begin at X and go on towards Z, `turned` by an angle
    /// against the axes of the shape. What is nearer to the core gives way less.
    /// On a palm, negative reach counts the extra records after the stem,
    /// two ribs to a record. Each uses four entries of `press` for
    /// bend, translation, rotation XYZ, and [W, ground, released].
    /// `bow` holds the two ground normals' XZ components with Y=1.
    pub reach: f32,
    pub press: [[f32; 3]; 8],
    pub turned: f32,
    /// Share of leaves and needle clusters left on this piece, 0 to 1.
    pub leaves: f32,
}
impl Default for Joint {
    fn default() -> Self {
        Self {
            span: [0., 1.],
            at: [0.; 3],
            turn: [0., 0., 0., 1.],
            keeps: 1.,
            bow: [[0.; 2]; 2],
            branches_only: false,
            reach: 0.,
            press: [[0.; 3]; 8],
            turned: 0.,
            leaves: 1.,
        }
    }
}
/// Copies that stand close together. A plot out of view costs next to nothing.
#[derive(Clone, Debug)]
pub struct Plot {
    at: Location,
    copies: Vec<Copy>,
    joints: Vec<Joint>,
    tree: Option<Tree>,
    /// A ball around the feet of all copies, and the largest size of any.
    feet: (Vec3, f32),
    size: f32,
}
#[derive(Clone, Copy, Debug)]
struct Tree {
    id: u64,
    shape: usize,
    span: [f32; 2],
    stood: Option<Location>,
}
impl Plot {
    /// The first copy is wood cut from this tree. Its foot moves and its
    /// span can split, so neither identifies it across pictures. On the first
    /// frame, `stood` points back to the original, unjointed instance.
    pub fn on_tree(
        mut self,
        id: u64,
        shape: usize,
        span: [f32; 2],
        stood: Option<Location>,
    ) -> Self {
        self.tree = Some(Tree {
            id,
            shape,
            span,
            stood,
        });
        self
    }
    /// An articulated tree before any section has taken the stem's place.
    /// Its most recent pose can stand in for a split still being prepared.
    pub fn whole_tree(&self, id: u64) -> bool {
        self.tree.is_some_and(|tree| {
            tree.id == id && self.copies.first().is_some_and(|c| c.shape == tree.shape)
        })
    }
    /// Its copies, to fill their room again.
    pub fn into_copies(self) -> Vec<Copy> {
        self.copies
    }
    /// The copies and joints are in metres from `at`.
    pub fn new(at: Location, copies: Vec<Copy>, joints: Vec<Joint>) -> Self {
        let feet = || copies.iter().map(|c| Vec3::from(c.at));
        let low = feet().reduce(Vec3::min).unwrap_or_default();
        let high = feet().reduce(Vec3::max).unwrap_or_default();
        let size = copies
            .iter()
            .map(|c| c.size[0].max(c.size[1]))
            .fold(0., f32::max);
        Self {
            at,
            copies,
            joints,
            tree: None,
            feet: (0.5 * (low + high), 0.5 * low.distance(high)),
            size,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Packed {
    position: [f32; 3],
    arm: [f16; 4],
    normal: [i8; 4],
    uv: [f32; 2],
    hangs: f32,
    dice: [u8; 4],
    kind: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    turn: [f32; 4],
    offset: [f32; 4],
    show: [f32; 4],
    sway: [f32; 4],
    more: [f32; 4],
    breeze: [f32; 2],
    // Local frame on a limb. With no shoot here these are all zero.
    shoot: ShootPose,
}
// `crowd_far.wgsl` packs 34 f32s per Instance directly into the vertex buffer.
const _: () = assert!(size_of::<Instance>() == 34 * 4);
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PrevInstance {
    turn: [f32; 4],
    offset: [f32; 4],
    show: [f32; 4],
    sway: [f32; 4],
    more: [f32; 4],
    breeze: [f32; 4],
}
#[derive(Clone, Copy)]
struct PrevCopy {
    bin_index: usize,
    shoot_start: usize,
    shoot_end: usize,
    instance: Instance,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Held {
    at: [f32; 4],
    turn: [f32; 4],
    more: [f32; 4],
    bow: [f32; 4],
    press: [[f32; 4]; 8],
}

fn copy_key(levels: usize, foot: Location, size: [f32; 2], joints: &[Joint]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x100_0000_01b3);
    };
    // Refining a shape reuses its level numbers for different meshes.
    mix(levels as u64);
    mix(u64::from(foot.chart));
    mix(foot.cell[0] as u64);
    mix((foot.cell[0] >> 64) as u64);
    mix(foot.cell[1] as u64);
    mix((foot.cell[1] >> 64) as u64);
    for c in foot.local {
        mix((c * 1000.).round() as i64 as u64);
    }
    mix(u64::from(size[0].to_bits()));
    mix(u64::from(size[1].to_bits()));
    // A cut or a broken branch changes which pieces exist. Joint positions,
    // rotations and pressure, on the other hand, are part of the motion.
    mix(joints.len() as u64);
    for joint in joints {
        for value in [joint.span[0], joint.span[1], joint.keeps] {
            mix(u64::from(value.to_bits()));
        }
    }
    h
}

#[derive(Clone, Copy)]
struct Piece {
    tree: u64,
    span: [f32; 2],
    at: Instance,
}
impl Crowd {
    fn before_cut(&self, tree: Tree, size: [f32; 2]) -> Option<Instance> {
        // Adjacent logs share an end. Require the whole interval, so a
        // neighbour cannot lend its motion to this one.
        let first = self.prev_pieces.partition_point(|p| p.tree < tree.id);
        let parent = self.prev_pieces[first..]
            .iter()
            .take_while(|p| p.tree == tree.id)
            .find(|p| p.span[0] <= tree.span[0] && tree.span[1] <= p.span[1]);
        if let Some(p) = parent {
            return Some(p.at);
        }
        let stood = tree.stood?;
        let levels = self.shapes[tree.shape].levels.len();
        // A finer level can have arrived since the standing picture.
        for count in (1..=levels).rev() {
            let stamp = copy_key(count, stood, size, &[]);
            for level in 0..count {
                for cut in (0..=CUTS).rev().step_by(2) {
                    if let Some(Some(p)) =
                        self.prev_copies.get(&(key(level, tree.shape, cut), stamp))
                    {
                        return Some(p.instance);
                    }
                }
            }
        }
        None
    }
}

/// A shared mesh carried by one twig of a larger shape. Its vertices are
/// local to the twig, Y along it, Z out of its broad side.
#[derive(Clone, Copy, Debug)]
pub struct Shoot {
    pub shape: usize,
    pub at: [f32; 3],
    pub turn: [f32; 4],
    pub scale: f32,
    /// Same rank and limb as the sheet that stands for it from afar.
    pub rank: f32,
    pub limb: f32,
    pub hangs: f32,
    pub open: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShootPose {
    foot: [f32; 4],
    turn: [f32; 4],
    limb: [f32; 4],
}

params! {
    /// Range of individual needles, in terms of their projected width.
    #[derive(Debug)]
    pub enum Needles {
        Off = "off",
        Normal = "normal",
        Far = "far",
    }
}

/// Of detail, at most.
const LEVELS: usize = 4;
params! {
    /// How trees look.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Woods {
        /// So far away single trees stand in full detail. Beyond, simpler trees take over.
        pub far: f64 = 1100., "trees in sight" [200.0..=2000., "m", 50.];
        /// Draw the blades of the nearest shoots separately.
        pub needles: Needles = Needles::Normal, "needles near you";
        /// Nearby trees whose geometry can block or reflect diffuse light.
        pub bounce: f64 = 32., "trees in bounced light" [0.0..=125., "m", 1.];
        /// So far away distant trees show in simpler form beyond `far`, m.
        pub horizon: f64 = 3000., "distant wood" [1100.0..=5000., "m", 100.];
        /// How far away limbs, twigs and leaves stay as fine as near by. More takes time.
        pub fine: f64 = 1., "detail of trees" [0.25..=4., "×", 0.05];
        /// Farther trees stand still in the wind. In a light wind it is nearer.
        pub sways: f64 = 160., "swaying trees in sight" [0.0..=500., "m", 10.];
        /// 0 is none.
        pub moss: f64 = 1., "moss on trunks" [0.0..=4., "×", 0.05];
        /// How deep the cracks are when you stand beside a trunk.
        pub cracks: f64 = 1., "cracks in bark" [0.0..=3., "×", 0.05];
        /// How bright leaves are with the sun behind them.
        pub through: f64 = 1., "light through leaves" [0.0..=3., "×", 0.05];
        /// How much red a leaf transmits relative to its reflected colour.
        pub leaf_red: f64 = 1.15, "red through leaves" [0.0..=2., "×", 0.05];
        /// How much green a leaf transmits relative to its reflected colour.
        pub leaf_green: f64 = 1.1, "green through leaves" [0.0..=2., "×", 0.05];
        /// How much blue a leaf transmits relative to its reflected colour.
        pub leaf_blue: f64 = 0.5, "blue through leaves" [0.0..=2., "×", 0.05];
        /// Share of direct sunlight scattered towards the shaded side of a leaf.
        pub leaf_sun: f64 = 0.6, "sun through leaves" [0.0..=1., unit::PERCENT, 0.05];
        /// How much darker leaves are inside a crown than at its edge.
        pub dark: f64 = 1., "darkness in crowns" [0.0..=1.8, "×", 0.05];
        /// How much of the soil that a fallen tree tore out hangs on its roots. 0 leaves them bare.
        pub soil: f64 = 1., "soil on torn roots" [0.0..=1., "×", 0.05];
        /// How long the splinters are at the ends of a trunk that broke, over those of real wood.
        pub splinters: f64 = 1., "length of splinters" [0.0..=3., "×", 0.05];
        /// How many roots stretch, slide out and tear between a tree that tips and the hole.
        pub roots: f64 = 1., "roots at the hole" [0.0..=1., "×", 0.25];
    }
}

impl Woods {
    pub(super) fn leaf_light(&self) -> [f32; 4] {
        let gain = self.through as f32;
        [
            self.leaf_red as f32 * gain,
            self.leaf_green as f32 * gain,
            self.leaf_blue as f32 * gain,
            self.leaf_sun as f32,
        ]
    }
}

/// How much larger than it is a pixel counts at each [`Settings::quality`](crate::Settings),
/// from the lowest. Then coarser levels begin nearer, and fewer pieces are left of them.
const COARSER: [f32; 4] = [2., 1.4, 1., 0.8];
/// Triangles are cut off in steps of this many.
const CUTS: usize = 16;
/// Share of the ranks over which a piece shrinks, as in the shader.
const SOFT: f32 = 0.12;
/// From how many of its half widths away a ball is as wide as the sun, which is 0.0093
/// of its distance.
const UMBRA: f32 = 2. / 0.0093;
/// Two levels share a stretch in which the distance grows by this factor.
const BAND: f32 = 1.35;
/// Ranges in a buffer returned when a piece grows or leaves the wood.
/// Only a buffer with a hole needs a list. Merge its neighbours on return.
#[derive(Default)]
struct Space {
    end: u64,
    holes: Vec<Range<u64>>,
}

impl Space {
    fn find(&self, count: u64, limit: u64) -> Option<usize> {
        self.holes
            .iter()
            .position(|r| r.end - r.start >= count)
            .or_else(|| (self.end + count <= limit).then_some(self.holes.len()))
    }
    fn take(&mut self, index: usize, count: u64) -> u64 {
        if let Some(hole) = self.holes.get_mut(index) {
            let start = hole.start;
            hole.start += count;
            if hole.is_empty() {
                self.holes.remove(index);
            }
            start
        } else {
            let start = self.end;
            self.end += count;
            start
        }
    }
    fn give(&mut self, start: u64, count: u64) {
        if count == 0 {
            return;
        }
        let mut room = start..start + count;
        let i = self.holes.partition_point(|r| r.end < room.start);
        while i < self.holes.len() && self.holes[i].start <= room.end {
            let next = self.holes.remove(i);
            debug_assert!(next.end == room.start || next.start == room.end);
            room.start = room.start.min(next.start);
            room.end = room.end.max(next.end);
        }
        if room.end == self.end {
            self.end = room.start;
        } else {
            self.holes.insert(i, room);
        }
    }
    fn used(&self) -> u64 {
        self.end - self.holes.iter().map(|r| r.end - r.start).sum::<u64>()
    }
}

/// Room for the corners and triangles of many shapes, so that one draw after
/// another needs no other buffers.
struct Page {
    corners: Buffer,
    indices: Buffer,
    space: [Space; 2],
    layers: usize,
}
impl Page {
    /// Corners and triangles of a page. The first ones are smaller.
    const ROOM: u64 = 1 << 20;
    fn new(gpu: &Gpu, room: [u64; 2]) -> Self {
        let make = |label, size, usage| {
            gpu.device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            corners: make(
                "Corners of a crowd",
                room[0] * size_of::<Packed>() as u64,
                BufferUsages::VERTEX | gpu.traced(),
            ),
            indices: make(
                "Triangles of a crowd",
                room[1] * 4,
                BufferUsages::INDEX | (gpu.traced() & BufferUsages::STORAGE),
            ),
            space: Default::default(),
            layers: 0,
        }
    }
    fn reserve(&mut self, more: [u64; 2]) -> Option<[u64; 2]> {
        // Both must fit on the same page before either can claim its room.
        let a = self.space[0].find(more[0], self.corners.size() / size_of::<Packed>() as u64)?;
        let b = self.space[1].find(more[1], self.indices.size() / 4)?;
        self.layers += 1;
        Some([
            self.space[0].take(a, more[0]),
            self.space[1].take(b, more[1]),
        ])
    }
    fn give(&mut self, layer: &Layer) {
        self.layers -= 1;
        for (i, space) in self.space.iter_mut().enumerate() {
            space.give(u64::from(layer.first[i]), layer.room[i]);
        }
    }
}
struct Layer {
    /// Which page it is on, and where its corners and indices begin there.
    page: usize,
    first: [u32; 2],
    room: [u64; 2],
    /// Indices of the pieces below each rank, for what is whole and for what is cut out. The
    /// latter begin where the others end.
    cuts: [[u32; CUTS + 1]; 2],
    until: f32,
    whole: f32,
    least: f32,
    /// How many corners it has, and its triangles for rays: those that are in the way of the sun,
    /// and those of a crown. Snow is not among them. Then what those find.
    corners: u32,
    faces: [u32; 3],
    /// Whether the maps of [`Actors::crowns`] have some of it.
    crowned: bool,
    casters: Option<[Option<Caster>; 2]>,
}
/// One copy as `crowd_bent_cs` has it.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct BentCopy {
    turn: [f32; 4],
    offset: [f32; 4],
    show: [f32; 4],
    sway: [f32; 4],
    more: [f32; 4],
    corners: [u32; 4],
}
impl Layer {
    fn standing(
        &mut self,
        page: &Page,
        casters: &mut Casters,
        gpu: &Gpu,
        build: Build,
    ) -> Option<&[Option<Caster>; 2]> {
        if self.casters.is_none() {
            if !casters.admit(build, 2) {
                return None;
            }
            let corners = Corners {
                buffer: &page.corners,
                stride: size_of::<Packed>(),
                first: self.first[0],
                count: self.corners,
            };
            self.casters = Some(self.shadows(page, casters, gpu, corners, (build, 1.)));
        }
        self.casters.as_ref()
    }

    fn shadows(
        &self,
        page: &Page,
        casters: &mut Casters,
        gpu: &Gpu,
        corners: Corners<'_>,
        (build, tall): (Build, f32),
    ) -> [Option<Caster>; 2] {
        std::array::from_fn(|i| {
            let kept = self.faces[i]
                + if i == 1 && casters.path {
                    self.faces[2]
                } else {
                    0
                };
            (kept != 0).then(|| {
                let triangles = crate::rays::Triangles {
                    indices: &page.indices,
                    vertices: &page.corners,
                    first: self.first,
                    count: self.cuts[0][CUTS] + self.cuts[1][CUTS],
                    part: i as u32 + 1,
                    kept,
                    format: 4,
                    tall,
                };
                casters.mesh_caster(gpu, "Level of a crowd", corners, triangles, build)
            })
        })
    }
}

/// A copy on joints as rays find it: the shape and level that it is of, and how it hung when
/// it was bent last.
struct Bent {
    of: [usize; 2],
    copy: BentCopy,
    joints: Vec<Held>,
    corners: Buffer,
    casters: [Option<Caster>; 2],
}
/// One that shall hang there in this frame.
struct Hanging {
    /// Square of how far it is from the eye.
    far: f32,
    of: [usize; 2],
    copy: BentCopy,
    held: Range<usize>,
    /// Rays that its stem is in the way of, see [`Casters::share`], and whether its crown is.
    groups: Range<u32>,
    crown: bool,
}
/// No more of them than this are in the way of rays, the nearest ones.
const BENT: usize = 96;
struct Shape {
    shoots: Vec<Shoot>,
    levels: Vec<Layer>,
    /// Middle and radius of a ball around it, and its height.
    middle: f32,
    radius: f32,
    motion: MotionBounds,
    high: f32,
}

// Keep the front row, the skyline and the largest apparent tree between
// them in each direction. Trace their real cutouts. This puts a
// bound on instance uploads even in a forest covering the entire map.
const BEARINGS: usize = 1024;
/// Most distant tree kept in glass, in whole metres.
const GLASS_WOOD_M: u16 = 640;
#[derive(Clone, Copy)]
struct TreeInGlass<'a> {
    tree: &'a Copy,
    foot: Vec3,
    range: f32,
    rise: f32,
    span: f32,
}

#[derive(Default, Clone, Copy)]
struct Treeline<'a> {
    front: Option<TreeInGlass<'a>>,
    top: Option<TreeInGlass<'a>>,
    broad: Option<TreeInGlass<'a>>,
}
impl<'a> Treeline<'a> {
    fn bearing(delta: Vec3) -> usize {
        // Project onto the four sides of a diamond. Each half runs
        // from the negative X axis to the positive X axis.
        let x = delta.x / (delta.x.abs() + delta.z.abs()).max(1e-6);
        let half = 0.5 * (1. + x);
        let along = if delta.z < 0. { 2. - half } else { half };
        (along * (BEARINGS / 2) as f32) as usize % BEARINGS
    }
    fn see(&mut self, tree: TreeInGlass<'a>) {
        if self.front.is_none_or(|old| tree.range < old.range) {
            self.front = Some(tree);
        }
        if self.top.is_none_or(|old| tree.rise > old.rise) {
            self.top = Some(tree);
        }
        if self.broad.is_none_or(|old| tree.span > old.span) {
            self.broad = Some(tree);
        }
    }
    fn visible(self) -> impl Iterator<Item = TreeInGlass<'a>> {
        let different = |t: &TreeInGlass, seen: Option<TreeInGlass>| {
            seen.is_none_or(|s| !std::ptr::eq(t.tree, s.tree))
        };
        let top = self.top.filter(|t| different(t, self.front));
        let broad = self
            .broad
            .filter(|t| different(t, self.front) && different(t, self.top));
        self.front.into_iter().chain(top).chain(broad)
    }
}
/// One draw in one number, see [`key`], and its instances.
type Draw = (u32, Range<u32>);

/// What a pass draws one after another: a pipeline, and whether it is for what is cut out of
/// pages or for what is whole.
type Steps<const N: usize> = [(bool, RenderPipeline); N];
/// Fraction of sky or opaque scenery covered by all the sheets together.
struct Cover {
    size: [u32; 2],
    view: TextureView,
    motion: BindGroup,
    far_motion: Option<BindGroup>,
}
#[derive(Clone)]
struct Pipelines {
    /// First where leaves are, then what is whole, then light on those leaves that show. Most
    /// of a crown hides behind the rest of it.
    opaque: Steps<3>,
    distant: Steps<1>,
    gbuffer: Steps<3>,
    solid: Steps<3>,
    edges: Steps<2>,
    shadow: Steps<2>,
    crowns: Option<Steps<2>>,
    layout: BindGroupLayout,
    sampler: Sampler,
    bent: Option<(ComputePipeline, BindGroupLayout)>,
}

/// Give it shapes once and plots before each frame. As [`Actors`], or from
/// inside an `Actors` of your own that draws more than this.
#[derive(Default)]
pub struct Crowd {
    path: bool,
    shoot_pixel: f32,
    coats: Vec<[Vec4; 6]>,
    filter: bool,
    /// With MSAA the renderer can draw the distant crown over the finished sky.
    pub(crate) distant_light: bool,
    cover: Option<Cover>,
    /// Reused ranges of instances, from the far woods to the nearest crown.
    layers: Vec<(f32, Draw)>,
    // The same instance list is used again after the sky.
    first_leaf: std::sync::atomic::AtomicU32,
    pictures: Option<Pictures>,
    pages: Vec<Page>,
    shapes: Vec<Shape>,
    /// What the next frame shows. Keep the plots that stay as they are.
    pub plots: Vec<Arc<Plot>>,
    look: Option<Pipelines>,
    group: Option<BindGroup>,
    /// Coats, joints, and the places and joints of the picture before.
    tables: Option<[Stream; 4]>,
    instances: Option<Stream>,
    /// Of the picture, of each shadow map, and of fallen jointed copies for undersides.
    draws: [Vec<Draw>; CASCADES + 2],
    joints: Vec<Held>,
    prev_joints: Vec<Held>,
    prev_copies: HashMap<(u32, u64), Option<PrevCopy>>,
    prev_pieces: Vec<Piece>,
    next_pieces: Vec<Piece>,
    /// Room for those of the next picture.
    next_copies: HashMap<(u32, u64), Option<PrevCopy>>,
    ready: Vec<Instance>,
    prev_ready: Vec<PrevInstance>,
    /// Instances of one draw each while they are sorted, kept for their room.
    bins: Vec<Vec<Instance>>,
    prev_bins: Vec<Vec<PrevInstance>>,
    /// `(bin, index)` slots written for each copy's attached shoots in `prev_bins`,
    /// so duplicate-copy motion invalidation clears shoots alongside their parent.
    prev_shoot_slots: Vec<(usize, usize)>,
    /// The way the light goes.
    down: Vec3,
    bent: Vec<Bent>,
    far: far::FarBand,
}

fn smooth(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
impl Shape {
    /// For each level that shows where a pixel covers so many metres: its place, its share of
    /// the whole, and where that ends. It begins where that of the one before it does.
    fn shares(&self, pixel: f32) -> impl Iterator<Item = (usize, f32, f32)> + use<> {
        let last = self.levels.len() - 1;
        let until: [f32; LEVELS] =
            std::array::from_fn(|i| self.levels.get(i).map_or(0., |l| l.until));
        let mut left = 1.;
        // A plant whose leaves persist at every level has the same limbs
        // on both sides of the change. Never draw both sets over one another.
        let intact = self.levels[0].least == 1.;
        (0..=last).filter_map(move |i| {
            let goes = if i == last {
                0.
            } else if intact {
                f32::from(pixel >= until[i])
            } else {
                match pixel / until[i] {
                    r if r >= BAND => 1.,
                    r if r * BAND <= 1. => 0.,
                    r => smooth(-1., 1., r.ln() / BAND.ln()),
                }
            };
            let share = left * (1. - goes);
            left *= goes;
            (share > 0.).then_some((i, share, 1. - left))
        })
    }
    /// The same with the share of its pieces that is kept and how much they grow.
    fn levels(&self, pixel: f32) -> impl Iterator<Item = (usize, f32, f32)> + '_ {
        self.shares(pixel).map(move |(i, share, _)| {
            let level = &self.levels[i];
            let kept = (level.whole / pixel.max(1e-6))
                .powi(2)
                .clamp(level.least, 1.);
            (i, kept * share, 1. / kept.sqrt())
        })
    }
}

fn coarser(scene: &Scene<'_>) -> f32 {
    let settings = &scene.settings;
    let usual = COARSER[usize::from(settings.quality).min(COARSER.len() - 1)];
    usual / settings.picture.woods.fine as f32
}
/// The place on a line that is nearest to another.
fn nearest(to: Vec3, [a, b]: [Vec3; 2]) -> Vec3 {
    let way = b - a;
    a + way * ((to - a).dot(way) / way.length_squared().max(1e-9)).clamp(0., 1.)
}
/// Way from the foot of a shadow's owner to where it ends: at the ground, or farther off
/// where the land falls away. Nothing hides the whole sun beyond `UMBRA`.
fn falls(down: Vec3, radius: f32) -> Vec3 {
    6. * radius / (-down.y).max(6. / UMBRA) * down
}
/// Whether neither a ball nor its shadow shows between these sides, or so far `beside` them.
fn unseen(sides: &[Vec4; 4], down: Vec3, middle: Vec3, radius: f32, beside: f32) -> bool {
    let end = middle + falls(down, radius);
    sides.iter().any(|p| {
        [middle, end]
            .iter()
            .all(|v| p.truncate().dot(*v) + p.w < -radius - beside)
    })
}
fn valid_scale([across, up]: [f32; 2]) -> bool {
    across > 0. && up > 0. && across.is_finite() && up.is_finite()
}
/// Where a copy with its foot there stands. Its trunk leans instead of bending, so in wind the
/// shadow of its stem lies up to 19 cm beside where it would for each metre that the top gives
/// way, while its crown bends in the maps. At the foot and at the top both agree.
fn whole(copy: &Copy, foot: Vec3, high: f32) -> Affine3A {
    let [across, up] = copy.size;
    let size = Mat3A::from_diagonal(Vec3::new(across, up, across));
    let span = high * up;
    let [x, z] = if span > 0. {
        copy.bend.map(|b| b / span)
    } else {
        [0.; 2]
    };
    let lean = Mat3A::from_cols(Vec3::X.into(), Vec3::new(x, 1., z).into(), Vec3::Z.into());
    Affine3A {
        matrix3: lean * Mat3A::from_quat(Quat::from_array(copy.turn)) * size,
        translation: foot.into(),
    }
}
/// What bounds the view, with their normals inwards. Its far side is open.
fn sides(lens: &Lens) -> [Vec4; 4] {
    let row = |i| lens.view_proj.row(i);
    [
        row(3) + row(0),
        row(3) - row(0),
        row(3) + row(1),
        row(3) - row(1),
    ]
    .map(|p| p / p.truncate().length())
}

impl Crowd {
    /// Empty copy reusing style-independent distant-wood pipelines so a
    /// background restyle skips recompiling them.
    pub fn bare_like(&self) -> Self {
        let mut crowd = Self::default();
        crowd.far.set_pipelines(self.far.pipelines());
        crowd
    }
    /// Adopt pipelines already compiled for the same device without recompiling.
    pub fn follow_style(&mut self, model: &Self, rays: bool) {
        self.look = model.look.clone();
        if !self.far.has_pipelines() {
            self.far.set_pipelines(model.far.pipelines());
        }
        if !rays {
            self.path = false;
            self.bent = Vec::new();
            for layer in self.shapes.iter_mut().flat_map(|s| &mut s.levels) {
                layer.casters = None;
            }
        }
        self.group = None;
        self.far.invalidate_draw_group();
    }
    /// Returns the number for [`Corner::coat`], the same for the same coat.
    pub fn coat(&mut self, c: &Coat) -> u8 {
        let [low, high] = c.colours.map(Vec3::from);
        let [from, to] = c.turns.unwrap_or_default();
        let [inside, through] = c.sheet.unwrap_or([1., 0.]);
        let flag = |on: bool| if on { 1. } else { 0. };
        let (tiles, moss) = match c.skin {
            None | Some(Skin::Pigment) => ([-1., 0., 0., 0.], 0.),
            Some(Skin::Page(number)) => ([number.into(); 4], 0.),
            Some(Skin::Once(t)) => ([t.number.into(), t.number.into(), t.wide, t.wide], 0.),
            Some(Skin::Bark {
                tiles: [a, b],
                moss,
            }) => ([a.number.into(), b.number.into(), a.wide, b.wide], moss),
        };
        let deep = match c.skin {
            Some(Skin::Bark { tiles: [a, b], .. }) => Vec4::new(a.deep, b.deep, 1., 0.),
            _ => Vec4::ZERO,
        };
        let coat = [
            low.extend(from),
            high.extend(to),
            Vec4::new(inside, through, moss, 0.),
            Vec4::new(
                c.rough,
                flag(c.turns.is_none()),
                flag(c.sheet.is_some()),
                flag(c.skin == Some(Skin::Pigment)),
            ),
            tiles.into(),
            deep,
        ];
        let known = self.coats.iter().position(|k| *k == coat);
        known.unwrap_or_else(|| {
            assert!(self.coats.len() < 256, "a crowd has at most 256 coats");
            self.coats.push(coat);
            self.group = None;
            self.far.invalidate_draw_group();
            self.coats.len() - 1
        }) as u8
    }
    /// The pictures that its coats show. Without any they are white.
    pub fn wear(&mut self, pictures: Pictures) {
        self.pictures = Some(pictures);
        self.group = None;
        self.far.invalidate_draw_group();
        self.reset();
    }
    /// Set width of a distant wood tile in metres.
    pub fn set_far_tile_side(&mut self, side: f32) {
        self.far.set_tile_side(side);
    }
    /// Upload or replace the compact distant trees of one tile on the GPU.
    pub fn set_far_tile(
        &mut self,
        gpu: &Gpu,
        tile: [i128; 2],
        origin: Location,
        trees: &[FarTree],
    ) {
        self.far.set_tile(gpu, tile, origin, trees, &self.shapes);
    }
    /// Remove a distant tile from the GPU pool.
    pub fn remove_far_tile(&mut self, tile: [i128; 2]) {
        self.far.remove_tile(tile);
    }
    /// Drop all distant tiles from the GPU pool.
    pub fn clear_far(&mut self) {
        self.far.clear();
    }
    /// Update collective wind bend, breeze, and snow load for distant trees.
    pub fn set_far_wind(&mut self, bend: [f32; 2], breeze: [f32; 2], laden: f32) {
        self.far.set_wind(bend, breeze, laden);
    }
    /// Whether any distant tiles are currently resident.
    pub fn has_far(&self) -> bool {
        !self.far.is_empty()
    }
    /// Keeps the triangles on the graphics card, finest level first. Both sides
    /// of them show.
    pub fn shape(&mut self, gpu: &Gpu, levels: &[Level]) -> usize {
        self.keep(gpu, Model::new(levels, gpu.rays))
    }
    /// The same with a shape that is made, whose corners count through these coats.
    pub fn add(&mut self, gpu: &Gpu, mut model: Model, coats: &[Coat]) -> usize {
        self.count(&mut model, coats);
        self.keep(gpu, model)
    }
    /// Keep the existing place on the card when a cut advances. Nothing in
    /// a submitted picture will read it again before these writes.
    pub fn replace(&mut self, gpu: &Gpu, shape: usize, mut model: Model, coats: &[Coat]) {
        self.count(&mut model, coats);
        let old = &mut self.shapes[shape];
        for layer in old.levels.iter().skip(model.levels.len()) {
            self.pages[layer.page].give(layer);
        }
        let levels = model
            .levels
            .into_iter()
            .enumerate()
            .map(|(i, l)| write_layer(gpu, &mut self.pages, l, old.levels.get(i)))
            .collect();
        *old = Shape {
            shoots: Vec::new(),
            levels,
            middle: model.middle,
            radius: model.radius,
            high: model.high,
            motion: model.motion,
        };
        // The ray tracer caches both the bent vertices and the topology.
        self.bent.retain(|b| b.of[0] != shape);
    }
    /// Release a private shape which no plot uses any longer. It may be
    /// assigned to another piece with [Self::replace].
    pub fn retire(&mut self, shape: usize) {
        let old = &mut self.shapes[shape];
        for layer in old.levels.drain(..) {
            self.pages[layer.page].give(&layer);
        }
        // Pages have stable numbers, so only drop wholly unused pages
        // at the end. Interior holes go to the next shape on the card.
        while self.pages.last().is_some_and(|page| page.layers == 0) {
            self.pages.pop();
        }
        old.shoots.clear();
        (old.radius, old.middle, old.high) = (0., 0., 0.);
        self.bent.retain(|b| b.of[0] != shape);
    }
    /// Associate the twigs of the finest crown with their instanced
    /// meshes. Their shadows still come from the corresponding cut-outs.
    pub fn shoots(&mut self, shape: usize, mut shoots: Vec<Shoot>) {
        for shoot in &mut shoots {
            // The GPU compares the sheet's packed rank with exactly this one.
            shoot.rank = f16::from_f32(shoot.rank).to_f32();
            shoot.limb = (shoot.limb * 255.).round() / 255.;
        }
        self.shapes[shape].shoots = shoots;
    }
    /// Puts finer levels before those that a shape has. Only what comes near needs them, and
    /// they are most of its triangles. What shows it goes on to do so.
    ///
    /// # Panics
    /// If they are too many for one shape.
    pub fn refine(&mut self, gpu: &Gpu, shape: usize, mut model: Model, coats: &[Coat]) {
        self.count(&mut model, coats);
        let own = &mut self.shapes[shape];
        assert!(
            own.levels.len() + model.levels.len() <= LEVELS,
            "a shape has at most {LEVELS} levels of detail"
        );
        let finer = model.levels.into_iter();
        let finer: Vec<_> = finer.map(|l| layer(gpu, &mut self.pages, l)).collect();
        own.levels.splice(..0, finer);
        own.radius = own
            .radius
            .max(model.radius + (model.middle - own.middle).abs());
        own.motion.arm = own.motion.arm.max(model.motion.arm);
        own.motion.hang = own.motion.hang.max(model.motion.hang);
        // Its levels have other numbers now.
        self.bent.retain(|b| b.of[0] != shape);
    }
    /// Makes the corners of a model count through all coats instead of its own.
    fn count(&mut self, model: &mut Model, coats: &[Coat]) {
        let numbers: Vec<u32> = coats.iter().map(|c| self.coat(c).into()).collect();
        for corner in model.levels.iter_mut().flat_map(|l| &mut l.corners) {
            corner.kind = corner.kind & !255 | numbers[(corner.kind & 255) as usize];
        }
    }
    fn keep(&mut self, gpu: &Gpu, model: Model) -> usize {
        let Model {
            levels,
            middle,
            radius,
            high,
            motion,
        } = model;
        let levels = levels
            .into_iter()
            .map(|l| layer(gpu, &mut self.pages, l))
            .collect();
        self.shapes.push(Shape {
            shoots: Vec::new(),
            levels,
            middle,
            radius,
            high,
            motion,
        });
        self.shapes.len() - 1
    }
    /// Space taken up by shapes on the card, and total buffer capacity, in bytes.
    pub fn geometry_bytes(&self) -> [u64; 2] {
        let mut used = 0;
        let mut room = 0;
        for page in &self.pages {
            used += page.space[0].used() * size_of::<Packed>() as u64 + page.space[1].used() * 4;
            room += page.corners.size() + page.indices.size();
        }
        [used, room]
    }
    /// Triangles of the last frame in the picture and in the shadow maps.
    pub fn triangles(&self) -> [usize; 2] {
        let count = |d: &Draw| {
            let (level, shape, cut) = unkey(d.0);
            let parts = self.shapes[shape].levels[level].cuts;
            parts.iter().map(|p| p[cut] as usize / 3).sum::<usize>() * d.1.len()
        };
        let [view, light @ ..] = &self.draws;
        [
            view.iter().map(count).sum(),
            light.iter().flatten().map(count).sum(),
        ]
    }
    pub(crate) fn filter_edges(&mut self, eye: Vec3) {
        self.filter = true;
        // Gathering groups copies by model. With alpha blending the back
        // of the wood must not paint over the pine in front just because
        // its model has a higher number. Split out near crowns, where the
        // shader distinguishes the sides of individual leaves. Farther
        // away keep batches together, ordered by the nearest trunk.
        let layers = &mut self.layers;
        layers.clear();
        for (key, range) in &self.draws[0] {
            let (level, shape, cut) = unkey(*key);
            let shape = &self.shapes[shape];
            if shape.levels[level].cuts[1][cut] == 0 {
                layers.push((f32::INFINITY, (*key, range.clone())));
                continue;
            }
            let mut start = range.start;
            let mut nearest = f32::INFINITY;
            let mut i = range.start;
            while i < range.end {
                let instance = &self.ready[i as usize];
                if instance.shoot.foot[3] > 0. {
                    // Keep shoots of one parent tree batched together so alpha
                    // sorting does not split a crown into one draw per twig.
                    let mut end = i + 1;
                    while end < range.end
                        && self.ready[end as usize].offset == instance.offset
                        && self.ready[end as usize].shoot.foot[3] > 0.
                    {
                        end += 1;
                    }
                    let high = 1. / instance.sway[2].max(1e-4);
                    let centre = Vec3::from_slice(&instance.offset) + Vec3::Y * (0.5 * high);
                    let distance = centre.distance_squared(eye);
                    if start < i {
                        layers.push((nearest, (*key, start..i)));
                    }
                    layers.push((distance, (*key, i..end)));
                    start = end;
                    nearest = f32::INFINITY;
                    i = end;
                    continue;
                }
                let centre = Vec3::from_slice(&instance.offset)
                    + Vec3::Y * (shape.middle * instance.offset[3]);
                let distance = centre.distance_squared(eye);
                if distance < 40. * 40. {
                    if start < i {
                        layers.push((nearest, (*key, start..i)));
                    }
                    layers.push((distance, (*key, i..i + 1)));
                    start = i + 1;
                    nearest = f32::INFINITY;
                } else {
                    nearest = nearest.min(distance);
                }
                i += 1;
            }
            if start < range.end {
                layers.push((nearest, (*key, start..range.end)));
            }
        }
        layers.sort_unstable_by(|(a, left), (b, right)| {
            b.total_cmp(a).then(left.1.start.cmp(&right.1.start))
        });
        self.draws[0].clear();
        self.draws[0].extend(layers.drain(..).map(|(_, draw)| draw));
    }
    pub(crate) fn has_edges(&self) -> bool {
        self.filter
            && self.group.is_some()
            && (self.far.drawn()
                || self.draws[0].iter().any(|(key, _)| {
                    let (level, shape, cut) = unkey(*key);
                    self.shapes[shape].levels[level].cuts[1][cut] != 0
                }))
    }
    pub(crate) fn cover(&mut self, device: &Device, size: [u32; 2]) -> &TextureView {
        if self
            .cover
            .as_ref()
            .is_none_or(|c| c.size != size || (c.far_motion.is_none() && self.far.drawn()))
        {
            let texture = crate::gpu::texture(
                device,
                "Leaf cover",
                size,
                TextureFormat::R8Unorm,
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            );
            let view = texture.create_view(&TextureViewDescriptor::default());
            // The leaf-only motion pass never reads bark. Use its colour slot
            // for the mask to keep the device limit of 26 sampled textures.
            let mask = texture.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2Array),
                ..Default::default()
            });
            let look = self.look.as_ref().expect("a prepared crowd");
            let pages = self.pictures.as_ref().expect("a prepared crowd");
            let mut entries: Vec<_> = self
                .tables
                .as_ref()
                .expect("tables for the prepared crowd")
                .iter()
                .map(|t| t.buffer.as_entire_binding())
                .chain(std::iter::once(BindingResource::TextureView(&mask)))
                .chain(pages.views[1..].iter().map(BindingResource::TextureView))
                .chain([BindingResource::Sampler(&look.sampler)])
                .collect();
            let motion = crate::gpu::group(device, &look.layout, &entries);
            let far_motion = self.far.previous().map(|prev| {
                entries[2] = prev.as_entire_binding();
                crate::gpu::group(device, &look.layout, &entries)
            });
            self.cover = Some(Cover {
                size,
                view,
                motion,
                far_motion,
            });
        }
        &self.cover.as_ref().expect("leaf mask allocated above").view
    }
    fn confirmed<'p>(
        &self,
        pyramid: Option<&'p crate::occlusion::Pyramid>,
    ) -> Option<crate::Indirect<'p>> {
        let first = self.first_leaf.load(std::sync::atomic::Ordering::Relaxed);
        // Wrappers that draw directly through opaque or opaque_gbuffer have no
        // candidates in the pyramid, even when terrain is culled.
        pyramid.filter(|_| first != u32::MAX).map(|p| {
            let mut draws = p.confirmed();
            draws.rewind(first);
            draws
        })
    }
    pub(crate) fn edges(
        &self,
        pass: &mut RenderPass<'_>,
        pyramid: Option<&crate::occlusion::Pyramid>,
        motion: bool,
    ) {
        let mut draws = self.confirmed(pyramid);
        let group = if motion {
            &self
                .cover
                .as_ref()
                .expect("leaf light before motion")
                .motion
        } else {
            self.group.as_ref().expect("a prepared crowd")
        };
        let step = usize::from(motion);
        // The far band is behind the regular wood. Give both the same
        // fractional coverage, even where the only background is sky.
        if let Some(look) = &self.look {
            let group = motion
                .then(|| self.cover.as_ref()?.far_motion.as_ref())
                .flatten();
            self.far.draw(
                pass,
                &look.edges[step..=step],
                &self.pages,
                &self.shapes,
                group,
            );
        }
        self.draw_bound(pass, 0, draws.as_mut(), group, false, |l| {
            &l.edges[step..=step]
        });
    }
    pub(crate) fn resolve_far(&mut self, cmd: &mut CommandEncoder, meter: &mut crate::Meter) {
        self.far.issue(cmd, meter);
    }

    fn draw_far(&self, pass: &mut RenderPass<'_>, gbuf: bool) {
        let Some(look) = &self.look else { return };
        let steps: &[_] = if (gbuf && self.filter) || (!gbuf && self.distant_light) {
            // Only the wood needs depth. The far leaves are drawn once
            // against the real background, after the sky.
            if gbuf {
                &look.gbuffer[1..2]
            } else {
                &look.opaque[1..2]
            }
        } else if !gbuf {
            &look.opaque
        } else {
            &look.gbuffer
        };
        self.far.draw(pass, steps, &self.pages, &self.shapes, None);
    }
    pub(crate) fn against_sky(
        &self,
        pass: &mut RenderPass<'_>,
        pyramid: Option<&crate::occlusion::Pyramid>,
    ) {
        if self.distant_light
            && let Some(look) = &self.look
        {
            self.far
                .draw(pass, &look.distant, &self.pages, &self.shapes, None);
            if let Some(group) = &self.group {
                self.draw_bound(
                    pass,
                    0,
                    self.confirmed(pyramid).as_mut(),
                    group,
                    true,
                    |l| &l.distant,
                );
            }
        }
    }
    fn draw(
        &self,
        pass: &mut RenderPass<'_>,
        which: usize,
        indirect: Option<&mut crate::Indirect<'_>>,
        steps: impl Fn(&Pipelines) -> &[(bool, RenderPipeline)],
    ) {
        if let Some(group) = &self.group {
            self.draw_bound(pass, which, indirect, group, false, steps);
        }
    }
    fn draw_bound(
        &self,
        pass: &mut RenderPass<'_>,
        which: usize,
        mut indirect: Option<&mut crate::Indirect<'_>>,
        group: &BindGroup,
        after_sky: bool,
        steps: impl Fn(&Pipelines) -> &[(bool, RenderPipeline)],
    ) {
        let (Some(look), Some(instances)) = (&self.look, &self.instances) else {
            return;
        };
        if self.draws[which].is_empty() {
            return;
        }
        pass.set_bind_group(1, group, &[]);
        pass.set_vertex_buffer(1, instances.buffer.slice(..));
        let mut page = None;
        // The cover and colour of leaves use the same instances.
        let start = indirect.as_ref().map_or(0, |d| d.mark());
        let mut end = None;
        for (step, (cut_out, pipeline)) in steps(look).iter().enumerate() {
            if step == 2
                && let Some(draws) = &mut indirect
            {
                end = Some(draws.mark());
                draws.rewind(start);
            }
            let part = usize::from(*cut_out);
            pass.set_pipeline(pipeline);
            for (key, range) in &self.draws[which] {
                let (level, shape, cut) = unkey(*key);
                let level = &self.shapes[shape].levels[level];
                let count = level.cuts[part][cut];
                if count == 0 {
                    continue;
                }
                // Each cut-out in the confirmed list belongs to just one
                // of the two passes. Keep the indirect cursor over all
                // candidates even when this group goes in the other pass.
                if self.distant_light
                    && which == 0
                    && *cut_out
                    && (self.ready[range.start as usize].more[0] < 0.) != after_sky
                {
                    if let Some(draws) = &mut indirect {
                        draws.rewind(draws.mark() + range.len() as u32);
                    }
                    continue;
                }
                if page != Some(level.page) {
                    page = Some(level.page);
                    let page = &self.pages[level.page];
                    pass.set_vertex_buffer(0, page.corners.slice(..));
                    pass.set_index_buffer(page.indices.slice(..), IndexFormat::Uint32);
                }
                let [corners, indices] = level.first;
                let from = indices + part as u32 * level.cuts[0][CUTS];
                if let Some(draws) = &mut indirect {
                    draws.draw(pass, range.len());
                } else {
                    pass.draw_indexed(from..from + count, corners as i32, range.clone());
                }
            }
        }
        if let (Some(draws), Some(end)) = (indirect, end) {
            draws.rewind(end);
        }
    }
    /// Put copies that hang on joints in the way of rays, each in its true shape.
    fn bend(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        casters: &mut Casters,
        mut hanging: Vec<Hanging>,
    ) {
        let Some(((pipeline, layout), group)) = self
            .look
            .as_ref()
            .and_then(|l| l.bent.as_ref())
            .zip(self.group.as_ref())
        else {
            return;
        };
        hanging.sort_by(|a, b| a.far.total_cmp(&b.far));
        hanging.truncate(BENT);
        // Those that stand still keep their shapes, and the others take what is left.
        let mut had = std::mem::take(&mut self.bent);
        let joints = &self.joints;
        let mut same =
            |one: &dyn Fn(&Bent) -> bool| had.iter().position(one).map(|i| had.swap_remove(i));
        let still: Vec<_> = hanging
            .iter()
            .map(|h| {
                same(&|b| {
                    b.of == h.of
                        && b.copy == h.copy
                        && bytemuck::cast_slice::<_, u8>(&b.joints)
                            == bytemuck::cast_slice::<_, u8>(&joints[h.held.clone()])
                })
            })
            .collect();
        for (
            Hanging {
                of,
                copy,
                held,
                groups,
                crown,
                ..
            },
            still,
        ) in hanging.into_iter().zip(still)
        {
            let layer = &mut self.shapes[of[0]].levels[of[1]];
            let page = &self.pages[layer.page].corners;
            let held = &self.joints[held];
            let moves = still.is_none();
            // The record of a shape for rays knows how tall it is.
            let alike = |b: &Bent| b.of == of && b.copy.offset[3] == copy.offset[3];
            let mut bent = still.or_else(|| same(&alike)).unwrap_or_else(|| {
                let places = gpu.device.create_buffer(&BufferDescriptor {
                    label: Some("Bent copy"),
                    size: 16 * u64::from(layer.corners),
                    usage: gpu.traced(),
                    mapped_at_creation: false,
                });
                let corners = Corners {
                    buffer: &places,
                    stride: 16,
                    first: 0,
                    count: layer.corners,
                };
                let casters = layer.shadows(
                    &self.pages[layer.page],
                    casters,
                    gpu,
                    corners,
                    (Build::Moving, copy.offset[3]),
                );
                Bent {
                    of,
                    copy,
                    joints: Vec::new(),
                    casters,
                    corners: places,
                }
            });
            if moves {
                bent.copy = copy;
                bent.joints.clear();
                bent.joints.extend_from_slice(held);
                let table = gpu.device.create_buffer_init(&util::BufferInitDescriptor {
                    label: Some("Bent copy"),
                    contents: bytemuck::bytes_of(&copy),
                    usage: BufferUsages::UNIFORM,
                });
                let own = crate::gpu::group(
                    &gpu.device,
                    layout,
                    &[
                        page.as_entire_binding(),
                        bent.corners.as_entire_binding(),
                        table.as_entire_binding(),
                    ],
                );
                let mut pass = cmd.begin_compute_pass(&ComputePassDescriptor {
                    label: Some("Bent copies for rays"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, casters.scene(), &[]);
                pass.set_bind_group(1, group, &[]);
                pass.set_bind_group(2, &own, &[]);
                pass.dispatch_workgroups(layer.corners.div_ceil(64), 1, 1);
                drop(pass);
                bent.casters
                    .iter()
                    .flatten()
                    .for_each(|part| casters.again(part));
            }
            put(casters, &bent.casters, &Affine3A::IDENTITY, groups, crown);
            self.bent.push(bent);
        }
    }
    /// Forget previous-frame transforms after a world reset.
    pub fn reset(&mut self) {
        self.prev_copies.clear();
        self.prev_pieces.clear();
        self.next_pieces.clear();
        self.next_copies.clear();
        self.prev_joints.clear();
        self.far.reset();
    }
    /// Sort what one pass sees and note its draws. `sees` says how many metres a
    /// pixel covers on a ball, or nothing for one that is out of view. It may ask
    /// for the place on the core in the ball that is nearest to another.
    fn gather(
        &mut self,
        which: usize,
        anchor: Location,
        wants_targets: bool,
        sees: impl Fn(Vec3, f32, &dyn Fn(Vec3) -> Vec3) -> Option<f32>,
    ) {
        let mut bins = std::mem::take(&mut self.bins);
        let mut prev_bins = std::mem::take(&mut self.prev_bins);
        // Where each was before is only asked by what mixes pictures over time.
        let emit_prev = which == 0 && wants_targets;
        if which == 0 {
            self.next_copies.clear();
            self.next_pieces.clear();
            self.prev_shoot_slots.clear();
        }
        let mut used = vec![];
        let mut first = 0;
        let jointed_only = which == CASCADES + 1;
        // No copy of any shape goes farther from its foot, not even a fallen one.
        let reach = self
            .shapes
            .iter()
            .map(|s| s.radius + s.middle + s.high)
            .fold(0., f32::max);
        for plot in &self.plots {
            let joints = first;
            first += plot.joints.len() as u32;
            if jointed_only && plot.joints.is_empty() {
                continue;
            }
            let from = plot.at.relative_to(anchor);
            if !from.iter().all(|v| v.abs() < FAR) {
                continue;
            }
            let from = Vec3::from(from.map(|v| v as f32));
            let (middle, around) = plot.feet;
            if sees(from + middle, around + reach * plot.size, &|_| {
                from + middle
            })
            .is_none()
            {
                continue;
            }
            for (number, copy) in plot.copies.iter().enumerate() {
                if jointed_only && copy.joints.is_empty() {
                    continue;
                }
                let shape = &self.shapes[copy.shape];
                let [across, up] = copy.size;
                let foot = from + Vec3::from(copy.at);
                let radius = shape.radius * across.max(up);
                let ball = if copy.joints.is_empty() {
                    let [x, z] = copy.bend;
                    (
                        foot + shape.middle * up * Vec3::Y,
                        radius + 0.5 * x.hypot(z),
                    )
                } else {
                    // One that hangs on joints may have fallen any way.
                    (foot, radius + shape.middle * up + shape.high * up)
                };
                let joints_here =
                    &plot.joints[copy.joints.start as usize..copy.joints.end as usize];
                // What fell or bends lies elsewhere than what stands on its foot.
                let core = |to: Vec3| {
                    let held = joints_here.iter().map(|j| {
                        let low = foot + Vec3::from(j.at);
                        nearest(
                            to,
                            [
                                low,
                                low + Quat::from_array(j.turn) * Vec3::Y * (j.span[1] - j.span[0]),
                            ],
                        )
                    });
                    let top = Vec3::new(copy.bend[0], shape.high * up, copy.bend[1]);
                    let upright = || nearest(to, [foot, foot + top]);
                    held.min_by(|a, b| a.distance_squared(to).total_cmp(&b.distance_squared(to)))
                        .unwrap_or_else(upright)
                };
                let Some(pixel) = sees(ball.0, ball.1, &core) else {
                    continue;
                };
                if across.min(up) <= 0. {
                    continue;
                }
                // A crown's apparent width depends on its horizontal
                // stretch. Use the same filter for a long trunk as for a short one.
                let ridge = pixel >= 0.13 * across;
                let pixel = pixel / across.max(up);
                for (level, keep, grows) in shape.levels(pixel) {
                    let cut = (keep * (1. + SOFT) * CUTS as f32).ceil().min(CUTS as f32) as usize;
                    // Coarse ones have few triangles, and share a draw instead.
                    let cut = if level == 0 {
                        cut.next_multiple_of(2)
                    } else {
                        cut.next_multiple_of(CUTS / 2)
                    };
                    let high = shape.high * up;
                    // A ridge can still be in the regular forest. Once
                    // a pixel spans a whole spray, use the same coverage
                    // as the far band. Cuts are even, so the preceding
                    // slot is free for those copies of the same shape.
                    let distant = which == 0
                        && ridge
                        && cut > 0
                        && copy.joints.is_empty()
                        && shape.levels[level].crowned;
                    let place =
                        (LEVELS * copy.shape + level) * (CUTS + 1) + cut - usize::from(distant);
                    if bins.len() <= place {
                        bins.resize_with(place + 1, Vec::new);
                    }
                    if emit_prev && prev_bins.len() <= place {
                        prev_bins.resize_with(place + 1, Vec::new);
                    }
                    if bins[place].is_empty() {
                        used.push((key(level, copy.shape, cut), place));
                    }
                    let blades = if which == 0
                        && level == 0
                        && self.shoot_pixel > 0.
                        && !shape.shoots.is_empty()
                    {
                        let share = 1. - smooth(0.8, 1.2, pixel / self.shoot_pixel);
                        // The last packed rank may round to one.
                        if share == 1. {
                            1. + f32::EPSILON
                        } else {
                            share
                        }
                    } else {
                        0.
                    };
                    let mut pose = ShootPose::zeroed();
                    pose.foot[3] = -blades;
                    let inst = Instance {
                        turn: copy.turn,
                        offset: foot.extend(up).to_array(),
                        show: [across, keep, grows, copy.laden],
                        sway: [copy.bend[0], copy.bend[1], 1. / high, copy.bows],
                        more: [
                            if distant {
                                -1.
                            } else {
                                (joints + copy.joints.start) as f32
                            },
                            copy.joints.len() as f32,
                            copy.tint,
                            copy.sky,
                        ],
                        breeze: copy.breeze,
                        shoot: pose,
                    };
                    let mut copy_key_for_shoots = None;
                    if emit_prev {
                        let foot_world = plot.at.translated(copy.at.map(f64::from));
                        let k = (
                            key(level, copy.shape, cut),
                            copy_key(shape.levels.len(), foot_world, copy.size, joints_here),
                        );
                        let mut was = self
                            .prev_copies
                            .get(&k)
                            .copied()
                            .flatten()
                            .map(|p| p.instance);
                        if let Some(tree) = plot.tree
                            && (number == 0 || joints_here.first().is_some_and(|j| j.branches_only))
                        {
                            if number == 0 {
                                self.next_pieces.push(Piece {
                                    tree: tree.id,
                                    span: tree.span,
                                    at: inst,
                                });
                            }
                            if was.is_none() {
                                was = self.before_cut(tree, copy.size);
                            }
                        }
                        let mut prev = was.map(|p| PrevInstance {
                            turn: p.turn,
                            offset: p.offset,
                            show: p.show,
                            sway: p.sway,
                            more: p.more,
                            breeze: [p.breeze[0], p.breeze[1], 1., -p.shoot.foot[3]],
                        });
                        // Two equal copies on the same foot have no unambiguous
                        // match. Neither may take the other's motion.
                        let entry = self.next_copies.entry(k);
                        match entry {
                            std::collections::hash_map::Entry::Vacant(slot) => {
                                let shoot_start = self.prev_shoot_slots.len();
                                slot.insert(Some(PrevCopy {
                                    bin_index: prev_bins[place].len(),
                                    shoot_start,
                                    shoot_end: shoot_start,
                                    instance: inst,
                                }));
                                copy_key_for_shoots = Some(k);
                            }
                            std::collections::hash_map::Entry::Occupied(mut slot) => {
                                if let Some(other) = slot.get_mut().take() {
                                    prev_bins[place][other.bin_index] = PrevInstance::zeroed();
                                    for &(sbin, sidx) in
                                        &self.prev_shoot_slots[other.shoot_start..other.shoot_end]
                                    {
                                        prev_bins[sbin][sidx] = PrevInstance::zeroed();
                                    }
                                }
                                prev = None;
                            }
                        }
                        prev_bins[place].push(prev.unwrap_or_else(PrevInstance::zeroed));
                    }
                    bins[place].push(inst);
                    if blades > 0. {
                        // A shoot inherits the tree's current and previous pose,
                        // including joints, wind and the height of the stem.
                        let previous =
                            emit_prev.then(|| prev_bins[place][prev_bins[place].len() - 1]);
                        for shoot in &shape.shoots {
                            if shoot.rank >= blades {
                                continue;
                            }
                            let bin = LEVELS * shoot.shape * (CUTS + 1) + CUTS;
                            if bins.len() <= bin {
                                bins.resize_with(bin + 1, Vec::new);
                            }
                            if bins[bin].is_empty() {
                                used.push((key(0, shoot.shape, CUTS), bin));
                            }
                            let mut child = inst;
                            child.shoot = ShootPose {
                                foot: Vec3::from(shoot.at).extend(shoot.scale).to_array(),
                                turn: shoot.turn,
                                limb: [shoot.hangs, shoot.limb, shoot.open, shoot.rank],
                            };
                            bins[bin].push(child);
                            if let Some(prev) = previous {
                                if prev_bins.len() <= bin {
                                    prev_bins.resize_with(bin + 1, Vec::new);
                                }
                                let sidx = prev_bins[bin].len();
                                prev_bins[bin].push(prev);
                                if copy_key_for_shoots.is_some() {
                                    self.prev_shoot_slots.push((bin, sidx));
                                }
                            }
                        }
                        if let Some(k) = copy_key_for_shoots
                            && let Some(Some(entry)) = self.next_copies.get_mut(&k)
                        {
                            entry.shoot_end = self.prev_shoot_slots.len();
                        }
                    }
                }
            }
        }
        let draws = &mut self.draws[which];
        draws.clear();
        used.sort_unstable();
        for (key, place) in used {
            let start = self.ready.len() as u32;
            self.ready.append(&mut bins[place]);
            if emit_prev {
                self.prev_ready.append(&mut prev_bins[place]);
            }
            draws.push((key, start..self.ready.len() as u32));
        }
        self.bins = bins;
        self.prev_bins = prev_bins;
    }
}
/// Level, shape and cut.
fn key(level: usize, shape: usize, cut: usize) -> u32 {
    (level as u32) << 28 | (shape as u32) << 8 | cut as u32
}
fn unkey(key: u32) -> (usize, usize, usize) {
    (
        (key >> 28) as usize,
        (key >> 8 & 0xf_ffff) as usize,
        (key & 255) as usize,
    )
}

/// A copy in the way of rays.
fn put(
    casters: &mut Casters,
    [solid, leafy]: &[Option<Caster>; 2],
    at: &Affine3A,
    groups: Range<u32>,
    crown: bool,
) {
    if let Some(solid) = solid {
        casters.share(solid, at, groups);
    }
    if let Some(leafy) = leafy.as_ref().filter(|_| crown) {
        casters.crown(leafy, at);
    }
}

fn ready(level: &Level, plant: bool, rays: bool) -> Ready {
    // What rays towards the sun find. The maps of crowns have the rest.
    let solid = |c: &Corner| c.core || !plant && !c.lies;
    // Which of the two sets casts shadows. Snow is absent and only half
    // of the cutout cards block the sun. See caster.wgsl.
    let shadow = |c: &Corner| -> u32 {
        if !rays || c.lies {
            0
        } else if c.cut && c.tone >= 0.5 {
            // The sun pass uses the sparse set. Indirect rays test all cards.
            3
        } else if solid(c) {
            1
        } else {
            2
        }
    };
    let part = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let pack = |c: &Corner| {
        let n = Vec3::from(c.normal).normalize_or(Vec3::Y);
        let snorm = |v: f32| (v * 127.).round() as i8;
        let [x, y, z] = c.arm;
        Packed {
            position: c.position,
            arm: [x, y, z, c.rank].map(f16::from_f32),
            normal: [
                snorm(n.x),
                snorm(n.y),
                snorm(n.z),
                if c.grows { 127 } else { 0 },
            ],
            uv: c.uv,
            hangs: c.hangs,
            dice: [c.flutter, c.limb, c.tone, c.open].map(part),
            kind: u32::from(c.coat)
                | u32::from(c.core) << 8
                | u32::from(c.lies) << 9
                | u32::from(c.cut) << 10
                | u32::from(c.second) << 11
                | u32::from(solid(c)) << 12
                | u32::from(c.firm) << 13
                | shadow(c) << 14,
        }
    };
    let corners: Vec<Packed> = level.corners.iter().map(pack).collect();
    let mut faces: Vec<[u32; 3]> = level.indices.as_chunks::<3>().0.to_vec();
    let rank = |f: &[u32; 3]| level.corners[f[0] as usize].rank;
    let is_cut = |f: &[u32; 3]| level.corners[f[0] as usize].cut;
    faces.sort_by(|a, b| is_cut(a).cmp(&is_cut(b)).then(rank(a).total_cmp(&rank(b))));
    let (solids, cuts) = faces.split_at(faces.partition_point(|f| !is_cut(f)));
    let below = |faces: &[[u32; 3]]| {
        std::array::from_fn(|i| {
            3 * faces.partition_point(|f| rank(f) <= i as f32 / CUTS as f32) as u32
        })
    };
    let mut counts = [0; 3];
    for face in &faces {
        let part = corners[face[0] as usize].kind >> 14;
        if part != 0 {
            counts[part as usize - 1] += 3;
        }
    }
    Ready {
        cuts: [below(solids), below(cuts)],
        until: level.until,
        whole: level.whole,
        least: level.least,
        faces: counts,
        crowned: level.corners.iter().any(|c| !solid(c)),
        corners,
        triangles: faces,
    }
}
fn layer(gpu: &Gpu, pages: &mut Vec<Page>, level: Ready) -> Layer {
    write_layer(gpu, pages, level, None)
}
fn write_layer(gpu: &Gpu, pages: &mut Vec<Page>, level: Ready, old: Option<&Layer>) -> Layer {
    let Ready {
        corners,
        triangles,
        cuts,
        until,
        whole,
        least,
        faces,
        crowned,
    } = level;
    let more = [corners.len() as u64, 3 * triangles.len() as u64];
    let fits = |l: &&Layer| more[0] <= l.room[0] && more[1] <= l.room[1];
    let (page, [corner, index], room) = if let Some(l) = old.filter(fits) {
        (l.page, l.first.map(u64::from), l.room)
    } else {
        // When a kerf grows through more triangles, make room for the
        // following ones as well. Ordinary immutable shapes stay packed.
        let room = old.map_or(more, |l| {
            [0, 1].map(|i| l.room[i].max(more[i].next_power_of_two()))
        });
        if let Some(l) = old {
            pages[l.page].give(l);
        }
        let (page, first) = pages
            .iter_mut()
            .enumerate()
            .find_map(|(i, p)| p.reserve(room).map(|at| (i, at)))
            .unwrap_or_else(|| {
                let base = Page::ROOM >> 4_usize.saturating_sub(pages.len());
                let mut page = Page::new(gpu, [room[0].max(base), room[1].max(3 * base)]);
                let first = page
                    .reserve(room)
                    .expect("a new page holds its first shape");
                pages.push(page);
                (pages.len() - 1, first)
            });
        (page, first, room)
    };
    let place = &pages[page];
    gpu.queue.write_buffer(
        &place.corners,
        corner * size_of::<Packed>() as u64,
        bytemuck::cast_slice(&corners),
    );
    gpu.queue
        .write_buffer(&place.indices, index * 4, bytemuck::cast_slice(&triangles));
    Layer {
        page,
        room,
        first: [corner as u32, index as u32],
        cuts,
        until,
        whole,
        least,
        corners: corners.len() as u32,
        faces,
        crowned,
        casters: None,
    }
}

impl Actors for Crowd {
    fn restyle(&mut self, kit: &Kit<'_>) -> Result<()> {
        let device = &kit.gpu.device;
        let numbers = constants();
        let code = [kit.prelude, &numbers, include_str!("../shaders/crowd.wgsl")].join("\n");
        let module = checked(kit.gpu, "Crowd", || Gpu::shader(device, "Crowd", &[&code]))?;
        let table = |binding| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::VERTEX_FRAGMENT | ShaderStages::COMPUTE,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let picture = |binding| texture_entry(binding, FLOAT, TextureViewDimension::D2Array);
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Coats and joints"),
            entries: &[
                table(0),
                table(1),
                table(2),
                table(3),
                picture(4),
                picture(5),
                picture(6),
                picture(7),
                sampler_entry(8, SamplerBindingType::Filtering),
            ],
        });
        let make = |label,
                    group,
                    vertex,
                    fragment: Option<&str>,
                    targets: &[Option<ColorTargetState>],
                    samples,
                    compare: CompareFunction,
                    bias| {
            Gpu::render_pipeline(
                device,
                &RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&device.create_pipeline_layout(&PipelineLayoutDescriptor {
                        label: Some(label),
                        bind_group_layouts: &[Some(group), Some(&layout)],
                        immediate_size: 0,
                    })),
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some(vertex),
                        buffers: &[
                            Some(VertexBufferLayout {
                                array_stride: size_of::<Packed>() as u64,
                                step_mode: VertexStepMode::Vertex,
                                attributes: &vertex_attr_array![0=>Float32x3,1=>Float16x4,2=>Snorm8x4,3=>Float32x2,4=>Float32,5=>Unorm8x4,6=>Uint32],
                            }),
                            Some(VertexBufferLayout {
                                array_stride: size_of::<Instance>() as u64,
                                step_mode: VertexStepMode::Instance,
                                attributes: &vertex_attr_array![7=>Float32x4,8=>Float32x4,9=>Float32x4,10=>Float32x4,11=>Float32x4,12=>Float32x2,13=>Float32x4,14=>Float32x4,15=>Float32x4],
                            }),
                        ],
                        compilation_options: Default::default(),
                    },
                    primitive: PrimitiveState::default(),
                    depth_stencil: Some(DepthStencilState {
                        format: DEPTH,
                        // What is there already keeps its place.
                        depth_write_enabled: Some(!matches!(
                            compare,
                            CompareFunction::Equal | CompareFunction::Greater
                        )),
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
                        targets,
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
        use CompareFunction::{Equal, GreaterEqual, LessEqual};
        let shades = |whole, cut| {
            [
                (false, "Shadows of a crowd", whole, None),
                (true, "Shade of leaves", cut, Some("crowd_shade_fs")),
            ]
            .map(|(cut_out, label, vertex, fragment)| {
                let of = kit.cascade;
                let made = make(label, of, vertex, fragment, &[], 1, LessEqual, raised);
                (cut_out, made)
            })
        };
        let light = [Some(ColorTargetState {
            format: HDR,
            blend: None,
            write_mask: ColorWrites::ALL,
        })];
        let shown =
            |vertex, fragments: [&str; 3], targets: &[Option<ColorTargetState>], samples| {
                let dark: Vec<_> = targets
                    .iter()
                    .map(|target| {
                        target.clone().map(|target| ColorTargetState {
                            write_mask: ColorWrites::empty(),
                            ..target
                        })
                    })
                    .collect();
                let [cover, whole, leaves] = fragments;
                [
                    (true, "Cover of leaves", cover, &dark[..], GreaterEqual),
                    (false, "Crowd", whole, targets, GreaterEqual),
                    (true, "Leaves of a crowd", leaves, targets, Equal),
                ]
                .map(|(cut_out, label, fragment, targets, compare)| {
                    let (of, flat) = (kit.scene, DepthBiasState::default());
                    let fragment = Some(fragment);
                    let made = make(label, of, vertex, fragment, targets, samples, compare, flat);
                    (cut_out, made)
                })
            };
        self.look = Some(checked(kit.gpu, "Crowd", || Pipelines {
            opaque: shown(
                "crowd_vs",
                ["crowd_cover_fs", "crowd_fs", "crowd_cut_fs"],
                &light,
                SAMPLES,
            ),
            distant: [(
                true,
                make(
                    "Distant leaves",
                    kit.scene,
                    "crowd_vs",
                    Some("crowd_distant_fs"),
                    &[Some(ColorTargetState {
                        format: HDR,
                        blend: Some(BlendState::ALPHA_BLENDING),
                        write_mask: ColorWrites::COLOR,
                    })],
                    SAMPLES,
                    CompareFunction::Greater,
                    DepthBiasState::default(),
                ),
            )],
            gbuffer: shown(
                "crowd_gbuf_vs",
                ["crowd_cover_gbuf_fs", "crowd_gbuf_fs", "crowd_cut_gbuf_fs"],
                &GBUFFER_TARGETS,
                1,
            ),
            solid: shown(
                "crowd_gbuf_vs",
                ["crowd_solid_fs", "crowd_gbuf_fs", "crowd_solid_gbuf_fs"],
                &GBUFFER_TARGETS,
                1,
            ),
            edges: [
                ("Leaf light", "crowd_edge_fs", CompareFunction::Greater),
                ("Leaf motion", "crowd_edge_gbuf_fs", GreaterEqual),
            ]
            .map(|(label, entry, compare)| {
                let mut motion = GBUFFER_TARGETS;
                motion[0].as_mut().expect("the lit target").write_mask = ColorWrites::empty();
                let light = [
                    Some(ColorTargetState {
                        format: HDR,
                        // Alpha also carries the brush and light reserved for rays.
                        write_mask: ColorWrites::COLOR,
                        blend: Some(BlendState::ALPHA_BLENDING),
                    }),
                    Some(ColorTargetState {
                        format: TextureFormat::R8Unorm,
                        write_mask: ColorWrites::RED,
                        blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    }),
                ];
                let targets = if compare == CompareFunction::Greater {
                    &light[..]
                } else {
                    &motion[..]
                };
                (
                    true,
                    make(
                        label,
                        kit.scene,
                        "crowd_gbuf_vs",
                        Some(entry),
                        targets,
                        1,
                        compare,
                        DepthBiasState::default(),
                    ),
                )
            }),
            shadow: shades("crowd_shadow", "crowd_shadow_cut"),
            crowns: kit
                .rays
                .then(|| shades("crowd_crown_shadow", "crowd_crown_shadow_cut")),
            layout: layout.clone(),
            sampler: crate::pack::sampler(device),
            bent: kit.rays.then(|| {
                let entry = |binding, ty| BindGroupLayoutEntry {
                    binding,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::Buffer {
                        ty,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                };
                let own = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
                    label: Some("Bent copy"),
                    entries: &[
                        entry(0, BufferBindingType::Storage { read_only: true }),
                        entry(1, BufferBindingType::Storage { read_only: false }),
                        entry(2, BufferBindingType::Uniform),
                    ],
                });
                (
                    crate::gpu::compute(
                        device,
                        &module,
                        "Bent copies for rays",
                        "crowd_bent_cs",
                        &[Some(kit.scene), Some(&layout), Some(&own)],
                    ),
                    own,
                )
            }),
        })?);
        if !kit.rays {
            self.path = false;
            self.bent = Vec::new();
            for layer in self.shapes.iter_mut().flat_map(|s| &mut s.levels) {
                layer.casters = None;
            }
        }
        if !self.far.has_pipelines()
            && device
                .features()
                .contains(Features::INDIRECT_FIRST_INSTANCE)
        {
            self.far.set_pipelines(Some(far::FarPipelines::new(device)));
        }
        self.group = None;
        self.far.invalidate_draw_group();
        Ok(())
    }

    fn prepare(&mut self, gpu: &Gpu, scene: &Scene<'_>) {
        let lens = scene.lens;
        self.filter = false;
        self.distant_light = false;
        *self.first_leaf.get_mut() = u32::MAX;
        if scene.settings.picture.upscale == crate::Upscale::Off || scene.settings.view != 0 {
            self.cover = None;
        }
        let wants_targets = scene.settings.wants_targets();
        self.ready.clear();
        self.prev_ready.clear();
        self.draws.iter_mut().for_each(Vec::clear);
        self.joints.clear();
        let held = |j: &Joint| {
            let mut press = j.press.map(|p| Vec3::from(p).extend(0.).to_array());
            press[0][3] = j.leaves.clamp(0., 1.);
            press[1][3] = f32::from(j.branches_only);
            Held {
                at: Vec3::from(j.at).extend(j.span[0]).to_array(),
                turn: j.turn,
                more: [j.span[1], j.keeps, j.reach, j.turned],
                bow: [j.bow[0][0], j.bow[0][1], j.bow[1][0], j.bow[1][1]],
                press,
            }
        };
        self.joints
            .extend(self.plots.iter().flat_map(|p| &p.joints).map(held));
        let sides = sides(lens);
        let coarser = coarser(scene);
        self.shoot_pixel = match scene.settings.picture.woods.needles {
            Needles::Off => 0.,
            Needles::Normal => 0.006,
            Needles::Far => 0.010,
        };
        self.gather(0, lens.anchor, wants_targets, |middle, radius, core| {
            if sides
                .iter()
                .any(|p| p.truncate().dot(middle) + p.w < -radius)
            {
                return None;
            }
            let pixel = lens.pixel_at(core(lens.eye).distance(lens.eye).max(0.1));
            Some(coarser * pixel)
        });
        // Room for everything that `light` adds is made there.
        let tables = self.tables.get_or_insert_with(|| {
            [
                "Coats",
                "Joints",
                "Previous crowd instances",
                "Previous crowd joints",
            ]
            .map(|label| Stream::new(&gpu.device, label, BufferUsages::STORAGE))
        });
        let contents: [&[u8]; 4] = [
            bytemuck::cast_slice(&self.coats),
            bytemuck::cast_slice(&self.joints),
            bytemuck::cast_slice(&self.prev_ready),
            bytemuck::cast_slice(&self.prev_joints),
        ];
        let mut grew = false;
        for (i, (table, bytes)) in tables.iter_mut().zip(contents).enumerate() {
            // Coats stay as they are until a new one comes.
            if i > 0 || self.group.is_none() {
                grew |= table.reserve(&gpu.device, bytes.len());
                table.write(gpu, bytes);
            }
        }
        if (grew || self.group.is_none())
            && let Some(look) = &self.look
        {
            let pictures = self.pictures.get_or_insert_with(|| Pictures::blank(gpu));
            let entries: Vec<_> = tables
                .iter()
                .map(|t| t.buffer.as_entire_binding())
                .chain(pictures.views.iter().map(BindingResource::TextureView))
                .chain([BindingResource::Sampler(&look.sampler)])
                .collect();
            self.group = Some(crate::gpu::group(&gpu.device, &look.layout, &entries));
            self.cover = None;
            self.far.invalidate_draw_group();
        }
        self.far.prepare(
            gpu,
            scene,
            &self.shapes,
            self.tables.as_ref(),
            self.pictures.as_ref(),
            self.look.as_ref(),
        );
    }

    fn finish_picture(&mut self, _: &mut CommandEncoder) {
        std::mem::swap(&mut self.prev_copies, &mut self.next_copies);
        self.next_pieces.sort_by_key(|p| p.tree);
        std::mem::swap(&mut self.prev_pieces, &mut self.next_pieces);
        std::mem::swap(&mut self.prev_joints, &mut self.joints);
        self.far.finish_picture();
    }

    fn light(&mut self, gpu: &Gpu, scene: &Scene<'_>, maps: &[Mat4; CASCADES]) {
        let sides = sides(scene.lens);
        let down = maps[0].row(2).truncate().normalize();
        self.down = down;
        for (i, map) in maps.iter().enumerate() {
            // Texels in one metre. A shadow close by shows larger than they are, so
            // its shapes have to be finer, and a far one may be coarser.
            let scale = map.row(0).truncate().length();
            let texel = coarser(scene) * [0.6, 1., 2., 2.][i] * 2. / (scale * SHADOW_SIZE as f32);
            let deep = map.row(2).truncate().length();
            self.gather(i + 1, scene.lens.anchor, false, |middle, radius, _| {
                if unseen(&sides, down, middle, radius, 0.) {
                    return None;
                }
                let at = map.transform_point3(middle);
                let edge = 1. + radius * scale;
                // Too small for this map, or so far towards the sun that a wider one has it.
                (at.x.abs() < edge && at.y.abs() < edge && at.z > -radius * deep && radius > texel)
                    .then_some(texel)
            });
        }
        let eye = scene.lens.eye;
        self.gather(
            CASCADES + 1,
            scene.lens.anchor,
            false,
            |middle, radius, _| {
                let flat = (middle.x - eye.x).hypot(middle.z - eye.z);
                (flat < f32::from(160_u16) + radius).then_some(0.1)
            },
        );
        let ready = self.instances.get_or_insert_with(|| {
            Stream::new(&gpu.device, "Places of a crowd", BufferUsages::VERTEX)
        });
        ready.write(gpu, bytemuck::cast_slice(&self.ready));
    }

    fn cast(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        scene: &Scene<'_>,
        casters: &mut Casters,
    ) {
        if self.path != casters.path {
            self.path = casters.path;
            self.bent.clear();
            for layer in self.shapes.iter_mut().flat_map(|s| &mut s.levels) {
                layer.casters = None;
            }
        }
        if casters.path
            && let (Some(tables), Some(pictures)) = (&self.tables, &self.pictures)
        {
            casters.foliage(&gpu.device, &tables[0].buffer, &pictures.rays);
        }
        // The raster pass already shades distant leaves and their sun shadows.
        let radius_of_light = if casters.path {
            scene.settings.picture.woods.bounce as f32
        } else {
            REACH
        };
        let reach_of_mirrors = if casters.path {
            (scene.settings.picture.woods.far as f32).min(f32::from(GLASS_WOOD_M))
        } else {
            radius_of_light
        };
        let mut line = vec![Treeline::default(); if casters.path { BEARINGS } else { 0 }];
        let (lens, down) = (scene.lens, self.down);
        let mut hanging = Vec::new();
        let mut first_joint = 0;
        let sides = sides(lens);
        let reach = self
            .shapes
            .iter()
            .map(|s| s.radius + s.middle + s.high)
            .fold(0., f32::max);
        for plot in &self.plots {
            let joints = first_joint;
            first_joint += plot.joints.len();
            let from = plot.at.relative_to(lens.anchor);
            if !from.iter().all(|v| v.abs() < FAR) {
                continue;
            }
            let from = Vec3::from(from.map(|v| v as f32));
            let (middle, around) = (from + plot.feet.0, plot.feet.1 + reach * plot.size);
            let ends = middle + falls(down, around);
            let distance = nearest(lens.eye, [middle, ends]).distance(lens.eye);
            let lights = distance <= radius_of_light + around
                && !unseen(&sides, down, middle, around, BESIDE);
            if !lights && (!casters.path || distance > reach_of_mirrors + around) {
                continue;
            }
            for copy in &plot.copies {
                if !valid_scale(copy.size) {
                    continue;
                }
                let [across, up] = copy.size;
                let shape = &mut self.shapes[copy.shape];
                let size = across.max(up);
                let foot = from + Vec3::from(copy.at);
                // It may have fallen any way.
                let radius =
                    (shape.middle + shape.radius) * size + copy.bend[0].hypot(copy.bend[1]);
                let end = foot + falls(down, radius);
                let delta = foot - lens.eye;
                let range = delta.length();
                // Only a tree admitted by the lighting pass may spend a
                // shared upload slot, even just behind the observer.
                if !lights
                    || (casters.path && range > radius_of_light + radius)
                    || unseen(&sides, down, foot, radius, BESIDE)
                    || nearest(lens.eye, [foot, end]).distance(lens.eye) > radius_of_light + radius
                {
                    if casters.path && copy.joints.is_empty() && range <= reach_of_mirrors + radius
                    {
                        let extent = range.max(0.001);
                        line[Treeline::bearing(delta)].see(TreeInGlass {
                            tree: copy,
                            foot,
                            range,
                            rise: (delta.y + shape.high * up) / extent,
                            span: shape.radius * size / extent,
                        });
                    }
                    continue;
                }
                if shape.levels.iter().any(|l| l.crowned) {
                    casters.crowned();
                }
                let pixel = lens.pixel_at(range.max(0.1)) / size;
                // Less than a pixel.
                if shape.radius < pixel {
                    continue;
                }
                let at = whole(copy, foot, shape.high);
                // Two levels at once would hide twice as much of the sky.
                let most = shape
                    .shares(pixel)
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|s| s.0);
                let mut begun = 0;
                for (level, _, ends) in shape.shares(pixel) {
                    let ends = (ends * GROUPS as f32).round() as u32;
                    if ends == begun {
                        continue;
                    }
                    let groups = begun..ends;
                    begun = ends;
                    let crown = most == Some(level);
                    let layer = &mut shape.levels[level];
                    if layer.faces == [0; 3] {
                        continue;
                    }
                    if !copy.joints.is_empty() {
                        let held =
                            joints + copy.joints.start as usize..joints + copy.joints.end as usize;
                        let bent = BentCopy {
                            turn: copy.turn,
                            offset: foot.extend(up).to_array(),
                            show: [across, 1., 1., copy.laden],
                            sway: [
                                copy.bend[0],
                                copy.bend[1],
                                1. / (shape.high * up),
                                copy.bows,
                            ],
                            more: [held.start as f32, held.len() as f32, copy.tint, copy.sky],
                            corners: [layer.first[0], layer.corners, 0, 0],
                        };
                        // A palm packs rib deflections after its stem. The
                        // cache must notice a leaf moving on a still trunk.
                        let ribs =
                            (-plot.joints[copy.joints.start as usize].reach).max(0.) as usize;
                        let held = held.start..held.end + ribs;
                        hanging.push(Hanging {
                            far: foot.distance_squared(lens.eye),
                            of: [copy.shape, level],
                            copy: bent,
                            held,
                            groups,
                            crown,
                        });
                        continue;
                    }
                    if let Some(parts) =
                        layer.standing(&self.pages[layer.page], casters, gpu, Build::Still)
                    {
                        put(casters, parts, &at, groups, crown);
                    }
                }
            }
        }
        for tree in line.into_iter().flat_map(Treeline::visible) {
            let shape = &mut self.shapes[tree.tree.shape];
            if let Some(layer) = shape.levels.last_mut()
                && layer.faces != [0; 3]
                && let Some(parts) =
                    layer.standing(&self.pages[layer.page], casters, gpu, Build::Scenery)
            {
                let at = whole(tree.tree, tree.foot, shape.high);
                for part in parts.iter().flatten() {
                    casters.reflected(part, &at);
                }
            }
        }
        self.bend(gpu, cmd, casters, hanging);
    }

    fn candidates(&self, list: &mut crate::Candidates) {
        if self.group.is_none() || self.look.is_none() {
            return;
        }
        for part in [1, 0] {
            for (key, range) in &self.draws[0] {
                let (level, k, cut) = unkey(*key);
                let shape = &self.shapes[k];
                let level = &shape.levels[level];
                let count = level.cuts[part][cut];
                if count == 0 {
                    continue;
                }
                let [base, indices] = level.first;
                let from = indices + part as u32 * level.cuts[0][CUTS];
                for i in range.clone() {
                    let at = &self.ready[i as usize];
                    if let Some(ball) = shape.motion.around(shape, at) {
                        list.push(ball, from..from + count, base as i32, i);
                    } else {
                        list.always(from..from + count, base as i32, i);
                    }
                }
            }
        }
    }
    fn selected(&self, pass: &mut RenderPass<'_>, draws: &mut crate::Indirect<'_>, gbuf: bool) {
        if self.filter || self.distant_light {
            self.first_leaf
                .store(draws.mark(), std::sync::atomic::Ordering::Relaxed);
        }
        self.draw(pass, 0, Some(draws), |l| {
            if !gbuf {
                &l.opaque
            } else if self.filter {
                &l.solid
            } else {
                &l.gbuffer
            }
        });
        // The far band does its own culling and has no second list.
        if !draws.late {
            self.draw_far(pass, gbuf);
        }
    }
    fn counts(&self) -> crate::Visibility {
        let mut count = crate::Visibility::default();
        let [eye, shadow] = self.triangles();
        let [main, maps @ ..] = &self.draws;
        let pieces = |d: &Draw| {
            let (level, k, cut) = unkey(d.0);
            let parts = &self.shapes[k].levels[level].cuts;
            d.1.len() as u64 * parts.iter().filter(|p| p[cut] != 0).count() as u64
        };
        count
            .eye
            .record(true, main.iter().map(pieces).sum(), eye as u64);
        count
            .shadow
            .record(true, maps.iter().flatten().map(pieces).sum(), shadow as u64);
        count
    }
    fn shadow(&self, pass: &mut RenderPass<'_>, cascade: usize) {
        self.draw(pass, cascade + 1, None, |look| &look.shadow);
    }

    fn touch(&self, pass: &mut RenderPass<'_>, _far: bool) {
        self.draw(pass, CASCADES + 1, None, |look| &look.shadow[..1]);
    }

    fn crowns(&self, pass: &mut RenderPass<'_>, cascade: usize) {
        self.draw(pass, cascade + 1, None, |look| {
            look.crowns.as_ref().expect("a pass only with rays")
        });
    }

    fn opaque(&self, pass: &mut RenderPass<'_>) {
        // With a bounce the G-buffer draws the forest. The extra four
        // samples are only read at plain surfaces, never at foliage.
        if !self.path {
            self.draw(pass, 0, None, |look| &look.opaque);
            self.draw_far(pass, false);
        }
    }

    fn opaque_gbuffer(&self, pass: &mut RenderPass<'_>) {
        self.draw(pass, 0, None, |l| {
            if self.filter { &l.solid } else { &l.gbuffer }
        });
        self.draw_far(pass, true);
    }

    fn foliage(&mut self) -> Option<&mut Crowd> {
        Some(self)
    }
}

#[test]
fn tree_motion_uses_the_last_picture_even_across_shadow_views() {
    let (device, _queue) = Device::noop(&DeviceDescriptor::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut crowd = Crowd::default();
    crowd.shapes.push(Shape {
        shoots: Vec::new(),
        levels: vec![Layer {
            page: 0,
            first: [0; 2],
            room: [3; 2],
            cuts: [[3; CUTS + 1]; 2],
            until: 1.,
            whole: 1.,
            least: 1.,
            corners: 3,
            faces: [1, 0, 0],
            crowned: false,
            casters: None,
        }],
        middle: 0.5,
        radius: 1.,
        motion: MotionBounds::default(),
        high: 1.,
    });
    let view = |crowd: &mut Crowd, bend: f32, high: f32| {
        let mut joint = Joint::default();
        joint.span[1] = high;
        joint.press[0][0] = bend;
        let copy = Copy {
            bend: [bend, 0.],
            joints: 0..1,
            ..Copy::default()
        };
        crowd.plots = vec![Arc::new(Plot::new(Location::ZERO, vec![copy], vec![joint]))];
        crowd.ready.clear();
        crowd.prev_ready.clear();
        crowd.gather(0, Location::ZERO, true, |_, _, _| Some(0.01));
        crowd.gather(1, Location::ZERO, false, |_, _, _| Some(0.01));
        let p = crowd.prev_ready[0];
        (p.breeze[2] > 0.).then_some(p.sway[0])
    };
    assert_eq!(view(&mut crowd, 0.1, 1.), None);
    crowd.finish_picture(&mut encoder);
    assert_eq!(view(&mut crowd, 0.2, 1.), Some(0.1));
    assert_eq!(view(&mut crowd, 0.3, 1.), Some(0.1));
    crowd.finish_picture(&mut encoder);
    assert_eq!(view(&mut crowd, 0.3, 1.), Some(0.3));
    crowd.finish_picture(&mut encoder);
    assert_eq!(view(&mut crowd, 0.3, 0.5), None);
    crowd.finish_picture(&mut encoder);
    crowd.reset();
    assert_eq!(view(&mut crowd, 0.3, 0.5), None);

    // A standing tree has no joints. It may become two bodies between
    // pictures, both of which need its actual bend in the wind.
    let stood = Location::new(3., 1., 4.);
    let standing = Copy {
        bend: [0.12, 0.],
        ..Copy::default()
    };
    crowd.plots = vec![Arc::new(Plot::new(stood, vec![standing], vec![]))];
    let picture = |crowd: &mut Crowd| {
        crowd.ready.clear();
        crowd.prev_ready.clear();
        crowd.gather(0, Location::ZERO, true, |_, _, _| Some(0.01));
    };
    picture(&mut crowd);
    crowd.finish_picture(&mut encoder);
    crowd.plots = [[0., 0.4], [0.4, 1.]]
        .map(|span| {
            let copy = Copy {
                joints: 0..1,
                ..Copy::default()
            };
            let joint = Joint {
                span,
                ..Joint::default()
            };
            let foot = stood.translated([0., f64::from(span[0]), 0.]);
            Arc::new(Plot::new(foot, vec![copy], vec![joint]).on_tree(7, 0, span, Some(stood)))
        })
        .into();
    picture(&mut crowd);
    assert_eq!(crowd.prev_ready.len(), 2);
    for p in &crowd.prev_ready {
        assert!(p.breeze[2] > 0.);
        assert_eq!(p.sway[0], 0.12);
        assert_eq!(p.more[1], 0.);
    }
}

#[test]
fn degenerate_tree_scale_produces_finite_transform() {
    for bad in [
        [1., 0.],
        [0., 1.],
        [-1., 2.],
        [1., -2.],
        [f32::NAN, 1.],
        [1., f32::NAN],
        [f32::INFINITY, 1.],
        [1., f32::INFINITY],
    ] {
        assert!(!valid_scale(bad), "expected reject for {bad:?}");
    }
    assert!(valid_scale([0.5, 2.]));

    for (size, high) in [
        ([1., 0.], 4.),
        ([0., 1.], 4.),
        ([1., -2.], 4.),
        ([1., 2.], 0.),
        ([1., 2.], f32::NAN),
    ] {
        let copy = Copy {
            size,
            bend: [0.3, -0.2],
            ..Copy::default()
        };
        let at = whole(&copy, Vec3::new(1., 2., 3.), high);
        assert!(at.is_finite(), "size={size:?} high={high} -> {at:?}");
        let span = high * size[1];
        if span <= 0. || span.is_nan() {
            assert_eq!(at.matrix3.y_axis.x, 0.);
            assert_eq!(at.matrix3.y_axis.z, 0.);
        }
    }

    let copy = Copy {
        size: [1., 2.],
        bend: [0.8, -0.4],
        ..Copy::default()
    };
    let at = whole(&copy, Vec3::new(1., 2., 3.), 4.);
    assert!(at.is_finite());
    assert!((at.matrix3.y_axis.x - 0.2).abs() < 1e-6);
    assert!((at.matrix3.y_axis.z - (-0.1)).abs() < 1e-6);
}

#[test]
fn room_returned_by_a_cut_can_span_old_neighbours() {
    let mut space = Space::default();
    let mut spans = vec![];
    for amount in [3, 11, 4, 18, 5] {
        let slot = space.find(amount, 41).unwrap();
        spans.push((space.take(slot, amount), amount));
    }
    assert_eq!(space.used(), 41);
    for i in [1, 3, 2] {
        let (from, n) = spans[i];
        space.give(from, n);
    }
    assert_eq!(space.used(), 8);
    let i = space.find(33, 41).unwrap();
    assert_eq!(space.take(i, 33), 3);
    assert!(space.find(1, 41).is_none());
    space.give(3, 33);
    space.give(0, 3);
    space.give(36, 5);
    assert!(space.holes.is_empty());
    assert_eq!(space.end, 0);
}
