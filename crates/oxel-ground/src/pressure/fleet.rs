//! Water held back by a group of vehicles. The spatial index only narrows
//! the search. The order in which holders arrived still decides ties.
use super::{Atlas, Holder, Key, add};
use crate::atlas::{KeyMap, distance, tile};

/// From anywhere in a tile, a holder in it or a neighbouring tile is at
/// most 2√2 tile widths away. A holder four tiles over is at least three
/// widths away. Outside that neighbourhood keep the full search.
const REACH: i128 = 3;

fn square(at: Key, reach: i128) -> impl Iterator<Item = Key> {
    (-reach..=reach).flat_map(move |x| (-reach..=reach).map(move |z| add(at, x, z)))
}

pub(crate) fn check_contact(t: &mut crate::atlas::Patch) {
    t.contacted = t
        .data
        .iter()
        .any(|c| c.env.displacement != 0. || c.env.previous_displacement != 0.);
}

#[derive(Default)]
pub(crate) struct Fleet {
    /// Holder slots linked by the tile their centre is in.
    heads: KeyMap<usize>,
    next: Vec<Option<usize>>,
    /// Contacted tiles with no centre in the tile or its eight neighbours.
    /// For instance, a boat can be much longer than a car.
    far: KeyMap<usize>,
    recent: Vec<usize>,
    slots: Vec<usize>,
    nearby: Vec<Holder>,
    pub tiles: Vec<usize>,
    #[cfg(test)]
    probes: usize,
    #[cfg(test)]
    pub comparisons: std::sync::atomic::AtomicUsize,
}

impl Fleet {
    pub fn start(&mut self, map: &Atlas) -> bool {
        self.heads.clear();
        self.next.clear();
        self.far.clear();
        self.recent.clear();
        for (i, h) in map.holders.iter().enumerate() {
            self.next.push(self.heads.insert(tile(h.at.cell), i));
        }
        let mut dry = true;
        for (i, t) in map.patches.iter().enumerate() {
            if t.contacted {
                self.contact(t.key, i);
                dry = false;
            }
        }
        dry
    }

    pub fn contact(&mut self, key: Key, index: usize) {
        self.recent.push(index);
        self.check(key, index);
    }

    /// Index a newly contacted tile without altering `recent`, which wave replay
    /// updates in exact vehicle order.
    pub(crate) fn track(&mut self, key: Key, index: usize) {
        self.check(key, index);
    }

    pub fn forget(&mut self, key: Key) {
        self.far.remove(&key);
    }

    pub(crate) fn has_far(&self) -> bool {
        !self.far.is_empty()
    }

    pub(crate) fn recent_tiles(&self) -> &[usize] {
        &self.recent
    }

    fn check(&mut self, key: Key, index: usize) {
        if !square(key, 1).any(|k| self.heads.contains_key(&k)) {
            self.far.insert(key, index);
        }
    }

    /// A vehicle can arrive, or cross a tile boundary between two substeps.
    pub fn moved(&mut self, map: &Atlas, slot: usize, at: Key) {
        if let Some(previous) = map.holders.get(slot) {
            let old = tile(previous.at.cell);
            if old == at {
                return;
            }
            let link = self.heads.get_mut(&old).expect("indexed holder");
            if *link == slot {
                if let Some(next) = self.next[slot] {
                    *link = next;
                } else {
                    self.heads.remove(&old);
                }
            } else {
                let mut i = *link;
                while self.next[i] != Some(slot) {
                    i = self.next[i].expect("indexed holder");
                }
                self.next[i] = self.next[slot];
            }
            for k in square(old, 1) {
                if let Some(&i) = map.ids.get(&k)
                    && map.patches[i].contacted
                {
                    self.check(k, i);
                }
            }
        } else {
            self.next.push(None);
        }
        self.next[slot] = self.heads.insert(at, slot);
        if !self.far.is_empty() {
            for k in square(at, 1) {
                self.far.remove(&k);
            }
        }
    }

    /// A wheel can borrow a column without displacing any water. As in a
    /// full pass, clear that mark at the next release even if the next
    /// vehicle is elsewhere. An older mark already has a nonzero column.
    pub fn release(&mut self, map: &mut Atlas) {
        for k in self.recent.drain(..) {
            let t = &mut map.patches[k];
            check_contact(t);
            if !t.contacted {
                self.far.remove(&t.key);
            }
        }
    }

    pub fn select(&mut self, map: &Atlas, slot: Option<usize>) {
        self.tiles.clear();
        self.nearby.clear();
        let Some(i) = slot else {
            self.tiles.extend(
                map.patches
                    .iter()
                    .enumerate()
                    .filter_map(|(k, t)| t.contacted.then_some(k)),
            );
            return;
        };
        let at = tile(map.holders[i].at.cell);
        #[cfg(test)]
        {
            self.probes += self.far.len();
        }
        for key in square(at, REACH) {
            #[cfg(test)]
            {
                self.probes += 1;
            }
            if let Some(&t) = map.ids.get(&key)
                && map.patches[t].contacted
            {
                self.tiles.push(t);
            }
        }
        self.tiles.extend(self.far.iter().filter_map(|(&key, &t)| {
            (distance(at, key) > REACH && map.patches[t].contacted).then_some(t)
        }));
        if self.tiles.is_empty() {
            return;
        }
        // Each tile within reach can itself see that far in every direction.
        self.slots.clear();
        for key in square(at, 2 * REACH) {
            #[cfg(test)]
            {
                self.probes += 1;
            }
            let mut link = self.heads.get(&key).copied();
            while let Some(i) = link {
                self.slots.push(i);
                link = self.next[i];
            }
        }
        #[cfg(test)]
        {
            self.probes += self.slots.len() + self.tiles.len();
        }
        self.slots.sort_unstable();
        self.nearby
            .extend(self.slots.iter().map(|&i| map.holders[i]));
    }

