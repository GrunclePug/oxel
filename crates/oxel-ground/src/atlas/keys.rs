//! Maps from tile addresses. Contacts, samples and the mesh look tiles up tens
//! of thousands of times per tick, where the standard hash costs more than the
//! work that follows it. Addresses come from the world, never from an attacker.
use super::Key;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

pub(crate) type KeyMap<V> = HashMap<Key, V, BuildHasherDefault<KeyHasher>>;

#[derive(Default)]
pub(crate) struct KeyHasher(u64);

impl Hasher for KeyHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for word in bytes.chunks(8) {
            let mut b = [0; 8];
            b[..word.len()].copy_from_slice(word);
            self.write_u64(u64::from_ne_bytes(b));
        }
    }
    #[inline]
    fn write_u64(&mut self, word: u64) {
        // An odd multiplier spreads each word upwards only.
        self.0 = (self.0 ^ word)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(29);
    }
    #[inline]
    fn write_usize(&mut self, word: usize) {
        self.write_u64(word as u64);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::hash::BuildHasher;

    #[test]
    fn neighbouring_tiles_anywhere_in_the_world_spread_over_the_table() {
        let build = BuildHasherDefault::<KeyHasher>::default();
        for base in [0, 1 << 60, -(1_i128 << 97)] {
            let hashes: Vec<_> = (0..64 * 64_i128)
                .map(|i| build.hash_one([base + i % 64, i / 64 - base]))
                .collect();
            // The table uses the low bits for the place and the top seven to
            // tell neighbours in it apart.
            let places: HashSet<_> = hashes.iter().map(|h| h % 8192).collect();
            assert!(places.len() > 2800, "{} places at {base}", places.len());
            let tags: HashSet<_> = hashes.iter().map(|h| h >> 57).collect();
            assert_eq!(tags.len(), 128);
        }
    }
}
