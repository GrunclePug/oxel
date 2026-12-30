//! Settled bed heights used to measure changes in a distant footprint.
//! The mesh's rolling columns hold raw geology, before flooding or settling.
//! A live patch can outlast those columns or be near a different observer.
use super::{Arc, GroundCell, Key, OnceLock, Site};
use crate::atlas::SIDE;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

type Heights = [f64; SIDE * SIDE];
/// At most 4 MiB of heights per saved site, shared by all its observers.
const LIMIT: usize = (4 << 20) / size_of::<Heights>();

#[derive(Clone, Default)]
pub(crate) struct Budget(Arc<AtomicUsize>);

struct Original {
    heights: Heights,
    _slot: Slot,
}

struct Slot(Arc<AtomicUsize>);
impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

#[derive(Clone, Default)]
pub(crate) struct Bed(OnceLock<Arc<Original>>);

impl Bed {
    /// Capture before restricting the patch or applying any saved edits.
    pub fn keep(&self, site: &Site, cells: &[GroundCell]) {
        self.read(site, || heights(cells));
    }

    /// A patch may already have been present when a save was opened.
    pub fn get(&self, site: &Site, key: Key) -> Option<&Heights> {
        self.read(site, || heights(&site.tile(key)))
    }

    fn read(&self, site: &Site, make: impl FnOnce() -> Heights) -> Option<&Heights> {
        if let Some(original) = self.0.get() {
            return Some(&original.heights);
        }
        let Budget(used) = site.beds.as_ref()?;
        used.try_update(Relaxed, Relaxed, |n| (n < LIMIT).then_some(n + 1))
            .ok()?;
        // A second observer racing the first gives its reservation back.
        // When full, try again another time after a patch has left.
        let slot = Slot(used.clone());
        let original = self.0.get_or_init(|| {
            Arc::new(Original {
                heights: make(),
                _slot: slot,
            })
        });
        Some(&original.heights)
    }
}

pub(crate) fn heights(cells: &[GroundCell]) -> Heights {
    std::array::from_fn(|i| cells[i].env.water.bed)
}

#[test]
fn the_last_copy_of_a_bed_gives_its_space_back() {
    let mut site = Site::new(Arc::new(|_: [f64; 2]| crate::Column::default()));
    let next = Bed::default();
    assert!(next.read(&site, || unreachable!()).is_none());
    site.beds = Some(Budget::default());
    let mut full: Vec<_> = (0..LIMIT).map(|_| Bed::default()).collect();
    for bed in &full {
        assert!(bed.read(&site, || [0.; SIDE * SIDE]).is_some());
    }
    let copy = full[0].clone();
    full.swap_remove(0);
    assert!(next.read(&site, || unreachable!()).is_none());
    drop(copy);
    assert!(next.read(&site, || [1.; SIDE * SIDE]).is_some());
    assert_eq!(next.read(&site, || unreachable!()).unwrap()[0], 1.);
}
