//! A fixed arena shared by the CPU walk and the card. Legacy pages are
//! row-major. In a travelling window each leaf has a pinned hierarchical
//! prefix and an independently replaceable suffix. No sample occurs in both.
use crate::horizon::Tile;
use std::io;

pub type Page = [u32; 256];
const FREE: u32 = u32::MAX;
const BANDED: u32 = 1 << 31;
const OFFSET: u32 = (1 << 28) - 1;

/// Each refinement adds three new samples per parent, in Morton order.
/// Both maps are checked against Layout::index for all 256 positions.
const fn permutation() -> ([u8; 256], [u8; 256]) {
    let mut rank = [0; 256];
    let mut cell = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut morton = 0;
        let mut bit = 0;
        while bit < 4 {
            morton |= ((i >> bit) & 1) << (2 * bit);
            morton |= ((i >> (bit + 4)) & 1) << (2 * bit + 1);
            bit += 1;
        }
        let mut base = 64;
        while morton != 0 && morton % 4 == 0 {
            morton /= 4;
            base /= 4;
        }
        let k = if morton == 0 {
            0
        } else {
            base + 3 * (morton / 4) + morton % 4 - 1
        };
        rank[i] = k as u8;
        cell[k] = i as u8;
        i += 1;
    }
    (rank, cell)
}
const ORDER: ([u8; 256], [u8; 256]) = permutation();

impl Tile {
    /// Fill exactly one run of the array, skipping all earlier bands.
    pub fn band(
        self,
        start: usize,
        out: &mut [u32],
        mut read: impl FnMut([i128; 2]) -> (f32, bool),
    ) {
        for (&at, word) in ORDER.1[start..start + out.len()].iter().zip(out) {
            let (height, water) = read(self.cell(u32::from(at % 16), u32::from(at / 16)));
            assert!(height.is_finite());
            *word = height.to_bits() & !1 | u32::from(water);
        }
    }
}

pub(crate) struct Samples<'a> {
    pub stride: usize,
    pub prefix: &'a [u32],
    pub detail: &'a [u32],
}
impl Samples<'_> {
    pub fn read(&self, row: usize) -> u32 {
        if self.prefix.is_empty() {
            return self.detail[row];
        }
        let index = usize::from(ORDER.0[row]);
        if index < self.prefix.len() {
            self.prefix[index]
        } else {
            self.detail[index - self.prefix.len()]
        }
    }
}

pub struct Pages {
    words: Vec<u32>,
    owners: Vec<u32>,
    used: Vec<u64>,
    picture: u64,
    hand: usize,
    ids: usize,
    directory: usize,
    arena: usize,
    evictions: usize,
    dirty: Vec<(usize, usize)>,
}
impl Pages {
    pub fn new(slots: usize) -> Self {
        Self::with_limit(slots, slots * 16)
    }
    pub fn with_limit(slots: usize, ids: usize) -> Self {
        Self::storage(slots, ids, 0, ids)
    }
    fn storage(slots: usize, ids: usize, directory: usize, arena: usize) -> Self {
        assert!(slots > 0 && ids > 0 && arena + slots * 256 < BANDED as usize);
        Self {
            words: vec![0; arena + slots * 256],
            directory,
            arena,
            owners: vec![FREE; slots],
            used: vec![0; slots],
            picture: 1,
            hand: 0,
            ids,
            evictions: 0,
            dirty: Vec::with_capacity(slots * 3),
        }
    }
    /// Build the new window on a worker. Each supplied stride is relative
    /// to that leaf's pitch and must divide 16. Do not publish a partial ring.
    pub fn with_prefixes(
        slots: usize,
        strides: &[u8],
        mut read: impl FnMut(usize, &mut [u32]) -> io::Result<()>,
    ) -> io::Result<Self> {
        let ids = strides.len();
        let first = 1 + 2 * ids;
        let mut arena = first;
        for &s in strides {
            if !s.is_power_of_two() || s > 16 {
                return Err(io::Error::other("invalid prefix step"));
            }
            arena += (16 / usize::from(s)).pow(2);
        }
        if ids == 0 || arena > OFFSET as usize || slots == 0 {
            return Err(io::Error::other("invalid prefix arena"));
        }
        let mut pages = Self::storage(slots, ids, 1 + ids, arena);
        pages.words[0] = BANDED | ids as u32;
        let mut p = first;
        for (id, &s) in strides.iter().enumerate() {
            let end = p + (16 / usize::from(s)).pow(2);
            pages.words[1 + id] = p as u32 | (s.ilog2() << 28);
            read(id, &mut pages.words[p..end])?;
            p = end;
        }
        pages.dirty.push((0, arena));
        Ok(pages)
    }
    /// Size of the immutable directory and base allocation, in bytes.
    pub fn pinned_bytes(&self) -> usize {
        self.arena * 4
    }

    pub fn prefix_len(&self, id: u32) -> usize {
        if self.directory == 0 {
            return 0;
        }
        let log = self.words[1 + id as usize] >> 28;
        256 >> (2 * log)
    }

