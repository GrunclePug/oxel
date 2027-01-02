//! What pictures show of all that flies.
use crate::Particle;
use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
};

/// A list that each tick writes once. Pictures get the list itself, and as long as one
/// of them holds it the next tick writes into another. So it costs the same to hand
/// over, however long it is.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Sight {
    now: Arc<Vec<Particle>>,
    /// Lists of the ticks before, the oldest first. Their memory comes back.
    #[serde(skip)]
    before: Vec<Arc<Vec<Particle>>>,
}
/// So many lists are on their way at the same time at most, or somebody keeps them.
const LISTS: usize = 8;

impl Sight {
    /// Start an empty list for the next tick.
    pub fn begin(&mut self) {
        if Arc::get_mut(&mut self.now).is_none() {
            let free = self
                .before
                .iter_mut()
                .position(|list| Arc::get_mut(list).is_some());
            let next = free.map(|i| self.before.remove(i)).unwrap_or_default();
            self.before.push(std::mem::replace(&mut self.now, next));
            if self.before.len() > LISTS {
                self.before.remove(0);
            }
        }
        self.clear();
    }
    /// The list as it is, for a picture. It never changes any more.
    pub fn list(&self) -> Arc<Vec<Particle>> {
        self.now.clone()
    }
}
impl Deref for Sight {
    type Target = Vec<Particle>;
    fn deref(&self) -> &Vec<Particle> {
        &self.now
    }
}
impl DerefMut for Sight {
    /// Whoever adds something after a picture has the list gets one of his own.
    fn deref_mut(&mut self) -> &mut Vec<Particle> {
        Arc::make_mut(&mut self.now)
    }
}
