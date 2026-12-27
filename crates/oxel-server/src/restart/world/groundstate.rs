//! Changed cells since generation, grouped by physical tile for saving.
//! Two peers can be at different revisions without retaining a frame queue.
use crate::restart::{
    cadence::{Cadence, millis},
    store::*,
};
use crate::save::Saves;
use anyhow::{Result, ensure};
use oxel_chunks::{Commit, WorldStore};
use oxel_ground::{Domain, GroundCell, systems::state};
use oxel_server::Cell;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
type Key = [i128; 2];

#[derive(Default)]
struct Tile {
    cells: BTreeMap<Key, (u64, GroundCell)>,
    dirty: bool,
}

#[derive(Default)]
pub struct Land {
    slots: BTreeMap<Key, usize>,
    tiles: Vec<Tile>,
    cursor: u64,
}

#[derive(Serialize, Deserialize)]
pub struct Index {
    pub tick: u64,
    pub cadence: Cadence,
    pub dug: [u32; 2],
    slots: BTreeMap<Key, usize>,
}

impl Land {
    pub fn scan(&mut self, world: &Domain, tick: u64) {
        self.cursor = world.visit_edits(self.cursor, |at, value| {
            let key = at.map(|x| x >> 4);
            let old = self
                .slots
                .get(&key)
                .and_then(|&i| self.tiles[i].cells.get(&at));
            if old.is_some_and(|(_, c)| *c == value) {
                return;
            }
            if old.is_none() && value == world.generated_cell(at) {
                return;
            }
            let i = *self.slots.entry(key).or_insert_with(|| {
                self.tiles.push(Tile::default());
                self.tiles.len() - 1
            });
            let tile = &mut self.tiles[i];
            tile.cells.insert(at, (tick, value));
            tile.dirty = true;
        });
        // A display stamp finds new edits. Confinement can then fade without
        // changing the picture, and archiving a dormant tile rounds some
        // values. Read back the settled solver rows even in these two cases.
        for tile in &mut self.tiles {
            for (&at, row) in &mut tile.cells {
                let current = world.physics_cell(at);
                if row.1 != current {
                    *row = (tick, current);
                    tile.dirty = true;
                }
            }
        }
    }

    pub fn changes(&self, since: Option<u64>) -> Vec<Cell> {
        self.tiles
            .iter()
            .flat_map(|t| t.cells.iter())
            .filter_map(|(&at, &(tick, c))| since.is_none_or(|then| tick > then).then_some((at, c)))
            .collect()
    }

    pub fn save(&mut self, saves: &mut Saves, tick: u64, cadence: Cadence, dug: [u32; 2]) {
        let index = Index {
            tick,
            cadence,
            dug,
            slots: self.slots.clone(),
        };
        saves.row(
            millis(tick),
            (CLOCK, 0),
            index.slots.len() * size_of::<(Key, usize)>(),
            move || Ok(state::encode(*b"MAPS", 1, &index)?),
        );
        for (i, tile) in self.tiles.iter_mut().enumerate() {
            if !std::mem::take(&mut tile.dirty) {
                continue;
            }
            let cells: Vec<Cell> = tile.cells.iter().map(|(&at, &(_, c))| (at, c)).collect();
            saves.row(
                millis(tick),
                (SOIL, i),
                size_of_val(cells.as_slice()),
                move || Ok(state::encode(*b"TILE", 1, &cells)?),
            );
        }
    }

    pub fn load(world: &mut Domain, db: &WorldStore, head: Commit) -> Result<(Self, Index)> {
        let index: Index = state::decode(*b"MAPS", 1, &read(db, head, CLOCK, 0)?)?;
        let mut land = Self {
            slots: index.slots.clone(),
            tiles: (0..index.slots.len()).map(|_| Tile::default()).collect(),
            cursor: 0,
        };
        for (&key, &i) in &land.slots {
            ensure!(
                i < land.tiles.len() && land.tiles[i].cells.is_empty(),
                "bad tile slot"
            );
            let cells: Vec<Cell> = state::decode(*b"TILE", 1, &read(db, head, SOIL, i)?)?;
            ensure!(!cells.is_empty() && cells.len() <= 256, "bad tile size");
            for (at, c) in cells {
                ensure!(
                    at.map(|x| x >> 4) == key
                        && land.tiles[i].cells.insert(at, (index.tick, c)).is_none(),
                    "misplaced cell"
                );
            }
        }
        ensure!(world.replace_cells(&land.changes(None)), "bad cell on disk");
        Ok((land, index))
    }
}
