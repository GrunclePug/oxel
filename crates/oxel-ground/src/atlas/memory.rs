//! Games without the store feature keep sleeping tiles in the atlas.
use super::*;

pub(super) type Store = std::convert::Infallible;

impl Atlas {
    pub(crate) fn stored(&self, _: Key) -> bool {
        false
    }

    pub(crate) fn archived(&self, key: Key) -> Option<Arc<Archive>> {
        self.dormant.get(&key).cloned()
    }

    pub(super) fn wake_tile(&mut self, key: Key) -> Option<Arc<Archive>> {
        self.dormant.remove(&key)
    }

    pub(super) fn sleep_tiles(&mut self, tiles: Vec<(Key, Arc<Archive>)>, _moved: bool) {
        for (key, archive) in tiles {
            self.dormant.insert(key, archive);
        }
    }

    pub(crate) fn sleeping_keys(&self) -> Vec<Key> {
        self.dormant.keys().collect()
    }

    pub(super) fn sleeping(&self) -> std::io::Result<(Places<Arc<Archive>>, leaf::Reliefs)> {
        Ok((self.dormant.clone(), self.reliefs.clone()))
    }
}
