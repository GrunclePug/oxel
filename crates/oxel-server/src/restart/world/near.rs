//! The live tree is a projection of the Domain for nearby pictures. Each
//! changed band is also staged with the next exact ground checkpoint.
use crate::{Cell, Key, Surface, Window, tile, visible::Base};
use crate::{restart::store::*, save::Saves};
use anyhow::{Context, Result, ensure};
use oxel_chunks::{Address, Band, Commit, Edit, Layout, Merge, Quantity, WorldStore};
use oxel_ground::{Domain, Location, systems::state};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

type Samples = BTreeMap<u8, Surface>;
type Place = (Key, u32);
const STEPS: [u32; 5] = [16, 8, 4, 2, 1];

fn address([x, z]: Key) -> Address {
    Address::flat(0, [x, z, 0])
}
fn band(step: u32) -> Band {
    Band {
        quantity: PICTURE,
        step,
    }
}
fn place([x, z]: Key) -> (Place, u8) {
    static ORDER: LazyLock<[(u32, u8); 256]> = LazyLock::new(|| {
        let layout = Layout::new([16, 16, 1], 16, 1).expect("picture tile");
        std::array::from_fn(|i| {
            let index = layout
                .index([i as u32 % 16, i as u32 / 16, 0])
                .expect("local coordinate");
            let step = STEPS
                .into_iter()
                .find(|&s| layout.band_range(s).expect("band").contains(&index))
                .expect("covered");
            (step, i as u8)
        })
    });
    let (step, row) = ORDER[((x & 15) + 16 * (z & 15)) as usize];
    ((tile([x, z]), step), row)
}
fn global([x, z]: Key, i: u8) -> Key {
    [16 * x + i128::from(i % 16), 16 * z + i128::from(i / 16)]
}

#[derive(Clone, Copy)]
pub struct Receipt {
    pub cut: Commit,
    pub area: Window,
}

pub struct Pictures {
    tree: WorldStore,
    empty: Commit,
    cut: Commit,
    bands: BTreeMap<Place, Samples>,
    // A bounded working set of immutable generator values. The slot is
    // only a hint. Verify the full coordinate, including on distant maps.
    bases: Vec<Option<(Key, Base)>>,
    // All peers on the previous root can use the same sorted changes.
    delta: Vec<Cell>,
    parent: Commit,
    pending: BTreeMap<Place, Vec<u8>>,
    collected: u64,
}

impl Pictures {
    pub fn open(disk: &WorldStore, head: Commit) -> Result<Self> {
        let tree = WorldStore::memory(
            3,
            71,
            1,
            &[Quantity {
                id: PICTURE,
                merge: Merge::Replace,
            }],
        )?;
        let empty = tree.head()?;
        let mut store = Self {
            tree,
            empty,
            cut: empty,
            bands: BTreeMap::new(),
            bases: vec![None; 256 * 256],
            delta: Vec::new(),
            parent: empty,
            pending: BTreeMap::new(),
            collected: 0,
        };
        if head.version > 0 {
            let start = disk.at(0)?.context("no generator root")?;
            // Rebuild only the compact display index on a host restart.
            disk.walk(start.root, head.root, |a| {
                let [x, z, _] = a.ijh();
                if a != address([x, z]) {
                    return Ok(());
                }
                for (b, bytes) in disk.read_cube(head.root, a)? {
                    if b.quantity != PICTURE {
                        continue;
                    }
                    let samples: Samples = state::decode(*b"SEEN", 2, &bytes)?;
                    if !samples
                        .keys()
                        .all(|&i| place(global([x, z], i)) == (([x, z], b.step), i))
                    {
                        return Err(state::invalid("wrong display band"));
                    }
                    store.bands.insert(([x, z], b.step), samples);
                    store.pending.insert(([x, z], b.step), bytes);
                }
                Ok(())
            })?;
            store.publish(store.pending.keys().copied().collect())?;
            store.pending.clear();
        }
        Ok(store)
    }

