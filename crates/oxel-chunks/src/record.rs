//! Changed slices in one cube of a world commit. Unknown
//! quantities can be forwarded without decoding them. An empty body is a reset.
use crate::{Address, Time};
use std::collections::VecDeque;

pub const MAJOR: u8 = 1;
pub const MINOR: u8 = 0;
const HEADER: usize = 84;
const FIELD: usize = 12;
const CRC: usize = 4;

/// Zero is generated. All records of a world commit share its number.
pub type Version = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub world: u64,
    pub generator: u32,
    pub address: Address,
    pub version: Version,
    pub at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BrickId {
    pub quantity: u16,
    pub index: u32,
}

/// Bytes of one changed brick. A codec identifies both layout and encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Brick<'a> {
    pub id: BrickId,
    pub codec: u16,
    pub bytes: &'a [u8],
}

/// Feedback from drawing. The requested address already includes the pixel
/// level. A lower resolution answer names the ancestor it actually supplies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Feedback {
    pub address: Address,
    pub brick: BrickId,
    pub pixels: u32,
    pub known: Version,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Upload<'a> {
    pub header: Header,
    /// Bytes in the law's layout, after unpacking on the host.
    pub brick: Brick<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    Checksum,
    Format,
    Length,
    Address,
    Order,
    Version,
}

#[derive(Clone, Copy, Debug)]
pub struct Record<'a> {
    bytes: &'a [u8],
    header: Header,
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N], Invalid> {
    let (head, rest) = bytes.split_first_chunk().ok_or(Invalid::Length)?;
    *bytes = rest;
    Ok(*head)
}

fn next<'a>(bytes: &mut &'a [u8]) -> Result<Brick<'a>, Invalid> {
    let quantity = u16::from_le_bytes(take(bytes)?);
    let codec = u16::from_le_bytes(take(bytes)?);
    let index = u32::from_le_bytes(take(bytes)?);
    let len = u32::from_le_bytes(take(bytes)?) as usize;
    let (body, rest) = bytes.split_at_checked(len).ok_or(Invalid::Length)?;
    *bytes = rest;
    Ok(Brick {
        id: BrickId { quantity, index },
        codec,
        bytes: body,
    })
}

