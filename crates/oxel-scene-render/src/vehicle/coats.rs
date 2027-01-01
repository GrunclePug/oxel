//! Surfaces for the fleet and other models that wear mud, dust, water or snow.
//! The game supplies the current coat for each part and a stable layer identity.
use crate::vehicle::{Shape, truck};
use glam::Vec3;
use oxel_coat::{Base, Coat, Finish, Load, Spot, Surface, shapes::Mesh};
use crate::coat::{Bend, Coats, Sample, Snapshot};
use oxel_ground::Location;
use oxel_ground_render::{Gpu, WheelPress, skin::Anchor};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Weak},
};

/// A shape with the texture that lies over it.
#[derive(Debug)]
pub struct Cut {
    /// The ground presses it out of shape where it is drawn.
    pub bends: bool,
    pub mesh: Mesh,
    /// The moving surface beneath the coat. Empty for rigid parts.
    pub anchors: Vec<Anchor>,
    pub surface: Arc<Surface>,
    /// Its triangles from here on are glass.
    pub glass: usize,
    pub base: Base,
    /// Texels of the tread and their shares of its area.
    pub tread: Vec<(u32, f64)>,
    /// Tells shapes apart.
    pub mark: u64,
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
pub fn area(shape: &Shape) -> f64 {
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
    fn new(shape: &Shape, pitch: f64, finishes: Vec<Finish>) -> Option<Self> {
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
        let surface = Arc::new(Surface::with_finishes(
            &mesh.corners,
            &mesh.triangles,
            pitch,
            finishes,
        ));
        let far = |[_, y, z]: [f32; 3]| y.hypot(z);
        let rim = surface.spots.iter().map(|s| far(s.at)).fold(0., f32::max);
        let on_tread = |s: &Spot| {
            let [_, y, z] = s.out;
            s.area > 0. && far(s.at) > OUT * rim && y.hypot(z) > OUT
        };
        let texels = (0..).zip(&surface.spots);
        let tread = texels.filter(|(_, s)| shape.rubber && on_tread(s));
        let area: f64 = tread.clone().map(|(_, s)| f64::from(s.area)).sum();
        Some(Self {
            tread: tread.map(|(i, s)| (i, f64::from(s.area) / area)).collect(),
            surface,
            glass: if shape.glass { 0 } else { mesh.triangles.len() },
            mesh,
            anchors: vec![],
            mark: mark(shape),
            bends: false,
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
pub type Cuts = Arc<[Option<Arc<Cut>>]>;

/// The pickup uses one cut for the body, including its glass, and one shared by four tyres.
pub fn pickup() -> Cuts {
    let Ok([body, wheel]) = truck::skins() else {
        return Arc::new([None, None]);
    };
    let cut = |skin: truck::Skin, pitch, bends| {
        let mut cut = Cut::new(&skin.shape, metres(pitch), skin.finishes)?;
        cut.glass = skin.glass;
        cut.bends = bends;
        Some(Arc::new(cut))
    };
    Arc::new([cut(body, BODY, false), cut(wheel, WHEEL, true)])
}
/// The same for any shapes, with the old ones of those that stay as they are. Two that are
/// alike, such as a lamp that is on and one that is off, have the same.
pub fn recut(shapes: &[Shape], old: &[Option<Arc<Cut>>]) -> Cuts {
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
        new.push(cut.or_else(|| Cut::new(shape, pitch, Vec::new()).map(Arc::new)));
    }
    new.into()
}

/// What a tick reports for one part. Only the wardrobe can touch the live coat.
#[derive(Clone, Debug)]
pub struct Coated {
    pub cut: Arc<Cut>,
    /// Stays the same while this part keeps this coat, even as its tiles change.
    pub layer: Arc<()>,
    pub snapshot: Snapshot,
    load: Load,
    depth: f64,
}
impl Coated {
    pub fn new(cut: Arc<Cut>) -> Self {
        Self {
            cut,
            layer: Arc::new(()),
            snapshot: Snapshot::default(),
            load: Load::default(),
            depth: 0.,
        }
    }
    /// Mass and moments of what sticks to it, and the volume of deposit
    /// per square metre of tread, in metres. A tyre swap can change the
    /// available voids even when the deposited mass stays the same.
    pub fn weigh(&self) -> (Load, f64) {
        (self.load, self.depth)
    }
    pub fn update(&mut self, coat: &mut Coat) {
        self.snapshot = self.snapshot.next(coat);
        self.load = coat.load();
        let tread = &self.cut.tread;
        self.depth = if self.load.kg > 0. {
            tread
                .iter()
                .map(|&(i, weight)| f64::from(coat.deep(i)) * weight)
                .sum()
        } else {
            0.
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

/// Fraction of the open tread volume displaced by what lies on it.
pub(crate) fn filled(v: &oxel_vehicle::Vehicle, wheel: usize, depth: f64) -> f64 {
    if depth <= 0. {
        return 0.;
    }
    let (height, open) = v.wheels[wheel].mount.tyre.tread(v.tyre);
    (depth / (height * open)).min(1.)
}

#[cfg(test)]
mod packing {
    use super::*;
    use oxel_ground::{Column, Controls, Domain, TyreKind};

    #[test]
    fn the_same_road_dirt_fills_more_of_the_shallower_grooves() {
        let cut = pickup()[1].clone().unwrap();
        let mut coat = Coat::new(cut.surface.clone(), cut.base);
        coat.spread(oxel_coat::Stuff::Dirt, 2., 0.5, |[_, y, _]| y < 0.);
        let mut worn = Coated::new(cut.clone());
        worn.update(&mut coat);

        let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column::default());
        let mut pack = |tyre| {
            world.step(
                1. / 60.,
                Controls {
                    tyre,
                    brake: true,
                    ..Controls::default()
                },
            );
            truck::wears(&mut world, |i| (i == 1).then(|| worn.weigh()));
            let v = world.pickup().unwrap();
            let w = &v.wheels[0];
            let (height, open) = w.mount.tyre.tread(v.tyre);
            (w.coverage, height * open)
        };
        let (shallow, highway) = pack(TyreKind::Highway);
        let (deep, mud) = pack(TyreKind::Mud);
        assert!(
            deep > 0. && shallow > deep && shallow < 1.,
            "highway {shallow}, mud {deep}"
        );
        assert!((shallow * highway - deep * mud).abs() < 1e-8);

        // Pass the very same coating to the other suspension rigs. Even
        // front and rear tyres on one machine can have different moulds.
        let shows = crate::vehicle::rig::Shows { manned: true };
        for kind in crate::vehicle::kinds() {
            let mut v = oxel_vehicle::Vehicle::new(kind.build());
            v.tyre = oxel_vehicle::TyreKind::AllTerrain;
            let (_, loads) = kind.rig().weigh_parts(&v, shows, |_| Some(worn.weigh()));
            for (w, (_, full)) in v.wheels.iter().zip(loads) {
                let (height, open) = w.mount.tyre.tread(v.tyre);
                let expected = (deep * mud / (height * open)).min(1.);
                assert!((full - expected).abs() < 1e-8, "{}", kind.key);
            }
        }
    }
}

pub type Parts = Arc<[Option<Arc<Coated>>]>;

#[derive(Default)]
pub struct Layers {
    pub coats: Coats,
    /// Its shape for each cut that is still in use, and the layer of each coat.
    cuts: Vec<(Weak<Cut>, usize)>,
    layers: Vec<(Arc<()>, usize)>,
}

impl Layers {
    /// Drop coats absent from this picture before showing what remains.
    pub fn retain<'a>(&mut self, worn: impl Iterator<Item = &'a Arc<Coated>> + Clone) {
        let coats = &mut self.coats;
        self.layers.retain(|(old, layer)| {
            let stays = worn.clone().any(|new| Arc::ptr_eq(old, &new.layer));
            if !stays {
                coats.forget(*layer);
            }
            stays
        });
        self.cuts.retain(|(cut, shape)| {
            let stays = cut.strong_count() > 0;
            if !stays {
                coats.forget_shape(*shape);
            }
            stays
        });
    }

    /// Draw a coat in the same axes as its part.
    pub fn show(
        &mut self,
        gpu: &Gpu,
        coated: &Coated,
        sample: Sample,
        at: Location,
        turn: [f64; 4],
    ) -> usize {
        let coats = &mut self.coats;
        let known = self
            .layers
            .iter()
            .find(|(c, _)| Arc::ptr_eq(c, &coated.layer));
        let layer = if let Some((_, layer)) = known {
            *layer
        } else {
            let own = Arc::downgrade(&coated.cut);
            let known = self.cuts.iter().find(|(cut, _)| cut.ptr_eq(&own));
            let shape = known.map(|(_, shape)| *shape).unwrap_or_else(|| {
                let cut = &coated.cut;
                let shape = coats.attached(gpu, &cut.mesh, &cut.surface, &cut.anchors);
                coats.glaze(shape, cut.glass);
                if cut.bends {
                    coats.soften(gpu, shape);
                }
                self.cuts.push((own, shape));
                shape
            });
            // Rubber boots have no tread map. Only wheel skins follow the
            // single-sided wheel geometry.
            let layer = coats.layer_on(gpu, shape, !coated.cut.tread.is_empty());
            self.layers.push((coated.layer.clone(), layer));
            layer
        };
        coats.show_sample(gpu, layer, sample, at, turn);
        layer
    }
    /// How the ground presses the part that wears this coat, as that is drawn now.
    pub fn bend(&mut self, coated: &Coated, bend: Option<Bend>) {
        if let Some(layer) = self.layer_of(coated) {
            self.coats.bend(layer, bend);
        }
    }
    /// The same contact as the underlying fleet wheel.
    pub fn press(&mut self, coated: &Coated, load: WheelPress) {
        if let Some(layer) = self.layer_of(coated) {
            self.coats.press(layer, load);
        }
    }
    fn layer_of(&self, coated: &Coated) -> Option<usize> {
        self.layers
            .iter()
            .find(|(c, _)| Arc::ptr_eq(c, &coated.layer))
            .map(|(_, layer)| *layer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_pickup_keeps_its_glass_trim_and_metal_separate() {
        let cuts = pickup();
        for (piece, expected) in [
            (
                0,
                &[
                    Finish::Glass,
                    Finish::Paint,
                    Finish::Plastic,
                    Finish::Steel,
                    Finish::Rubber,
                    Finish::Tyre,
                ][..],
            ),
            (1, &[Finish::Tyre, Finish::Steel][..]),
        ] {
            let cut = cuts[piece].as_ref().unwrap();
            let surface = &cut.surface;
            assert_eq!(surface.faces.len(), cut.mesh.triangles.len());
            for &finish in expected {
                assert!(surface.faces.contains(&finish), "piece {piece}, {finish:?}");
                let area: f32 = surface
                    .spots
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| surface.base_at(*k, Base::CLOTH) == finish.base())
                    .map(|(_, s)| s.area)
                    .sum();
                println!("piece {piece}, {finish:?} area {area:.3} m²");
                assert!(area > 0.005);
            }
        }
    }
}
