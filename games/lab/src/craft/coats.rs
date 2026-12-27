//! What sticks to the crafts: mud, dust, snow and water. Every part that a craft shows wears
//! a coat over all of its surface, and no craft has code for that.
use super::{Card, FLEET, Shape, Shown};
use crate::truck;
use glam::Vec3;
use oxel_coat::{Base, Coat, Habits, Spot, Surface, shapes::Mesh};
use oxel_ground::{Domain, Worn};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError},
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

/// A coat on one part of a craft. The world changes it, and frames look at it in between.
#[derive(Debug)]
pub struct Coated {
    pub cut: Arc<Cut>,
    worn: Mutex<Worn>,
}
impl Coated {
    /// Nobody leaves a coat half changed, also not in a panic.
    fn worn(&self) -> MutexGuard<'_, Worn> {
        self.worn.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// What it weighs, kg, and which share of the voids it fills if it lies on a tread.
    pub fn rides(&self) -> [f64; 2] {
        let mut worn = self.worn();
        let tread = &self.cut.tread;
        let deep: f64 = tread.iter().map(|i| f64::from(worn.coat.deep(*i))).sum();
        let voids = 1e-3 * f64::from(VOIDS) * tread.len() as f64;
        [worn.coat.load().kg, (deep / voids.max(1e-9)).min(1.)]
    }
    /// Look at it, unless the world is at it just now and `wait` is false.
    pub fn see(&self, wait: bool, look: impl FnOnce(&Coat)) {
        if wait {
            return look(&self.worn().coat);
        }
        match self.worn.try_lock() {
            Ok(worn) => look(&worn.coat),
            Err(TryLockError::Poisoned(worn)) => look(&worn.into_inner().coat),
            Err(TryLockError::WouldBlock) => {}
        }
    }
}

struct Dress {
    card: &'static Card,
    placed: u64,
    /// One for each part, where that has a surface.
    coats: Arc<[Option<Arc<Coated>>]>,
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
    /// now, and give each its coats to show.
    pub fn dress(
        &mut self,
        world: &mut Domain,
        crafts: &mut [Shown],
        dt: Option<f64>,
        wait: bool,
        habits: &Habits,
    ) {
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
            for (part, coated) in dress.coats.iter().enumerate() {
                let (Some(coated), Some(dt)) = (coated, dt) else {
                    continue;
                };
                let (at, turn) = craft.place(part);
                let mut worn = coated.worn();
                if moved {
                    worn.moved();
                }
                let base = *worn.coat.base();
                worn.coat.tune(&base, habits);
                world.wear(&mut worn, at, turn, dt);
            }
            craft.coats = Some(dress.coats.clone());
        }
    }
    /// The cuts for what a craft has on. Laying a texture over a shape takes longer than a
    /// tick, so without `wait` it has none at first, and later the old ones for a while.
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
        if let Some((stamp, made)) = fitted.making.take_if(|(_, m)| wait || m.is_finished()) {
            fitted.stamp = Some(stamp);
            if let Ok(cuts) = made.join() {
                fitted.cuts = cuts;
            }
        }
        Some(fitted.cuts.clone())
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
        let mut old: Vec<Option<Arc<Coated>>> =
            known.map_or(vec![], |i| self.dresses[i].coats.to_vec());
        let suits = |c: &Option<Arc<Coated>>, part: usize| {
            let both = c.as_ref().zip(cut(part));
            both.is_some_and(|(c, cut)| Arc::ptr_eq(&c.cut, cut))
        };
        let mut own: Vec<Option<Arc<Coated>>> = (0..count)
            .map(|i| old.get_mut(i).filter(|c| suits(c, i))?.take())
            .collect();
        let coats = own.iter_mut().enumerate().map(|(part, own)| {
            let cut = cut(part)?;
            if own.is_some() {
                return own.take();
            }
            if let Some(gone) = old.iter_mut().find(|c| suits(c, part)) {
                return gone.take();
            }
            let worn = Worn::new(Coat::new(cut.surface.clone(), cut.base));
            Some(Arc::new(Coated {
                cut: cut.clone(),
                worn: Mutex::new(worn),
            }))
        });
        let dress = Dress {
            card: craft.card,
            placed: craft.placed,
            coats: coats.collect(),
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
