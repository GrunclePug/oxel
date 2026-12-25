//! A shape at the size of one tree.
use super::array::*;
use super::{Limb, Shape};
use crate::{math::PI, species::Tree};

/// Bits that depend on nothing but the arguments.
pub fn hash(seed: u32, index: u32) -> u64 {
    let mut x = ((seed as u64) << 32 | index as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}
/// An even number from 0 to 1.
pub fn dice(seed: u32, index: u32) -> f64 {
    (hash(seed, index) >> 11) as f64 / (1u64 << 53) as f64
}
/// Up if there is no direction.
pub fn unit(a: V3) -> V3 {
    let long = norm(a);
    if long < 1e-9 {
        return [0., 1., 0.];
    }
    scale(a, 1. / long)
}

/// Where a tree has the limbs of its shape, in metres with the foot of the
/// stem at the origin. The mesh and whoever breaks branches read the same.
pub struct Stand {
    pub tree: Tree,
    pub shape: &'static Shape,
    /// Foot of the crown and its radius, m.
    pub base: f64,
    pub radius: f64,
    turn: [f64; 2],
    mirror: f64,
    /// Of each limb: the limb of order 1 that carries it, 0 for the stem.
    pub carrier: Vec<u16>,
    /// What the stem's thickness at a carrier's foot makes of its radius.
    thick: Vec<f64>,
}
impl Stand {
    pub fn new(tree: &Tree, seed: u32) -> Self {
        let shape = Shape::of(tree, seed);
        let around = 2. * PI * dice(seed, 1);
        let mut stand = Self {
            tree: *tree,
            shape,
            // A shrub has leaves down to the ground.
            base: if shape.base > 0.01 {
                tree.height - tree.crown_length()
            } else {
                0.
            },
            radius: 0.5 * tree.crown_width(),
            turn: [around.cos(), around.sin()],
            mirror: if dice(seed, 2) < 0.5 { -1. } else { 1. },
            carrier: Vec::with_capacity(shape.limbs.len()),
            thick: Vec::with_capacity(shape.limbs.len()),
        };
        let h = tree.height;
        for (i, l) in shape.limbs.iter().enumerate() {
            let on_stem = shape.limbs[l.parent as usize].order == 0;
            let up = l.parent as usize;
            stand.carrier.push(match l.order {
                0 => 0,
                1 if on_stem => i as u16,
                _ => stand.carrier[up],
            });
            stand.thick.push(if l.order == 0 || !on_stem {
                stand.thick.get(up).copied().unwrap_or(1.)
            } else if l.from[1] < 0.03 {
                1.
            } else {
                // Its share of the stem was stored where the shape has it. The
                // crown of this tree may start elsewhere.
                let stored = tree.diameter(l.from[1] as f64 * h);
                (tree.diameter(stand.lift(l.from[1])) / stored.max(1e-6)).min(2.)
            });
        }
        stand
    }
    /// Several canes from the ground instead of one stem.
    pub fn shrub(&self) -> bool {
        self.shape
            .limbs
            .iter()
            .any(|l| l.order == 1 && l.from[1] < 0.01)
    }
    /// Height in metres of a height of the shape. The crown starts where the
    /// tree's does.
    fn lift(&self, y: f32) -> f64 {
        let (y, base) = (y as f64, self.shape.base as f64);
        if y < base {
            y / base * self.base
        } else {
            self.base + (y - base) * self.up()
        }
    }
    fn round(&self, x: f64, z: f64) -> [f64; 2] {
        let (x, [c, s]) = (x * self.mirror, self.turn);
        [c * x - s * z, s * x + c * z]
    }
    /// Metres of a place on a limb of the shape. A branch keeps its form: all
    /// of it moves with its foot.
    pub fn place(&self, limb: usize, p: [f32; 3]) -> V3 {
        let [x, z] = self.round(p[0] as f64 * self.radius, p[2] as f64 * self.radius);
        let y = match self.carrier[limb] {
            0 => self.lift(p[1]),
            k => {
                let foot = self.shape.limbs[k as usize].from[1];
                self.lift(foot) + (p[1] - foot) as f64 * self.up()
            }
        };
        [x, y, z]
    }
    /// Metres in the crown for a height of the shape.
    fn up(&self) -> f64 {
        (self.tree.height - self.base) / (1. - self.shape.base as f64)
    }
    /// How much more the crown is stretched up than out.
    pub fn tall(&self) -> f64 {
        self.up() * self.shape.wide as f64 / self.radius
    }
    /// A direction of the shape.
    pub fn way(&self, d: [f32; 3]) -> V3 {
        let [x, z] = self.round(d[0] as f64, d[2] as f64);
        unit([x, d[1] as f64 * self.tall(), z])
    }
    /// The middle of the stem at a height.
    pub fn stem(&self, y: f64) -> V3 {
        let limbs = self.shape.limbs.iter().enumerate();
        let mut ends = limbs
            .filter(|(_, l)| l.order == 0)
            .map(|(i, _)| self.limb(i).0)
            .skip_while(|e| e[1][1] < y);
        let Some([a, b]) = ends.next() else {
            return [0., y, 0.];
        };
        let t = ((y - a[1]) / (b[1] - a[1]).max(1e-9)).clamp(0., 1.);
        let p = add(a, scale(sub(b, a), t));
        [p[0], y, p[2]]
    }
    /// Where the stem ends.
    pub fn top(&self) -> f64 {
        let stem = self.shape.limbs.iter().filter(|l| l.order == 0);
        self.lift(stem.map(|l| l.to[1]).fold(0., f32::max))
    }
    /// Ends and radii of a limb, m. The stem itself follows the tree.
    pub fn limb(&self, index: usize) -> ([V3; 2], [f64; 2]) {
        let l: &Limb = &self.shape.limbs[index];
        let r = self.tree.dbh * self.thick[index];
        (
            [self.place(index, l.from), self.place(index, l.to)],
            l.radius.map(|x| x as f64 * r),
        )
    }
}
