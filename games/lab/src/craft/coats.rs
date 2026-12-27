//! What sticks to the crafts: mud, dust, snow and water. Every part that a craft shows wears
//! a coat over all of its surface, and no craft has code for that.
use super::{Card, FLEET, Shape, Shown};
use crate::truck;
use glam::{DQuat, DVec3, Vec3};
use oxel_coat::{Base, Coat, Load, Motion, Patch, Settings, Spot, Surface, shapes::Mesh, touch};
use oxel_coat_render::{Sample, Snapshot};
use oxel_ground::{Domain, Location, Worn, systems::Slot};
use oxel_plants::{
    forest::{Drawn, Held},
    woods,
};
use std::{
    collections::HashMap,
    f64::consts::TAU,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
    thread::{self, JoinHandle},
};

/// A shape with the texture that lies over it.
#[derive(Debug)]
pub struct Cut {
    pub mesh: Mesh,
    pub surface: Arc<Surface>,
    /// Its triangles from here on are glass.
    pub glass: usize,
    base: Base,
    /// The texels on the tread of a wheel.
    tread: Vec<u32>,
    /// Tells shapes apart.
    mark: u64,
}
/// Texels for one shape and for all of a craft, and the least and the greatest width of
/// one, cm.
const TEXELS: [u32; 2] = [40_000, 150_000];
const PITCH: [u32; 2] = [1, 32];
/// The same on the body of the pickup, which one looks at most, and on its wheels.
const BODY: u32 = 2;
const WHEEL: u32 = 4;
/// What is smaller than this wears none, cm²: bolts, and the pieces that springs are drawn from.
const SMALL: u32 = 100;
/// The voids of a tread are as deep as this many mm on the mean of all of it.
const VOIDS: u32 = 5;
/// The tread is what lies at least so far out, as a share of the radius.
const OUT: f32 = 1. - 0.1;
/// Index of the head and left/right hand segments in [`oxel_walker::draw::SEGMENTS`].
pub const PERSON_HEAD: usize = 14;
const PERSON_HANDS: [usize; 2] = [12, 13];
/// Texel pitch in cm for person boots/knees/hands, person clothes, and fallen tree trunks.
const PERSON_FINE: u32 = 2;
const PERSON_CLOTH: u32 = 3;
const TRUNK_PITCH: u32 = 5;
/// Sides around a trunk bark cylinder for tree coats.
const TRUNK_SIDES: usize = 12;

fn mark(shape: &Shape) -> u64 {
    let mut hash = DefaultHasher::new();
    for corner in &shape.corners {
        (
            corner.position.map(f32::to_bits),
            corner.normal.map(f32::to_bits),
        )
            .hash(&mut hash);
    }
    shape.indices.hash(&mut hash);
    (shape.lid, shape.glass, shape.rubber).hash(&mut hash);
    hash.finish()
}
fn place(shape: &Shape, corner: u32) -> Vec3 {
    Vec3::from(shape.corners[corner as usize].position)
}
/// The normal of a triangle by its corners, twice as long as its area in m².
fn across(shape: &Shape, [a, b, c]: [u32; 3]) -> Vec3 {
    let [a, b, c] = [a, b, c].map(|i| place(shape, i));
    (b - a).cross(c - a)
}
/// What of it could wear a coat, m².
fn area(shape: &Shape) -> f64 {
    if shape.lid {
        return 0.;
    }
    let all = shape.indices.as_chunks::<3>().0.iter();
    all.map(|t| 0.5 * f64::from(across(shape, *t).length()))
        .sum()
}
fn metres(cm: u32) -> f64 {
    0.01 * f64::from(cm)
}
impl Cut {
    /// With texels of this width, m.
    fn new(shape: &Shape, pitch: f64) -> Option<Self> {
        if 1e4 * area(shape) < f64::from(SMALL) {
            return None;
        }
        let normal = |i: u32| Vec3::from(shape.corners[i as usize].normal);
        let triangles = shape.indices.as_chunks::<3>().0.iter().map(|&[a, b, c]| {
            // Outside is where its normals look.
            let out: Vec3 = [a, b, c].map(normal).iter().sum();
            if across(shape, [a, b, c]).dot(out) < 0. {
                [a, c, b]
            } else {
                [a, b, c]
            }
        });
        let mesh = Mesh {
            triangles: triangles.collect(),
            corners: shape.corners.iter().map(|c| c.position).collect(),
            normals: shape.corners.iter().map(|c| c.normal).collect(),
        };
        let metal: f32 = shape.corners.iter().map(|c| c.metal).sum();
        let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, pitch));
        let far = |[_, y, z]: [f32; 3]| y.hypot(z);
        let rim = surface.spots.iter().map(|s| far(s.at)).fold(0., f32::max);
        let on_tread = |s: &Spot| {
            let [_, y, z] = s.out;
            s.area > 0. && far(s.at) > OUT * rim && y.hypot(z) > OUT
        };
        let texels = (0..).zip(&surface.spots);
        let tread = texels.filter(|(_, s)| shape.rubber && on_tread(s));
        Some(Self {
            tread: tread.map(|(i, _)| i).collect(),
            surface,
            glass: if shape.glass { 0 } else { mesh.triangles.len() },
            mesh,
            mark: mark(shape),
            base: if shape.glass {
                Base::GLASS
            } else if shape.rubber {
                Base::RUBBER
            } else if metal > 0.5 * shape.corners.len() as f32 {
                Base::STEEL
            } else {
                Base::PAINT
            },
        })
    }
}

