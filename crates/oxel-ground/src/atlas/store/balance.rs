//! Per-tile stock changes from the generator, in nanolitres. There is one
//! conserved quantity for all water phases together and one per mineral.
//! Suspended sediment already belongs to its mineral. Count it only once.
use super::*;
use oxel_chunks::{Merge, Quantity, Supply};

const SCALE: f64 = 1_000_000_000_000.;
const WATER: u16 = 128;
const LIVE_GROUND: u16 = 1;
const STOCKS: usize = 5;
pub(super) type Amounts = [i64; STOCKS];

pub(super) fn schema() -> impl Iterator<Item = Quantity> {
    let merge = Merge::Add;
    (WATER..WATER + STOCKS as u16).map(move |id| Quantity { id, merge })
}

pub(super) fn band(i: usize) -> Band {
    let quantity = WATER + i as u16;
    Band { quantity, step: 16 }
}

pub(super) fn count(a: &crate::Inventory) -> io::Result<Amounts> {
    let [g, s, d, m] = a.minerals_m3;
    let amounts = [a.water_equivalent_m3(), g, s, d, m].map(|v| (v * SCALE).round());
    if !(amounts.iter()).all(|n| (i64::MIN as f64..-(i64::MIN as f64)).contains(n)) {
        return Err(invalid("ground amount out of range"));
    }
    Ok(amounts.map(|n| n as i64))
}

/// A stock that did not change has no band.
pub(super) fn insert(bands: &mut bands::Bands, balance: &crate::Inventory) -> io::Result<()> {
    let amounts = count(balance)?.into_iter().enumerate();
    let changed = amounts.filter(|(_, n)| *n != 0);
    bands.extend(changed.map(|(i, n)| (band(i), n.to_le_bytes().to_vec())));
    Ok(())
}

pub(super) fn verify(bands: &mut bands::Bands, balance: &crate::Inventory) -> io::Result<()> {
    for (i, n) in count(balance)?.into_iter().enumerate() {
        let found = bands.remove(&band(i));
        if found.as_deref() != (n != 0).then_some(&n.to_le_bytes()[..]) {
            return Err(invalid("ground amount does not match its quantities"));
        }
    }
    Ok(())
}

/// What belongs in a root, measured before choosing sheets for the writer.
pub(super) type Frame = KeyMap<crate::Inventory>;

/// Expand only the persisted columns and rubble to level 0 without cloning
/// solver-only patch buffers or mutating the live patch.
fn exact_columns(patch: &Patch) -> (Shared<Vec<GroundCell>>, Rubble) {
    if patch.level == 0 {
        return (patch.data.clone(), patch.rubble.clone());
    }
    let from = patch.level;
    let wide = SIDE >> from;
    let above = |k: usize| [((k / SIDE) >> from) * wide + ((k % SIDE) >> from), k];
    let pairs = (0..SIDE * SIDE).map(above);
    let active = pairs.clone().filter(|_| patch.soil_active);
    let mut rubble = patch.rubble.at_level(SIDE * SIDE, active);
    rubble.grows_from(&patch.rubble, pairs);
    let mut data = patch.data.clone();
    for level in (1..=from).rev() {
        let fold = patch.finer[level - 1].clone();
        data = fold.promote(&data, SIDE >> level, &patch.shapes[level - 1]);
    }
    (data, rubble)
}

impl Atlas {
    /// The balance of everything that waits for a root, and the sheets of the live patches.
    pub(super) fn measure(
        &self,
        live: &[usize],
        retiring: impl Iterator<Item = (Key, crate::Inventory)>,
    ) -> (Frame, Vec<Tile>) {
        let store = self.store.as_ref().expect("attached");
        #[cfg(test)]
        store.measurements.fetch_add(1, Relaxed);
        let staged = store.staged.tiles.iter();
        let mut frame: Frame = staged.map(|(&k, t)| (k, t.difference())).collect();
        frame.extend(retiring);
        let boxed = self.site.is_fine();
        let sheets = workers::map(live, 8, |&i| {
            // The writer counts the same columns again.
            let t = &self.patches[i];
            let (data, rubble) = exact_columns(t);
            Tile {
                page: Default::default(),
                archive: Some(Archive::of(data, rubble, t)),
                fine: boxed.then(|| Arc::new(self.fine_box(t))),
                reliefs: if boxed {
                    Shapes::default()
                } else {
                    self.shapes(t.key)
                },
                prints: None,
            }
        });
        let keys = live.iter().map(|&i| self.patches[i].key);
        frame.extend(keys.zip(sheets.iter().map(Tile::difference)));
        (frame, sheets)
    }

    fn fine_box(&self, t: &Patch) -> FineBox {
        let leaves = self.leaves.iter().enumerate();
        let leaves = leaves.filter(|(_, l)| self.split.host(l.key) == t.key);
        let cells = |i: usize, l: &Patch| {
            // The solver can defer a tiny change of water or
            // snow above this leaf until the next contact.
            if l.heard == t.edits {
                return l.data.clone();
            }
            let cells = (0..SIDE * SIDE).map(|j| self.leaf_cell(i, j));
            cells.collect::<Vec<_>>().into()
        };
        FineBox {
            baseline: t.baseline,
            split: self.split,
            leaves: leaves
                .map(|(i, l)| (l.key, (cells(i, l), l.rubble.clone())))
                .collect(),
        }
    }
}

/// A retirement transfers stock between the live solver and its durable
/// sheets. The solver gives this account before encoding any fine samples.
#[derive(Default)]
pub(super) struct Transfer([i128; STOCKS]);

impl Transfer {
    pub(super) fn change(&mut self, before: Amounts, after: Amounts) {
        self.include(Self(std::array::from_fn(|i| {
            i128::from(after[i]) - i128::from(before[i])
        })));
    }

    pub(super) fn include(&mut self, other: Self) {
        for (n, change) in self.0.iter_mut().zip(other.0) {
            *n += change;
        }
    }

    pub(super) fn supplies(&self) -> Vec<Supply> {
        let amounts = self.0.into_iter().enumerate();
        let supply = |(i, amount)| Supply {
            quantity: band(i).quantity,
            source: LIVE_GROUND,
            amount,
        };
        amounts.filter(|(_, n)| *n != 0).map(supply).collect()
    }
}
