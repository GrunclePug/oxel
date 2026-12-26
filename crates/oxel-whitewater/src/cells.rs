//! Where the water is kept: tiles of 8 x 8 columns that exist only where
//! something moves. A column lies in one piece in memory, so one instruction
//! works on many of its cells. Every field is a plain array over all tiles.
use rayon::prelude::*;
use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
};

/// Cells of a column. The highest one touches the surface.
pub const TALL: usize = 32;
/// Columns along the side of a tile, and in it.
pub const SIDE: usize = 8;
pub const AREA: usize = SIDE * SIDE;
/// Columns that a tile has in the arrays: its own, and then the faces at its
/// far rim along x and along z. They count where no tile follows, because each
/// face is kept with the cell behind it. Water flows in and out there.
pub const ROOM: usize = AREA + RIMS;
pub const RIMS: usize = 2 * SIDE;
/// Tiles have places in the arrays, [`first`] being their first column.
/// Place 1 is still water: whoever has no neighbour reads it. Place 0 is never
/// used, so that a kernel may look at the cell before a column. For the same
/// reason all arrays go on for one tile after the last one.
pub const STILL: u32 = 1;

#[repr(C, align(64))]
#[derive(Clone, Copy, Debug)]
pub struct Col(pub [f32; TALL]);
impl Col {
    pub const ZERO: Self = Self([0.; TALL]);
    pub const ONE: Self = Self([1.; TALL]);
}
impl std::ops::Deref for Col {
    type Target = [f32; TALL];
    #[inline(always)]
    fn deref(&self) -> &[f32; TALL] {
        &self.0
    }
}
impl std::ops::DerefMut for Col {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [f32; TALL] {
        &mut self.0
    }
}

/// The nine tiles around a place, itself in the middle, along x first.
pub type Near = [u32; 9];
pub const WEST: usize = 3;
pub const EAST: usize = 5;
pub const NORTH: usize = 1;
pub const SOUTH: usize = 7;

/// Mixes the two numbers of a tile, which nobody chooses to harm us.
#[derive(Clone, Copy, Default)]
pub struct Mix(u64);
impl Hasher for Mix {
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..b.len()].copy_from_slice(b);
            self.0 = (self.0.rotate_left(23) ^ u64::from_le_bytes(word))
                .wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
    }
    fn write_usize(&mut self, _: usize) {}
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }
}
pub type ByTile<T> = HashMap<[i32; 2], T, BuildHasherDefault<Mix>>;

/// Which tiles there are, and who lies beside whom.
#[derive(Clone, Default)]
pub struct Map {
    places: ByTile<u32>,
    /// Tile at each place, along x and z.
    pub at: Vec<[i32; 2]>,
    pub near: Vec<Near>,
    /// Places in use, in the order of their tiles.
    pub live: Vec<u32>,
    free: Vec<u32>,
}
impl Map {
    pub fn new() -> Self {
        Self {
            places: ByTile::default(),
            at: vec![[i32::MIN; 2]; 2],
            near: vec![[STILL; 9]; 2],
            live: vec![],
            free: vec![],
        }
    }
    pub fn find(&self, tile: [i32; 2]) -> Option<u32> {
        self.places.get(&tile).copied()
    }
    /// Places that the arrays need.
    pub fn len(&self) -> usize {
        self.at.len() + 1
    }
    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }
    /// Makes room for a tile. Its arrays still hold what was there before.
    pub fn add(&mut self, tile: [i32; 2]) -> u32 {
        if let Some(place) = self.find(tile) {
            return place;
        }
        let place = self.free.pop().unwrap_or_else(|| {
            self.at.push(tile);
            self.near.push([STILL; 9]);
            self.at.len() as u32 - 1
        });
        self.at[place as usize] = tile;
        self.places.insert(tile, place);
        let at = self
            .order(tile)
            .expect_err("a tile without a place is not in use");
        self.live.insert(at, place);
        self.meet(tile);
        place
    }
    pub fn remove(&mut self, place: u32) {
        let tile = self.at[place as usize];
        self.places.remove(&tile);
        self.live.remove(self.order(tile).expect("it was in use"));
        self.near[place as usize] = [STILL; 9];
        self.at[place as usize] = [i32::MIN; 2];
        self.free.push(place);
        // The place that is used next may not depend on the order of removal.
        self.free.sort_unstable_by(|a, b| b.cmp(a));
        self.meet(tile);
    }
    /// Where a tile stands among those in use, or would stand.
    fn order(&self, [x, z]: [i32; 2]) -> Result<usize, usize> {
        self.live.binary_search_by_key(&[z, x], |&p| {
            let [x, z] = self.at[p as usize];
            [z, x]
        })
    }
    /// Tells the tiles around one that came or went who lies beside them.
    fn meet(&mut self, changed: [i32; 2]) {
        for dz in -1..=1 {
            for dx in -1..=1 {
                if let Some(place) = self.find([changed[0] + dx, changed[1] + dz]) {
                    let [x, z] = self.at[place as usize];
                    self.near[place as usize] = std::array::from_fn(|k| {
                        let k = k as i32;
                        self.find([x + k % 3 - 1, z + k / 3 - 1]).unwrap_or(STILL)
                    });
                }
            }
        }
    }
}