/// By place in the list of shapes.
type Cuts = Arc<[Option<Arc<Cut>>]>;
/// Those of the shapes of a card.
fn cuts(craft: usize) -> Cuts {
    let card = &FLEET[craft];
    if card.is_pickup() {
        let body = truck::body().ok();
        let cut = body.and_then(|(body, glass)| {
            Some(Cut {
                glass,
                ..Cut::new(&body, metres(BODY))?
            })
        });
        let wheel = truck::wheel().ok();
        let wheel = wheel.and_then(|w| Cut::new(&w, metres(WHEEL)));
        return Arc::new([cut, wheel].map(|c| c.map(Arc::new)));
    }
    if card.is_person() {
        return person_cuts();
    }
    recut(&(card.shapes)(), &[])
}
/// Bone-local anatomical coat cuts for the default person mesh: rubber boots, cloth
/// knees/shins, hands, torso, arms and head.
fn person_cuts() -> Cuts {
    let Ok(segments) = oxel_walker::draw::segments() else {
        return Arc::new([]);
    };
    segments
        .into_iter()
        .enumerate()
        .map(|(i, seg)| {
            if seg.triangles.is_empty() {
                return None;
            }
            let fine = seg.boot || matches!(i, 2 | 3 | 12 | 13);
            let pitch = metres(if fine { PERSON_FINE } else { PERSON_CLOTH });
            let mesh = Mesh {
                corners: seg.corners,
                normals: seg.normals,
                triangles: seg.triangles,
            };
            let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, pitch));
            let base = if seg.boot { Base::RUBBER } else { Base::CLOTH };
            let glass = mesh.triangles.len();
            Some(Arc::new(Cut {
                mesh,
                surface,
                glass,
                base,
                tread: vec![],
                mark: i as u64 + 1,
            }))
        })
        .collect()
}
/// Bark coat cut for one stiff link of a fallen or moved tree trunk.
fn trunk_cut(drawn: &Drawn, link: &Held) -> Option<Arc<Cut>> {
    let long = link.span[1] - link.span[0];
    if long <= 0.1 {
        return None;
    }
    let mid_r = 0.5 * drawn.tree.diameter(0.5 * (link.span[0] + link.span[1]));
    if mid_r < 0.01 {
        return None;
    }
    let rings = ((long * 2.).ceil() as usize).clamp(2, 16);
    let mut corners = Vec::with_capacity(rings * TRUNK_SIDES);
    let mut normals = Vec::with_capacity(rings * TRUNK_SIDES);
    let mut triangles = Vec::with_capacity((rings - 1) * TRUNK_SIDES * 2);
    for r in 0..rings {
        let t = r as f64 / (rings - 1) as f64;
        let up = t * long;
        let y = link.span[0] + up;
        let rad = (0.5 * drawn.tree.diameter(y)).max(0.01);
        for s in 0..TRUNK_SIDES {
            let (sin, cos) = (TAU * s as f64 / TRUNK_SIDES as f64).sin_cos();
            corners.push([(rad * cos) as f32, up as f32, (rad * sin) as f32]);
            normals.push([cos as f32, 0., sin as f32]);
        }
    }
    for r in 0..rings - 1 {
        let a0 = (r * TRUNK_SIDES) as u32;
        let b0 = ((r + 1) * TRUNK_SIDES) as u32;
        for s in 0..TRUNK_SIDES {
            let s1 = ((s + 1) % TRUNK_SIDES) as u32;
            let s = s as u32;
            triangles.push([a0 + s, b0 + s, b0 + s1]);
            triangles.push([a0 + s, b0 + s1, a0 + s1]);
        }
    }
    let mesh = Mesh {
        corners,
        normals,
        triangles,
    };
    let surface = Arc::new(Surface::new(
        &mesh.corners,
        &mesh.triangles,
        metres(TRUNK_PITCH),
    ));
    let glass = mesh.triangles.len();
    Some(Arc::new(Cut {
        mesh,
        surface,
        glass,
        base: Base::BARK,
        tread: vec![],
        mark: link.span[0].to_bits() ^ link.span[1].to_bits().rotate_left(1),
    }))
}
/// The same for any shapes, with the old ones of those that stay as they are. Two that are
/// alike, such as a lamp that is on and one that is off, have the same.
fn recut(shapes: &[Shape], old: &[Option<Arc<Cut>>]) -> Cuts {
    let mut new: Vec<Option<Arc<Cut>>> = Vec::with_capacity(shapes.len());
    let [one, all] = TEXELS.map(f64::from);
    let [least, most] = PITCH.map(metres);
    // The larger the craft, the coarser, also what is small on it.
    let whole: f64 = shapes.iter().map(area).sum();
    for shape in shapes {
        let pitch = (area(shape) / one).max(whole / all).sqrt();
        let pitch = pitch.clamp(least, most);
        let same = mark(shape);
        let known = old.iter().chain(&new).flatten().find(|c| c.mark == same);
        let cut = known.cloned();
        new.push(cut.or_else(|| Cut::new(shape, pitch).map(Arc::new)));
    }
    new.into()
}

/// The cuts of a craft that has shapes of its own on, and those that are being made for
/// others, each with the number of its shapes.
struct Fitted {
    stamp: Option<u64>,
    cuts: Cuts,
    making: Option<(u64, JoinHandle<Cuts>)>,
}

/// What a tick reports for one part. Only the wardrobe can touch the live coat.
#[derive(Clone, Debug)]
pub struct Coated {
    pub cut: Arc<Cut>,
    /// Stays the same while this part keeps this coat, even as its tiles change.
    pub layer: Arc<()>,
    snapshot: Snapshot,
    load: Load,
    fill: f64,
}
impl Coated {
    /// Mass, first moment and second moments of what sticks to it, plus share of tread voids filled.
    pub fn weigh(&self) -> (Load, f64) {
        (self.load, self.fill)
    }
    fn update(&mut self, coat: &mut Coat) {
        self.snapshot = self.snapshot.next(coat);
        self.load = coat.load();
        let tread = &self.cut.tread;
        self.fill = if tread.is_empty() || self.load.kg <= 0. {
            0.
        } else {
            let deep: f64 = tread.iter().map(|i| f64::from(coat.deep(*i))).sum();
            let voids = 1e-3 * f64::from(VOIDS) * tread.len() as f64;
            (deep / voids.max(1e-9)).min(1.)
        };
    }
    pub fn sample(&self, from: Option<&(Parts, f32)>, part: usize) -> Sample {
        if let Some((parts, t)) = from
            && let Some(Some(old)) = parts.get(part)
            && Arc::ptr_eq(&self.layer, &old.layer)
        {
            return old.snapshot.towards(&self.snapshot, *t);
        }
        self.snapshot.sample()
    }
}

pub type Parts = Arc<[Option<Arc<Coated>>]>;

/// What sticks to one moved or fallen tree trunk link.
#[derive(Clone, Debug)]
pub struct TrunkCoat {
    pub key: (Slot, u64, u64),
    pub at: Location,
    pub turn: [f64; 4],
    pub coated: Arc<Coated>,
    pub from: Option<(Arc<Coated>, f32)>,
}
impl TrunkCoat {
    pub fn sample(&self) -> Sample {
        if let Some((old, t)) = &self.from
            && Arc::ptr_eq(&self.coated.layer, &old.layer)
        {
            return old.snapshot.towards(&self.coated.snapshot, *t);
        }
        self.coated.snapshot.sample()
    }
    /// Blend trunk coats from one tick to the next, keeping pose and coat continuity.
    pub fn blend(before: &[Self], after: &[Self], t: f64) -> Arc<[Self]> {
        if after.is_empty() {
            return Arc::new([]);
        }
        after
            .iter()
            .map(|next| {
                let mut out = next.clone();
                if let Some(prev) = before.iter().find(|p| p.key == next.key) {
                    let step = prev.at.relative_to(next.at).map(|d| d * (1. - t));
                    out.at = next.at.translated(step);
                    let [p, q] = [prev.turn, next.turn].map(DQuat::from_array);
                    out.turn = p.slerp(q, t).to_array();
                    if Arc::ptr_eq(&prev.coated.layer, &next.coated.layer) {
                        out.from = Some((prev.coated.clone(), t as f32));
                    }
                }
                out
            })
            .collect()
    }
}

struct Dress {
    card: &'static Card,
    placed: u64,
    /// One for each part, where that has a surface.
    coats: Parts,
    worn: Vec<Option<Worn>>,
}
type TreeKey = (Slot, u64, u64);
type TreeCoat = Option<(Worn, Arc<Coated>)>;

type Regions = Vec<Option<(std::ops::Range<usize>, [usize; 3])>>;

/// A spring can use hundreds of rigid pieces without a single coat.
/// Number only the cuts, retaining their original indices for drawing.
/// When the shape budget overflows keep the largest cuts first.
fn regions<'a>(pickup: bool, parts: impl ExactSizeIterator<Item = Option<&'a Cut>>) -> Regions {
    let mut layout = vec![None; parts.len()];
    let mut visible: Vec<_> = parts
        .enumerate()
        .filter_map(|(i, cut)| Some((i, cut?.surface.spots.len())))
        .collect();
    if !pickup && visible.len() > 256 {
        visible.sort_by_key(|&(i, n)| (std::cmp::Reverse(n), i));
        visible.truncate(256);
    }
    let width = 256 / visible.len().max(1);
    for (order, (i, _)) in visible.into_iter().enumerate() {
        let (start, dims) = if pickup {
            if i == 0 {
                (0, [4, 4, 8])
            } else {
                (128 + (i - 1) * 32, [2, 4, 4])
            }
        } else {
            let dims = if width >= 8 {
                [2, 2, width / 4]
            } else {
                [1, 1, width]
            };
            (order * width, dims)
        };
        let end = start + dims.iter().product::<usize>();
        layout[i] = (end <= 256).then_some((start..end, dims));
    }
    layout
}

