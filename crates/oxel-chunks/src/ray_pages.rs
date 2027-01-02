//! Bricks that stay where they are in one array on the card. A change sends
//! the bricks it touched and the tree over them, not the whole view.
use crate::{
    Address, RayBrick,
    ray::{COLUMN, Leaf, MASK_WORDS, UNIFORM, local, plant},
};
use std::collections::BTreeMap;

/// Words for a uniform brick, for columns, for packed cells and for full ones.
const ROOM: [u32; 4] = [
    2,
    257,
    1 + MASK_WORDS as u32 + 1024,
    1 + MASK_WORDS as u32 + 4096,
];

struct Held {
    ptr: u32,
    room: usize,
    bounds: [u8; 6],
}

/// What changed since the patch before. Write all `words` first, in as many
/// pictures as you like, for they only fill places that the current tree does
/// not use. Then replace the tree. Ask for the next patch after that.
#[derive(Default)]
pub struct RayPatch {
    /// The array has to hold this many words.
    pub room: u32,
    /// Where to write, and how many of `words` belong there, in order.
    pub spans: Vec<[u32; 2]>,
    pub words: Vec<u32>,
    pub nodes: Vec<[u32; 8]>,
}

/// A brick as the card reads it. Making one is most of the work of an insert.
pub struct RayWords {
    words: Vec<u32>,
    flags: u32,
    bounds: [u8; 6],
}
impl RayWords {
    pub fn new(brick: &RayBrick) -> Self {
        let mut words = vec![];
        if brick.bounds[3] != 0 {
            brick.write(&mut words);
        }
        Self {
            words,
            flags: brick.flags,
            bounds: brick.bounds,
        }
    }
}

pub struct RayPages {
    held: BTreeMap<Address, Held>,
    free: [Vec<u32>; 4],
    /// Places that the tree on the card may still read.
    retired: Vec<(usize, u32)>,
    /// Words so far.
    room: u32,
    /// New bricks by their room, so that neighbours in the array go together.
    fresh: [Fresh; 4],
}

#[derive(Default)]
struct Fresh {
    spans: Vec<[u32; 2]>,
    words: Vec<u32>,
}
impl Fresh {
    fn push(&mut self, ptr: u32, words: &[u32]) {
        let count = words.len() as u32;
        match self.spans.last_mut() {
            Some([to, n]) if *to + *n == ptr => *n += count,
            _ => self.spans.push([ptr, count]),
        }
        self.words.extend(words);
    }
}

impl RayPages {
    /// Give the edge of a cell in metres.
    pub fn new(pitch: f32) -> Self {
        assert!(pitch > 0. && pitch.is_finite());
        let mut fresh = <[Fresh; 4]>::default();
        fresh[0].push(0, &[pitch.to_bits()]);
        Self {
            held: BTreeMap::new(),
            free: Default::default(),
            retired: vec![],
            room: 1,
            fresh,
        }
    }

    pub fn len(&self) -> usize {
        self.held.len()
    }
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// Replace what is at this address. An empty brick only removes it.
    pub fn insert(&mut self, address: Address, brick: &RayBrick) {
        self.insert_packed(address, &RayWords::new(brick));
    }

    /// The same with words that another thread prepared.
    pub fn insert_packed(&mut self, address: Address, brick: &RayWords) {
        self.remove(address);
        if brick.bounds[3] == 0 {
            return;
        }
        let room = if brick.flags & UNIFORM != 0 {
            0
        } else if brick.flags & COLUMN != 0 {
            1
        } else if brick.words.len() <= ROOM[2] as usize {
            2
        } else {
            3
        };
        let ptr = self.free[room].pop().unwrap_or_else(|| {
            let end = self.room;
            self.room = end.checked_add(ROOM[room]).expect("fewer than 2^32 words");
            end
        });
        self.fresh[room].push(ptr, &brick.words);
        let bounds = brick.bounds;
        self.held.insert(address, Held { ptr, room, bounds });
    }

    pub fn remove(&mut self, address: Address) {
        if let Some(old) = self.held.remove(&address) {
            self.retired.push((old.room, old.ptr));
        }
    }

    /// Everything since the last call. The tree is local to `origin`, which
    /// may differ each time, so that positions stay small wherever the eye is.
    pub fn publish(&mut self, origin: Address) -> RayPatch {
        let mut patch = RayPatch {
            room: self.room,
            ..RayPatch::default()
        };
        for fresh in &mut self.fresh {
            patch.spans.append(&mut fresh.spans);
            patch.words.append(&mut fresh.words);
        }
        let mut leaves: Vec<_> = self
            .held
            .iter()
            .map(|(&a, held)| Leaf {
                item: held.ptr,
                at: local(origin, a).expect("near the origin"),
                bounds: held.bounds,
            })
            .collect();
        if !leaves.is_empty() {
            patch.nodes.reserve(2 * leaves.len());
            let mut slot = 0;
            plant(&mut patch.nodes, &mut leaves, 0, &mut |&ptr| {
                slot += 1;
                [slot - 1, ptr]
            });
        }
        // Once this patch is on the card, nothing reads them.
        for (room, ptr) in self.retired.drain(..) {
            self.free[room].push(ptr);
        }
        // The lowest place is taken next.
        for free in &mut self.free {
            free.sort_unstable_by(|a, b| b.cmp(a));
        }
        patch
    }
}
