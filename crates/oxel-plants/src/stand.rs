//! Compact, self-contained representation of standing trees for distant bands and `oxel-chunks`.
//!
//! Each tree occupies [`TREE_BYTES`] (16) bytes in little-endian wire layout:
//! - `0..2`  `x: u16` — local X inside the 35.84 m tile (`0..65535`, ~0.55 mm step)
//! - `2..4`  `z: u16` — local Z inside the 35.84 m tile (`0..65535`, ~0.55 mm step)
//! - `4..8`  `ground_y: f32` — elevation of the foot, metres
//! - `8..10` `height_cm: u16` — height in centimetres (`0..655.35 m`, 1 cm step)
//! - `10..12` `dbh_tenth_mm: u16` — stem DBH in 0.1 mm (`0..6.55 m`)
//! - `12`    `kind_bits: u8` — bits `0..4` species code, bits `4..7` looks (`0..5`), bit `7` open
//! - `13`    `state_bits: u8` — bits `0..2` [`State`], bits `2..4` dead stage (`0..3`), bits `4..8` leaves (`0..15`)
//! - `14`    `yaw: u8` — rotation about Y (`0..255` -> `0..2π`)
//! - `15`    `tint: u8` — colour variation byte (`(seed >> 40) & 255`)
//!
//! A tile payload begins with an 8-byte header (`[VERSION, flags, sky, 0]` + `count: u32`) followed
//! by `count` records, so `oxel-chunks` can store or stream one brick per tile without decoding
//! roots, wood, or contacts.
use crate::{
    forest::{LOOKS, looks},
    grove::{SIDE, Stem, Tile, corner},
    species::{BIRCH, HAZEL, OAK, PALM, PINE, SITKA, SPRUCE, Species, Tree},
};
use oxel_ground::CELL;
use std::f32::consts::TAU;

/// Wire format version for [`StandTile::encode`] / [`StandTile::decode`].
pub const VERSION: u8 = 1;
/// Bytes in a [`StandTile`] header.
pub const TILE_HEADER_BYTES: usize = 8;
/// Bytes per tree in a [`StandTile`] payload.
pub const TREE_BYTES: usize = 16;

/// Known species table indexed by the low 4 bits of `kind_bits`.
pub const SPECIES: [&Species; 7] = [&SPRUCE, &SITKA, &PINE, &BIRCH, &OAK, &HAZEL, &PALM];
/// Dead-tree age stages in years indexed by bits `2..4` of `state_bits`, matching `Class`.
pub const DEAD_STAGES: [u8; 4] = [0, 2, 7, 14];

/// Lifecycle state of one tree in a compact band record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    Standing = 0,
    Felled = 1,
    Broken = 2,
    Uprooted = 3,
}
impl State {
    pub fn from_bits(bits: u8) -> Self {
        match bits & 3 {
            0 => Self::Standing,
            1 => Self::Felled,
            2 => Self::Broken,
            _ => Self::Uprooted,
        }
    }
}

/// One tree in 16 bytes: enough to derive its exact rendering class, stretch, pose, and state
/// without carrying roots, wood, sway, or contact state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StandTree {
    pub x: u16,
    pub z: u16,
    pub ground_y: f32,
    pub height_cm: u16,
    pub dbh_tenth_mm: u16,
    pub kind_bits: u8,
    pub state_bits: u8,
    pub yaw: u8,
    pub tint: u8,
}

