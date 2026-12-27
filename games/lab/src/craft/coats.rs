//! What sticks to the crafts: mud, dust, snow and water. Every part that a craft shows wears
//! a coat over all of its surface, and no craft has code for that.
use super::{Card, FLEET, Shape, Shown};
use crate::truck;
use glam::Vec3;
use oxel_coat::{Base, Coat, Load, Settings, Spot, Surface, shapes::Mesh};
use oxel_coat_render::{Sample, Snapshot};
use oxel_ground::{Domain, Worn};
use std::{
    collections::HashMap,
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
    recut(&(card.shapes)(), &[])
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
    /// What it weighs, kg, and which share of the voids it fills if it lies on a tread.
    pub fn rides(&self) -> [f64; 2] {
        [self.load.kg, self.fill]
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

struct Dress {
    card: &'static Card,
    placed: u64,
    /// One for each part, where that has a surface.
    coats: Parts,
    worn: Vec<Option<Worn>>,
}
/// All coats of a world.
#[derive(Default)]
pub struct Wardrobe {
    dresses: Vec<Dress>,
    /// The world owns the surfaces so that switching coats off frees them too.
    ready: HashMap<usize, Cuts>,
    asked: HashMap<usize, JoinHandle<Cuts>>,
    fitted: HashMap<usize, Fitted>,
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
            self.ready.clear();
            self.fitted.clear();
            self.asked.clear();
            for craft in crafts {
                craft.coats = None;
            }
            return;
        }
        self.dresses
            .retain(|d| crafts.iter().any(|c| c.card == d.card));
        let whole = world.has_pickup() && world.carriage().is_none();
        for craft in crafts {
            let Some(n) = FLEET.iter().position(|card| card == craft.card) else {
                continue;
            };
            let pickup = craft.card.is_pickup();
            if craft.away() || (pickup && !whole) || (!pickup && craft.parts.is_empty()) {
                continue;
            }
            let Some(cuts) = self.cuts(craft, n, wait) else {
                continue;
            };
            let i = self.fits(craft, &cuts);
            let dress = &mut self.dresses[i];
            let moved = std::mem::replace(&mut dress.placed, craft.placed) != craft.placed;
            for (part, worn) in dress.worn.iter_mut().enumerate() {
                let Some(worn) = worn else { continue };
                if moved {
                    worn.moved();
                }
                if let Some(dt) = dt {
                    let (at, turn) = craft.place(part);
                    let base = *worn.coat.base();
                    worn.coat.tune(&base, &settings.habits);
                    world.wear(worn, at, turn, dt);
                }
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
        let cut = |part: usize| {
            // The body of the pickup comes first and then its wheels.
            let hub = usize::from(part > 0);
            let shape = craft.parts.get(part).map_or(hub, |p| p.shape);
            cuts.get(shape)?.as_ref()
        };
        let count = craft.parts.len().max(1 + craft.hubs.len());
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(half: f64) -> Shape {
        let mut shape = Shape::default();
        shape.block(glam::DVec3::ZERO, glam::DVec3::splat(half), [1.; 3], 0.5);
        shape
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
        assert_eq!(clean.rides(), [0.; 2]);
        let kg = now.rides()[0];
        assert!(kg > 0. && Arc::ptr_eq(&clean.layer, &now.layer));
        craft.parts.swap(0, 1);
        let i = wardrobe.fits(&craft, &cuts);
        let moved = wardrobe.dresses[i].coats[1].as_ref().unwrap();
        assert_eq!(kg, moved.rides()[0]);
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
}
