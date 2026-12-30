//! A read-only, origin-relative view of a pinned world. All construction and
//! page fills belong on workers. A query borrows only immutable packed arrays.
use crate::{Address, BrickId, Feedback, Layout, Side, Version};
use std::collections::BTreeMap;

pub const RAY_WGSL: &str = include_str!("ray.wgsl");
pub const WATER: u16 = 255;
pub(super) const COLUMN: u32 = 32;
pub(super) const UNIFORM: u32 = 64;
/// Four cells to a word, for a volume without fog and with materials below 256.
pub(super) const PACKED: u32 = 128;
pub(super) const MASK_WORDS: usize = 19;

/// Heights are measured from the bottom of this 16-cell cube in cell units.
/// Zero water or a water level below ground means dry.
#[derive(Clone, Copy)]
pub struct ColumnSample {
    pub material: u8,
    pub height: f32,
    pub water: f32,
}

#[derive(Clone, Copy, Default)]
pub struct Voxel {
    /// Zero transmits light. A nonzero material stops the ray.
    pub material: u16,
    /// Extinction in units of 1/256 per metre.
    pub density: u16,
}

#[derive(Clone)]
pub struct RayBrick {
    pub(super) bounds: [u8; 6],
    pub(super) flags: u32,
    pub(super) samples: Vec<u32>,
}

