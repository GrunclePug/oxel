//! Games without the store feature keep sleeping tiles in the atlas.
use super::*;

pub(super) type Store = std::convert::Infallible;
pub(super) type PreviewPage = std::convert::Infallible;

pub(super) fn preview_page(
    page: &PreviewPage,
    _: &Site,
    _: Key,
) -> (Arc<Archive>, Vec<GroundCell>) {
    match *page {}
}

impl Atlas {
    pub(crate) fn stored(&self, _: Key) -> bool {
        false
    }

    pub(crate) fn previews(&self, _: Key) -> bool {
        false
    }

    pub(crate) fn archived(&self, key: Key) -> Option<Arc<Archive>> {
        self.dormant.get(&key).cloned()
    }

    pub(super) fn wake_tile(&mut self, key: Key) -> Option<Arc<Archive>> {
        self.dormant.remove(&key)
    }

    pub(super) fn wake_tile_plan(
        &mut self,
        key: Key,
    ) -> (Option<Arc<Archive>>, Option<PreviewPage>) {
        (self.wake_tile(key), None)
    }

    pub(super) fn finish_preview_wake(&mut self, _: Key, _: Arc<Archive>) {}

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

impl crate::Domain {
    /// Cumulative wall time spent waiting on the ground store writer or
    /// synchronous disk reads.
    pub fn store_wait_time(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
}