    pub fn scan(&mut self, world: &mut Domain) -> Result<()> {
        self.parent = self.cut;
        self.delta.clear();
        let mut dirty = BTreeSet::new();
        world.drain_edits(|world, at, cell| {
            let (key, row) = place(at);
            let slot = &mut self.bases[((at[1] & 255) * 256 + (at[0] & 255)) as usize];
            let base = match *slot {
                Some((point, base)) if point == at => base,
                _ => {
                    let base = Base::read(&world.generated_cell(at));
                    *slot = Some((at, base));
                    base
                }
            };
            let new = base.difference(&cell);
            if self.bands.get(&key).and_then(|m| m.get(&row)).copied() == new {
                return;
            }
            let samples = self.bands.entry(key).or_default();
            dirty.insert(key);
            self.delta.push((at, new));
            if let Some(p) = new {
                samples.insert(row, p);
            } else {
                samples.remove(&row);
            }
        });
        if dirty.is_empty() {
            return Ok(());
        }
        self.delta.sort_unstable_by_key(|c| c.0);
        for &key in &dirty {
            let samples = &self.bands[&key];
            let bytes = if samples.is_empty() {
                self.bands.remove(&key);
                vec![]
            } else {
                state::encode(*b"SEEN", 2, samples)?
            };
            self.pending.insert(key, bytes);
        }
        self.publish(dirty)
    }

    fn publish(&mut self, dirty: BTreeSet<Place>) -> Result<()> {
        let mut edits = Vec::with_capacity(dirty.len());
        for (key, step) in dirty {
            let bytes = &self.pending[&(key, step)];
            let a = address(key);
            let b = band(step);
            let values = (!bytes.is_empty()).then_some(bytes.as_slice());
            edits.push(Edit {
                address: a,
                band: b,
                values,
            });
        }
        if !edits.is_empty() {
            self.cut = self.tree.commit(self.cut, &edits, &[])?;
        }
        Ok(())
    }

    pub fn save(&mut self, saves: &mut Saves, now: u32) {
        for ((key, step), bytes) in std::mem::take(&mut self.pending) {
            saves.change(now, address(key), band(step), bytes);
        }
    }

    pub fn collect(&mut self, peers: impl Iterator<Item = Commit>) -> Result<()> {
        if self.cut.version - self.collected >= 256 {
            let pins: Vec<_> = peers.chain([self.empty]).collect();
            self.tree.collect(&pins)?;
            self.collected = self.cut.version;
        }
        Ok(())
    }

    pub fn receipt(&self, at: Location) -> Receipt {
        Receipt {
            cut: self.cut,
            area: Window::new(at, self.cut.root),
        }
    }

    fn samples(&self, c: Commit, key: Key, step: u32) -> Result<Samples> {
        Ok(match self.tree.read(c.root, address(key), band(step))? {
            Some(bytes) => state::decode(*b"SEEN", 2, &bytes)?,
            None => Samples::default(),
        })
    }

    pub fn changes(&self, seen: Option<Receipt>, area: Window) -> Result<Vec<Cell>> {
        ensure!(area.root == self.cut.root, "stale picture");
        if let Some(old) = seen
            && old.area.centre == area.centre
        {
            if old.cut == self.cut {
                return Ok(Vec::new());
            }
            if old.cut == self.parent {
                return Ok(self
                    .delta
                    .iter()
                    .copied()
                    .filter(|c| area.contains(tile(c.0)))
                    .collect());
            }
        }
        let [low, high] = area.corners().map(address);
        let before = seen.map_or(self.empty, |old| old.cut);
        let mut changed = BTreeSet::new();
        let mut visit = |old: Commit, entering: bool| {
            self.tree.changes(old.root, self.cut.root, low, high, |c| {
                let [x, z, _] = c.address.ijh();
                let key = [x, z];
                if !entering || seen.is_some_and(|s| !s.area.contains(key)) {
                    changed.insert((key, c.band.step));
                }
                Ok(())
            })
        };
        visit(before, false)?;
        if seen.is_some_and(|s| s.area.centre != area.centre) {
            visit(self.empty, true)?;
        }
        let mut out = vec![];
        for (key, step) in changed {
            let mut old = if seen.is_some_and(|s| s.area.contains(key)) {
                self.samples(before, key, step)?
            } else {
                Samples::default()
            };
            if let Some(current) = self.bands.get(&(key, step)) {
                for (&i, &p) in current {
                    if old.remove(&i) != Some(p) {
                        out.push((global(key, i), Some(p)));
                    }
                }
            }
            out.extend(old.into_keys().map(|i| (global(key, i), None)));
        }
        out.sort_unstable_by_key(|row| row.0);
        Ok(out)
    }
}

