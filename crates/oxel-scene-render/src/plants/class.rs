//! Trees of about one size share a shape on the graphics card, stretched to fit each of them.
//! A shape takes some megabytes there, and a wood has ten thousand trees.
use anyhow::Result;
use oxel_ground_render::{
    Gpu,
    crowd::{Coat, Corner, Level, Picture, Pictures, Skin, Tile},
};
use oxel_plants::{
    Species, Tree,
    forest::{Bow, PLAIN},
    math::{AIR, STANDARD_GRAVITY},
    shape::{
        Detail, Dress, Material, Part, ROOT, SECOND, Surface, TreeModel, Vertex,
        pictures::{BARK, LEAVES, Page},
    },
    stand::StandTree,
    sway::Sway,
};
use std::collections::HashMap;

mod canopy;

/// Steps of height and of slenderness, as logarithms: a sixth up or down in height at most, a
/// fourth across. A small tree may be stretched by a fourth both ways, for nobody has seen how it
/// grew, and a dead one by more, for each has broken in a way of its own. So may one that is
/// crooked.
const STEP: [[f64; 2]; 4] = [[0.3, 0.45], [0.45; 2], [0.7; 2], [0.7; 2]];
/// Lower ones are small, m.
const SMALL: f64 = 6.;
/// So many of the looks of `forest::looks` are drawn for small trees.
const FEW: u32 = 2;
/// Years since a tree died: its needles are still on it, its twigs are gone, its limbs too.
const DEAD: [f64; 4] = [0., 2., 7., 14.];