pub(super) fn layout(columns: bool) -> Layout {
    Layout::new([16, 16, if columns { 1 } else { 16 }], 16, 4).expect("fixed brick")
}
impl RayBrick {
    pub fn columns(mut read: impl FnMut(u32, u32) -> ColumnSample) -> Self {
        Self::build(true, |[i, j, _]| {
            let c = read(i, j);
            let level = |v: f32| (v.clamp(0., 16.) * 128.).round() as u32;
            let top = level(c.height);
            let water = level(c.water);
            assert!(top == 0 || c.material != 0);
            u32::from(c.material) | (top << 8) | (water << 20)
        })
    }
    pub fn volume(mut read: impl FnMut([u32; 3]) -> Voxel) -> Self {
        Self::build(false, |at| {
            let v = read(at);
            u32::from(v.material) | (u32::from(v.density) << 16)
        })
    }
    pub(super) fn build(columns: bool, mut read: impl FnMut([u32; 3]) -> u32) -> Self {
        let mut samples = vec![0u32; if columns { 256 } else { 4096 }];
        let mut bounds = [16, 16, 16, 0, 0, 0];
        for h in 0..if columns { 1 } else { 16 } {
            for j in 0..16 {
                for i in 0..16 {
                    let at = [i, j, h];
                    let v = read(at);
                    samples[rank(at, columns)] = v;
                    let top = if columns {
                        ((v >> 20).max((v >> 8) & 4095)).div_ceil(128)
                    } else if v != 0 {
                        h + 1
                    } else {
                        0
                    };
                    if top > 0 {
                        for k in 0..3 {
                            bounds[k] = bounds[k].min(at[k] as u8);
                            bounds[k + 3] = bounds[k + 3].max([i + 1, j + 1, top][k] as u8);
                        }
                    }
                }
            }
        }
        let mut flags = if columns { COLUMN } else { 0 };
        if samples.iter().all(|&x| x == samples[0]) {
            flags |= UNIFORM;
            samples.truncate(1);
        }
        Self {
            bounds,
            flags: flags | 1,
            samples,
        }
    }
    /// One cell of a complete volume, as the reader of [`Self::volume`] gave it.
    pub fn voxel(&self, at: [u32; 3]) -> Voxel {
        assert!(
            self.step() == 1 && self.flags & COLUMN == 0,
            "a complete volume"
        );
        let uniform = self.flags & UNIFORM != 0;
        let v = self.samples[if uniform { 0 } else { rank(at, false) }];
        Voxel {
            material: v as u16,
            density: (v >> 16) as u16,
        }
    }
    pub fn step(&self) -> u32 {
        self.flags & 31
    }
    /// Keep a shorter prefix of this same array. A uniform cube is exact at any width.
    pub fn prefix(mut self, step: u32) -> Self {
        assert!(step.is_power_of_two() && step <= 16 && step >= self.step());
        if self.flags & UNIFORM == 0 {
            self.flags = (self.flags & !31) | step;
            self.samples.truncate(
                layout(self.flags & COLUMN != 0)
                    .band_range(step)
                    .expect("valid stride")
                    .end
                    / 4,
            );
        }
        self
    }
    /// The words that a walk reads for this brick. Cells take a byte where that is enough.
    pub(super) fn write(&self, out: &mut Vec<u32>) {
        let volume = self.flags & (COLUMN | UNIFORM) == 0 && self.step() != 0;
        let packed = volume && self.samples.iter().all(|&v| v < 256);
        out.push((self.flags & !PACKED) | if packed { PACKED } else { 0 });
        if volume {
            out.extend(self.mask());
        }
        if packed {
            out.extend(self.samples.chunks(4).map(|four| {
                (0..)
                    .zip(four)
                    .fold(0, |word, (k, v)| word | (v << (8 * k)))
            }));
        } else {
            out.extend(&self.samples);
        }
    }
    // One bit per possible uniform volume of side 2, 4 or 8. Store no
    // representative samples. The ray always reads the original array.
    fn mask(&self) -> [u32; MASK_WORDS] {
        let mut mask = [0; MASK_WORDS];
        let s = self.step();
        if s == 0 || self.flags & (UNIFORM | COLUMN) != 0 {
            return mask;
        }
        for edge in [2, 4, 8].into_iter().filter(|&e| e > s) {
            let n = 16 / edge;
            for z in 0..n {
                for y in 0..n {
                    for x in 0..n {
                        let p = [x * edge, y * edge, z * edge];
                        let v = self.samples[rank(p, false)];
                        let same = (0..8).all(|b| {
                            let q = std::array::from_fn(|k| p[k] + ((b >> k) & 1) * (edge / 2));
                            self.samples[rank(q, false)] == v
                                && (edge / 2 == s || marked(&mask, q, edge / 2))
                        });
                        if same {
                            let bit = mark(p, edge);
                            mask[bit / 32] |= 1 << (bit % 32);
                        }
                    }
                }
            }
        }
        mask
    }
}
fn mark([x, y, z]: [u32; 3], edge: u32) -> usize {
    let n = 16 / edge;
    (match edge {
        2 => 0,
        4 => 512,
        _ => 576,
    } + x / edge
        + n * (y / edge + n * (z / edge))) as usize
}
fn marked(mask: &[u32], at: [u32; 3], edge: u32) -> bool {
    let bit = mark(at, edge);
    mask[bit / 32] & (1 << (bit % 32)) != 0
}

/// Rank within a single 16-wide Layout block. CPU and WGSL use the same bit order.
const fn ranked(at: [u32; 3], axes: u32) -> u16 {
    let (mut m, mut b) = (0, 0);
    while b < 4 {
        let mut k = 0;
        while k < axes {
            m |= ((at[k as usize] >> b) & 1) << (b * axes + k);
            k += 1;
        }
        b += 1;
    }
    if m == 0 {
        return 0;
    }
    let shift = (m.trailing_zeros() / axes + 1) * axes;
    ((1 << (4 * axes - shift)) + (m >> (shift - axes)) - (m >> shift) - 1) as u16
}
const fn ranks<const CELLS: usize>(axes: u32) -> [u16; CELLS] {
    let mut table = [0; CELLS];
    let mut i = 0;
    while i < CELLS {
        let c = i as u32;
        table[i] = ranked([c % 16, c / 16 % 16, c / 256], axes);
        i += 1;
    }
    table
}
static COLUMN_RANKS: [u16; 256] = ranks(2);
static VOLUME_RANKS: [u16; 4096] = ranks(3);