    pub fn owns(&self, holders: &[Holder], at: super::Location, first: usize) -> bool {
        #[cfg(test)]
        self.comparisons
            .fetch_add(holders.len(), std::sync::atomic::Ordering::Relaxed);
        super::owner(holders, at) == first
    }

    pub fn holders<'a>(&'a self, key: Key, all: &'a [Holder]) -> &'a [Holder] {
        if self.nearby.is_empty() || self.far.contains_key(&key) {
            all
        } else {
            &self.nearby
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Location,
        pressure::{footprint, owner},
        site::Site,
    };

    #[test]
    fn releasing_the_last_distant_column_ends_the_full_search() {
        let mut world = crate::Domain::new_empty(crate::TestBed::default());
        let bed = &mut world.bed;
        bed.map.holders.push(Holder {
            first: 0,
            at: Location::ZERO,
            tick: 0,
        });
        let key = [10, 0];
        let k = bed.map.ensure(key, 0);
        bed.map.patches[k].data[0].env.previous_displacement = 0.1;
        bed.water_contact(k);
        bed.start_vehicles();
        assert!(bed.fleet.far.contains_key(&key));
        bed.begin_guests();
        assert!(!bed.map.patches[k].contacted);
        assert!(bed.fleet.far.is_empty());
    }

    #[test]
    fn distant_holders_only_compete_for_their_own_water() {
        let mut map = Atlas::new(Site::new(std::sync::Arc::new(crate::TestBed::default())));
        let mut fleet = Fleet::default();
        let mut single = None;
        for n in [1, 2, 4, 8, 16] {
            fleet.probes = 0;
            for i in map.holders.len()..n {
                let x = i as i128 * 16;
                let k = map.ensure([x, 0], 0);
                map.patches[k].contacted = true;
                map.holders.push(Holder {
                    first: 4 * (1 + i),
                    at: Location::at_cell(x * 16, 0),
                    tick: 0,
                });
            }
            assert!(!fleet.start(&map));
            for (i, h) in map.holders.iter().enumerate() {
                fleet.select(&map, Some(i));
                assert_eq!(fleet.tiles.len(), 1);
                let t = &map.patches[fleet.tiles[0]];
                assert_eq!(t.key, tile(h.at.cell));
                let holders = fleet.holders(t.key, &map.holders);
                assert_eq!(holders.len(), 1);
                assert_eq!(holders[0].first, h.first);
            }
            assert!(fleet.probes > 0);
            assert_eq!(fleet.probes, n * *single.get_or_insert(fleet.probes));
        }
    }

    #[test]
    fn crossing_tiles_preserves_owners_and_pressure() {
        let mut map = Atlas::new(Site::new(std::sync::Arc::new(crate::TestBed::default())));
        for x in -10..=10 {
            let i = map.ensure([x, 0], 0);
            let t = &mut map.patches[i];
            t.contacted = true;
            for (j, c) in t.data.iter_mut().enumerate() {
                c.env.water.depth = 0.25;
                c.env.displacement = 0.01 * (j % 7) as f64;
            }
        }
        let holder = |first, x| Holder {
            first,
            at: Location::at_cell(x, 0),
            tick: 0,
        };
        // The first two share a tile, with ties between them. First wheel
        // numbers are deliberately out of order.
        map.holders
            .extend([holder(20, 2), holder(4, 9), holder(8, 130)]);
        let mut fleet = Fleet::default();
        assert!(!fleet.start(&map));
        for (slot, h) in [
            (0, holder(20, 2)),
            (0, holder(20, -80)),
            (3, holder(12, -84)),
            (3, holder(12, 7)),
            (2, holder(8, 15)),
        ] {
            fleet.moved(&map, slot, tile(h.at.cell));
            if slot == map.holders.len() {
                map.holders.push(h);
            } else {
                map.holders[slot] = h;
            }
            for (i, who) in map.holders.iter().enumerate() {
                fleet.select(&map, Some(i));
                for (k, t) in map.patches.iter().enumerate() {
                    let seen = fleet.tiles.contains(&k);
                    for j in 0..t.data.len() {
                        let at = t.point(j);
                        let expected = owner(&map.holders, at);
                        if seen {
                            assert_eq!(owner(fleet.holders(t.key, &map.holders), at), expected);
                        } else {
                            assert_ne!(expected, who.first, "missed {at:?}");
                        }
                    }
                }
                let mut all = Fleet::default();
                all.select(&map, None);
                let a = footprint(&map, &mut all, who.at, who.first);
                let b = footprint(&map, &mut fleet, who.at, who.first);
                assert_eq!((a.force, a.torque), (b.force, b.torque));
            }
        }
    }
}