#[derive(Clone, Copy, Debug)]
pub struct Class {
    kind: &'static Species,
    key: Key,
}
/// Species, which of `STEP` it goes by, steps of height and of slenderness, whether it
/// stood in the open, stage of `DEAD`, looks, and winter.
type Key = (&'static str, usize, [i32; 2], bool, usize, u32, bool);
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
        let size = match () {
            () if tree.dead > 0. => 2,
            () if tree.height < SMALL => 1,
            () if looks >= PLAIN => 3,
            () => 0,
        };
        let steps = STEP[size];
        let far = |years: f64| (years - tree.dead).abs();
        let dead = (0..DEAD.len())
            .filter(|&i| (i > 0) == (tree.dead > 0.))
            .min_by(|&a, &b| far(DEAD[a]).total_cmp(&far(DEAD[b])))
            .expect("a tree is alive or dead");
        if tree.kind.palm > 0. {
            let (form, look) = tree.palm_form(looks);
            let cm = (form.height * 100.).round() as i32;
            return Self {
                kind: tree.kind,
                key: (tree.kind.name, 1, [cm, 0], false, dead, look, winter),
            };
        }
        let key = (
            tree.kind.name,
            size,
            [
                (tree.height.ln() / steps[0]).round() as i32,
                ((tree.height / tree.dbh).ln() / steps[1]).round() as i32,
            ],
            // Few are crooked, and those have the crown of one in a wood wherever they stand.
            tree.open > 0.5 && size != 3,
            dead,
            match size {
                0 | 3 => looks,
                1 => looks % FEW,
                // Few are dead, and seldom two side by side.
                _ => 0,
            },
            winter,
        );
        Self {
            kind: tree.kind,
            key,
        }
    }
    /// Derive the exact same [`Class`] from a compact 16-byte [`StandTree`].
    pub fn of_stand(tree: &StandTree, winter: bool) -> Self {
        Self::of(&tree.to_tree(), tree.looks(), winter)
    }
    /// The one whose shape all of them take.
    pub fn tree(&self) -> Tree {
        let (_, size, steps, open, dead, ..) = self.key;
        let mut tree = if self.kind.palm > 0. {
            Tree::new(self.kind, self.kind.growth[0], f64::from(steps[0]) * 0.01)
        } else {
            let [height, slender] = [0, 1].map(|k| (f64::from(steps[k]) * STEP[size][k]).exp());
            Tree::new(self.kind, height / slender, height)
        };
        (tree.open, tree.dead) = (f64::from(u8::from(open)), DEAD[dead]);
        tree
    }
    /// Which of the looks of `forest::looks` it has.
    pub fn looks(&self) -> u32 {
        self.key.5
    }
    /// How a tree stretches the shape, across and up.
    pub fn stretch(&self, tree: &Tree) -> [f32; 2] {
        let own = self.tree();
        [
            (tree.dbh / own.dbh) as f32,
            (tree.height / own.height) as f32,
        ]
    }
    fn sheds(&self) -> bool {
        matches!(self.kind.shape, "birch" | "oak" | "hazel")
    }
    /// Metres across a pixel at the handover to the next coarser tree.
    /// A cut stem and the crown it still carries change at the same distance.
    pub(crate) fn until(&self, level: Detail) -> f32 {
        let (winter, dead) = (self.key.6, DEAD[self.key.4] > 0.);
        match level {
            Detail::Near if winter && self.sheds() => 0.04,
            Detail::Near => 0.032,
            // A five-metre frond reduced to two arches differs from
            // the full curve by up to 16 cm between the joints.
            Detail::Middle if self.kind.palm > 0. => 0.17,
            // Exposed tips of a snag or a bare winter branch stay visible longer.
            Detail::Middle if dead => 0.24,
            Detail::Middle if winter => 0.21,
            Detail::Middle => 0.13,
            Detail::Far if dead => 0.76,
            Detail::Far if winter && self.sheds() => 0.78,
            // A hazel stool is broad and nearly round, with little
            // overlap between its several leaders from above.
            Detail::Far if winter || self.kind.shape == "hazel" => 0.65,
            Detail::Far if self.kind.shape == "spruce" => 0.55,
            Detail::Far => 0.5,
            Detail::Distant => f32::INFINITY,
        }
    }
    pub(crate) fn model(&self, tree: &Tree) -> TreeModel {
        let winter = self.key.6;
        // As much snow as it can hold. Less of it shows less.
        let dress = Dress {
            leaves: if winter && self.sheds() { 0. } else { 1. },
            snow: if winter { 0.12 } else { 0. },
        };
        TreeModel::new(tree, self.looks(), dress)
    }

    /// Some of its levels of detail, on any thread.
    pub fn draw(&self, wanted: Levels) -> Drawing {
        let (tree, looks, winter) = (self.tree(), self.key.5, self.key.6);
        let bow = Bow::new(&tree, looks);
        let mut coats = vec![];
        let mut shoots = vec![];
        let pine_live = tree.kind.shape == "pine" && tree.dead == 0.;
        let model = self.model(&tree);
        let mut level = |detail, until, whole, least| {
            let (parts, baked) = if pine_live {
                let (parts, tufts) = model.with_tufts(detail);
                if detail == Detail::Near
                    && wanted == Levels::Finest
                    && let Some(number) = parts
                        .iter()
                        .position(|p| p.material.surface == Surface::Leaf)
                {
                    shoots = tufts
                        .iter()
                        .enumerate()
                        .map(|(i, t)| {
                            crate::plants::shoots::place(
                                t,
                                shoot_rank(t, number, i),
                                limb_rank(t.limb),
                            )
                        })
                        .collect();
                }
                let crossed = matches!(detail, Detail::Near | Detail::Middle | Detail::Far);
                let inflate = match detail {
                    Detail::Near => 1.0,
                    Detail::Middle => 1.06,
                    Detail::Far => 1.035,
                    Detail::Distant => 1.12,
                };
                (parts, Some((tufts, crossed, inflate)))
            } else {
                (model.mesh(detail), None)
            };
            let palm = tree.kind.palm > 0.;
            let (corners, indices) = corners_with_baked(
                &parts,
                &mut coats,
                Some(&bow),
                palm,
                baked
                    .as_ref()
                    .map(|(t, crossed, inflate)| (t.as_slice(), *crossed, *inflate)),
            );
            Level {
                corners,
                indices,
                until,
                whole,
                least: if palm { 1. } else { least },
            }
        };
        let snow = winter && tree.kind.palm == 0. && tree.dead == 0. && wanted != Levels::Finest;
        let snag = tree.kind.palm == 0.
            && tree.dead > 0.
            && tree.dead < 10.
            && matches!(wanted, Levels::Afar | Levels::Most);
        let reference = snow.then(|| level(Detail::Near, 0., 0., 1.));
        let bare = (snag && wanted == Levels::Afar).then(|| level(Detail::Middle, 0., 0., 1.));
        let mut levels = vec![];
        if wanted == Levels::Finest {
            levels.push(level(Detail::Near, self.until(Detail::Near), 0.015, 0.3));
        }
        if matches!(wanted, Levels::Most | Levels::Middle) {
            levels.push(level(Detail::Middle, self.until(Detail::Middle), 0.07, 0.4));
        }
        if matches!(wanted, Levels::Most | Levels::Afar) {
            let far = level(Detail::Far, self.until(Detail::Far), 0.4, 0.3);
            // These last sprays have already replaced most of the
            // crown. Dropping more of them spreads the rest past its edge.
            let last = level(Detail::Distant, self.until(Detail::Distant), 1., 1.);

            levels.extend([far, last]);
        }
        if let Some(full) = reference {
            canopy::snow::fit(&full, &mut levels, &coats, wanted != Levels::Afar);
        } else if snag {
            let at = levels.len() - 2;
            let (middle, last) = levels.split_at_mut(at);
            let bark = middle
                .first()
                .or(bare.as_ref())
                .expect("a snag has a middle level");
            canopy::snow::fit(bark, last, &coats, false);
        } else if tree.kind.palm == 0. && !winter && matches!(wanted, Levels::Most | Levels::Afar) {
            let (last, more) = levels.split_last_mut().expect("last crown");
            let far = more.last().expect("far crown");
            if tree.dead == 0. || last.corners.iter().filter(|v| v.cut).count() >= 24 {
                canopy::fit(far, last, &coats)
            }
        }
        Drawing {
            shoots,
            levels,
            coats,
            sway: Sway::of(&tree, STANDARD_GRAVITY),
            bow,
            middle: tree.wind(10., AIR)[1],
        }
    }
}
/// Which levels of a shape somebody makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Levels {
    /// All but the finest.
    Most,
    /// What shows of a tree far away, and the one between that and the finest.
    Afar,
    Middle,
    Finest,
}
/// What goes to the graphics card. The corners count through these coats.
pub struct Drawing {
    pub shoots: Vec<oxel_ground_render::crowd::Shoot>,
    pub levels: Vec<Level>,
    pub coats: Vec<Coat>,
    /// On Earth.
    pub sway: Sway,
    pub bow: Bow,
    /// Height of the middle of the crown, m.
    pub middle: f64,
}