fn rank([x, y, z]: [u32; 3], column: bool) -> usize {
    let flat = (x + 16 * y) as usize;
    if column {
        COLUMN_RANKS[flat].into()
    } else {
        VOLUME_RANKS[flat + 256 * z as usize].into()
    }
}

pub struct RayScene {
    pub(super) origin: Address,
    pub(super) pitch: f32,
    pub(super) version: Version,
    pub(super) quantity: u16,
    pub(super) bricks: BTreeMap<Address, RayBrick>,
}
#[derive(Default, Debug)]
pub struct Trace {
    pub hit: Option<RayHit>,
    /// Optical depth up to the first opaque sample or range limit.
    pub optical_depth: f32,
    /// Nearest missing or insufficiently detailed brick, even on a miss.
    pub feedback: Option<Feedback>,
    pub nodes: u32,
    pub steps: u32,
}
#[derive(Debug, PartialEq)]
pub struct RayHit {
    pub address: Address,
    pub cell: [u32; 3],
    pub distance: f32,
    /// None when the ray starts inside a solid.
    pub side: Option<Side>,
    pub material: u16,
    pub version: Version,
    pub step: u32,
    pub fine_enough: bool,
}
pub struct RaySnapshot {
    pub version: Version,
    pub(super) pitch: f32,
    pub(super) quantity: u16,
    pub(super) addresses: Vec<Address>,
    pub(super) strides: Vec<u32>,
    pub(super) nodes: Vec<[u32; 8]>,
    pub(super) words: Vec<u32>,
}

impl RayScene {
    pub fn new(origin: Address, pitch: f32, version: Version) -> Self {
        assert!(pitch > 0. && pitch.is_finite());
        Self {
            origin,
            pitch,
            version,
            quantity: 0,
            bricks: BTreeMap::new(),
        }
    }
    pub fn insert(&mut self, address: Address, brick: RayBrick) {
        assert!(
            local(self.origin, address).is_some(),
            "rebase into the same local chart"
        );
        if brick.bounds[3] == 0 {
            self.bricks.remove(&address);
        } else {
            self.bricks.insert(address, brick);
        }
    }
    /// A generator may supply just a bound before a ray asks for this cube.
    /// The first ray reports feedback without accessing the generator.
    pub fn declare(&mut self, address: Address) {
        self.insert(
            address,
            RayBrick {
                bounds: [0, 0, 0, 16, 16, 16],
                flags: 0,
                samples: vec![],
            },
        );
    }
    pub fn snapshot(&self) -> RaySnapshot {
        self.over(None)
    }
    pub(super) fn over(&self, generated: Option<&Self>) -> RaySnapshot {
        let mut view = RaySnapshot {
            version: self.version,
            pitch: self.pitch,
            quantity: self.quantity,
            addresses: vec![],
            strides: vec![],
            nodes: vec![],
            words: vec![self.pitch.to_bits()],
        };
        let fallback = generated.into_iter().flat_map(|g| {
            assert_eq!((g.origin, g.pitch), (self.origin, self.pitch));
            g.bricks
                .iter()
                .filter(|(a, _)| !self.bricks.contains_key(a))
        });
        let mut items = self
            .bricks
            .iter()
            .chain(fallback)
            .filter(|(_, b)| b.bounds[3] != 0)
            .map(|(&a, b)| Leaf {
                item: (a, b),
                at: local(self.origin, a).expect("local chart"),
                bounds: b.bounds,
            })
            .collect::<Vec<_>>();
        if !items.is_empty() {
            let mut nodes = vec![];
            plant(&mut nodes, &mut items, 0, &mut |&(a, b)| {
                let place = [view.addresses.len() as u32, view.words.len() as u32];
                view.addresses.push(a);
                view.strides.push(b.step());
                b.write(&mut view.words);
                place
            });
            view.nodes = nodes;
        }
        view
    }
}