impl StandTree {
    /// Pack a standing [`Stem`] inside `tile` with ground elevation `ground_y` (metres).
    pub fn from_stem(stem: &Stem, tile: Tile, ground_y: f64, state: State) -> Self {
        let side = SIDE as f64 * CELL;
        let [dx, _, dz] = stem.at.relative_to(corner(tile));
        let quant = |v: f64| ((v / side).clamp(0., 1.) * f64::from(u16::MAX)).round() as u16;
        let species = species_code(stem.tree.kind);
        let look = (looks(stem.seed) as u8) & 7;
        let open = u8::from(stem.tree.open > 0.5) << 7;
        let dead = dead_stage(stem.tree.dead) << 2;
        let leaves = if stem.tree.dead > 0. { 0 } else { 15 << 4 };
        let yaw_norm = stem.yaw.rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU;
        Self {
            x: quant(dx),
            z: quant(dz),
            ground_y: ground_y as f32,
            height_cm: (stem.tree.height * 100.)
                .round()
                .clamp(1., f64::from(u16::MAX)) as u16,
            dbh_tenth_mm: (stem.tree.dbh * 1e4).round().clamp(1., f64::from(u16::MAX)) as u16,
            kind_bits: (species & 15) | (look << 4) | open,
            state_bits: (state as u8 & 3) | dead | leaves,
            yaw: (yaw_norm * f64::from(u8::MAX)).round() as u8,
            tint: ((stem.seed >> 40) & 255) as u8,
        }
    }
    /// Local X and Z inside the tile, metres.
    pub fn local_xz(&self) -> [f32; 2] {
        let side = SIDE as f32 * CELL as f32;
        [
            f32::from(self.x) / f32::from(u16::MAX) * side,
            f32::from(self.z) / f32::from(u16::MAX) * side,
        ]
    }
    pub fn species(&self) -> &'static Species {
        let code = usize::from(self.kind_bits & 15);
        SPECIES.get(code).copied().unwrap_or(&SPRUCE)
    }
    pub fn looks(&self) -> u32 {
        u32::from((self.kind_bits >> 4) & 7)
    }
    pub fn open(&self) -> bool {
        (self.kind_bits >> 7) != 0
    }
    pub fn state(&self) -> State {
        State::from_bits(self.state_bits)
    }
    pub fn dead_stage(&self) -> usize {
        usize::from((self.state_bits >> 2) & 3)
    }
    pub fn leaves(&self) -> f32 {
        f32::from(self.state_bits >> 4) / f32::from(15u8)
    }
    pub fn yaw_rad(&self) -> f32 {
        f32::from(self.yaw) / f32::from(u8::MAX) * TAU
    }
    pub fn tint_norm(&self) -> f32 {
        f32::from(self.tint) / f32::from(u8::MAX)
    }
    /// Reconstruct the [`Tree`] parameters for class lookup and stretching.
    pub fn to_tree(&self) -> Tree {
        let height = f64::from(self.height_cm) * 1e-2;
        let dbh = f64::from(self.dbh_tenth_mm) * 1e-4;
        let mut tree = Tree::new(self.species(), dbh, height);
        tree.open = f64::from(u8::from(self.open()));
        tree.dead = f64::from(DEAD_STAGES[self.dead_stage()]);
        tree
    }
    pub fn to_le_bytes(&self) -> [u8; TREE_BYTES] {
        let mut out = [0u8; TREE_BYTES];
        out[0..2].copy_from_slice(&self.x.to_le_bytes());
        out[2..4].copy_from_slice(&self.z.to_le_bytes());
        out[4..8].copy_from_slice(&self.ground_y.to_le_bytes());
        out[8..10].copy_from_slice(&self.height_cm.to_le_bytes());
        out[10..12].copy_from_slice(&self.dbh_tenth_mm.to_le_bytes());
        out[12] = self.kind_bits;
        out[13] = self.state_bits;
        out[14] = self.yaw;
        out[15] = self.tint;
        out
    }
    pub fn from_le_bytes(bytes: [u8; TREE_BYTES]) -> Self {
        Self {
            x: u16::from_le_bytes([bytes[0], bytes[1]]),
            z: u16::from_le_bytes([bytes[2], bytes[3]]),
            ground_y: f32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            height_cm: u16::from_le_bytes([bytes[8], bytes[9]]),
            dbh_tenth_mm: u16::from_le_bytes([bytes[10], bytes[11]]),
            kind_bits: bytes[12],
            state_bits: bytes[13],
            yaw: bytes[14],
            tint: bytes[15],
        }
    }
}

