//! An OXCB brick carrying the change between two versions of a slice.
use crate::{Brick, Record, Slice, Version};
use std::io;

/// The brick id carries quantity and ordinal. Its record carries world,
/// address, generator, new version and time. All integers are little endian.
pub const DIFF: u16 = 0xff01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Merge {
    Add = 0,
    Replace = 1,
    Maximum = 2,
    Minimum = 3,
    /// Replace a complete ray brick, including its checked spatial bounds.
    RayReplace = 4,
}

impl Merge {
    pub(crate) fn decode(v: u8) -> io::Result<Self> {
        match v {
            0 => Ok(Self::Add),
            1 => Ok(Self::Replace),
            2 => Ok(Self::Maximum),
            3 => Ok(Self::Minimum),
            4 => Ok(Self::RayReplace),
            _ => Err(invalid()),
        }
    }

    /// The server combines proposals in stable order after checking rights,
    /// bounds and their bases. Reject overflow before publishing any result.
    pub fn apply(self, old: i128, value: i128) -> Option<i128> {
        match self {
            Self::Add => old.checked_add(value),
            Self::Replace | Self::RayReplace => Some(value),
            Self::Maximum => Some(old.max(value)),
            Self::Minimum => Some(old.min(value)),
        }
    }
}

/// Schema entry owned by the law. Never take the rule from a peer on trust.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quantity {
    pub id: u16,
    pub merge: Merge,
}

impl Quantity {
    pub fn check(self, brick: Brick<'_>) -> io::Result<Diff<'_>> {
        let d = Diff::parse(brick.bytes)?;
        if brick.codec != DIFF || self.id != brick.id.quantity || self.merge != d.merge {
            return Err(invalid());
        }
        Ok(d)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Diff<'a> {
    pub before: Version,
    pub slice: Slice,
    pub merge: Merge,
    /// Units, element width and legal range belong to the quantity's law.
    pub values: &'a [u8],
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid slice change")
}

impl<'a> Diff<'a> {
    fn validate(&self) -> io::Result<()> {
        let s = self.slice;
        if s.step.contains(&0) || (0..3).any(|i| s.start[i] >= s.end[i]) || self.values.is_empty() {
            return Err(invalid());
        }
        Ok(())
    }
    pub fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        self.validate()?;
        out.clear();
        out.extend_from_slice(&self.before.to_le_bytes());
        out.push(self.merge as u8);
        for axis in [self.slice.start, self.slice.end, self.slice.step] {
            for x in axis {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        out.extend_from_slice(self.values);
        Ok(())
    }
    pub fn parse(bytes: &'a [u8]) -> io::Result<Self> {
        let (header, values) = bytes.split_first_chunk::<45>().ok_or_else(invalid)?;
        let before = u64::from_le_bytes(header.first_chunk().copied().expect("fixed header"));
        let merge = Merge::decode(header[8])?;
        let mut coords = header[9..].as_chunks::<4>().0.iter().copied();
        let mut triple = || {
            std::array::from_fn(|_| u32::from_le_bytes(coords.next().expect("nine coordinates")))
        };
        let slice = Slice {
            start: triple(),
            end: triple(),
            step: triple(),
        };
        let d = Self {
            before,
            slice,
            merge,
            values,
        };
        d.validate()?;
        Ok(d)
    }
}

/// Each changed cube in a transaction carries the same parent world version.
pub fn base(record: Record<'_>) -> io::Result<Version> {
    let mut before = None;
    for b in record.bricks() {
        let v = Diff::parse(b.bytes)?.before;
        if b.codec != DIFF || v >= record.header().version || before.is_some_and(|old| old != v) {
            return Err(invalid());
        }
        before = Some(v);
    }
    before.ok_or_else(invalid)
}
