//! A table of tiles that grows with the world and that a picture of the world
//! keeps.
use super::{Key, KeyMap};
use crate::shared::Shared;

/// Tiles of a region along each side, as a power of two.
const REGION: u32 = 3;
const TILES: usize = 1 << (2 * REGION);

/// Cloning shares everything. A write then copies the 64 places around it and
/// the list of regions, not the whole table, so it costs the same after an hour
/// of driving as after a minute.
#[derive(Clone)]
pub(crate) struct Places<V> {
    regions: Shared<KeyMap<Shared<[Option<V>; TILES]>>>,
    len: usize,
}
impl<V> Default for Places<V> {
    fn default() -> Self {
        Self {
            regions: Default::default(),
            len: 0,
        }
    }
}

fn split([x, z]: Key) -> (Key, usize) {
    let low = |v: i128| (v & ((1 << REGION) - 1)) as usize;
    ([x >> REGION, z >> REGION], low(z) << REGION | low(x))
}

impl<V> Places<V> {
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    #[inline]
    pub fn get(&self, key: &Key) -> Option<&V> {
        let (region, i) = split(*key);
        self.regions.get(&region)?[i].as_ref()
    }
    #[cfg(test)]
    pub fn contains_key(&self, key: &Key) -> bool {
        self.get(key).is_some()
    }
    /// Small squares usually fit a single region. For a large one
    /// walk only occupied regions, as for the list of visible tiles.
    #[cfg(feature = "store")]
    pub fn intersects(&self, lo: Key, hi: Key) -> bool {
        if self.is_empty() {
            return false;
        }
        if (0..2).all(|i| hi[i] - lo[i] < 4) {
            return (lo[0]..=hi[0]).any(|x| (lo[1]..=hi[1]).any(|z| self.get(&[x, z]).is_some()));
        }
        let mut hit = false;
        self.within(lo, hi, |_| hit = true);
        hit
    }
    /// Visit occupied tiles in a picture without sorting the whole archive.
    /// The caller sets bits, so the order of regions does not matter.
    pub fn within(&self, lo: Key, hi: Key, mut visit: impl FnMut(Key)) {
        let [first, last] = [lo, hi].map(|k| split(k).0);
        let inside = |a: Key, b: Key, k: Key| (0..2).all(|i| a[i] <= k[i] && k[i] <= b[i]);
        let mut region = |key: Key, tiles: &[Option<V>; TILES]| {
            for (i, tile) in tiles.iter().enumerate() {
                if tile.is_some() {
                    let [x, z] = key.map(|k| k << REGION);
                    let at = [x + (i % (1 << REGION)) as i128, z + (i >> REGION) as i128];
                    if inside(lo, hi, at) {
                        visit(at);
                    }
                }
            }
        };
        let [w, h] = [0, 1].map(|a| last[a] - first[a] + 1);
        if w.saturating_mul(h) < self.regions.len() as i128 {
            for z in first[1]..=last[1] {
                for x in first[0]..=last[0] {
                    if let Some(tiles) = self.regions.get(&[x, z]) {
                        region([x, z], tiles);
                    }
                }
            }
        } else {
            for (&key, tiles) in self.regions.iter() {
                if inside(first, last, key) {
                    region(key, tiles);
                }
            }
        }
    }
    /// All of them in the order of their addresses.
    pub fn iter(&self) -> impl Iterator<Item = (Key, &V)> {
        let mut regions: Vec<_> = self.regions.iter().collect();
        regions.sort_unstable_by_key(|(key, _)| **key);
        let mut all: Vec<(Key, &V)> = Vec::with_capacity(self.len);
        for ([x, z], places) in regions {
            all.extend(places.iter().enumerate().filter_map(|(i, v)| {
                let (dx, dz) = (i % (1 << REGION), i >> REGION);
                Some((
                    [(x << REGION) + dx as i128, (z << REGION) + dz as i128],
                    v.as_ref()?,
                ))
            }));
        }
        all.sort_unstable_by_key(|(key, _)| *key);
        all.into_iter()
    }
    pub fn keys(&self) -> impl Iterator<Item = Key> + use<'_, V> {
        self.iter().map(|(key, _)| key)
    }
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, v)| v)
    }
}
impl<V: Clone> Places<V> {
    /// The place, which holds what `new` gives if it held nothing.
    pub fn at(&mut self, key: Key, new: impl FnOnce() -> V) -> &mut V {
        let (region, i) = split(key);
        let empty = || Shared::from(std::array::from_fn(|_| None));
        let place = &mut self.regions.entry(region).or_insert_with(empty)[i];
        self.len += usize::from(place.is_none());
        place.get_or_insert_with(new)
    }
    pub fn insert(&mut self, key: Key, value: V) -> Option<V> {
        let mut value = Some(value);
        let place = self.at(key, || value.take().expect("called at most once"));
        value.map(|v| std::mem::replace(place, v))
    }
    pub fn remove(&mut self, key: &Key) -> Option<V> {
        self.get(key)?;
        let (region, i) = split(*key);
        let places = self.regions.get_mut(&region)?;
        let old = places[i].take();
        if places.iter().all(Option::is_none) {
            self.regions.remove(&region);
        }
        self.len -= 1;
        old
    }
}