// Integer subtraction must precede conversion even for a site 2^100 cubes away.
pub(super) fn local(o: Address, a: Address) -> Option<[i32; 3]> {
    if o.face() != a.face() || o.level() != a.level() {
        return None;
    }
    let mut offset = [0; 3];
    for (k, c) in offset.iter_mut().enumerate() {
        let d = a.ijh()[k].checked_sub(o.ijh()[k])?;
        if !(-(1 << 19)..1 << 19).contains(&d) {
            return None;
        }
        *c = d as i32 * 16;
    }
    Some(offset)
}
/// A cube in local cells with the bounds of what it holds.
pub(super) struct Leaf<T> {
    pub item: T,
    pub at: [i32; 3],
    pub bounds: [u8; 6],
}

/// Split along integer planes, never across a cube. The two halves cannot
/// overlap, so the direction fixes traversal order even in fog. `place` says
/// which slot and which word belong to a leaf.
pub(super) fn plant<T>(
    nodes: &mut Vec<[u32; 8]>,
    leaves: &mut [Leaf<T>],
    depth: u32,
    place: &mut impl FnMut(&T) -> [u32; 2],
) -> u32 {
    let id = nodes.len() as u32;
    nodes.push([0; 8]);
    let mut lo = [i32::MAX; 3];
    let mut hi = [i32::MIN; 3];
    for leaf in leaves.iter() {
        for k in 0..3 {
            lo[k] = lo[k].min(leaf.at[k] + i32::from(leaf.bounds[k]));
            hi[k] = hi[k].max(leaf.at[k] + i32::from(leaf.bounds[k + 3]));
        }
    }
    let (kind, ptr) = if let [leaf] = leaves {
        let [slot, ptr] = place(&leaf.item);
        (slot + 3, ptr)
    } else {
        assert!(depth < 64, "local chart too deep");
        let axis = (0..3)
            .max_by_key(|&k| (hi[k] - 1).div_euclid(16) - lo[k].div_euclid(16))
            .expect("three axes");
        let pivot = (lo[axis].div_euclid(16) + (hi[axis] - 1).div_euclid(16)).div_euclid(2) * 16;
        let mut split = 0;
        for i in 0..leaves.len() {
            if leaves[i].at[axis] <= pivot {
                leaves.swap(i, split);
                split += 1;
            }
        }
        let (left, right) = leaves.split_at_mut(split);
        plant(nodes, left, depth + 1, place);
        (axis as u32, plant(nodes, right, depth + 1, place))
    };
    let [x, y, z] = lo.map(|x| (x as f32).to_bits());
    let [u, v, w] = hi.map(|x| (x as f32).to_bits());
    nodes[id as usize] = [x, y, z, kind, u, v, w, ptr];
    id
}

impl RaySnapshot {
    pub fn nodes(&self) -> &[[u32; 8]] {
        &self.nodes
    }
    pub fn words(&self) -> &[u32] {
        &self.words
    }
    pub fn input(&self, from: [f32; 3], direction: [f32; 3], width: f32, far: f32) -> [f32; 8] {
        let length = direction.iter().map(|d| d * d).sum::<f32>().sqrt();
        assert!(
            from.iter().all(|v| v.is_finite())
                && length.is_finite()
                && length > 0.
                && width >= 0.
                && width.is_finite()
                && far.is_finite()
                && far >= 0.
        );
        let [x, y, z] = from.map(|v| v / self.pitch);
        // Keep component ratios intact. Normalising each component can turn
        // a shared edge into a tiny, spurious interval.
        let [dx, dy, dz] = direction;
        [
            x,
            y,
            z,
            width * length,
            dx,
            dy,
            dz,
            far / self.pitch / length,
        ]
    }
    pub fn ray(&self, from: [f32; 3], direction: [f32; 3], width: f32, far: f32) -> Trace {
        let input = self.input(from, direction, width, far);
        self.decode(input, self.walk(input))
    }
    pub fn decode(&self, input: [f32; 8], r: [u32; 8]) -> Trace {
        let [id, xyz, material, side, t, fog, want, steps] = r;
        let length = input[4..7].iter().map(|d| d * d).sum::<f32>().sqrt();
        let hit = (id != 0).then(|| {
            let slot = (id - 1) as usize;
            let step = self.strides[slot];
            let t = f32::from_bits(t);
            RayHit {
                address: self.addresses[slot],
                cell: [xyz & 15, (xyz >> 4) & 15, xyz >> 8],
                distance: t * length * self.pitch,
                side: [
                    Side::East,
                    Side::North,
                    Side::West,
                    Side::South,
                    Side::Up,
                    Side::Down,
                ]
                .get(side as usize)
                .copied(),
                material: material as u16,
                version: self.version,
                step,
                fine_enough: step == 1 || step as f32 <= input[3] * t,
            }
        });
        let feedback = (want != 0).then(|| Feedback {
            address: self.addresses[((want >> 5) - 1) as usize],
            brick: BrickId {
                quantity: self.quantity,
                index: 0,
            },
            pixels: 16 / (want & 31),
            known: self.version,
        });
        Trace {
            hit,
            feedback,
            optical_depth: f32::from_bits(fog) * length,
            nodes: steps >> 16,
            steps: steps & 65535,
        }
    }
}

