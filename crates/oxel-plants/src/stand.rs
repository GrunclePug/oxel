//! Standing trees in 16 bytes each, enough to draw them far away.
use crate::{
    forest::looks,
    grove::{SIDE, Stem, Tile, corner},
    species::{BIRCH, HAZEL, OAK, PALM, PINE, SITKA, SPRUCE, Species, Tree},
};
use oxel_ground::CELL;
use std::f64::consts::{PI, TAU};

/// By the low 4 bits of `kind_bits`.
pub const SPECIES: [&Species; 7] = [&SPRUCE, &SITKA, &PINE, &BIRCH, &OAK, &HAZEL, &PALM];
/// Years since death by bits 2 and 3 of `state_bits`, as in the classes of the renderer.
pub const DEAD_STAGES: [u8; 4] = [0, 2, 7, 14];

/// One tree of a tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StandTree {
    /// Where it is in the tile, in 65535 parts of its side.
    pub x: u16,
    pub z: u16,
    /// Elevation of its foot, m.
    pub ground_y: f32,
    pub height_cm: u16,
    pub dbh_tenth_mm: u16,
    /// Species in 4 bits, looks in 3, and whether it grew in the open.
    pub kind_bits: u8,
    /// Two bits of 0, the stage of a dead one in 2 and its leaves in 4.
    pub state_bits: u8,
    /// A whole turn is 255.
    pub yaw: u8,
    pub tint: u8,
}

fn share(v: f64, whole: f64) -> u16 {
    ((v / whole).clamp(0., 1.) * f64::from(u16::MAX)).round() as u16
}
fn count(v: f64) -> u16 {
    v.round().clamp(1., f64::from(u16::MAX)) as u16
}
impl StandTree {
    /// A tree at metres from the corner of its tile, its foot at an elevation.
    pub fn new(tree: &Tree, looks: u32, [x, y, z]: [f64; 3], yaw: f64, tint: u8) -> Self {
        let side = SIDE as f64 * CELL;
        let is = |s: &&Species| s.name == tree.kind.name;
        let species = SPECIES.iter().position(is).unwrap_or(0) as u8;
        let open = u8::from(tree.open > 0.5) << 7;
        let off = |stage: &usize| (f64::from(DEAD_STAGES[*stage]) - tree.dead).abs();
        let near = (1..DEAD_STAGES.len()).min_by(|a, b| off(a).total_cmp(&off(b)));
        let state_bits = match near {
            Some(stage) if tree.dead > 0. => (stage as u8) << 2,
            _ => 15 << 4,
        };
        Self {
            x: share(x, side),
            z: share(z, side),
            ground_y: y as f32,
            height_cm: count(tree.height * 100.),
            dbh_tenth_mm: count(tree.dbh * 1e4),
            kind_bits: species | ((looks as u8 & 7) << 4) | open,
            state_bits,
            yaw: (yaw.rem_euclid(TAU) / TAU * f64::from(u8::MAX)).round() as u8,
            tint,
        }
    }
    pub fn looks(&self) -> u32 {
        u32::from((self.kind_bits >> 4) & 7)
    }
    pub fn to_tree(&self) -> Tree {
        let kind = usize::from(self.kind_bits & 15);
        Tree {
            kind: SPECIES.get(kind).copied().unwrap_or(&SPRUCE),
            dbh: f64::from(self.dbh_tenth_mm) * 1e-4,
            height: f64::from(self.height_cm) * 1e-2,
            dead: f64::from(DEAD_STAGES[usize::from((self.state_bits >> 2) & 3)]),
            open: f64::from(self.kind_bits >> 7),
        }
    }
}

/// The trees of a tile, and how much of the sky its ground sees, 255 for all of it.
#[derive(Clone, Debug, PartialEq)]
pub struct StandTile {
    pub sky: u8,
    pub trees: Vec<StandTree>,
}
impl StandTile {
    pub fn empty() -> Self {
        Self {
            sky: u8::MAX,
            trees: Vec::new(),
        }
    }
    pub fn from_stems(
        ground: fn(oxel_ground::Location) -> f64,
        tile: Tile,
        stems: &[Stem],
    ) -> Self {
        let area = (SIDE as f64 * CELL).powi(2);
        let crown = |s: &Stem| PI * (0.5 * s.tree.crown_width()).powi(2);
        let covered: f64 = stems.iter().map(crown).sum();
        let open = (1. - (1. - 0.25) * (covered / area).min(1.)).clamp(0., 1.);
        let pack = |s: &Stem| {
            let [x, _, z] = s.at.relative_to(corner(tile));
            let tint = (s.seed >> 40) as u8;
            StandTree::new(&s.tree, looks(s.seed), [x, ground(s.at), z], s.yaw, tint)
        };
        Self {
            sky: (open * f64::from(u8::MAX)).round() as u8,
            trees: stems.iter().map(pack).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grove::Name;

    #[test]
    fn stand_tile_round_trips_all_species() {
        let tile = [3, -5];
        let base = corner(tile);
        let mut stems = Vec::new();
        for (i, kind) in SPECIES.iter().enumerate() {
            let mut tree = Tree::aged(kind, 45.);
            if i % 2 == 1 {
                tree.open = 1.;
            }
            if i == 2 {
                tree = tree.died(6.5);
            }
            stems.push(Stem {
                name: Name {
                    tile,
                    place: i as u32,
                },
                tree,
                at: base.translated([2. + 3. * i as f64, 0., 4. + 2. * i as f64]),
                yaw: 0.7 * i as f64,
                leans: [0.; 2],
                seed: 1000 + i as u64 * 97,
            });
        }
        let packed = StandTile::from_stems(|_| 123.5, tile, &stems);
        for (stem, rec) in stems.iter().zip(&packed.trees) {
            let tree = rec.to_tree();
            assert_eq!(tree.kind.name, stem.tree.kind.name);
            assert!((tree.height - stem.tree.height).abs() <= 0.011);
            assert!((tree.dbh - stem.tree.dbh).abs() <= 0.0002);
            assert_eq!(rec.looks(), looks(stem.seed));
            assert_eq!(tree.dead > 0., stem.tree.dead > 0.);
            assert_eq!(tree.open > 0.5, stem.tree.open > 0.5);
            assert!((rec.ground_y - 123.5).abs() < 1e-4);
        }
    }
}
