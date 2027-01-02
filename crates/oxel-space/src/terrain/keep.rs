//! Things that are made once, shared, and dropped when nobody has asked for
//! them for longest.
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock, RwLock};

struct Slot<V> {
    value: OnceLock<Arc<V>>,
    used: AtomicU64,
}
pub struct Keep<K, V> {
    slots: RwLock<HashMap<K, Arc<Slot<V>>>>,
    clock: AtomicU64,
    room: usize,
}

impl<K: Copy + Eq + Hash, V> Keep<K, V> {
    /// Holds about `room` of them.
    pub fn new(room: usize) -> Self {
        Self {
            slots: RwLock::default(),
            clock: AtomicU64::new(0),
            room,
        }
    }
    pub fn len(&self) -> usize {
        self.slots
            .read()
            .expect("no holder of the lock panicked")
            .len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn has(&self, key: &K) -> bool {
        self.slots
            .read()
            .expect("no holder of the lock panicked")
            .get(key)
            .is_some_and(|s| s.value.get().is_some())
    }
    /// Whoever asks first makes it, and the others wait. `make` must not wait
    /// for work that may ask for the same thing, so it may not hand anything
    /// to a pool of threads that steal.
    pub fn get(&self, key: K, make: impl FnOnce() -> V) -> Arc<V> {
        let now = self.clock.fetch_add(1, Relaxed);
        let old = self
            .slots
            .read()
            .expect("no holder of the lock panicked")
            .get(&key)
            .cloned();
        let slot = old.unwrap_or_else(|| {
            let mut all = self.slots.write().expect("no holder of the lock panicked");
            if all.len() >= self.room && !all.contains_key(&key) {
                let mut age: Vec<u64> = all.values().map(|s| s.used.load(Relaxed)).collect();
                let (_, &mut limit, _) = age.select_nth_unstable(self.room / 4);
                all.retain(|_, s| s.used.load(Relaxed) > limit || s.value.get().is_none());
            }
            all.entry(key)
                .or_insert_with(|| {
                    Arc::new(Slot {
                        value: OnceLock::new(),
                        used: AtomicU64::new(now),
                    })
                })
                .clone()
        });
        slot.used.store(now, Relaxed);
        slot.value.get_or_init(|| Arc::new(make())).clone()
    }
}

/// Does `work` for each item, on a few threads of its own.
pub fn spread<T: Sync>(items: &[T], threads: usize, work: impl Fn(&T) + Sync) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let run = || {
        while let Some(item) = items.get(next.fetch_add(1, Relaxed)) {
            work(item)
        }
    };
    std::thread::scope(|s| {
        for _ in 1..threads.min(items.len()) {
            s.spawn(run);
        }
        run();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_askers_get_one_thing_and_the_oldest_goes_first() {
        let made = AtomicU64::new(0);
        let keep = Keep::new(8);
        let ask = |k: u64| {
            *keep.get(k, || {
                made.fetch_add(1, Relaxed);
                k * 7
            })
        };
        spread(&[3u64; 64], 8, |&k| assert_eq!(ask(k), 21));
        assert_eq!(made.load(Relaxed), 1);
        for k in 0..100 {
            assert_eq!((ask(3), ask(k)), (21, k * 7));
            assert!(keep.len() <= 8);
        }
        // Number 3 was in use all the time.
        assert_eq!(made.load(Relaxed), 100);
    }
}
