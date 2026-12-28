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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ColumnSample, RayScene, RaySnapshot, Voxel};

    struct Card {
        words: Vec<u32>,
        nodes: Vec<[u32; 8]>,
    }
    impl Card {
        /// The old tree has to give the same answers until the new one is in.
        fn take(&mut self, patch: RayPatch, check: impl Fn(&RaySnapshot)) {
            self.words.resize(patch.room as usize, 0);
            let mut words = &patch.words[..];
            for [to, n] in patch.spans {
                let (now, rest) = words.split_at(n as usize);
                self.words[to as usize..][..now.len()].copy_from_slice(now);
                words = rest;
                check(&self.view());
            }
            assert!(words.is_empty());
            self.nodes = patch.nodes;
        }
        fn view(&self) -> RaySnapshot {
            RaySnapshot {
                version: 1,
                pitch: 0.5,
                quantity: 0,
                addresses: vec![],
                strides: vec![],
                nodes: self.nodes.clone(),
                words: self.words.clone(),
            }
        }
    }

    fn brick(kind: u32, seed: u32) -> RayBrick {
        let mix = |n: u32| (n.wrapping_mul(2_654_435_761) ^ seed.wrapping_mul(40_503)) >> 13;
        match kind {
            0 => RayBrick::volume(|_| Voxel {
                material: 3,
                density: 0,
            }),
            1 => RayBrick::columns(|i, j| ColumnSample {
                height: (1 + mix(i + 16 * j) % 15) as f32,
                water: 0.,
                material: 5,
            }),
            2 | 3 => RayBrick::volume(|[i, j, h]| Voxel {
                material: u16::from(mix(i / 2 + 8 * (j / 2 + 8 * (h / 2))) % 3 == 0) * 7,
                density: (kind == 3).into(),
            }),
            _ => RayBrick::volume(|_| Voxel::default()),
        }
    }

    #[test]
    fn patches_answer_like_a_whole_view_at_every_moment() {
        let mut seed = 1_u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % n
        };
        let mut pages = RayPages::new(0.5);
        let mut card = Card {
            words: vec![],
            nodes: vec![],
        };
        let origin = Address::flat(9, [1 << 80; 3]);
        let mut scene = RayScene::new(origin, 0.5, 1);
        let rays: Vec<[f32; 8]> = (0..150)
            .map(|_| {
                let mut v = |n: u32| next(n) as f32 / 7. + 0.01;
                [
                    v(500),
                    v(500),
                    v(500),
                    0.,
                    v(9) - 0.6,
                    v(9) - 0.6,
                    v(9) - 0.6,
                    1e4,
                ]
            })
            .collect();
        for round in 0..30 {
            let before = scene.snapshot();
            for _ in 0..12 {
                let at = [next(4), next(4), next(4)].map(|v| (1 << 80) + i128::from(v));
                let new = brick(next(5), next(1000));
                pages.insert(Address::flat(9, at), &new);
                scene.insert(Address::flat(9, at), new);
            }
            let same = |a: &RaySnapshot, b: &RaySnapshot| {
                for &r in &rays {
                    // Slots may differ, what the ray meets may not.
                    assert_eq!(a.walk(r)[1..6], b.walk(r)[1..6], "round {round}");
                }
            };
            card.take(pages.publish(origin), |view| same(view, &before));
            same(&card.view(), &scene.snapshot());
        }
        let most = 64 * ROOM.iter().sum::<u32>();
        assert!(pages.room < most, "freed places are used again");
    }
}