impl<'a> Record<'a> {
    /// Write into caller-owned capacity. Fields are strictly ordered by quantity
    /// and then local brick index. No padding or host byte order on the wire.
    pub fn encode(
        header: Header,
        bricks: &[Brick<'_>],
        out: &'a mut Vec<u8>,
    ) -> Result<Self, Invalid> {
        if header.version == 0 {
            return Err(Invalid::Version);
        }
        if bricks.windows(2).any(|w| w[0].id >= w[1].id) {
            return Err(Invalid::Order);
        }
        let mut size = HEADER + CRC;
        for brick in bricks {
            u32::try_from(brick.bytes.len()).map_err(|_| Invalid::Length)?;
            size = size
                .checked_add(FIELD)
                .and_then(|s| s.checked_add(brick.bytes.len()))
                .ok_or(Invalid::Length)?;
        }
        out.clear();
        out.try_reserve(size).map_err(|_| Invalid::Length)?;
        out.extend_from_slice(b"OXCB");
        out.extend_from_slice(&[
            MAJOR,
            MINOR,
            header.address.face().unwrap_or(255),
            header.address.level(),
        ]);
        for x in header.address.ijh() {
            out.extend_from_slice(&x.to_le_bytes());
        }
        out.extend_from_slice(&header.world.to_le_bytes());
        out.extend_from_slice(&header.generator.to_le_bytes());
        out.extend_from_slice(&header.version.to_le_bytes());
        out.extend_from_slice(&header.at.0.to_le_bytes());
        for b in bricks {
            out.extend_from_slice(&b.id.quantity.to_le_bytes());
            out.extend_from_slice(&b.codec.to_le_bytes());
            out.extend_from_slice(&b.id.index.to_le_bytes());
            out.extend_from_slice(&(b.bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(b.bytes);
        }
        out.extend_from_slice(&crc32fast::hash(out).to_le_bytes());
        Ok(Self { bytes: out, header })
    }

    /// The transport bounds and frames the outer slice before this call.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Invalid> {
        let (mut input, crc) = bytes.split_last_chunk::<CRC>().ok_or(Invalid::Length)?;
        if input.len() < HEADER {
            return Err(Invalid::Length);
        }
        if crc32fast::hash(input) != u32::from_le_bytes(*crc) {
            return Err(Invalid::Checksum);
        }
        let magic = take::<4>(&mut input)?;
        let [major, _, face, level] = take(&mut input)?;
        if magic != *b"OXCB" || major != MAJOR {
            return Err(Invalid::Format);
        }
        let mut ijh = [0; 3];
        for x in &mut ijh {
            *x = i128::from_le_bytes(take(&mut input)?);
        }
        let address = if face == 255 {
            Address::flat(level, ijh)
        } else {
            Address::planet(face, level, ijh).ok_or(Invalid::Address)?
        };
        let header = Header {
            world: u64::from_le_bytes(take(&mut input)?),
            generator: u32::from_le_bytes(take(&mut input)?),
            address,
            version: u64::from_le_bytes(take(&mut input)?),
            at: Time(i64::from_le_bytes(take(&mut input)?)),
        };
        if header.version == 0 {
            return Err(Invalid::Version);
        }
        let mut last = None;
        while !input.is_empty() {
            let b = next(&mut input)?;
            if last >= Some(b.id) {
                return Err(Invalid::Order);
            }
            last = Some(b.id);
        }
        Ok(Self { bytes, header })
    }

    pub fn header(self) -> Header {
        self.header
    }
    pub fn bytes(self) -> &'a [u8] {
        self.bytes
    }
    pub fn minor(self) -> u8 {
        self.bytes[5]
    }
    pub fn bricks(self) -> impl Iterator<Item = Brick<'a>> {
        let mut body = &self.bytes[HEADER..self.bytes.len() - CRC];
        std::iter::from_fn(move || {
            (!body.is_empty()).then(|| next(&mut body).expect("validated brick"))
        })
    }
}

/// Bounded hints for live readers. A gap requires comparing world roots.
pub struct Changes {
    floor: Version,
    recent: VecDeque<Header>,
}

impl Changes {
    pub fn new(after: Version, capacity: usize) -> Self {
        assert!(capacity > 0);
        Self {
            floor: after,
            recent: VecDeque::with_capacity(capacity),
        }
    }
    pub fn current(&self) -> Version {
        self.recent.back().map_or(self.floor, |h| h.version)
    }
    pub fn push(&mut self, h: Header) -> Result<(), Invalid> {
        self.publish(&[h])
    }
    /// Publish an entire step at once. If even one header is missing
    /// from the window, readers will have to compare roots.
    pub fn publish(&mut self, step: &[Header]) -> Result<(), Invalid> {
        let h = step.first().ok_or(Invalid::Length)?;
        if h.version <= self.current()
            || step.iter().any(|r| {
                (r.world, r.generator, r.version, r.at) != (h.world, h.generator, h.version, h.at)
            })
        {
            return Err(Invalid::Version);
        }
        if h.version != self.current() + 1 {
            self.floor = h.version - 1;
            self.recent.clear();
        }
        for &row in step {
            if self.recent.len() == self.recent.capacity() {
                self.floor = self.recent.pop_front().expect("nonempty journal").version;
            }
            self.recent.push_back(row);
        }
        Ok(())
    }
    pub fn since(&self, after: Version) -> Option<impl Iterator<Item = &Header>> {
        if !(self.floor..=self.current()).contains(&after) {
            return None;
        }
        let first = self.recent.partition_point(|h| h.version <= after);
        Some(self.recent.range(first..))
    }
}
