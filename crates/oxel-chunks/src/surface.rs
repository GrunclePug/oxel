//! A fixed arena shared by the CPU walk and the card. Each directory entry
//! is a word offset to a 16 by 16 tile. Zero means the tile isn't resident.
pub type Page = [u32; 256];
const FREE: u32 = u32::MAX;

pub struct Pages {
    words: Vec<u32>,
    owners: Vec<u32>,
    used: Vec<u64>,
    picture: u64,
    hand: usize,
    ids: usize,
    evictions: usize,
    dirty: Vec<(usize, usize)>,
}
impl Pages {
    pub fn new(slots: usize) -> Self {
        Self::with_limit(slots, slots * 16)
    }
    pub fn with_limit(slots: usize, ids: usize) -> Self {
        assert!(slots > 0 && ids > 0 && ids + slots * 256 < u32::MAX as usize);
        Self {
            words: vec![0; ids + slots * 256],
            owners: vec![FREE; slots],
            used: vec![0; slots],
            picture: 1,
            hand: 0,
            ids,
            evictions: 0,
            dirty: Vec::with_capacity(slots * 3),
        }
    }
    pub fn words(&self) -> &[u32] {
        &self.words
    }
    pub fn directory_len(&self) -> usize {
        self.ids
    }
    pub(crate) fn offset(&self, id: u32) -> usize {
        self.words[..self.ids]
            .get(id as usize)
            .copied()
            .unwrap_or(0) as usize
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
        let p = *self.words[..self.ids].get(id as usize)? as usize;
        if p == 0 {
            return None;
        }
        let slot = (p - self.ids) / 256;
        self.used[slot] = self.picture;
        Some(slot as u32)
    }
    pub fn install(&mut self, id: u32, page: &Page) -> Option<u32> {
        if id as usize >= self.ids {
            return None;
        }
        let slot = if let Some(index) = self.touch(id) {
            let p = self.words[id as usize] as usize;
            if self.words[p..p + 256] == *page {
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
                self.words[old as usize] = 0;
                self.dirty.push((old as usize, 1));
                self.evictions += 1;
            }
            self.owners[slot] = id;
            self.used[slot] = self.picture;
            self.words[id as usize] = (self.ids + slot * 256) as u32;
            self.dirty.push((id as usize, 1));
            slot
        };
        let p = self.ids + slot * 256;
        self.words[p..p + 256].copy_from_slice(page);
        self.dirty.push((p, 256));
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