/// All pictures of bark and of twigs, which takes as long as some frames.
pub fn pictures(gpu: &Gpu) -> Result<Pictures> {
    let (tiles, pages) = read_pictures()?;
    Pictures::new(&gpu.device, &gpu.queue, &tiles, &pages)
}

/// Bark tiles and leaf pages, including the pine shoots. The projection
/// checks use the same cutouts on machines without a graphics device.
pub fn read_pictures() -> Result<(Vec<Picture>, Vec<Picture>)> {
    fn read(page: &Page) -> image::ImageResult<Picture> {
        let picture = |bytes| image::load_from_memory(bytes).map(|i| i.into_rgb8());
        Ok(Picture {
            colour: picture(page.colour)?,
            relief: picture(page.relief)?,
        })
    }
    let all = |pages: Vec<&'static Page>, leaves: bool| -> Result<Vec<Picture>> {
        std::thread::scope(|threads| {
            let reads: Vec<_> = pages
                .into_iter()
                .enumerate()
                .map(|(i, page)| {
                    threads.spawn(move || {
                        let picture = read(page)?;
                        if leaves {
                            canopy::remember(i, &picture.relief);
                        }
                        Ok::<_, image::ImageError>(picture)
                    })
                })
                .collect();
            reads
                .into_iter()
                .map(|one| Ok(one.join().expect("reading a picture does not panic")?))
                .collect()
        })
    };
    std::thread::scope(|threads| -> Result<(Vec<Picture>, Vec<Picture>)> {
        let baked = threads.spawn(|| {
            let page = crate::plants::shoots::bake::page();
            canopy::remember(LEAVES.len(), &page.relief);
            page
        });
        let tiles = all(BARK.iter().collect(), false)?;
        let mut pages = all(LEAVES.iter().map(|(page, _)| page).collect(), true)?;
        pages.push(baked.join().expect("baking pine shoots does not panic"));
        Ok((tiles, pages))
    })
}
/// Whether a surface is cut out of a page.
fn is_cut(surface: Surface) -> bool {
    matches!(surface, Surface::Leaf | Surface::Twigs)
}
fn coat(m: &Material) -> Coat {
    let wood = matches!(m.surface, Surface::Bark | Surface::Twig);
    let sheet = matches!(m.surface, Surface::Leaf | Surface::Twigs | Surface::Snow);
    let tile = |number: u8| {
        let page = &BARK[usize::from(number)];
        Tile {
            number,
            wide: page.metres,
            deep: page.deep,
        }
    };
    Coat {
        colours: [m.low, m.high],
        turns: wood.then_some(m.turns),
        rough: m.roughness,
        sheet: sheet.then_some([m.shade, m.through]),
        skin: m.pages.map(|pages| match m.surface {
            surface if is_cut(surface) => Skin::Page(pages[0]),
            Surface::Rings => Skin::Once(tile(pages[0])),
            _ => Skin::Bark {
                tiles: pages.map(tile),
                moss: m.moss,
            },
        }),
    }
}
fn dice(n: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    h = (h ^ (h >> 15)).wrapping_mul(0x85eb_ca6b);
    (h ^ (h >> 13)) as f32 / u32::MAX as f32
}
/// The sheet and its live needles change places together. An outer
/// spray still needs a distinct rank for that change. At 30% retention,
/// ranks below 0.216 remain whole through the 12% soft edge.
pub(crate) fn shoot_rank(t: &oxel_plants::shape::Tuft, number: usize, piece: usize) -> f32 {
    let rank = sheet_rank(number, piece);
    if t.rim { 0.20 * rank } else { rank }
}
pub(crate) fn sheet_rank(number: usize, piece: usize) -> f32 {
    dice(piece as u32 + 7919 * number as u32)
}
pub(crate) fn limb_rank(limb: u16) -> f32 {
    dice(u32::from(limb) + 0x1_0000)
}
/// Cuts parts into their pieces. Those of a tree have the bow of its stem, along which that is
/// cut off.
pub fn corners(
    parts: &[Part],
    coats: &mut Vec<Coat>,
    tree: Option<&Bow>,
) -> (Vec<Corner>, Vec<u32>) {
    corners_with_baked(parts, coats, tree, false, None)
}
fn corners_with_baked(
    parts: &[Part],
    coats: &mut Vec<Coat>,
    tree: Option<&Bow>,
    palm: bool,
    baked_pine: Option<(&[oxel_plants::shape::Tuft], bool, f64)>,
) -> (Vec<Corner>, Vec<u32>) {
    let (mut out, mut indices) = (Vec::new(), Vec::new());
    let pieces: Vec<_> = parts
        .iter()
        .map(|part| {
            if baked_pine.is_some() && part.material.surface == Surface::Leaf {
                Vec::new()
            } else {
                pieces(part)
            }
        })
        .collect();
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
        let is_baked_leaf = baked_pine.is_some() && part.material.surface == Surface::Leaf;
        let mut own = if is_baked_leaf {
            crate::plants::shoots::baked_coat()
        } else {
            coat(&part.material)
        };
        // The inner bark can change tint with every step of a slider.
        // Carry it on the corners instead of spending a coat per step.
        let pigment = part.material.surface == Surface::Rings
            && own.skin.is_none()
            && own.colours[0] == own.colours[1];
        if pigment {
            own.skin = Some(Skin::Pigment);
            own.colours = [[1.; 3]; 2];
        }
        let coat = coats.iter().position(|c| *c == own).unwrap_or_else(|| {
            coats.push(own);
            coats.len() - 1
        }) as u8;
        if let Some((tufts, crossed, inflate)) = baked_pine.filter(|_| is_baked_leaf) {
            crate::plants::shoots::baked_corners(
                tufts,
                number,
                coat,
                crossed,
                inflate,
                &mut out,
                &mut indices,
            );
            continue;
        }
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
        let surface = part.material.surface;
        let cut = is_cut(surface);
        // The place to which a piece shrinks: its middle, or the foot of a card, which is its
        // first two corners.
        let mut middle = vec![([0f32; 3], 0f32); count];
        for (v, &k) in part.vertices.iter().zip(piece) {
            let (sum, n) = &mut middle[k];
            if cut && *n > 1. {
                continue;
            }
            (0..3).for_each(|i| sum[i] += v.position[i]);
            *n += 1.;
        }
        let first = out.len() as u32;
        let soil = tree.is_none() && surface == Surface::Soil;
        let corner = |v: &Vertex, k: usize| {
            let second = v.limb == SECOND;
            let core = tree.filter(|_| second || number == 0 && k == 0 && surface == Surface::Bark);
            let firm = tree.is_some() && v.limb == ROOT;
            let (sum, n) = middle[k];
            // A card, or a flake, which is one triangle.
            let sheet = cut || n < 4.;
            // Each frond has one moving rib. Never shrink or inflate
            // it to stand in for a neighbouring leaf between levels.
            let rib = palm && cut;
            let still = core.is_some() || tree.is_none() || rib;
            // The soil between the roots of a plate shrinks as it is lost, snow on a leaf as it
            // melts. Single clods fall off.
            let shrinks = soil && v.limb == 0;
            let lies = surface == Surface::Snow || shrinks;
            Corner {
                position: v.position,
                arm: match core {
                    Some(bow) => {
                        let [x, y, z] = v.position;
                        let middle = bow.at(second, f64::from(y)).as_vec3();
                        [x - middle.x, 0., z - middle.z]
                    }
                    _ if shrinks => v.position,
                    _ if still => [0.; 3],
                    _ => std::array::from_fn(|i| v.position[i] - sum[i] / n),
                },
                rank: match () {
                    () if still || v.rim => 0.,
                    () if sheet => sheet_rank(number, k),
                    () => 0.05 + 0.95 * (since + k) as f32 / all as f32,
                },
                grows: sheet && !still && !lies && !v.rim,
                normal: v.normal,
                uv: if pigment {
                    [part.material.low[0], part.material.low[1]]
                } else {
                    v.uv
                },
                tone: if pigment {
                    part.material.low[2]
                } else {
                    v.tone
                },
                open: v.open,
                cut,
                hangs: v.hangs,
                flutter: v.flutter,
                limb: if rib {
                    f32::from(v.rib.expect("a leaf of a palm")) / 255.
                } else if firm || still && !(soil && v.limb > 0) {
                    0.
                } else {
                    limb_rank(v.limb)
                },
                coat,
                core: core.is_some(),
                second,
                firm,
                lies,
            }
        };
        out.extend(part.vertices.iter().zip(piece).map(|(v, &k)| corner(v, k)));
        indices.extend(part.indices.iter().map(|i| i + first));
        if tree.is_some() && number == 0 {
            skirt(&mut out, &mut indices, first as usize, part);
        }
    }
    (out, indices)
}
/// The foot goes on into the ground, which may slope.
pub(crate) fn skirt(out: &mut Vec<Corner>, indices: &mut Vec<u32>, first: usize, part: &Part) {
    const DEEP: f32 = 0.6;
    // At a low cut the first ring can be followed immediately by a root.
    let foot = part
        .vertices
        .iter()
        .take_while(|v| v.limb == 0 && v.position[1] == 0.)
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
    use oxel_plants::shape::mesh;
    use oxel_plants::{shape::Stand, species::*};

    #[test]
    fn a_class_is_near_all_of_its_trees() {
        for kind in [&SPRUCE, &PINE, &BIRCH, &OAK, &HAZEL] {
            for years in 5..90 {
                let tree = Tree::aged(kind, f64::from(years));
                let [across, up] = Class::of(&tree, 1, false).stretch(&tree);
                let most = if tree.height < SMALL {
                    [0.26; 2]
                } else {
                    [0.17, 0.26]
                };
                assert!(
                    (up - 1.).abs() < most[0] && (across / up - 1.).abs() < most[1],
                    "{} of {years} years",
                    kind.name
                );
            }
        }
    }
    /// Or a wood would change when the rest of its shapes comes.
    #[test]
    fn a_tree_drawn_in_two_parts_is_the_same() {
        for (kind, winter) in [
            (&SPRUCE, true),
            (&BIRCH, false),
            (&BIRCH, true),
            (&OAK, false),
        ] {
            let class = Class::of(&Tree::aged(kind, 40.), 2, winter);
            let seen = |d: Drawing| {
                let look = |l: Level| {
                    let corners = l.corners.iter();
                    let corners = corners.map(|c| {
                        let coat = d.coats[usize::from(c.coat)];
                        (c.position, c.arm, c.rank, c.normal, c.uv, coat)
                    });
                    (
                        corners.collect::<Vec<_>>(),
                        l.indices,
                        l.until,
                        l.whole,
                        l.least,
                    )
                };
                d.levels.into_iter().map(look).collect::<Vec<_>>()
            };
            let mut parts = seen(class.draw(Levels::Middle));
            parts.extend(seen(class.draw(Levels::Afar)));
            assert!(parts == seen(class.draw(Levels::Most)), "{}", kind.name);
        }
    }
    #[test]
    fn every_level_has_a_stem_and_pieces_that_go() {
        let tree = Tree::aged(&BIRCH, 30.);
        let class = Class::of(&tree, 0, false);
        for level in [Levels::Most, Levels::Finest]
            .into_iter()
            .flat_map(|levels| class.draw(levels).levels)
        {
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
                (f64::from(high) / class.tree().height - 1.).abs() < 0.03,
                "{high} of {}",
                class.tree().height
            );
            for face in level.indices.as_chunks::<3>().0 {
                let [a, b, c] = face.map(|i| level.corners[i as usize].rank);
                assert!(a == b && b == c && (0. ..=1.).contains(&a));
            }
        }
    }
    /// A second top was a limb once: it waved in the wind as a twig does, and went as soon as
    /// limbs broke. Both leaders must be replaced together when cut.
    #[test]
    fn a_second_top_is_as_firm_as_the_stem() {
        for kind in [&SPRUCE, &PINE, &BIRCH, &OAK] {
            let tree = Tree::aged(kind, 60.);
            let class = Class::of(&tree, PLAIN, false);
            let stand = Stand::new(&class.tree(), PLAIN);
            let [from, to] = stand.forks().expect("this look is forked");
            for levels in [Levels::Finest, Levels::Most] {
                let drawing = class.draw(levels);
                for level in &drawing.levels {
                    let second: Vec<_> = level.corners.iter().filter(|c| c.second).collect();
                    let high = |c: &&&Corner| f64::from(c.position[1]) > 0.5 * (from + to);
                    assert!(second.iter().filter(high).count() > 0, "{}", kind.name);
                    for c in level.corners.iter().filter(|c| c.core) {
                        assert!(c.limb == 0. && c.rank == 0., "{c:?}");
                        // The foot is wider.
                        let round = f64::from(c.arm[0].hypot(c.arm[2]));
                        let thin = c.position[1] < 1. || round < 0.7 * class.tree().dbh;
                        assert!(thin, "{}: {c:?}", kind.name);
                    }
                    assert!(level.corners.iter().all(|c| !c.firm || c.limb == 0.));
                }
            }
        }
    }
    #[test]
    fn outer_pine_shoots_change_one_at_a_time() {
        let class = Class::of(&Tree::aged(&PINE, 40.), 2, false);
        let near = class.draw(Levels::Finest);
        let leaves = near.levels[0].corners.iter().filter(|c| c.cut).step_by(8);
        let mut outer = vec![];
        assert_eq!(leaves.clone().count(), near.shoots.len());
        for (leaf, shoot) in leaves.zip(&near.shoots) {
            assert_eq!(leaf.rank, shoot.rank);
            if !leaf.grows {
                assert!(leaf.rank <= 0.20);
                outer.push(leaf.rank);
            }
        }
        outer.sort_unstable_by(f32::total_cmp);
        outer.dedup();
        assert!(outer.len() > 8, "only {} switching ranks", outer.len());
    }

    /// Or the thin ones would be left with their lower ends in the air.
    #[test]
    fn thick_limbs_go_last() {
        for kind in [&SPRUCE, &PINE, &BIRCH, &OAK, &HAZEL] {
            let bow = Bow::new(&Tree::aged(kind, 60.), 3);
            let parts = mesh(
                &Tree::aged(kind, 60.),
                3,
                Detail::Near,
                Dress {
                    leaves: 1.,
                    snow: 0.,
                },
            );
            let (corners, _) = corners(&parts, &mut vec![], Some(&bow));
            // Stem, skirt, thick limbs and thin ones come in this order.
            // A spray on the rim keeps its size and is present from the
            // first rank. Its removal order is independent of the wood.
            assert!(corners.iter().any(|c| c.cut && !c.grows && c.rank == 0.));
            let ranks: Vec<f32> = corners
                .iter()
                .filter(|c| !c.cut && !c.core && !c.grows && !c.firm)
                .map(|c| c.rank)
                .collect();
            assert!(ranks.len() > 100 && ranks.is_sorted(), "{}", kind.name);
            // Ridges of snow on them do the same. They have six corners, cushions more.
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
            let ridge = |k: usize| of.iter().filter(|&&p| p == of[k]).take(7).count() == 6;
            let (corners, _) = super::corners(&snow, &mut vec![], Some(&bow));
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
    #[test]
    fn stand_record_matches_stem_class_and_stretch() {
        use oxel_ground::Location;
        use oxel_plants::{
            forest::looks,
            grove::{Name, Stem},
            stand::{StandTree, State},
        };
        for kind in [&SPRUCE, &PINE, &BIRCH, &OAK, &HAZEL] {
            for years in [15., 55.] {
                let stem = Stem {
                    name: Name {
                        tile: [0, 0],
                        place: 1,
                    },
                    tree: Tree::aged(kind, years),
                    at: Location::new(4., 0., 6.),
                    yaw: 1.2,
                    leans: [0.; 2],
                    seed: 4242,
                };
                let rec = StandTree::from_stem(&stem, [0, 0], 10., State::Standing);
                let direct = Class::of(&stem.tree, looks(stem.seed), false);
                let from_rec = Class::of_stand(&rec, false);
                assert_eq!(
                    direct, from_rec,
                    "class mismatch for {} {years}y",
                    kind.name
                );
                let a = direct.stretch(&stem.tree);
                let b = from_rec.stretch(&rec.to_tree());
                assert!((a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01);
            }
        }
    }
}

#[cfg(test)]
#[test]
fn palm_fronds_keep_their_ends_when_the_lens_moves() {
    use oxel_plants::species::PALM;
    for years in [3., 7., 25., 50.] {
        let class = Class::of(&Tree::lit(&PALM, years, 1.), 2, false);
        let near = class.draw(Levels::Finest);
        let rest = class.draw(Levels::Most);
        let mut collar = std::collections::BTreeMap::new();
        for level in near.levels.iter().chain(&rest.levels) {
            let crown = level.corners.iter().filter(|c| c.cut);
            let mut on = std::collections::BTreeMap::new();
            for c in crown.clone() {
                let rib = (255. * c.limb).round() as usize;
                assert!(rib < 32);
                assert_eq!(*on.entry(rib).or_insert(c.hangs), c.hangs);
            }
            assert!(on.len() >= 8 && on.keys().copied().eq(0..on.len()));
            assert!(on.values().zip(on.values().skip(1)).all(|(a, b)| a > b));
            if collar.is_empty() {
                collar = on;
            } else {
                assert_eq!(collar, on);
            }
            assert!(
                crown.clone().all(|c| !c.grows && c.rank == 0.),
                "a palm frond was thinned or stretched at age {years}"
            );
        }
    }
}
