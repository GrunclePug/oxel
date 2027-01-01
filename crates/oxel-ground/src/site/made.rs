//! Authored tiles that were worked out lately. Waking a tile asks for the same one up to three
//! times, and who drives comes to those ahead of them in a moment.
use super::GroundCell;
use crate::atlas::{Key, KeyMap};
use std::{
    collections::VecDeque,
    sync::{Arc, PoisonError, RwLock},
};

/// Tiles that are kept: what comes in half a second of fast driving, with what is around it.
const MOST: usize = 384;
const _: () = assert!(MOST * 256 * size_of::<GroundCell>() <= 64 << 20);

#[derive(Default)]
struct Kept {
    tiles: KeyMap<Arc<[GroundCell]>>,
    /// The oldest first.
    order: VecDeque<Key>,
}
/// The generator gives the same bits whenever somebody asks. So nobody can tell whether a tile
/// comes from here, and nobody waits for one that another thread still works on.
#[derive(Default)]
pub(super) struct Made {
    kept: RwLock<Kept>,
    #[cfg(test)]
    pub worked_out: std::sync::atomic::AtomicUsize,
}
impl Made {
    pub fn get(&self, key: Key) -> Option<Arc<[GroundCell]>> {
        let kept = self.kept.read().unwrap_or_else(PoisonError::into_inner);
        kept.tiles.get(&key).cloned()
    }
    #[cfg(test)]
    pub fn clear(&self) {
        *self.kept.write().unwrap_or_else(PoisonError::into_inner) = Kept::default();
    }
    pub fn has(&self, key: Key) -> bool {
        let kept = self.kept.read().unwrap_or_else(PoisonError::into_inner);
        kept.tiles.contains_key(&key)
    }
    pub fn put(&self, key: Key, cells: &[GroundCell]) {
        #[cfg(test)]
        self.worked_out
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let cells = cells.into();
        let mut kept = self.kept.write().unwrap_or_else(PoisonError::into_inner);
        if kept.tiles.insert(key, cells).is_some() {
            return;
        }
        kept.order.push_back(key);
        if kept.order.len() > MOST
            && let Some(old) = kept.order.pop_front()
        {
            kept.tiles.remove(&old);
        }
    }
}