/// First column of a tile in the arrays.
#[inline(always)]
pub fn first(place: u32) -> usize {
    place as usize * ROOM
}
/// Columns -3 to 10 along a line through a tile, `row` being the line. The
/// tiles before and after are given. Where none follows there is the rim.
#[inline(always)]
pub fn line(before: u32, own: u32, after: u32, along_x: bool, row: usize) -> [usize; 14] {
    let rim = first(own) + AREA + if along_x { row } else { SIDE + row };
    let mut columns = [rim; 14];
    let mut k = 0;
    while k < 14 {
        let tile = if k < 3 {
            before
        } else if k < 3 + SIDE {
            own
        } else {
            after
        };
        let i = (k + SIDE - 3) % SIDE;
        if k < 3 + SIDE || after != STILL {
            columns[k] = first(tile)
                + if along_x {
                    row * SIDE + i
                } else {
                    i * SIDE + row
                };
        }
        k += 1;
    }
    columns
}
/// The four columns beside column `i` of a tile: west, east, north, south.
#[inline(always)]
pub fn beside(near: &Near, place: u32, i: usize) -> [usize; 4] {
    let (x, z) = (i % SIDE, i / SIDE);
    let own = first(place) + i;
    [
        if x > 0 {
            own - 1
        } else {
            first(near[WEST]) + i + SIDE - 1
        },
        if x + 1 < SIDE {
            own + 1
        } else if near[EAST] == STILL {
            first(place) + AREA + z
        } else {
            first(near[EAST]) + i + 1 - SIDE
        },
        if z > 0 {
            own - SIDE
        } else {
            first(near[NORTH]) + i + AREA - SIDE
        },
        if z + 1 < SIDE {
            own + SIDE
        } else if near[SOUTH] == STILL {
            first(place) + AREA + SIDE + x
        } else {
            first(near[SOUTH]) + i + SIDE - AREA
        },
    ]
}

/// Lets several threads write to different tiles of one array.
pub struct Shared<T>(*mut T, usize);
// SAFETY: `Shared<T>` only forwards access to a live `&mut [T]` whose elements are `Send`; callers must not outlive that slice.
unsafe impl<T: Send> Send for Shared<T> {}
// SAFETY: concurrent callers must access disjoint ranges via `part` or synchronize reads via `read` (`read` requires `T: Sync` if shared across threads).
unsafe impl<T: Send> Sync for Shared<T> {}
impl<T> Shared<T> {
    pub fn new(all: &mut [T]) -> Self {
        Self(all.as_mut_ptr(), all.len())
    }
    /// # Safety
    /// The backing slice from [`Self::new`] must remain live, `from + count` must
    /// not exceed its length, and no two threads may hold overlapping ranges at once.
    // SAFETY: caller guarantees the backing slice is live, `from + count <= self.1`, and no two threads hold overlapping ranges.
    #[expect(
        clippy::mut_from_ref,
        reason = "callers access disjoint tile slices per thread"
    )]
    #[inline(always)]
    pub unsafe fn part(&self, from: usize, count: usize) -> &mut [T] {
        debug_assert!(from + count <= self.1);
        // SAFETY: caller guarantees the backing slice is live, `from + count <= self.1`, and this range is uniquely borrowed.
        unsafe { std::slice::from_raw_parts_mut(self.0.add(from), count) }
    }
    #[inline(always)]
    pub fn start(&self) -> *mut T {
        self.0
    }
    /// # Safety
    /// The backing slice from [`Self::new`] must remain live, `at` must be within
    /// its length, nobody may write to it at the same time, and concurrent reads
    /// across threads require `T: Sync`.
    // SAFETY: caller guarantees the backing slice is live, `at < self.1`, no concurrent writes occur, and `T: Sync` for cross-thread reads.
    #[inline(always)]
    pub unsafe fn read(&self, at: usize) -> &T {
        debug_assert!(at < self.1);
        // SAFETY: caller guarantees the backing slice is live, `at < self.1`, and no concurrent write aliases it.
        unsafe { &*self.0.add(at) }
    }
}

/// Work in ns that is worth another thread. At the end of a loop all wait for the
/// slowest, and on a busy machine that is one that has just lost its processor. So
/// a loop over little stays on the thread that asked for it.
const GRAIN: usize = 20_000;
/// Tiles that one thread takes at least, if each needs about so many ns.
pub fn least(nanos: usize) -> usize {
    (GRAIN / nanos).max(1)
}
/// Runs `job` for tiles, side by side. One takes about `nanos`.
pub fn each(tiles: &[u32], nanos: usize, job: impl Fn(u32) + Sync + Send) {
    tiles
        .par_iter()
        .with_min_len(least(nanos))
        .for_each(|&place| job(place));
}
