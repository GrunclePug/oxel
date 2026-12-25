//! Trees of about one size share a shape on the graphics card, stretched by a
//! few percent to fit each of them.
use glam::Vec3;
use std::collections::HashMap;
use terrain_plants::{
    Species, Tree,
    math::AIR,
    shape::{BLADE, Detail, Dress, Material, Part, Surface, Vertex, mesh},
    sway::Sway,
};
use terrain_render::crowd::{Coat, Corner, Cut, Level, Sheet};

/// Steps of the sizes, as logarithms: a tenth up or down at most.
const STEP: f64 = 0.19;

#[derive(Clone, Copy, Debug)]
pub struct Class {
    kind: &'static Species,
    key: Key,
}
type Key = (&'static str, i32, i32, bool, i32, u32, bool);
impl PartialEq for Class {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}
impl Eq for Class {}
impl std::hash::Hash for Class {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key.hash(state);
    }
}
impl Class {
    /// `looks` as in `forest::looks`. Bare in winter, if it sheds its leaves.
    pub fn of(tree: &Tree, looks: u32, winter: bool) -> Self {
        let step = |v: f64| (v.ln() / STEP).round() as i32;
        let sheds = matches!(tree.kind.shape, "birch" | "oak" | "hazel");
        let dead = (tree.dead / 6.).ceil() as i32;
        let key = (
            tree.kind.name,
            step(tree.dbh),
            step(tree.height),
            tree.open,
            dead,
            looks,
            winter && sheds,
        );
        Self {
            kind: tree.kind,
            key,
        }
    }
    /// The one whose shape all of them take.
    pub fn tree(&self) -> Tree {
        let (_, dbh, height, open, dead, ..) = self.key;
        let size = |n: i32| (f64::from(n) * STEP).exp();
        let mut tree = Tree::new(self.kind, size(dbh), size(height));
        (tree.open, tree.dead) = (open, 6. * f64::from(dead));
        tree
    }
    /// How a tree stretches the shape, across and up.
    pub fn stretch(&self, tree: &Tree) -> [f32; 2] {
        let own = self.tree();
        [
            (tree.dbh / own.dbh) as f32,
            (tree.height / own.height) as f32,
        ]
    }
    /// All levels of detail, on any thread.
    pub fn draw(&self) -> Drawing {
        let (tree, looks, bare) = (self.tree(), self.key.5, self.key.6);
        let mut coats = vec![];
        let mut level = |detail, until, whole, least| {
            // As much snow as it can hold. Less of it shows less.
            let dress = Dress {
                leaves: if bare { 0. } else { 1. },
                snow: 0.12,
            };
            let parts = mesh(&tree, looks, detail, dress);
            let (corners, indices) = corners(&parts, &mut coats, Some((tree.kind.shape, detail)));
            Level {
                corners,
                indices,
                until,
                whole,
                least,
            }
        };
        let levels = vec![
            level(Detail::Near, 0.032, 0.015, 0.3),
            level(Detail::Middle, 0.13, 0.07, 0.4),
            level(Detail::Far, f32::INFINITY, 0.4, 0.3),
        ];
        Drawing {
            levels,
            coats,
            sway: Sway::of(&tree),
            middle: tree.wind(10., AIR)[1],
        }
    }
}
/// What goes to the graphics card. The corners count through these coats.
pub struct Drawing {
    pub levels: Vec<Level>,
    pub coats: Vec<Coat>,
    pub sway: Sway,
    /// Height of the middle of the crown, m.
    pub middle: f64,
}