pub(crate) fn finish(own: &Shown) -> oxel_server::Finish {
    let mut f = oxel_server::Finish::default();
    let parts = own.coats.as_deref().unwrap_or_default();
    let layout = regions(
        own.card.is_pickup(),
        parts.iter().map(|p| p.as_ref().map(|c| c.cut.as_ref())),
    );
    for (part, region) in parts.iter().zip(layout) {
        if let (Some(c), Some((range, bins))) = (part, region) {
            c.snapshot
                .stains(&c.cut.surface, bins, &mut f.0.as_flattened_mut()[range]);
        }
    }
    f
}

/// All coats of a world.
#[derive(Default)]
pub struct Wardrobe {
    dresses: Vec<Dress>,
    parked: HashMap<usize, Dress>,
    visitors: HashMap<u64, (oxel_server::Finish, Parts)>,
    /// The world owns the surfaces so that switching coats off frees them too.
    ready: HashMap<usize, Cuts>,
    asked: HashMap<usize, JoinHandle<Cuts>>,
    fitted: HashMap<usize, Fitted>,
    /// Coats for moved/fallen tree trunk links, keyed by `(slot, span[0], span[1])`.
    trees: HashMap<TreeKey, TreeCoat>,
}
impl Drop for Wardrobe {
    fn drop(&mut self) {
        let refits = self.fitted.values_mut().filter_map(|f| f.making.take());
        for job in self
            .asked
            .drain()
            .map(|(_, j)| j)
            .chain(refits.map(|(_, j)| j))
        {
            let _ = job.join();
        }
    }
}
impl Wardrobe {
    /// Joined games have just one locally simulated guest. Keep its real
    /// coat across dismounts, but start a new trajectory on re-entry.
    pub(crate) fn switch_guest(&mut self, from: usize, to: usize) {
        if let Some(mut dress) = self.dresses.pop() {
            for layer in dress.worn.iter_mut().flatten() {
                layer.moved();
            }
            self.parked.insert(from, dress);
        }
        if let Some(dress) = self.parked.remove(&to) {
            self.dresses.push(dress);
        }
    }

    /// Visual layers only. Reuse the cuts but never the local driver's live
    /// dress. A visitor cannot add mass to this world a second time.
    pub(crate) fn visit(&mut self, craft: &mut Shown, finish: oxel_server::Finish, wait: bool) {
        if finish == Default::default() {
            self.visitors.remove(&craft.placed);
            craft.coats = None;
            return;
        }
        if let Some((old, parts)) = self.visitors.get(&craft.placed)
            && old == &finish
        {
            craft.coats = Some(parts.clone());
            return;
        }
        let Some(n) = FLEET.iter().position(|c| c == craft.card) else {
            return;
        };
        let Some(cuts) = self.cuts(craft, n, wait) else {
            return;
        };
        let previous = self.visitors.get(&craft.placed);
        let count = if craft.card.is_person() {
            cuts.len()
        } else {
            craft.parts.len().max(craft.hubs.len() + 1)
        };
        let cut_at = |i: usize| {
            let shape = if craft.card.is_person() {
                i
            } else {
                craft.parts.get(i).map_or(usize::from(i > 0), |p| p.shape)
            };
            cuts.get(shape)?.as_ref()
        };
        let layout = regions(
            craft.card.is_pickup(),
            (0..count).map(|i| cut_at(i).map(Arc::as_ref)),
        );
        let parts: Parts = layout
            .into_iter()
            .enumerate()
            .map(|(i, region)| {
                let (range, bins) = region?;
                let bytes = &finish.0.as_flattened()[range.clone()];
                if bytes.iter().all(|&b| b == 0) {
                    return None;
                }
                let cut = cut_at(i)?;
                let before = previous
                    .and_then(|(_, parts)| parts.get(i)?.as_ref())
                    .filter(|p| Arc::ptr_eq(&p.cut, cut));
                if let Some(part) = before
                    && let Some((old, _)) = previous
                    && &old.0.as_flattened()[range] == bytes
                {
                    return Some(part.clone());
                }
                Some(Arc::new(Coated {
                    cut: cut.clone(),
                    layer: before.map(|p| p.layer.clone()).unwrap_or_default(),
                    snapshot: Snapshot::from_stains(&cut.surface, bins, bytes),
                    load: Load::default(),
                    fill: 0.,
                }))
            })
            .collect();
        self.visitors.insert(craft.placed, (finish, parts.clone()));
        craft.coats = Some(parts);
    }

