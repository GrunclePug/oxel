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