fn face(axis: usize, d: f32) -> u32 {
    if d > 0. {
        [2, 3, 5][axis]
    } else {
        [0, 1, 4][axis]
    }
}

fn slab(r: &[f32; 8], node: [u32; 8]) -> Option<(f32, f32, u32)> {
    let (mut near, mut far, mut side) = (0., r[7], 6);
    for axis in 0..3 {
        let (x, d) = (r[axis], r[axis + 4]);
        let (lo, hi) = (f32::from_bits(node[axis]), f32::from_bits(node[axis + 4]));
        if d == 0. {
            if x < lo || x >= hi {
                return None;
            }
        } else {
            let (a, b) = if d > 0. { (lo, hi) } else { (hi, lo) };
            let enter = (a - x) / d;
            if enter > near || (enter == near && side == 6) {
                near = enter;
                side = face(axis, d);
            }
            far = far.min((b - x) / d);
        }
    }
    (near < far).then_some((near, far, side))
}

// Resolve ties from plane times, without pushing the ray past a thin surface.
fn cell(r: &[f32; 8], base: [f32; 3], t: f32) -> [u32; 3] {
    std::array::from_fn(|k| {
        let (x, d) = (r[k], r[4 + k]);
        let mut i = ((x + d * t - base[k]).floor() as i32).clamp(0, 15);
        if d != 0. {
            let a = (base[k] + i as f32 - x) / d;
            let b = (base[k] + (i + 1) as f32 - x) / d;
            if (d < 0. && t >= a) || (d > 0. && t < a) {
                i -= 1;
            } else if (d < 0. && t < b) || (d > 0. && t >= b) {
                i += 1;
            }
        }
        i.clamp(0, 15) as u32
    })
}

