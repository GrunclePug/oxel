//! Resolve each vehicle's neighbourhood once, in parallel across the fleet.
//! Only addresses can be shared. A preceding wheel may change any column,
//! including whether a whole tile is wet, between two reads.
use super::{Atlas, Key, add};

const REACH: i128 = 3;
const WIDTH: usize = 2 * REACH as usize + 1;

struct Road {
    centre: Key,
    tiles: [usize; WIDTH * WIDTH],
}

#[derive(Default)]
pub(crate) struct Roads {
    places: Vec<Road>,
    geometry: u64,
    current: Option<usize>,
}

impl Atlas {
    pub(crate) fn prepare_roads(&mut self, centres: impl Iterator<Item = Key>) {
        let roads = &mut self.roads;
        roads.current = None;
        roads.places.clear();
        roads.places.extend(centres.map(|centre| Road {
            centre,
            tiles: [usize::MAX; WIDTH * WIDTH],
        }));
        roads.places.sort_unstable_by_key(|r| r.centre);
        roads.places.dedup_by_key(|r| r.centre);
        roads.geometry = self.geometry;
        let ids = &self.ids;
        let fill = |r: &mut Road| {
            for (i, tile) in r.tiles.iter_mut().enumerate() {
                let x = (i % WIDTH) as i128 - REACH;
                let z = (i / WIDTH) as i128 - REACH;
                if let Some(&n) = ids.get(&add(r.centre, x, z)) {
                    *tile = n;
                }
            }
        };
        if roads.places.len() > 1 {
            crate::workers::each(&mut roads.places, 1, |_, r| fill(r));
        } else if let Some(r) = roads.places.first_mut() {
            fill(r);
        }
    }

    pub(crate) fn select_road(&mut self, tile: Option<Key>) {
        self.roads.current = tile.and_then(|key| {
            self.roads
                .places
                .binary_search_by_key(&key, |r| r.centre)
                .ok()
        });
    }

    #[inline]
    fn road(&self) -> Option<&Road> {
        let i = self.roads.current?;
        // A guest returning to full detail can open more tiles mid-step.
        (self.roads.geometry == self.geometry).then(|| &self.roads.places[i])
    }

    #[inline]
    pub(crate) fn road_index(&self, key: Key) -> Option<usize> {
        let found = if let Some(r) = self.road() {
            let x = key[0] - r.centre[0] + REACH;
            let z = key[1] - r.centre[1] + REACH;
            if (0..WIDTH as i128).contains(&x) && (0..WIDTH as i128).contains(&z) {
                let i = r.tiles[z as usize * WIDTH + x as usize];
                (i != usize::MAX).then_some(i)
            } else {
                self.ids.get(&key).copied()
            }
        } else {
            self.ids.get(&key).copied()
        };
        if found.is_none() {
            self.note_outside();
        }
        found
    }

    pub(crate) fn wet_around(&self, key: Key) -> bool {
        let wet = |i: usize| {
            let t = &self.patches[i];
            t.active && t.wet
        };
        if let Some(r) = self.road().filter(|r| r.centre == key) {
            return r.tiles.iter().any(|&i| i != usize::MAX && wet(i));
        }
        (-REACH..=REACH).any(|x| {
            (-REACH..=REACH).any(|z| self.ids.get(&add(key, x, z)).is_some_and(|&i| wet(i)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fleet_reads_live_water_and_follows_new_tiles() {
        let mut domain = crate::Domain::new_empty(crate::TestBed::default());
        let map = &mut domain.bed.map;
        let centres = [[-400, -1], [300, 0], [300, 0]];
        let key = add(centres[0], 3, -3);
        let i = map.ensure(key, 0);
        map.prepare_roads(centres.into_iter());
        assert_eq!(map.roads.places.len(), 2);
        map.select_road(Some(centres[0]));
        assert!(!map.wet_around(centres[0]));
        map.patches[i].wet = true;
        assert!(map.wet_around(centres[0]));
        for x in -4..=4 {
            for z in -4..=4 {
                let key = add(centres[0], x, z);
                assert_eq!(map.road_index(key), map.ids.get(&key).copied());
            }
        }
        map.select_road(Some(centres[1]));
        assert!(!map.wet_around(centres[1]));
        assert_eq!(map.road_index(key), Some(i));
        assert_eq!(map.road_index(centres[1]), None);
        let j = map.ensure(centres[1], 0);
        map.patches[j].wet = true;
        assert_eq!(map.road_index(centres[1]), Some(j));
        assert!(map.wet_around(centres[1]));
    }
}
