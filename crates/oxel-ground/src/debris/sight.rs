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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_has_the_list_itself_and_the_memory_comes_back() {
        let mut sight = Sight::default();
        let flies = |id: u32| Particle {
            id,
            ..Particle::default()
        };
        let mut shown: Vec<Arc<Vec<Particle>>> = Vec::new();
        let mut places = std::collections::BTreeSet::new();
        for tick in 0..100 {
            sight.begin();
            assert!(sight.is_empty());
            sight.extend((0..50).map(|_| flies(tick)));
            shown.push(sight.list());
            assert_eq!(
                shown.last().unwrap().as_ptr(),
                sight.as_ptr(),
                "nobody copies it"
            );
            places.insert(sight.as_ptr().addr());
            if shown.len() > 3 {
                shown.remove(0);
            }
            for (list, was) in shown.iter().rev().zip((0..=tick).rev()) {
                assert!(list.len() == 50 && list.iter().all(|p| p.id == was));
            }
        }
        assert!(
            places.len() <= 5,
            "{} lists for four pictures",
            places.len()
        );
        // Somebody adds to what a picture already shows.
        sight.push(flies(7));
        assert_eq!([shown.last().unwrap().len(), sight.len()], [50, 51]);
    }
}
