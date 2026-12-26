//! What sticks to the crafts: mud, dust, snow and water. Every part that a craft shows wears
//! a coat over all of its surface, and no craft has code for that.
use super::{Card, FLEET, Shape, Shown};
use crate::truck;
use glam::Vec3;
use oxel_coat::{Base, Coat, Habits, Surface, shapes::Mesh};
use oxel_ground::{Domain, Worn, systems::params::Tuned};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError},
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
    /// Tells shapes apart.
    mark: u64,
}
/// Texels for one shape, and the least and the greatest width of one, cm.
const TEXELS: u32 = 40_000;
const PITCH: [u32; 2] = [1, 8];
/// The same on the body of the pickup, which one looks at most.
const BODY: u32 = 2;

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
impl Cut {
    fn new(shape: &Shape, pitch: Option<u32>) -> Option<Self> {
        if shape.lid || shape.indices.is_empty() {
            return None;
        }
        let corner = |i: u32| &shape.corners[i as usize];
        let place = |i: u32| Vec3::from(corner(i).position);
        let mut area = 0.;
        let triangles = shape.indices.as_chunks::<3>().0.iter().map(|&[a, b, c]| {
            let across = (place(b) - place(a)).cross(place(c) - place(a));
            area += 0.5 * f64::from(across.length());
            // Outside is where its normals look.
            let out: Vec3 = [a, b, c].map(|i| Vec3::from(corner(i).normal)).iter().sum();
            if across.dot(out) < 0. {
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
        let metres = |cm: u32| 0.01 * f64::from(cm);
        let [least, most] = PITCH.map(metres);
        let usual = (area / f64::from(TEXELS)).sqrt().clamp(least, most);
        let pitch = pitch.map_or(usual, metres);
        let metal: f32 = shape.corners.iter().map(|c| c.metal).sum();
        Some(Self {
            surface: Arc::new(Surface::new(&mesh.corners, &mesh.triangles, pitch)),
            glass: mesh.triangles.len(),
            mesh,
            mark: mark(shape),
            base: if metal > 0.5 * shape.corners.len() as f32 {
                Base::STEEL
            } else {
                Base::PAINT
            },
        })
    }
}

/// By place in the list of shapes.
type Cuts = Arc<[Option<Arc<Cut>>]>;
/// By place in the fleet, once somebody has asked.
static CUTS: LazyLock<Vec<OnceLock<Cuts>>> =
    LazyLock::new(|| FLEET.iter().map(|_| OnceLock::new()).collect());

/// Those of the shapes of a card. The first call takes a while.
fn cuts(craft: usize) -> &'static Cuts {
    CUTS[craft].get_or_init(|| {
        let card = &FLEET[craft];
        if card.is_pickup() {
            let body = truck::body().ok();
            let cut = body.and_then(|(body, glass)| {
                Some(Cut {
                    glass,
                    ..Cut::new(&body, Some(BODY))?
                })
            });
            return Arc::new([cut.map(Arc::new)]);
        }
        recut(&(card.shapes)(), &[])
    })
}
/// The same for any shapes, with the old ones of those that stay as they are.
fn recut(shapes: &[Shape], old: &[Option<Arc<Cut>>]) -> Cuts {
    let cut = |shape: &Shape| {
        let same = mark(shape);
        let known = old.iter().flatten().find(|c| c.mark == same);
        known
            .cloned()
            .or_else(|| Cut::new(shape, None).map(Arc::new))
    };
    shapes.iter().map(cut).collect()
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
    pub habits: Tuned<Habits>,
    dresses: Vec<Dress>,
    asked: Vec<usize>,
    fitted: HashMap<usize, Fitted>,
}
impl Wardrobe {
    /// Let `dt` seconds of the world act on what sticks to these crafts, which are there
    /// now, and give each its coats to show.
    pub fn dress(&mut self, world: &mut Domain, crafts: &mut [Shown], dt: Option<f64>, wait: bool) {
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
                worn.coat.tune(&base, &self.habits);
                world.wear(&mut worn, at, turn, dt);
            }
            craft.coats = Some(dress.coats.clone());
        }
    }
    /// The cuts for what a craft has on. Laying a texture over a shape takes longer than a
    /// tick, so without `wait` it has none at first, and later the old ones for a while.
    fn cuts(&mut self, craft: &Shown, n: usize, wait: bool) -> Option<Cuts> {
        if !wait && CUTS[n].get().is_none() {
            if !self.asked.contains(&n) {
                self.asked.push(n);
                thread::spawn(move || {
                    cuts(n);
                });
            }
            return None;
        }
        let Some((stamp, own)) = &craft.fitted else {
            return Some(cuts(n).clone());
        };
        let fitted = self.fitted.entry(n).or_insert_with(|| Fitted {
            stamp: None,
            cuts: cuts(n).clone(),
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
            let shape = craft.parts.get(part).map_or(0, |p| p.shape);
            cuts.get(shape)?.as_ref()
        };
        let count = craft.parts.len().max(1);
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
        let mut old: Vec<Arc<Coated>> = known.map_or(vec![], |i| {
            self.dresses[i].coats.iter().flatten().cloned().collect()
        });
        let coats = (0..count).map(|part| {
            let cut = cut(part)?;
            if let Some(i) = old.iter().position(|c| Arc::ptr_eq(&c.cut, cut)) {
                return Some(old.remove(i));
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
}