    pub(crate) fn samples(&self, id: u32) -> Option<Samples<'_>> {
        if id as usize >= self.ids {
            return None;
        }
        let off = self.words[self.directory + id as usize] as usize;
        let (stride, prefix) = if self.directory == 0 {
            if off == 0 {
                return None;
            }
            (1, &self.words[..0])
        } else {
            let info = self.words[1 + id as usize];
            let p = (info & OFFSET) as usize;
            (
                1usize << (info >> 28),
                &self.words[p..p + self.prefix_len(id)],
            )
        };
        let detail = if off == 0 {
            &self.words[..0]
        } else {
            &self.words[off..off + 256 - prefix.len()]
        };
        Some(Samples {
            stride: if off == 0 { stride } else { 1 },
            prefix,
            detail,
        })
    }
    pub fn words(&self) -> &[u32] {
        &self.words
    }
    /// Number of independently replaceable detail pages.
    pub fn capacity(&self) -> usize {
        self.owners.len()
    }
    pub fn directory_len(&self) -> usize {
        self.ids
    }
    pub fn evictions(&self) -> usize {
        self.evictions
    }
    /// Start after submitting all reads of the previous picture to one queue.
    /// Pin the entire new working set with touch before installing any pages.
    pub fn begin(&mut self) {
        self.picture += 1;
    }
    pub fn touch(&mut self, id: u32) -> Option<u32> {
        let p = *self.words[self.directory..self.directory + self.ids].get(id as usize)? as usize;
        if p == 0 {
            return None;
        }
        let slot = (p - self.arena) / 256;
        self.used[slot] = self.picture;
        Some(slot as u32)
    }
    pub fn install(&mut self, id: u32, page: &Page) -> Option<u32> {
        assert_eq!(
            self.directory, 0,
            "install only the missing suffix on a banded window"
        );
        self.install_detail(id, page)
    }
    /// Publish exactly the missing suffix. The immutable part survives every eviction.
    pub fn install_detail(&mut self, id: u32, page: &[u32]) -> Option<u32> {
        if id as usize >= self.ids || page.is_empty() || page.len() != 256 - self.prefix_len(id) {
            return None;
        }
        let entry = self.directory + id as usize;
        let slot = if let Some(index) = self.touch(id) {
            let p = self.words[entry] as usize;
            if self.words[p..p + page.len()] == *page {
                return Some(index);
            }
            index as usize
        } else {
            // A circular cursor makes the full-cache case independent of
            // iteration order and leaves the hot set alone.
            let n = self.used.len();
            let slot = (0..n)
                .map(|i| (self.hand + i) % n)
                .find(|&i| self.used[i] != self.picture)?;
            self.hand = (slot + 1) % n;
            let old = self.owners[slot];
            if old != FREE {
                self.words[self.directory + old as usize] = 0;
                self.dirty.push((self.directory + old as usize, 1));
                self.evictions += 1;
            }
            self.owners[slot] = id;
            self.used[slot] = self.picture;
            self.words[entry] = (self.arena + slot * 256) as u32;
            self.dirty.push((entry, 1));
            slot
        };
        let p = self.arena + slot * 256;
        self.words[p..p + page.len()].copy_from_slice(page);
        self.dirty.push((p, page.len()));
        Some(slot as u32)
    }
    /// Coalesce adjacent updates, including a page rewritten within a picture.
    pub fn flush(&mut self, mut write: impl FnMut(usize, &[u32])) -> usize {
        self.dirty.sort_unstable();
        let mut ranges = self.dirty.drain(..).peekable();
        let mut count = 0;
        while let Some((start, len)) = ranges.next() {
            let mut end = start + len;
            while let Some((p, n)) = ranges.next_if(|&(p, _)| p <= end) {
                end = end.max(p + n);
            }
            write(start, &self.words[start..end]);
            count += end - start;
        }
        count * 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_band_is_a_disjoint_slice_of_the_same_array() {
        let layout = crate::Layout::new([16, 16, 1], 16, 4).unwrap();
        for i in 0..256 {
            let k = layout.index([i % 16, i / 16, 0]).unwrap();
            assert_eq!(ORDER.0[i as usize] as usize, k);
            assert_eq!(ORDER.1[k], i as u8);
        }
        let mut pages = Pages::with_prefixes(1, &[16, 8, 4, 2, 1], |_, part| {
            for (k, x) in part.iter_mut().enumerate() {
                *x = k as u32;
            }
            Ok(())
        })
        .unwrap();
        for id in 0..4 {
            pages.begin();
            let n = pages.prefix_len(id);
            assert_eq!(n, 1 << (2 * id));
            assert!(pages.install_detail(id, &[0; 256]).is_none());
            let rest: Vec<_> = (n as u32..256).collect();
            pages.install_detail(id, &rest).unwrap();
            let tile = pages.samples(id).unwrap();
            for (i, rank) in ORDER.0.into_iter().enumerate() {
                assert_eq!(tile.read(i), u32::from(rank));
            }
            for old in 0..id {
                assert_eq!(pages.samples(old).unwrap().stride, 16 >> old);
            }
        }
        assert_eq!(pages.samples(4).unwrap().read(1), 64);
    }
    #[test]
    fn pinned_pages_survive_reuse_and_flush_only_changes() {
        let mut p = Pages::new(2);
        let mut mirror = vec![0; p.words().len()];
        let mut sync = |pages: &mut Pages| {
            let n = pages.flush(|i, part| mirror[i..i + part.len()].copy_from_slice(part));
            assert_eq!(mirror, pages.words());
            n
        };
        assert_eq!(p.install(1, &[5; 256]), Some(0));
        p.install(2, &[8; 256]).unwrap();
        assert_eq!(p.install(3, &[9; 256]), None);
        assert_eq!(sync(&mut p), 2056);
        p.begin();
        assert_eq!(p.touch(1), Some(0));
        assert_eq!(p.install(3, &[9; 256]), Some(1));
        assert_eq!(p.touch(2), None);
        assert_eq!(sync(&mut p), 1032);
        p.begin();
        p.install(3, &[9; 256]).unwrap();
        assert_eq!(sync(&mut p), 0);
        p.install(3, &[7; 256]).unwrap();
        p.install(3, &[4; 256]).unwrap();
        assert_eq!(sync(&mut p), 1024);
        assert_eq!(p.evictions(), 1);
    }
}