/// Compact tile payload ready for both distant GPU rendering and `oxel-chunks` bricks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StandTile {
    /// Canopy sky occlusion quantized to `0..255` (`255` = open sky).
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
        let covered: f64 = stems
            .iter()
            .map(|s| std::f64::consts::PI * (0.5 * s.tree.crown_width()).powi(2))
            .sum();
        let open = (1. - (1. - 0.25) * (covered / area).min(1.)).clamp(0., 1.);
        let sky = (open * f64::from(u8::MAX)).round() as u8;
        let trees = stems
            .iter()
            .map(|s| StandTree::from_stem(s, tile, ground(s.at), State::Standing))
            .collect();
        Self { sky, trees }
    }
    pub fn sky_norm(&self) -> f32 {
        f32::from(self.sky) / f32::from(u8::MAX)
    }
    /// Write little-endian bytes suitable for an `oxel-chunks` brick.
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.clear();
        let count = u32::try_from(self.trees.len()).unwrap_or(u32::MAX);
        out.reserve(TILE_HEADER_BYTES + (count as usize) * TREE_BYTES);
        out.extend_from_slice(&[VERSION, 0, self.sky, 0]);
        out.extend_from_slice(&count.to_le_bytes());
        for tree in self.trees.iter().take(count as usize) {
            out.extend_from_slice(&tree.to_le_bytes());
        }
    }
    /// Read a tile payload encoded with [`Self::encode`].
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < TILE_HEADER_BYTES || bytes[0] != VERSION || bytes[1] != 0 || bytes[3] != 0
        {
            return None;
        }
        let sky = bytes[2];
        let count = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        let body = &bytes[TILE_HEADER_BYTES..];
        if body.len() != count.checked_mul(TREE_BYTES)? {
            return None;
        }
        let mut trees = Vec::with_capacity(count);
        for &raw in body.as_chunks::<TREE_BYTES>().0 {
            let rec = StandTree::from_le_bytes(raw);
            if !rec.ground_y.is_finite()
                || rec.height_cm == 0
                || rec.dbh_tenth_mm == 0
                || usize::from(rec.kind_bits & 15) >= SPECIES.len()
                || rec.looks() >= LOOKS
            {
                return None;
            }
            trees.push(rec);
        }
        Some(Self { sky, trees })
    }
}

fn species_code(kind: &'static Species) -> u8 {
    SPECIES
        .iter()
        .position(|s| s.name == kind.name)
        .unwrap_or(0) as u8
}

fn dead_stage(years: f64) -> u8 {
    if years <= 0. {
        return 0;
    }
    (1..DEAD_STAGES.len())
        .min_by(|&a, &b| {
            (f64::from(DEAD_STAGES[a]) - years)
                .abs()
                .total_cmp(&(f64::from(DEAD_STAGES[b]) - years).abs())
        })
        .unwrap_or(1) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grove::Name;

    #[test]
    fn stand_tile_round_trips_all_species_and_states() {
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
        let mut packed = StandTile::from_stems(|_| 123.5, tile, &stems);
        packed.trees[1].state_bits = (packed.trees[1].state_bits & !3) | State::Felled as u8;
        let mut bytes = Vec::new();
        packed.encode(&mut bytes);
        assert_eq!(bytes.len(), TILE_HEADER_BYTES + stems.len() * TREE_BYTES);
        let decoded = StandTile::decode(&bytes).expect("valid payload");
        assert_eq!(decoded, packed);
        assert_eq!(decoded.trees[1].state(), State::Felled);
        for (stem, rec) in stems.iter().zip(&decoded.trees) {
            let tree = rec.to_tree();
            assert_eq!(tree.kind.name, stem.tree.kind.name);
            assert!((tree.height - stem.tree.height).abs() <= 0.011);
            assert!((tree.dbh - stem.tree.dbh).abs() <= 0.0002);
            assert_eq!(rec.looks(), looks(stem.seed));
            assert_eq!(rec.open(), stem.tree.open > 0.5);
            assert!((rec.ground_y - 123.5).abs() < 1e-4);
        }
    }
}