impl RaySnapshot {
    /// Packed shader ABI. Use input() to obtain a local ray.
    pub fn walk(&self, r: [f32; 8]) -> [u32; 8] {
        let mut out = [0; 8];
        let mut stack = [0u32; 64];
        let mut n = 0;
        let mut index = 0;
        if self.nodes.is_empty() {
            return out;
        }
        loop {
            let node = self.nodes[index];
            if out[7] >> 16 < 65535 {
                out[7] += 1 << 16;
            }
            if let Some((mut t, exit, mut side)) = slab(&r, node) {
                let (kind, ptr) = (node[3], node[7] as usize);
                if kind < 3 {
                    let (mut first, mut later) = (index + 1, ptr);
                    if r[4 + kind as usize] < 0. {
                        std::mem::swap(&mut first, &mut later);
                    }
                    stack[n] = later as u32;
                    n += 1;
                    index = first;
                    continue;
                }
                let slot = kind - 2;
                let flags = self.words[ptr];
                let step = flags & 31;
                let column = flags & COLUMN != 0;
                let uniform = flags & UNIFORM != 0;
                let packed = flags & PACKED != 0;
                let mut wanted = 1;
                while wanted < 16 && (2 * wanted) as f32 <= t * r[3] {
                    wanted *= 2;
                }
                if out[6] == 0 && (step == 0 || step > wanted) {
                    out[6] = (slot << 5) | wanted;
                }
                let base = std::array::from_fn(|i| (f32::from_bits(node[i]) / 16.).floor() * 16.);
                while step != 0 && t < exit {
                    if out[7] & 65535 < 65535 {
                        out[7] += 1;
                    }
                    let at = cell(&r, base, t);
                    let mut edge = if uniform { 16 } else { step };
                    let mut data = ptr + 1;
                    if !uniform && !column {
                        for e in [8, 4, 2] {
                            if e > step && marked(&self.words[data..], at, e) {
                                edge = e;
                                break;
                            }
                        }
                        data += MASK_WORDS;
                    }
                    let sample = if uniform {
                        0
                    } else {
                        rank(at.map(|i| i / step * step), column)
                    };
                    let value = if packed {
                        (self.words[data + sample / 4] >> (8 * (sample % 4))) & 255
                    } else {
                        self.words[data + sample]
                    };
                    let (mut end, mut next) = (exit, 6);
                    for k in 0..if column { 2 } else { 3 } {
                        let d = r[4 + k];
                        if d == 0. {
                            continue;
                        }
                        let plane = base[k] + ((at[k] / edge + u32::from(d > 0.)) * edge) as f32;
                        let cross = (plane - r[k]) / d;
                        if cross < end && cross > t {
                            end = cross;
                            next = face(k, d);
                        }
                    }
                    let mut material = value & 65535;
                    if column {
                        let ground = ((value >> 8) & 4095) as f32 / 128.;
                        let water = (value >> 20) as f32 / 128.;
                        let top = ground.max(water);
                        // Subtract the brick origin before resolving thin
                        // layers. Near a surface subtract its height before
                        // adding the small displacement of a grazing ray.
                        let h = r[2] - base[2];
                        let gap = |level: f32, t: f32| {
                            if h.abs() > 32. {
                                (h + r[6] * t) - level
                            } else {
                                (h - level) + r[6] * t
                            }
                        };
                        let within = |level: f32| {
                            level > 0. && (gap(level, t) < 0. || (gap(level, t) == 0. && r[6] < 0.))
                        };
                        material = if within(ground) {
                            value & 255
                        } else if within(water) {
                            u32::from(WATER)
                        } else {
                            0
                        };
                        if material != 0 && side == 6 && gap(top, t) == 0. {
                            side = 4;
                        }
                        if material == 0 && r[6] < 0. && top > 0. {
                            let dt = gap(top, t) / (-r[6]);
                            // Test the ray against the top at the open exit.
                            // Adding dt can round a thin remote layer out of existence.
                            if dt >= 0. && gap(top, end) < 0. {
                                t += dt;
                                side = 4;
                                material = if water > ground {
                                    u32::from(WATER)
                                } else {
                                    value & 255
                                };
                            }
                        }
                    }
                    if material != 0 {
                        // A top belongs to the filled cell immediately below it.
                        // Reprojecting the rounded ray time can move that cell up.
                        // On horizontal ties take the interval entered by the ray.
                        let [x, y, z] = if column && side == 4 {
                            let xy = if edge == 1 { at } else { cell(&r, base, t) };
                            let level = ((value >> 8) & 4095).max(value >> 20);
                            [xy[0], xy[1], (level - 1) / 128]
                        } else {
                            at
                        };
                        out[..5].copy_from_slice(&[
                            slot,
                            x | (y << 4) | (z << 8),
                            material,
                            side,
                            t.to_bits(),
                        ]);
                        return out;
                    }
                    if !column {
                        let depth = f32::from_bits(out[5])
                            + (value >> 16) as f32 * (end - t) * self.pitch / 256.;
                        out[5] = depth.to_bits();
                    }
                    t = end;
                    side = next;
                }
            }
            if n == 0 {
                return out;
            }
            n -= 1;
            index = stack[n] as usize;
        }
    }
}