#[test]
fn a_root_only_sends_new_or_changed_nearby_samples() -> Result<()> {
    use crate::grounds::Grounds;
    let mut world = Domain::new_empty(Grounds);
    let dir = tempfile::tempdir()?;
    let disk = open(&dir.path().join("area"))?;
    let mut images = Pictures::open(&disk, disk.head()?)?;
    let points = [[-1, 0], [-2, 0], [400, 0]];
    let change = |at, amount| {
        let mut c = world.generated_cell(at);
        c.layer.bed += amount;
        c.sync();
        (at, c)
    };
    let initial = points.map(|k| change(k, 0.01));
    let tiny = change(points[0], 0.01001);
    let reset = change(points[0], 0.);
    assert!(world.replace_cells(&initial));
    images.scan(&mut world)?;
    let here = images.receipt(Location::ZERO);
    let far = images.receipt(Location::at_cell(400, 0));
    let first = images.changes(None, here.area)?;
    assert_eq!(first.len(), 2);
    assert!(images.changes(Some(here), here.area)?.is_empty());
    assert_eq!(images.changes(Some(here), far.area)?[0].0, points[2]);
    assert!(world.replace_cells(&[tiny]));
    images.scan(&mut world)?;
    assert_eq!(here.cut, images.cut);
    assert!(world.replace_cells(&[reset]));
    images.scan(&mut world)?;
    assert_eq!(
        images.changes(Some(here), images.receipt(Location::ZERO).area)?,
        vec![(points[0], None)]
    );
    Ok(())
}

#[test]
fn parking_six_tiles_from_the_hole_leaves_it_out_until_return() -> Result<()> {
    use crate::grounds::Grounds;
    let mut world = Domain::new_empty(Grounds);
    let dir = tempfile::tempdir()?;
    let disk = open(&dir.path().join("parked"))?;
    let mut pictures = Pictures::open(&disk, disk.head()?)?;
    let pit = super::mud(0., 26.);
    let mut hole = world.generated_cell(pit.cell);
    hole.layer.bed -= 0.138;
    hole.sync();
    assert!(world.replace_cells(&[(pit.cell, hole)]));
    pictures.scan(&mut world)?;
    let parked = pictures.receipt(Location::new(-25.47086222273112, 0., 38.49642711584812));
    let near = pictures.receipt(pit);
    assert_eq!(parked.area.centre[1] - near.area.centre[1], 6);
    assert!(pictures.changes(None, parked.area)?.is_empty());
    let returned = pictures.changes(Some(parked), near.area)?;
    assert_eq!(returned, pictures.changes(None, near.area)?);
    assert_eq!(returned.len(), 1);
    assert_eq!(returned[0].0, pit.cell);
    Ok(())
}

#[test]
fn digging_then_driving_matches_a_full_tile_scan_and_a_restart() -> Result<()> {
    use super::{Game, Scene};
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("samples");
    let mut game = Game::open(&file, 5, Scene::GROUNDS)?;
    let mut seen = None;
    let mut view = BTreeMap::new();
    for (phase, batches) in [("warm", 2), ("dig", 5), ("drive", 20)] {
        for k in 0..batches {
            game.apply(0, super::traffic::command(phase, 0, k))?;
            game.advance(3, None)?;
            let here = game.land.receipt(game.focus(0));
            // A peer occasionally misses two updates, then catches up.
            if k % 7 < 2 && phase == "drive" {
                continue;
            }
            view.retain(|&at, _| here.area.contains(tile(at)));
            for (at, change) in game.land.changes(seen, here.area)? {
                if let Some(value) = change {
                    view.insert(at, value);
                } else {
                    view.remove(&at);
                }
            }
            seen = Some(here);
            let mut count = 0;
            game.domain.visit_edits(0, |at, cell| {
                if here.area.contains(tile(at)) {
                    let expected = Surface::between(&game.domain.generated_cell(at), &cell);
                    assert_eq!(
                        view.get(&at).copied(),
                        expected,
                        "tick {} cell {at:?}",
                        game.tick
                    );
                    count += usize::from(expected.is_some());
                }
            });
            assert!(count > 0 || phase == "warm");
            assert_eq!(view.len(), count);
        }
    }
    game.save(true)?;
    let expected = game.view(0, None)?.cells;
    game.saves.finish()?;
    let restored = Game::open(&file, 5, Scene::GROUNDS)?;
    assert_eq!(restored.view(0, None)?.cells, expected);
    restored.saves.finish()?;
    Ok(())
}