/// What the triangles of a crown stand for. From afar all of them are plain. Leaves are
/// as long as an ordinary one of the species.
fn cut(shape: &str, detail: Detail) -> Option<Cut> {
    let leaves = |long| {
        Some(Cut::Leaves {
            long,
            covers: BLADE as f32,
        })
    };
    match shape {
        _ if detail == Detail::Far => None,
        "spruce" => Some(Cut::Shoots(0.045)),
        "pine" => Some(Cut::Brush(0.015)),
        "birch" => leaves(0.05),
        "hazel" => leaves(0.09),
        "oak" => leaves(0.1),
        _ => None,
    }
}
fn coat(m: &Material, tree: Option<(&str, Detail)>) -> Coat {
    let wood = matches!(m.surface, Surface::Bark | Surface::Twig);
    Coat {
        colours: [m.low, m.high],
        turns: wood.then_some(m.turns),
        marks: m.marks.map(|k| (k.colour, k.share, k.size)),
        rough: m.roughness,
        sheet: matches!(m.surface, Surface::Leaf | Surface::Snow).then_some([m.shade, m.through]),
        cut: tree
            .filter(|_| m.surface == Surface::Leaf)
            .and_then(|(shape, detail)| cut(shape, detail)),
    }
}
fn dice(n: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    h = (h ^ (h >> 15)).wrapping_mul(0x85eb_ca6b);
    (h ^ (h >> 13)) as f32 / u32::MAX as f32
}
/// Cuts parts into their pieces, `of` a tree if that has the name of its shape. The
/// first piece of its bark is its stem.
pub fn corners(
    parts: &[Part],
    coats: &mut Vec<Coat>,
    of: Option<(&str, Detail)>,
) -> (Vec<Corner>, Vec<u32>) {
    let tree = of.is_some();
    let (mut out, mut indices) = (Vec::new(), Vec::new());
    let pieces: Vec<_> = parts.iter().map(pieces).collect();
    let count = |piece: &Vec<usize>| piece.iter().max().map_or(0, |n| n + 1);
    // Limbs are tubes, the thickest first, and go on from the bark to the twigs. One
    // count for both, or a limb would go before those that it carries.
    let is_wood = |part: &Part| matches!(part.material.surface, Surface::Bark | Surface::Twig);
    let wood: usize = parts
        .iter()
        .zip(&pieces)
        .filter(|(part, _)| is_wood(part))
        .map(|(_, piece)| count(piece))
        .sum();
    let mut before = 0;
    for (number, part) in parts.iter().enumerate() {
        let own = coat(&part.material, of);
        let coat = coats.iter().position(|c| *c == own).unwrap_or_else(|| {
            coats.push(own);
            coats.len() - 1
        }) as u8;
        let piece = &pieces[number];
        let count = count(piece);
        // Snow on limbs is counted by itself.
        let (since, all) = if is_wood(part) {
            (before, wood)
        } else {
            (0, count)
        };
        if is_wood(part) {
            before += count;
        }
        let mut middle = vec![([0f32; 3], 0f32); count];
        for (v, &k) in part.vertices.iter().zip(piece) {
            let (sum, n) = &mut middle[k];
            (0..3).for_each(|i| sum[i] += v.position[i]);
            *n += 1.;
        }
        let surface = part.material.surface;
        let first = out.len() as u32;
        // The soil of a plate shrinks as it falls off, snow on a leaf as it melts.
        let soil = !tree && surface == Surface::Soil;
        let lies = surface == Surface::Snow || soil;
        let corner = |v: &Vertex, k: usize| {
            let core = tree && number == 0 && k == 0 && surface == Surface::Bark;
            let (sum, n) = middle[k];
            // A leaf, a flake or a twig is one triangle.
            let sheet = n < 4.;
            let still = core || !tree;
            Corner {
                position: v.position,
                arm: if soil {
                    v.position
                } else if still {
                    [0.; 3]
                } else {
                    std::array::from_fn(|i| v.position[i] - sum[i] / n)
                },
                rank: match () {
                    () if still => 0.,
                    () if sheet => dice(k as u32 + 7919 * number as u32),
                    () => 0.05 + 0.95 * (since + k) as f32 / all as f32,
                },
                grows: sheet && !still && !lies,
                normal: v.normal,
                uv: v.uv,
                sheet: None,
                hangs: v.hangs,
                flutter: v.flutter,
                limb: if still {
                    0.
                } else {
                    dice(u32::from(v.limb) + 0x1_0000)
                },
                coat,
                core,
                lies,
            }
        };
        out.extend(part.vertices.iter().zip(piece).map(|(v, &k)| corner(v, k)));
        if let Some(cut) = own.cut {
            out[first as usize..]
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .for_each(|face| lay_flat(face, cut));
        }
        indices.extend(part.indices.iter().map(|i| i + first));
        if tree && number == 0 {
            skirt(&mut out, &mut indices, first as usize);
        }
    }
    (out, indices)
}
/// Tells the corners of a leaf's triangle apart, of which the last is its point. A
/// leaf keeps that where it is as it grows, and so its foot stays on the twig.
fn lay_flat(face: &mut [Corner; 3], cut: Cut) {
    let [a, b, tip] = face.map(|c| Vec3::from(c.position));
    let size = [(tip - 0.5 * (a + b)).length(), 0.5 * (a - b).length()];
    for (k, corner) in face.iter_mut().enumerate() {
        corner.sheet = Some(Sheet {
            size,
            corner: ((k + 1) % 3) as u8,
        });
        if !matches!(cut, Cut::Shoots(_)) {
            corner.arm = (Vec3::from(corner.position) - tip).to_array();
        }
    }
}
/// The foot goes on into the ground, which may slope.
fn skirt(out: &mut Vec<Corner>, indices: &mut Vec<u32>, first: usize) {
    const DEEP: f32 = 0.6;
    let foot = out[first..]
        .iter()
        .take_while(|c| c.position[1] < 1e-3 && c.core)
        .count() as u32;
    let (from, below) = (first as u32, out.len() as u32);
    for k in 0..foot {
        let mut corner = out[(from + k) as usize];
        corner.position[1] -= DEEP;
        corner.hangs -= DEEP;
        out.push(corner);
    }
    for k in 0..foot.saturating_sub(1) {
        let [a, b, c, d] = [from + k, from + k + 1, below + k, below + k + 1];
        indices.extend([a, c, b, b, c, d]);
    }
}
/// The number of the piece of each vertex, in the order in which they come.
fn pieces(part: &Part) -> Vec<usize> {
    let mut up: Vec<u32> = (0..part.vertices.len() as u32).collect();
    fn top(up: &mut [u32], mut i: u32) -> u32 {
        while up[i as usize] != i {
            up[i as usize] = up[up[i as usize] as usize];
            i = up[i as usize];
        }
        i
    }
    for face in part.indices.as_chunks::<3>().0 {
        let [a, b, c] = face.map(|i| top(&mut up, i));
        let least = a.min(b).min(c);
        [a, b, c].into_iter().for_each(|i| up[i as usize] = least);
    }
    let mut names = HashMap::new();
    (0..up.len() as u32)
        .map(|i| {
            let root = top(&mut up, i);
            let next = names.len();
            *names.entry(root).or_insert(next)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrain_plants::species::*;

    #[test]
    fn a_class_is_near_all_of_its_trees() {
        for kind in [&SPRUCE, &PINE, &BIRCH, &OAK, &HAZEL] {
            for years in 5..90 {
                let tree = Tree::aged(kind, f64::from(years));
                let [across, up] = Class::of(&tree, 1, false).stretch(&tree);
                assert!(
                    (across - 1.).abs() < 0.11 && (up - 1.).abs() < 0.11,
                    "{} of {years} years",
                    kind.name
                );
            }
        }
    }
    #[test]
    fn every_level_has_a_stem_and_pieces_that_go() {
        let tree = Tree::aged(&BIRCH, 30.);
        for level in Class::of(&tree, 0, false).draw().levels {
            let stem = level.corners.iter().filter(|c| c.core).count();
            assert!(
                stem > 6
                    && level
                        .corners
                        .iter()
                        .filter(|c| c.core)
                        .all(|c| c.rank == 0.)
            );
            let high = level
                .corners
                .iter()
                .filter(|c| c.core)
                .map(|c| c.position[1])
                .fold(0., f32::max);
            assert!(
                (f64::from(high) / tree.height - 1.).abs() < 0.15,
                "{high} of {}",
                tree.height
            );
            for face in level.indices.as_chunks::<3>().0 {
                let [a, b, c] = face.map(|i| level.corners[i as usize].rank);
                assert!(a == b && b == c && (0. ..=1.).contains(&a));
            }
        }
    }
    /// Or the thin ones would be left with their lower ends in the air.
    #[test]
    fn thick_limbs_go_last() {
        for kind in [&SPRUCE, &PINE, &BIRCH, &OAK, &HAZEL] {
            let parts = mesh(
                &Tree::aged(kind, 60.),
                3,
                Detail::Near,
                Dress {
                    leaves: 1.,
                    snow: 0.,
                },
            );
            let (corners, _) = corners(&parts, &mut vec![], Some((kind.shape, Detail::Near)));
            // Stem, skirt, thick limbs and thin ones come in this order. What is a single
            // triangle grows.
            let ranks: Vec<f32> = corners
                .iter()
                .filter(|c| !c.core && !c.grows)
                .map(|c| c.rank)
                .collect();
            assert!(ranks.len() > 100 && ranks.is_sorted(), "{}", kind.name);
            // Ridges of snow on them do the same.
            let parts = mesh(
                &Tree::aged(kind, 60.),
                3,
                Detail::Near,
                Dress {
                    leaves: 1.,
                    snow: 1.,
                },
            );
            let snow: Vec<_> = parts
                .into_iter()
                .filter(|p| p.material.surface == Surface::Snow)
                .collect();
            let of = pieces(&snow[0]);
            let ridge = |k: usize| of.iter().filter(|&&p| p == of[k]).take(4).count() > 3;
            let (corners, _) = super::corners(&snow, &mut vec![], Some((kind.shape, Detail::Near)));
            let ranks: Vec<f32> = (0..of.len())
                .filter(|&k| ridge(k))
                .map(|k| corners[k].rank)
                .collect();
            assert!(snow.len() == 1 && ranks.len() > 100, "{}", kind.name);
            assert!(
                ranks.is_sorted() && ranks[0] < 0.1 && ranks[ranks.len() - 1] < 0.9,
                "{}: {:?}",
                kind.name,
                ranks.last()
            );
        }
    }
}
