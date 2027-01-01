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

    /// Byte interval of just one immutable band of the full array. Steps
    /// block, block/2, ..., 1 partition the file with no repeated samples.
    pub fn band_range(self, step: u32) -> io::Result<std::ops::Range<usize>> {
        if step == self.block {
            let axes = if self.extent[2] == 1 { 2 } else { 3 };
            return Ok(0..self.cells / (step as usize).pow(axes) * self.width);
        }
        self.between(step.checked_mul(2).ok_or_else(invalid)?, step)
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

    fn prefix(self, q: Slice, len: usize) -> io::Result<bool> {
        let axes = if self.extent[2] == 1 { 2 } else { 3 };
        let mut samples = 1usize;
        for i in 0..3 {
            if q.step[i] == 0 || q.end[i] > self.extent[i] || q.start[i] > q.end[i] {
                return Err(invalid());
            }
            samples *= (q.end[i] - q.start[i]).div_ceil(q.step[i]) as usize;
        }
        if len != samples * self.width {
            return Err(invalid());
        }
        if samples == 0 {
            return Ok(false);
        }
        let stride = q.step[0];
        let prefix = q.start == [0; 3]
            && q.end == self.extent
            && stride.is_power_of_two()
            && stride <= self.block
            && q.step[..axes].iter().all(|&s| s == stride);
        Ok(prefix)
    }
    fn visit(
        q: Slice,
        mut sample: impl FnMut([u32; 3], usize) -> io::Result<()>,
    ) -> io::Result<()> {
        let range = |i: usize| (q.start[i]..q.end[i]).step_by(q.step[i] as usize);
        let mut row = 0;
        for h in range(2) {
            for j in range(1) {
                for i in range(0) {
                    sample([i, j, h], row)?;
                    row += 1;
                }
            }
        }
        Ok(())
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
        let prefix = self.prefix(q, out.len())?;
        if out.is_empty() {
            return Ok(Order::Rows);
        }
        let mut reader = source.open(region, quantity)?;
        if prefix && let Some(file) = &mut reader {
            file.rewind()?;
            file.read_exact(out)?;
        } else {
            Self::visit(q, |at, row| {
                let index = self.index(at).expect("validated region");
                let offset = (if prefix { index } else { row }) * self.width;
                let cell = &mut out[offset..offset + self.width];
                if let Some(file) = &mut reader {
                    file.seek(SeekFrom::Start((index * self.width) as u64))?;
                    file.read_exact(cell)
                } else {
                    source.generate(region, quantity, at, q.step, cell)
                }
            })?;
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

#[cfg(feature = "disk")]
mod stored {
    use super::*;
    use crate::{Band, Digest, Merge, WorldStore};

    /// One quantity at a pinned world root. Keep the pin until upload finishes.
    pub struct Field<'a> {
        store: &'a WorldStore,
        root: Digest,
        address: Address,
        quantity: u16,
        layout: Layout,
    }
    impl WorldStore {
        pub fn field(
            &self,
            root: Digest,
            address: Address,
            quantity: u16,
            layout: Layout,
        ) -> Field<'_> {
            Field {
                store: self,
                root,
                address,
                quantity,
                layout,
            }
        }
    }
    impl Field<'_> {
        /// Only intersected bands are opened. Verify one bounded cube band
        /// at a time, copying selected bytes straight to their final positions.
        /// Missing cache objects return NotFound. Add quantities combine a
        /// generated i64 and the stored offset. Other bands replace generation.
        /// Discard the whole output on any error.
        pub fn slice(
            &self,
            q: Slice,
            out: &mut [u8],
            mut generate: impl FnMut([u32; 3], [u32; 3], &mut [u8]) -> io::Result<()>,
        ) -> io::Result<Order> {
            let l = self.layout;
            let aligned = l.prefix(q, out.len())?;
            let rule = self.store.rule(self.quantity)?;
            let additive = rule == Merge::Add;
            if additive && l.width != 8 {
                return Err(invalid());
            }
            if out.is_empty() {
                return Ok(Order::Rows);
            }
            let step_at =
                |[x, y, h]: [u32; 3]| 1u32 << (x | y | h).trailing_zeros().min(l.block.ilog2());
            let mut needed = 0u32;
            if aligned {
                let mut s = l.block;
                while s >= q.step[0] {
                    needed |= s;
                    s >>= 1;
                }
            } else {
                Layout::visit(q, |at, _| {
                    needed |= step_at(at);
                    Ok(())
                })?;
            }
            if rule == Merge::RayReplace {
                let quantity = self.quantity;
                let meta = self
                    .store
                    .with_band(
                        self.root,
                        self.address,
                        Band { quantity, step: 32 },
                        crate::ray_store::header,
                    )?
                    .transpose()?;
                if let Some(mut brick) = meta {
                    if l != crate::ray::layout(brick.flags & crate::ray::COLUMN != 0) {
                        return Err(invalid());
                    }
                    let finest = 1 << needed.trailing_zeros();
                    let mut step = 16;
                    while step >= finest {
                        self.store
                            .with_band(self.root, self.address, Band { quantity, step }, |b| {
                                crate::ray_store::append(&mut brick, step, b)
                            })?
                            .ok_or_else(invalid)??;
                        if brick.step() == 1 {
                            break;
                        }
                        step /= 2;
                    }
                    Layout::visit(q, |at, row| {
                        let i = l.index(at).expect("validated cell");
                        let dst = if aligned { i } else { row } * 4;
                        let source = if brick.samples.len() == 1 { 0 } else { i };
                        out[dst..dst + 4].copy_from_slice(&brick.samples[source].to_le_bytes());
                        Ok(())
                    })?;
                    return Ok(if aligned {
                        Order::Hierarchical
                    } else {
                        Order::Rows
                    });
                }
            }
            let mut absent = 0;
            while needed != 0 {
                let step = 1 << needed.ilog2();
                needed ^= step;
                let range = l.band_range(step)?;
                let band = Band {
                    quantity: self.quantity,
                    step,
                };
                let read = self
                    .store
                    .with_band(self.root, self.address, band, |band| {
                        if band.len() != range.len() {
                            return Err(invalid());
                        }
                        if aligned {
                            out[range].copy_from_slice(band);
                            return Ok(());
                        }
                        Layout::visit(q, |at, row| {
                            if step_at(at) == step {
                                let src =
                                    l.index(at).expect("validated box") * l.width - range.start;
                                let dst = row * l.width;
                                out[dst..dst + l.width].copy_from_slice(&band[src..src + l.width]);
                            }
                            Ok(())
                        })
                    })?;
                if read.transpose()?.is_none() {
                    absent |= step;
                }
            }
            if additive || absent != 0 {
                Layout::visit(q, |at, row| {
                    let missing = step_at(at) & absent != 0;
                    if additive || missing {
                        let index = if aligned {
                            l.index(at).expect("validated box")
                        } else {
                            row
                        };
                        let dst = index * l.width;
                        let cell = &mut out[dst..dst + l.width];
                        if missing {
                            generate(at, q.step, cell)?;
                        } else {
                            let mut initial = [0; 8];
                            generate(at, q.step, &mut initial)?;
                            let offset =
                                i64::from_le_bytes(cell.first_chunk().copied().expect("i64 width"));
                            let value = i64::from_le_bytes(initial)
                                .checked_add(offset)
                                .ok_or_else(invalid)?;
                            cell.copy_from_slice(&value.to_le_bytes());
                        }
                    }
                    Ok(())
                })?;
            }
            Ok(if aligned {
                Order::Hierarchical
            } else {
                Order::Rows
            })
        }
    }
}
#[cfg(feature = "disk")]
pub use stored::Field;