impl<V: serde::Serialize> serde::Serialize for Places<V> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.iter())
    }
}
impl<'de, V: serde::Deserialize<'de> + Clone> serde::Deserialize<'de> for Places<V> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut places = Self::default();
        for (key, value) in Vec::<(Key, V)>::deserialize(d)? {
            if places.insert(key, value).is_some() {
                return Err(serde::de::Error::custom("duplicate ground tile"));
            }
        }
        Ok(places)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn it_holds_what_a_map_holds() {
        let (mut table, mut map) = (Places::default(), BTreeMap::new());
        let mut seed = 7_u64;
        for step in 0..20_000 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let [x, z] = [seed >> 33, seed >> 48].map(|v| i128::from(v % 40) - 20);
            let key = [x + (1 << 90), z - (1 << 70)];
            match seed >> 61 {
                0..4 => assert_eq!(table.insert(key, step), map.insert(key, step)),
                4..6 => assert_eq!(table.remove(&key), map.remove(&key)),
                6 => assert_eq!(table.at(key, || step), map.entry(key).or_insert(step)),
                _ => assert_eq!(table.get(&key), map.get(&key)),
            }
            assert_eq!(table.len(), map.len());
        }
        assert!(table.iter().eq(map.iter().map(|(k, v)| (*k, v))));
        map.keys().for_each(|k| assert!(table.remove(k).is_some()));
        assert!(table.is_empty() && table.regions.is_empty());
    }

    #[test]
    fn a_window_clips_partial_regions_on_both_sides_of_zero() {
        let mut table = Places::default();
        for z in -20..20 {
            for x in -20..20 {
                if (x + z) % 3 == 0 {
                    table.insert([x, z], ());
                }
            }
        }
        for r in [2, 12, 50] {
            let mut found = vec![];
            table.within([-r; 2], [r; 2], |p| found.push(p));
            found.sort_unstable();
            let wanted = table
                .keys()
                .filter(|p| p.iter().all(|v| (-r..=r).contains(v)));
            assert!(wanted.eq(found));
        }
    }

    #[test]
    fn a_write_beside_a_picture_copies_one_region() {
        let mut table = Places::default();
        for i in 0..100 * 100_i128 {
            table.insert([i % 100, i / 100], i);
        }
        let picture = table.clone();
        *table.at([50, 50], || 0) = -1;
        assert_eq!(
            (picture.get(&[50, 50]), table.get(&[50, 50])),
            (Some(&5050), Some(&-1))
        );
        let copied = |(key, places): (&Key, &Shared<[Option<i128>; TILES]>)| {
            places.as_ptr() != picture.regions[key].as_ptr()
        };
        assert_eq!(table.regions.iter().filter(|r| copied(*r)).count(), 1);
    }
}