    /// Let `dt` seconds of the world act on what sticks to these crafts, which are there
    /// now, and give each its coats to show. With [`Settings::OFF`] it frees all coats and
    /// costs nothing.
    pub fn dress(
        &mut self,
        world: &mut Domain,
        crafts: &mut [Shown],
        settings: &Settings,
        dt: Option<f64>,
        wait: bool,
    ) {
        if !settings.on {
            self.dresses.clear();
            self.parked.clear();
            self.visitors.clear();
            self.ready.clear();
            self.fitted.clear();
            self.asked.clear();
            self.trees.clear();
            for craft in crafts {
                craft.coats = None;
            }
            return;
        }
        self.dresses
            .retain(|d| crafts.iter().any(|c| c.card == d.card));
        let whole = world.has_pickup() && world.carriage().is_none();
        for craft in crafts.iter_mut() {
            let Some(n) = FLEET.iter().position(|card| card == craft.card) else {
                continue;
            };
            let pickup = craft.card.is_pickup();
            let person = craft.card.is_person() && craft.person.is_some();
            if (pickup && !whole) || (!pickup && !person && craft.parts.is_empty()) {
                continue;
            }
            let Some(cuts) = self.cuts(craft, n, wait) else {
                continue;
            };
            let i = self.fits(craft, &cuts);
            let dress = &mut self.dresses[i];
            let moved = std::mem::replace(&mut dress.placed, craft.placed) != craft.placed;
            // Craft away in high-altitude flight keep their coats attached so reentry thermal
            // marks and engine soot accumulate, while skipping ground/local-atmosphere wear.
            if moved {
                for worn in dress.worn.iter_mut().flatten() {
                    worn.moved();
                }
            }
            if !craft.away()
                && let Some(dt) = dt
            {
                let mut batch: Vec<(&mut Worn, Location, [f64; 4])> =
                    Vec::with_capacity(dress.worn.len());
                for (part, worn) in dress.worn.iter_mut().enumerate() {
                    let Some(worn) = worn else { continue };
                    let (at, turn) = craft.place(part);
                    let base = *worn.coat.base();
                    worn.coat.tune(&base, &settings.habits);
                    batch.push((worn, at, turn));
                }
                world.wear_many(&mut batch, dt);
            }
            for (part, worn) in dress.worn.iter_mut().enumerate() {
                let Some(worn) = worn else { continue };
                let Some(old) = &dress.coats[part] else {
                    continue;
                };
                if moved || !old.snapshot.current(&worn.coat) {
                    let part = Arc::make_mut(&mut dress.coats)[part]
                        .as_mut()
                        .expect("a coat");
                    let coated = Arc::make_mut(part);
                    if moved {
                        coated.layer = Arc::new(());
                    }
                    coated.update(&mut worn.coat);
                }
            }
            craft.coats = Some(dress.coats.clone());
        }
        if let Some(dt) = dt {
            self.transfer_held(crafts, dt);
        }
    }
    /// Let `dt` seconds of the world act on fallen/moved tree trunks and return their coats.
    pub fn dress_woods(
        &mut self,
        world: &mut Domain,
        seen: &woods::Seen,
        settings: &Settings,
        dt: Option<f64>,
    ) -> Arc<[TrunkCoat]> {
        if !settings.on {
            self.trees.clear();
            return Arc::new([]);
        }
        self.trees.retain(|&(slot, a, b), _| {
            seen.pieces.iter().any(|p| {
                p.slot == slot
                    && p.links
                        .iter()
                        .any(|l| l.span[0].to_bits() == a && l.span[1].to_bits() == b)
            })
        });
        let mut out = Vec::new();
        for piece in seen.pieces.iter() {
            for link in &piece.links {
                let key = (piece.slot, link.span[0].to_bits(), link.span[1].to_bits());
                let entry = self.trees.entry(key).or_insert_with(|| {
                    let cut = trunk_cut(piece, link)?;
                    let worn = Worn::new(Coat::new(cut.surface.clone(), cut.base));
                    let coated = Arc::new(Coated {
                        cut,
                        layer: Arc::new(()),
                        snapshot: Snapshot::default(),
                        load: Load::default(),
                        fill: 0.,
                    });
                    Some((worn, coated))
                });
                let Some((worn, coated)) = entry else {
                    continue;
                };
                let (body_at, body_turn) = link.body;
                let at = piece.origin.translated(body_at.to_array());
                let turn = body_turn.to_array();
                if let Some(dt) = dt {
                    let base = *worn.coat.base();
                    worn.coat.tune(&base, &settings.habits);
                    world.wear(worn, at, turn, dt);
                }
                if !coated.snapshot.current(&worn.coat) {
                    Arc::make_mut(coated).update(&mut worn.coat);
                }
                out.push(TrunkCoat {
                    key,
                    at,
                    turn,
                    coated: coated.clone(),
                    from: None,
                });
            }
        }
        out.into()
    }
    /// Let a craft apply its own exhaust soot or thermal marks directly to live coats in
    /// the wardrobe, refreshing snapshots for any part whose revision changed.
    pub fn mark(&mut self, craft: &mut Shown, work: impl FnOnce(&mut [Option<&mut Coat>])) {
        let Some(dress) = self.dresses.iter_mut().find(|d| d.card == craft.card) else {
            return;
        };
        let mut live: Vec<Option<&mut Coat>> = dress
            .worn
            .iter_mut()
            .map(|w| w.as_mut().map(|w| &mut w.coat))
            .collect();
        work(&mut live);
        drop(live);
        let mut changed = false;
        for (part, worn) in dress.worn.iter_mut().enumerate() {
            let Some(worn) = worn else { continue };
            let Some(old) = &dress.coats[part] else {
                continue;
            };
            if !old.snapshot.current(&worn.coat) {
                let slot = Arc::make_mut(&mut dress.coats)[part]
                    .as_mut()
                    .expect("a coat");
                Arc::make_mut(slot).update(&mut worn.coat);
                changed = true;
            }
        }
        if changed {
            craft.coats = Some(dress.coats.clone());
        }
    }
    /// The cuts for what a craft has on. Laying a texture over a shape takes longer than a
    /// tick. Never display the old cut over a shape that has already changed.
    fn cuts(&mut self, craft: &Shown, n: usize, wait: bool) -> Option<Cuts> {
        if let std::collections::hash_map::Entry::Vacant(slot) = self.ready.entry(n) {
            if !wait
                && !self
                    .asked
                    .entry(n)
                    .or_insert_with(|| thread::spawn(move || cuts(n)))
                    .is_finished()
            {
                return None;
            }
            slot.insert(self.asked.remove(&n).map_or_else(
                || cuts(n),
                |job| job.join().expect("a surface for this craft"),
            ));
        }
        let original = &self.ready[&n];
        let Some((stamp, own)) = &craft.fitted else {
            return Some(original.clone());
        };
        let fitted = self.fitted.entry(n).or_insert_with(|| Fitted {
            stamp: None,
            cuts: original.clone(),
            making: None,
        });
        if fitted.making.is_none() && fitted.stamp != Some(*stamp) {
            let (own, old) = (own.clone(), fitted.cuts.clone());
            fitted.making = Some((*stamp, thread::spawn(move || recut(&own, &old))));
        }
        if let Some((stamp, made)) = fitted.making.take_if(|(_, m)| wait || m.is_finished())
            && let Ok(cuts) = made.join()
        {
            fitted.stamp = Some(stamp);
            fitted.cuts = cuts;
        }
        (fitted.stamp == Some(*stamp)).then(|| fitted.cuts.clone())
    }
    /// The place of a dress with a coat for each part that the craft shows now. Parts whose
    /// shape stays keep theirs.
    fn fits(&mut self, craft: &Shown, cuts: &Cuts) -> usize {
        let person = craft.card.is_person() && craft.person.is_some();
        let cut = |part: usize| {
            if person {
                return cuts.get(part)?.as_ref();
            }
            // The body of the pickup comes first and then its wheels.
            let hub = usize::from(part > 0);
            let shape = craft.parts.get(part).map_or(hub, |p| p.shape);
            cuts.get(shape)?.as_ref()
        };
        let count = if person {
            oxel_walker::draw::SEGMENTS.len()
        } else {
            craft.parts.len().max(1 + craft.hubs.len())
        };
        let known = self.dresses.iter().position(|d| d.card == craft.card);
        let fits = |d: &Dress| {
            let same = |(i, c): (usize, &Option<Arc<Coated>>)| match (c, cut(i)) {
                (Some(coat), Some(cut)) => Arc::ptr_eq(&coat.cut, cut),
                (None, None) => true,
                _ => false,
            };
            d.coats.len() == count && d.coats.iter().enumerate().all(same)
        };
        if let Some(i) = known.filter(|i| fits(&self.dresses[*i])) {
            return i;
        }
        // Each part keeps its own, and then takes one of a part that is gone.
        let mut old = known.map_or_else(Vec::new, |i| {
            let dress = &mut self.dresses[i];
            dress
                .coats
                .iter()
                .cloned()
                .zip(dress.worn.drain(..))
                .map(|(coat, worn)| coat.zip(worn))
                .collect()
        });
        let suits = |c: &Option<(Arc<Coated>, Worn)>, part: usize| {
            let both = c.as_ref().zip(cut(part));
            both.is_some_and(|((c, _), cut)| Arc::ptr_eq(&c.cut, cut))
        };
        let own: Vec<_> = (0..count)
            .map(|i| old.get_mut(i).filter(|c| suits(c, i))?.take())
            .collect();
        let (coats, worn): (Vec<_>, Vec<_>) = own
            .into_iter()
            .enumerate()
            .map(|(part, own)| {
                let Some(cut) = cut(part) else {
                    return (None, None);
                };
                if let Some((coat, worn)) = own {
                    return (Some(coat), Some(worn));
                }
                if let Some((mut coat, mut worn)) = old
                    .iter_mut()
                    .find(|c| suits(c, part))
                    .and_then(Option::take)
                {
                    // Its mud comes along, its old trajectory does not.
                    Arc::make_mut(&mut coat).layer = Arc::new(());
                    worn.moved();
                    return (Some(coat), Some(worn));
                }
                let worn = Worn::new(Coat::new(cut.surface.clone(), cut.base));
                let coat = Arc::new(Coated {
                    cut: cut.clone(),
                    layer: Arc::new(()),
                    snapshot: Snapshot::default(),
                    load: Load::default(),
                    fill: 0.,
                });
                (Some(coat), Some(worn))
            })
            .unzip();
        let dress = Dress {
            card: craft.card,
            placed: known.map_or(craft.placed, |i| self.dresses[i].placed),
            coats: coats.into(),
            worn,
        };
        match known {
            Some(i) => self.dresses[i] = dress,
            None => self.dresses.push(dress),
        }
        known.unwrap_or(self.dresses.len() - 1)
    }
    /// Transfer mud, dirt and water between a person's hands and any rigid body they hold,
    /// conserving mass to the gram.
    fn transfer_held(&mut self, crafts: &mut [Shown], dt: f64) {
        if dt <= 0. {
            return;
        }
        let pairs: Vec<(usize, usize, usize)> = crafts
            .iter()
            .enumerate()
            .filter(|(_, c)| c.card.is_person())
            .filter_map(|(pi, person)| {
                let slot = person.held?;
                let (oi, part_idx) = crafts.iter().enumerate().find_map(|(oi, c)| {
                    let idx = c.slots.iter().position(|&s| s == slot)?;
                    Some((oi, idx))
                })?;
                Some((pi, oi, part_idx))
            })
            .collect();
        for (pi, oi, part_idx) in pairs {
            if pi == oi {
                continue;
            }
            let person_card = crafts[pi].card;
            let other_card = crafts[oi].card;
            let Some(pd) = self.dresses.iter().position(|d| d.card == person_card) else {
                continue;
            };
            let Some(od) = self.dresses.iter().position(|d| d.card == other_card) else {
                continue;
            };
            if pd == od {
                continue;
            }
            let (crate_at, crate_turn) = crafts[oi].place(part_idx);
            let crate_q = DQuat::from_array(crate_turn);
            let crate_motion = Motion {
                at: [0.; 3],
                turn: crate_turn,
                ..Motion::default()
            };
            let (person_dress, other_dress) = if pd < od {
                let (left, right) = self.dresses.split_at_mut(od);
                (&mut left[pd], &mut right[0])
            } else {
                let (left, right) = self.dresses.split_at_mut(pd);
                (&mut right[0], &mut left[od])
            };
            let Some(other_worn) = other_dress.worn.get_mut(part_idx).and_then(Option::as_mut)
            else {
                continue;
            };
            let Some(other_cut) = other_dress
                .coats
                .get(part_idx)
                .and_then(Option::as_ref)
                .map(|c| c.cut.clone())
            else {
                continue;
            };
            let held_s = &other_cut.surface;
            let mut person_changed = false;
            let mut other_changed = false;
            for &hand_idx in &PERSON_HANDS {
                let Some(hand_worn) = person_dress.worn.get_mut(hand_idx).and_then(Option::as_mut)
                else {
                    continue;
                };
                let Some(hand_cut) = person_dress
                    .coats
                    .get(hand_idx)
                    .and_then(Option::as_ref)
                    .map(|c| c.cut.clone())
                else {
                    continue;
                };
                let (hand_at, hand_turn) = crafts[pi].place(hand_idx);
                let hand_q = DQuat::from_array(hand_turn);
                let rel = DVec3::from_array(hand_at.relative_to(crate_at));
                let hand_s = &hand_cut.surface;
                let hand_mid = DVec3::from_array(std::array::from_fn(|k| {
                    0.5 * f64::from(hand_s.low[k] + hand_s.high[k])
                }));
                let hand_world = rel + hand_q * hand_mid;
                let in_crate = crate_q.inverse() * hand_world;
                let Some(c_idx) = held_s.near(in_crate.to_array(), 0.5) else {
                    continue;
                };
                let c_spot = held_s.spots[c_idx as usize];
                let contact = crate_q * DVec3::from_array(c_spot.at.map(f64::from));
                let normal =
                    (crate_q * DVec3::from_array(c_spot.out.map(f64::from))).normalize_or(DVec3::Y);
                let in_hand = hand_q.inverse() * (contact - rel);
                let Some(h_idx) = hand_s.near(in_hand.to_array(), 0.25) else {
                    continue;
                };
                let h_spot = hand_s.spots[h_idx as usize];
                let hand_pt = rel + hand_q * DVec3::from_array(h_spot.at.map(f64::from));
                let gap = contact - hand_pt;
                if gap.length() > 0.25 {
                    continue;
                }
                let tangent = normal.any_orthonormal_vector();
                let hand_motion = Motion {
                    at: (rel + gap).to_array(),
                    turn: hand_turn,
                    // Grip contact and finger micro-slip transfer film on grab and carry.
                    velocity: (tangent * 0.5).to_array(),
                    ..Motion::default()
                };
                let patch = Patch {
                    at: contact.to_array(),
                    velocity: [0.; 3],
                    normal: normal.to_array(),
                    reach: 0.25,
                };
                touch(
                    (&mut hand_worn.coat, &hand_motion),
                    (&mut other_worn.coat, &crate_motion),
                    &patch,
                    dt,
                );
                if person_dress.coats[hand_idx]
                    .as_ref()
                    .is_some_and(|c| !c.snapshot.current(&hand_worn.coat))
                {
                    let slot = Arc::make_mut(&mut person_dress.coats)[hand_idx]
                        .as_mut()
                        .expect("a coat");
                    Arc::make_mut(slot).update(&mut hand_worn.coat);
                    person_changed = true;
                }
                if other_dress.coats[part_idx]
                    .as_ref()
                    .is_some_and(|c| !c.snapshot.current(&other_worn.coat))
                {
                    let slot = Arc::make_mut(&mut other_dress.coats)[part_idx]
                        .as_mut()
                        .expect("a coat");
                    Arc::make_mut(slot).update(&mut other_worn.coat);
                    other_changed = true;
                }
            }
            if person_changed {
                crafts[pi].coats = Some(person_dress.coats.clone());
            }
            if other_changed {
                crafts[oi].coats = Some(other_dress.coats.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(half: f64) -> Shape {
        let mut shape = Shape::default();
        shape.block(glam::DVec3::ZERO, glam::DVec3::splat(half), [1.; 3], 0.5);
        shape
    }

    #[test]
    fn joined_buggy_springs_leave_room_for_muddy_wheels() {
        let mut world = Domain::new_empty(oxel_server::grounds::Grounds);
        let mut car = (Card::find("buggy").unwrap().build)();
        car.place(&mut world, Location::ZERO, 0.);
        let mut own = car.show(&world);
        let mut wardrobe = Wardrobe::default();
        wardrobe.dress(
            &mut world,
            std::slice::from_mut(&mut own),
            &Settings::default(),
            None,
            true,
        );
        wardrobe.mark(&mut own, |parts| {
            for coat in parts
                .iter_mut()
                .flatten()
                .filter(|c| *c.base() == Base::RUBBER)
            {
                coat.spread(oxel_coat::Stuff::Dirt, 8., 0.5, |_| true);
            }
        });
        let picture = finish(&own);
        assert_ne!(picture, Default::default());
        let mut other = car.show(&world);
        other.placed = 8;
        wardrobe.visit(&mut other, picture, true);
        let copied = other.coats.as_ref().unwrap();
        let mut tyres = 0;
        for (i, part) in own.coats.as_ref().unwrap().iter().enumerate() {
            if part.as_ref().is_some_and(|c| c.cut.base == Base::RUBBER) {
                let wheel = copied[i].as_ref().expect("rubber at the same part");
                let mut colour = [0; 1];
                wheel
                    .snapshot
                    .stains(&wheel.cut.surface, [1; 3], &mut colour);
                assert_ne!(colour, [0]);
                tyres += 1;
            }
        }
        assert!(tyres >= 4);
    }

    #[test]
    fn joined_pickup_keeps_mud_when_the_driver_gets_out() {
        let mut wardrobe = Wardrobe::default();
        let mut world = Domain::new_with_pickup(oxel_server::grounds::Grounds);
        let mut own = crate::craft::pickup::show(&world.pose(), 0., true, 0);
        wardrobe.dress(
            &mut world,
            std::slice::from_mut(&mut own),
            &Settings::default(),
            None,
            true,
        );
        wardrobe.mark(&mut own, |layers| {
            for i in [0, 2] {
                layers[i]
                    .as_mut()
                    .unwrap()
                    .spread(oxel_coat::Stuff::Dirt, 8., 0.5, |at| at[1] < 0.);
            }
        });
        let stained = finish(&own);
        assert!(stained.0[..4].as_flattened().iter().any(|&b| b != 0));
        assert!(stained.0[5].iter().any(|&b| b != 0));
        let mut visitor = crate::craft::pickup::show(&world.pose(), 0., false, 8);
        wardrobe.switch_guest(8, 9);
        wardrobe.visit(&mut visitor, stained, true);
        let parts = visitor.coats.as_ref().unwrap();
        assert!(parts[0].is_some() && parts[2].is_some() && parts[1].is_none());
        assert!(parts.iter().flatten().all(|c| c.weigh().0.kg == 0.));
        assert_ne!(finish(&visitor), Default::default());
        wardrobe.visit(&mut visitor, Default::default(), true);
        assert!(visitor.coats.is_none());
        wardrobe.switch_guest(9, 8);
        own.coats = None;
        wardrobe.dress(
            &mut world,
            std::slice::from_mut(&mut own),
            &Settings::default(),
            None,
            true,
        );
        assert_eq!(finish(&own), stained);
    }

    /// Who gets other propellers keeps the mud on the hull.
    #[test]
    fn a_refit_changes_only_the_coats_of_other_shapes() {
        let n = FLEET.iter().position(|c| c.key == "boat").unwrap();
        let mut craft = Shown::new(&FLEET[n], Default::default());
        let part = |shape| oxel_ground_render::Part {
            key: 0,
            shape,
            at: Default::default(),
            turn: [0., 0., 0., 1.],
        };
        craft.parts = vec![part(0), part(1), part(1)];
        let mut wardrobe = Wardrobe::default();
        let mut coats = |craft: &Shown| {
            let cuts = wardrobe.cuts(craft, n, true).unwrap();
            let i = wardrobe.fits(craft, &cuts);
            wardrobe.dresses[i].coats.clone()
        };
        craft.fitted = Some((1, Arc::new(vec![block(1.), block(0.1)])));
        let first = coats(&craft);
        assert!(!Arc::ptr_eq(
            first[1].as_ref().unwrap(),
            first[2].as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(&first, &coats(&craft)));
        craft.fitted = Some((2, Arc::new(vec![block(1.), block(0.2)])));
        let second = coats(&craft);
        let kept = |i: usize| Arc::ptr_eq(first[i].as_ref().unwrap(), second[i].as_ref().unwrap());
        assert_eq!([0, 1, 2].map(kept), [true, false, false]);
    }

    #[test]
    fn a_coat_moved_to_another_part_keeps_its_load_but_loses_its_history() {
        let part = |shape| oxel_ground_render::Part {
            key: 0,
            shape,
            at: Default::default(),
            turn: [0., 0., 0., 1.],
        };
        let mut craft = Shown::new(&FLEET[0], Default::default());
        let cuts = recut(&[block(0.2), block(0.002)], &[]);
        let mut wardrobe = Wardrobe::default();
        craft.parts = vec![part(0), part(1)];
        let i = wardrobe.fits(&craft, &cuts);
        let dress = &mut wardrobe.dresses[i];
        let before = dress.coats.clone();
        let coat = &mut dress.worn[0].as_mut().unwrap().coat;
        coat.spread(oxel_coat::Stuff::Dirt, 2., 0.5, |_| true);
        let now = Arc::make_mut(&mut dress.coats)[0].as_mut().unwrap();
        Arc::make_mut(now).update(coat);
        let clean = before[0].as_ref().unwrap();
        assert_eq!(clean.weigh().0.kg, 0.);
        assert_eq!(clean.weigh().1, 0.);
        let kg = now.weigh().0.kg;
        assert!(kg > 0. && Arc::ptr_eq(&clean.layer, &now.layer));
        craft.parts.swap(0, 1);
        let i = wardrobe.fits(&craft, &cuts);
        let moved = wardrobe.dresses[i].coats[1].as_ref().unwrap();
        assert_eq!(kg, moved.weigh().0.kg);
        assert!(!Arc::ptr_eq(&clean.layer, &moved.layer));
    }

    /// A lamp that goes on keeps its dirt, and nobody else gets it.
    #[test]
    fn a_lamp_keeps_its_coat() {
        let part = |shape| oxel_ground_render::Part {
            key: 0,
            shape,
            at: Default::default(),
            turn: [0., 0., 0., 1.],
        };
        let mut craft = Shown::new(&FLEET[0], Default::default());
        let cuts = recut(&[block(0.3), block(0.3), block(0.002)], &[]);
        assert!(cuts[2].is_none(), "a bolt wears a coat");
        let mut wardrobe = Wardrobe::default();
        let mut coats = |shapes: [usize; 3]| {
            craft.parts = shapes.map(part).to_vec();
            let i = wardrobe.fits(&craft, &cuts);
            wardrobe.dresses[i].coats.clone()
        };
        let dark = coats([0, 0, 2]);
        for shapes in [[1, 0, 2], [1, 1, 2], [0, 1, 2]] {
            let lit = coats(shapes);
            for i in 0..2 {
                let same = Arc::ptr_eq(dark[i].as_ref().unwrap(), lit[i].as_ref().unwrap());
                assert!(same, "part {i} of {shapes:?}");
            }
        }
    }

    /// Turning coats off drops all coats and keeps none.
    #[test]
    fn off_keeps_no_coats() {
        let mut world = Domain::new_empty(|_| Default::default());
        let n = FLEET.iter().position(|c| c.key == "boat").unwrap();
        let mut crafts = vec![Shown::new(&FLEET[n], Default::default())];
        crafts[0].parts = vec![oxel_ground_render::Part {
            key: 0,
            shape: 0,
            at: Default::default(),
            turn: [0., 0., 0., 1.],
        }];
        let mut wardrobe = Wardrobe::default();
        wardrobe.dress(
            &mut world,
            &mut crafts,
            &Settings::OFF,
            Some(1. / 60.),
            true,
        );
        assert!(crafts[0].coats.is_none() && wardrobe.dresses.is_empty());
        wardrobe.dress(
            &mut world,
            &mut crafts,
            &Settings::default(),
            Some(1. / 60.),
            true,
        );
        assert!(crafts[0].coats.is_some() && !wardrobe.dresses.is_empty());
        wardrobe.dress(
            &mut world,
            &mut crafts,
            &Settings::OFF,
            Some(1. / 60.),
            true,
        );
        assert!(crafts[0].coats.is_none() && wardrobe.dresses.is_empty());
    }

    /// Whatever one drives wears coats, and no more than the memory and a tick can bear.
    #[test]
    fn no_craft_wears_too_much() {
        for (n, card) in FLEET.iter().enumerate() {
            // The large ones take long.
            let shapes = (card.shapes)();
            let whole: f64 = shapes.iter().map(area).sum();
            if whole > 100. {
                continue;
            }
            let cuts = cuts(n);
            let worn: Vec<_> = cuts.iter().flatten().collect();
            let tiles: usize = worn.iter().map(|c| c.surface.order.len()).sum();
            let texels: usize = worn.iter().map(|c| c.surface.spots.len()).sum();
            println!(
                "{}: {} of {} shapes, {whole:.1} m², {tiles} tiles, {texels} texels",
                card.key,
                worn.len(),
                cuts.len(),
            );
            assert!(
                worn.len() < 100 && tiles < 10_000 && texels < 2_000_000,
                "{}",
                card.key
            );
        }
    }

    fn mud_column(_: [f64; 2]) -> oxel_ground::Column {
        oxel_ground::Column {
            soil: [0., 0.5, 0.5, 0.],
            moisture: 0.78,
            ..oxel_ground::Column::default()
        }
    }

    fn coat_kg(coats: &[Option<Arc<Coated>>], indices: &[usize]) -> f64 {
        indices
            .iter()
            .filter_map(|&i| coats.get(i)?.as_ref())
            .map(|c| c.weigh().0.kg)
            .sum()
    }

    /// Walking through mud dirties a person's boots and adds mass; walking through a puddle
    /// washes the boots clean again.
    #[test]
    fn person_boots_get_muddy_and_wash_in_puddle() {
        use crate::craft::{Helm, Keys};
        use oxel_ground::{Column, Controls, Guest, Location};
        let puddle = |at: [f64; 2]| {
            if at[1] < 3. {
                mud_column(at)
            } else {
                Column {
                    soil: [0., 0.1, 0.9, 0.],
                    water_level: Some(0.15),
                    ..Column::default()
                }
            }
        };
        let mut world = Domain::new_box(puddle, [[-8., -8.], [8., 12.]]);
        let card = Card::find("person").unwrap();
        let mut who = (card.build)();
        who.place(&mut world, Location::new(0., 0., -2.), 0.);
        let mut wardrobe = Wardrobe::default();
        let settings = Settings::default();
        let dt = 1. / 60.;
        let helm = Helm {
            controls: Controls {
                throttle: 1.,
                ..Controls::default()
            },
            look: [0., 0.],
            held: Keys::default(),
            ..Helm::default()
        };
        let mut mud_boots = 0.;
        let mut last_boots = 0.;
        for tick in 0..360 {
            who.steer(Some(&helm), dt);
            let at = who.show(&world).at;
            {
                let crate::craft::bumps::Moves::Itself(mover) = who.moves() else {
                    unreachable!()
                };
                let mut guests: Vec<&mut (dyn Guest + Send)> = vec![mover];
                world.step_among(dt, Controls::default(), Some(at), &mut guests);
            }
            let mut shown = vec![who.show(&world)];
            wardrobe.dress(&mut world, &mut shown, &settings, Some(dt), true);
            if let Some(coats) = &shown[0].coats {
                who.wears(&mut world, coats);
                last_boots = coat_kg(coats, &[0, 1]);
                if tick == 140 {
                    mud_boots = last_boots;
                }
            }
        }
        assert!(
            mud_boots > 0.005,
            "boots should pick up mud while walking on mud: {mud_boots:.5} kg"
        );
        assert!(
            last_boots < 0.7 * mud_boots,
            "walking through the puddle should wash boots: mud={mud_boots:.5} kg, after={last_boots:.5} kg"
        );
    }

    /// Kneeling / falling onto mud dirties a person's knees and shins.
    #[test]
    fn person_knees_get_muddy_after_kneeling() {
        use crate::craft::{Helm, bumps::Moves};
        use oxel_ground::{Controls, Guest, Location, systems::Push};
        let mut world = Domain::new_box(mud_column, [[-6., -6.], [6., 6.]]);
        let card = Card::find("person").unwrap();
        let mut who = (card.build)();
        who.place(&mut world, Location::new(0., 0., 0.), 0.);
        let mut wardrobe = Wardrobe::default();
        let settings = Settings::default();
        let dt = 1. / 60.;
        // Knock the person onto their knees/front in the mud and let them rise.
        if let Moves::Itself(mover) = who.moves() {
            mover.shove(
                0,
                Push {
                    axes: 0,
                    six: [0., 0., 280., 220., 0., 0.],
                },
            );
        }
        let mut knee_kg: f64 = 0.;
        for _ in 0..240 {
            who.steer(Some(&Helm::default()), dt);
            let at = who.show(&world).at;
            {
                let Moves::Itself(mover) = who.moves() else {
                    unreachable!()
                };
                let mut guests: Vec<&mut (dyn Guest + Send)> = vec![mover];
                world.step_among(dt, Controls::default(), Some(at), &mut guests);
            }
            let mut shown = vec![who.show(&world)];
            wardrobe.dress(&mut world, &mut shown, &settings, Some(dt), true);
            if let Some(coats) = &shown[0].coats {
                knee_kg = knee_kg.max(coat_kg(coats, &[2, 3]));
            }
        }
        assert!(
            knee_kg > 0.005,
            "knees/shins should pick up mud after kneeling in mud: {knee_kg:.5} kg"
        );
    }

    /// Carrying a muddy crate transfers mud onto the person's hands while conserving mass.
    #[test]
    fn carrying_muddy_crate_dirties_hands_and_conserves_mass() {
        use crate::craft::{Craft, Helm, Keys, bumps::Bumps};
        use oxel_bodies::Bodies;
        use oxel_ground::{Column, Controls, Guest, Location};
        let firm = |_: [f64; 2]| Column {
            hardness: 1.,
            joints: 0.,
            ..Column::default()
        };
        let mut world = Domain::new_box(firm, [[-8., -8.], [8., 8.]]);
        let bodies = Bodies::join(&mut world);
        let cargo_card = Card::find("crate").unwrap();
        let person_card = Card::find("person").unwrap();
        let mut cargo = (cargo_card.build)();
        cargo.launch(&mut world, &bodies);
        cargo.place(&mut world, Location::new(0., 0., 0.), 0.);
        let mut person = (person_card.build)();
        person.launch(&mut world, &bodies);
        // Apple box (part 4) sits at x = +3.5; stand right behind it facing +Z.
        person.place(&mut world, Location::new(3.5, 0., -0.55), 0.);

        let mut crafts: Vec<(&'static Card, Box<dyn Craft>)> =
            vec![(cargo_card, cargo), (person_card, person)];
        let mut bumps = Bumps::default();
        let mut wardrobe = Wardrobe::default();
        let settings = Settings::default();
        let dt = 1. / 60.;

        // Dress once so coats exist, then coat both apple boxes (parts 4 and 5) with wet mud.
        let mut shown: Vec<Shown> = crafts.iter().map(|(_, c)| c.show(&world)).collect();
        wardrobe.dress(&mut world, &mut shown, &settings, Some(dt), true);
        wardrobe.mark(&mut shown[0], |coats| {
            for i in [4, 5] {
                if let Some(coat) = coats.get_mut(i).and_then(Option::as_deref_mut) {
                    coat.spread(oxel_coat::Stuff::Mud, 1.5, 0.5, |_| true);
                    coat.spread(oxel_coat::Stuff::Water, 0.5, 1., |_| true);
                }
            }
        });
        let boxes_kg = |shown: &[Shown]| coat_kg(shown[0].coats.as_ref().unwrap(), &[4, 5]);
        let total_before =
            boxes_kg(&shown) + coat_kg(shown[1].coats.as_ref().unwrap(), &PERSON_HANDS);

        // Press F to pick up the muddy crate, then carry it for 1 second.
        let mut held = false;
        for tick in 0..90 {
            let tapped: Keys = if tick == 5 {
                [egui::Key::F].into_iter().collect()
            } else {
                Keys::default()
            };
            let helm = Helm {
                look: [0., 0.4],
                tapped,
                ..Helm::default()
            };
            crafts[1].1.steer(Some(&helm), dt);
            bumps.meet(&mut world, &mut crafts);
            let mut met = bumps.guests(&mut crafts);
            let focus = met[0].at();
            let mut guests: Vec<&mut (dyn Guest + Send)> = met.iter_mut().map(|m| m as _).collect();
            world.step_among(dt, Controls::default(), Some(focus), &mut guests);
            drop(guests);
            drop(met);
            crafts[1].1.act(&mut world, dt);
            let mut shown: Vec<Shown> = crafts.iter().map(|(_, c)| c.show(&world)).collect();
            held |= shown[1].held.is_some();
            // Call transfer_held directly on a dry floor (no world.wear wash) after dressing.
            wardrobe.dress(&mut world, &mut shown, &settings, None, true);
            wardrobe.transfer_held(&mut shown, dt);
        }
        let mut shown: Vec<Shown> = crafts.iter().map(|(_, c)| c.show(&world)).collect();
        wardrobe.dress(&mut world, &mut shown, &settings, None, true);
        let hand_after = coat_kg(shown[1].coats.as_ref().unwrap(), &PERSON_HANDS);
        let total_after = boxes_kg(&shown) + hand_after;
        assert!(held, "person should have picked up an apple box");
        assert!(
            hand_after > 0.001,
            "hands should pick up mud from carrying a muddy crate: {hand_after:.5} kg (held={:?}, slots={:?})",
            shown[1].held,
            shown[0].slots
        );
        assert!(
            (total_after - total_before).abs() < 1e-4,
            "mass must be conserved between crate and hands: before={total_before:.6}, after={total_after:.6}"
        );
    }

    /// A fallen tree trunk lying in mud picks up mud on its bark coat.
    #[test]
    fn fallen_tree_trunk_gets_muddy_in_mud() {
        use oxel_ground::{Controls, Location};
        use oxel_plants::{
            Tree,
            floor::Site,
            species::PINE,
            woods::{Plan, Woods},
        };

        static MUD_PLAN: Plan = Plan {
            cover: |_| None,
            holds: None,
            single: || vec![(Tree::new(&PINE, 0.35, 16.), Location::new(0., 0., 0.), 0.)],
            ground: |_| 0.,
            far: None,
            site: |_| Site::of(&mud_column([0., 0.]), 0.5),
        };
        let mut world = Domain::new_box(mud_column, [[-10., -10.], [10., 10.]]);
        let mut woods = Woods::new(&mut world, &MUD_PLAN);
        world.step_among(1. / 60., Controls::default(), Some(Location::ZERO), &mut []);
        let target = woods
            .find_saw(&world, Location::new(0., 0., -0.5), None)
            .unwrap();
        woods.cut(&mut world, target.which, 0.5, 0.);

        let mut wardrobe = Wardrobe::default();
        let settings = Settings::default();
        let dt = 1. / 60.;
        let mut impact_kg: f64 = 0.;
        let mut last_seen = None;
        for _ in 0..420 {
            world.step_among(dt, Controls::default(), Some(Location::ZERO), &mut []);
            let seen = woods.see(&world, false);
            let coats = wardrobe.dress_woods(&mut world, &seen, &settings, Some(dt));
            let kg: f64 = coats.iter().map(|c| c.coated.weigh().0.kg).sum();
            impact_kg = impact_kg.max(kg);
            last_seen = Some(seen);
        }
        // Now lift/roll the fallen trunk out of the mud as if winched or rolled over.
        let seen = last_seen.unwrap();
        for piece in seen.pieces.iter() {
            for link in &piece.links {
                let key = (piece.slot, link.span[0].to_bits(), link.span[1].to_bits());
                if let Some(Some((worn, coated))) = wardrobe.trees.get_mut(&key) {
                    let (body_at, body_turn) = link.body;
                    let at = piece
                        .origin
                        .translated(body_at.to_array())
                        .translated([0., 0.25, 0.]);
                    world.wear(worn, at, body_turn.to_array(), dt);
                    Arc::make_mut(coated).update(&mut worn.coat);
                }
            }
        }
        let coats = wardrobe.dress_woods(&mut world, &seen, &settings, None);
        let lifted_kg: f64 = coats.iter().map(|c| c.coated.weigh().0.kg).sum();
        assert!(
            impact_kg > 0.001 && lifted_kg > 0.05,
            "fallen trunk lying in mud should pick up mud: impact={impact_kg:.5} kg, lifted={lifted_kg:.5} kg (coats={})",
            coats.len()
        );
    }

    /// The sedan gets dirty on wet mud and washes off in a flooded puddle just like the pickup.
    #[test]
    fn sedan_gets_dirty_and_washes_like_pickup() {
        use crate::craft::{Craft, Helm, bumps::Bumps};
        use oxel_ground::{Column, Controls, Guest, Location};

        let mut world = Domain::new_box(mud_column, [[-12., -12.], [12., 12.]]);
        let card = Card::find("sedan").expect("sedan in fleet");
        let mut craft: Box<dyn Craft> = (card.build)();
        craft.place(&mut world, Location::new(0., 0., -4.), 0.);
        let mut crafts = vec![(card, craft)];
        let mut bumps = Bumps::default();
        let mut wardrobe = Wardrobe::default();
        let settings = Settings::default();
        let dt = 1. / 60.;
        let gas = Helm {
            held: [egui::Key::W].into_iter().collect(),
            ..Helm::default()
        };
        let step_sedan = |world: &mut Domain,
                          crafts: &mut [(&'static Card, Box<dyn Craft>)],
                          bumps: &mut Bumps,
                          wardrobe: &mut Wardrobe,
                          ticks: usize| {
            for _ in 0..ticks {
                crafts[0].1.steer(Some(&gas), dt);
                bumps.meet(world, crafts);
                let mut met = bumps.guests(crafts);
                let focus = met[0].at();
                let mut guests: Vec<&mut (dyn Guest + Send)> =
                    met.iter_mut().map(|m| m as _).collect();
                world.step_among(dt, Controls::default(), Some(focus), &mut guests);
                drop(guests);
                drop(met);
                let mut shown: Vec<Shown> = crafts.iter().map(|(_, c)| c.show(world)).collect();
                wardrobe.dress(world, &mut shown, &settings, Some(dt), true);
                if let Some(coats) = &shown[0].coats {
                    crafts[0].1.wears(world, coats);
                }
            }
        };
        let wheel_soil_kg = |wardrobe: &Wardrobe| -> f64 {
            wardrobe
                .dresses
                .iter()
                .filter(|d| d.card == card)
                .flat_map(|d| d.worn.iter().flatten())
                .filter(|w| *w.coat.base() == Base::RUBBER)
                .map(|w| w.coat.by_stuff()[..4].iter().sum::<f64>())
                .sum()
        };
        let total_soil_kg = |wardrobe: &Wardrobe| -> f64 {
            wardrobe
                .dresses
                .iter()
                .filter(|d| d.card == card)
                .flat_map(|d| d.worn.iter().flatten())
                .map(|w| w.coat.by_stuff()[..4].iter().sum::<f64>())
                .sum()
        };
        step_sedan(&mut world, &mut crafts, &mut bumps, &mut wardrobe, 180);
        let muddy_total = total_soil_kg(&wardrobe);
        let muddy_wheels = wheel_soil_kg(&wardrobe);
        assert!(
            muddy_total > 0.03 && muddy_wheels > 0.002,
            "sedan should pick up mud on tyres and body: total={muddy_total:.4} kg, wheels={muddy_wheels:.4} kg"
        );

        // Now drive the same muddy sedan through a clean flooded puddle and verify submerged wheels wash off.
        let puddle_col = |_: [f64; 2]| Column {
            soil: [0., 0., 0., 0.],
            water_level: Some(0.38),
            ..Column::default()
        };
        let mut puddle = Domain::new_box(puddle_col, [[-24., -24.], [24., 24.]]);
        crafts[0]
            .1
            .place(&mut puddle, Location::new(0., 0., -18.), 0.);
        step_sedan(&mut puddle, &mut crafts, &mut bumps, &mut wardrobe, 300);
        let washed_wheels = wheel_soil_kg(&wardrobe);
        let washed_total = total_soil_kg(&wardrobe);
        assert!(
            washed_wheels < 0.90 * muddy_wheels && washed_total < muddy_total,
            "sedan tyres should wash off in a puddle: wheels {muddy_wheels:.4} -> {washed_wheels:.4} kg, total {muddy_total:.4} -> {washed_total:.4} kg"
        );
    }
}
