//! Exact out-of-core reads. Hierarchical Z order (Pascucci and Frank, 2001)
//! keeps an aligned power-of-two sample of a whole region in one prefix.
use crate::Address;
use std::io::{self, Read, Seek, SeekFrom};

/// A logical full-sized array per quantity. The handle starts at byte zero
/// of that quantity's region. Each open needs an independent seek cursor.
pub trait Source {
    type Reader: Read + Seek;
    fn open(&self, region: Address, quantity: u16) -> io::Result<Option<Self::Reader>>;
    /// Visit sparse replacements from the same snapshot, including explicit
    /// zeros. A reset has no replacements. The caller never needs a dense file.
    fn edits(
        &self,
        _region: Address,
        _quantity: u16,
        _slice: Slice,
        _put: impl FnMut([u32; 3], &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        Ok(())
    }
    /// No stored region. Evaluate just one requested coordinate into the target.
    fn generate(
        &self,
        region: Address,
        quantity: u16,
        at: [u32; 3],
        step: [u32; 3],
        out: &mut [u8],
    ) -> io::Result<()>;
}

/// Half-open local box, sampled from its lower corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slice {
    pub start: [u32; 3],
    pub end: [u32; 3],
    pub step: [u32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// Use Layout::index with the original coordinates. No permutation before upload.
    Hierarchical,
    /// i varies fastest, then j, then height.
    Rows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    extent: [u32; 3],
    block: u32,
    width: usize,
    cells: usize,
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "invalid extent, stride or output size",
    )
}

impl Layout {
    /// One h-layer selects columns. Otherwise the block is cubic. Each
    /// extent must be tiled exactly by power-of-two blocks.
    pub fn new(extent: [u32; 3], block: u32, width: usize) -> io::Result<Self> {
        let axes = if extent[2] == 1 { 2 } else { 3 };
        if width == 0
            || !block.is_power_of_two()
            || extent.contains(&0)
            || extent[..axes].iter().any(|x| !x.is_multiple_of(block))
        {
            return Err(invalid());
        }
        let cells = extent
            .iter()
            .try_fold(1_usize, |n, &x| n.checked_mul(x as usize))
            .ok_or_else(invalid)?;
        cells.checked_mul(width).ok_or_else(invalid)?;
        Ok(Self {
            extent,
            block,
            width,
            cells,
        })
    }

    /// Every point appears once. First the block origins, then the other
    /// children of each parent in Morton order, from coarse to fine.
    pub fn index(self, at: [u32; 3]) -> Option<usize> {
        if (0..3).any(|i| at[i] >= self.extent[i]) {
            return None;
        }
        let axes = if self.extent[2] == 1 { 2 } else { 3 };
        let fan = 1 << axes;
        let mut m = 0usize;
        for i in (0..axes).rev() {
            m = m * (self.extent[i] / self.block) as usize + (at[i] / self.block) as usize;
        }
        let mut count = self.cells;
        for bit in (0..self.block.ilog2()).rev() {
            m *= fan;
            for (axis, x) in at.iter().take(axes).enumerate() {
                m |= (((x >> bit) & 1) as usize) << axis;
            }
        }
        for _ in 0..self.block.ilog2() {
            count /= fan;
            if !m.is_multiple_of(fan) {
                return Some(count + (m / fan) * (fan - 1) + (m % fan - 1));
            }
            m /= fan;
        }
        Some(m)
    }

    /// Byte range to append when refining a whole aligned field already
    /// held at the same version. A different version invalidates the prefix.
    pub fn between(self, held: u32, wanted: u32) -> io::Result<std::ops::Range<usize>> {
        if !held.is_power_of_two()
            || !wanted.is_power_of_two()
            || held > self.block
            || wanted > held
        {
            return Err(invalid());
        }
        let n = if self.extent[2] == 1 { 2 } else { 3 };
        let len = |step: u32| self.cells / (step as usize).pow(n) * self.width;
        Ok(len(held)..len(wanted))
    }

    /// Supply the final upload buffer. A whole aligned slice uses one
    /// sequential read. Arbitrary strides seek directly to the chosen cells.
    pub fn slice(
        self,
        source: &impl Source,
        region: Address,
        quantity: u16,
        q: Slice,
        out: &mut [u8],
    ) -> io::Result<Order> {
        let axes = if self.extent[2] == 1 { 2 } else { 3 };
        let mut samples = 1usize;
        for i in 0..3 {
            if q.step[i] == 0 || q.end[i] > self.extent[i] || q.start[i] > q.end[i] {
                return Err(invalid());
            }
            samples *= (q.end[i] - q.start[i]).div_ceil(q.step[i]) as usize;
        }
        if out.len() != samples * self.width {
            return Err(invalid());
        }
        if samples == 0 {
            return Ok(Order::Rows);
        }
        let stride = q.step[0];
        let prefix = q.start == [0; 3]
            && q.end == self.extent
            && stride.is_power_of_two()
            && stride <= self.block
            && q.step[..axes].iter().all(|&s| s == stride);
        let mut reader = source.open(region, quantity)?;
        if prefix && let Some(file) = &mut reader {
            file.rewind()?;
            file.read_exact(out)?;
        } else {
            let range = |i: usize| (q.start[i]..q.end[i]).step_by(q.step[i] as usize);
            let mut next = 0;
            for h in range(2) {
                for j in range(1) {
                    for i in range(0) {
                        let at = [i, j, h];
                        let index = self.index(at).expect("validated region");
                        let offset = if prefix { index * self.width } else { next };
                        let cell = &mut out[offset..offset + self.width];
                        if let Some(file) = &mut reader {
                            file.seek(SeekFrom::Start((index * self.width) as u64))?;
                            file.read_exact(cell)?;
                        } else {
                            source.generate(region, quantity, at, q.step, cell)?;
                        }
                        next += self.width;
                    }
                }
            }
        }
        source.edits(region, quantity, q, |at, bytes| {
            let index = self.index(at).ok_or_else(invalid)?;
            let mut row = 0;
            for i in (0..3).rev() {
                if !(q.start[i]..q.end[i]).contains(&at[i])
                    || !(at[i] - q.start[i]).is_multiple_of(q.step[i])
                {
                    return Ok(());
                }
                row = row * (q.end[i] - q.start[i]).div_ceil(q.step[i]) as usize
                    + ((at[i] - q.start[i]) / q.step[i]) as usize;
            }
            let begin = (if prefix { index } else { row }) * self.width;
            if bytes.len() != self.width {
                return Err(invalid());
            }
            out[begin..begin + self.width].copy_from_slice(bytes);
            Ok(())
        })?;
        Ok(if prefix {
            Order::Hierarchical
        } else {
            Order::Rows
        })
    }
}
