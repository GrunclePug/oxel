//! Canonical, immutable objects. The root binds a forest to its generator
//! and quantity schema. Skip unary paths in the signed integer octree.
use crate::{Address, Merge, Quantity, Version};
use std::{collections::BTreeMap, io};

pub type Digest = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Commit {
    pub version: Version,
    pub parent: Digest,
    pub root: Digest,
}

/// The coarsest band contains all its samples. Each finer one contains
/// only the suffix that Layout::between adds to the previous step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Band {
    pub quantity: u16,
    pub step: u32,
}

impl Ord for Band {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.quantity
            .cmp(&other.quantity)
            .then_with(|| other.step.cmp(&self.step))
    }
}
impl PartialOrd for Band {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// A band's net change between two roots. The digests name `Object::Values`.
/// An absent band takes its value from the generator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BandChange {
    pub address: Address,
    pub band: Band,
    pub before: Option<Digest>,
    pub after: Option<Digest>,
}

#[derive(Clone, Copy, Debug)]
pub struct Edit<'a> {
    pub address: Address,
    pub band: Band,
    /// Complete replacement of this band. None restores the generator.
    /// For Add quantities this is signed i64 per sample relative to generated.
    pub values: Option<&'a [u8]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Supply {
    pub quantity: u16,
    pub source: u16,
    pub amount: i128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Object {
    Root {
        world: u64,
        seed: u64,
        generator: u32,
        schema: Vec<Quantity>,
        /// Face (255 for flat) and resolution level.
        trees: BTreeMap<[u8; 2], Digest>,
    },
    Node {
        prefix: [i128; 3],
        bit: u8,
        children: BTreeMap<u8, Digest>,
    },
    Cube {
        address: Address,
        bands: Vec<(Band, Digest)>,
    },
    Values(Vec<u8>),
}

pub(crate) fn invalid(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

pub fn digest(bytes: &[u8]) -> Digest {
    *blake3::hash(bytes).as_bytes()
}

pub(crate) fn chart(a: Address) -> [u8; 2] {
    [a.face().unwrap_or(255), a.level()]
}
pub(crate) fn prefix(at: [i128; 3], bit: u8) -> [i128; 3] {
    let mask = (-1_i128).checked_shl(u32::from(bit) + 1).unwrap_or(0);
    at.map(|x| x & mask)
}
fn take<const N: usize>(b: &mut &[u8]) -> io::Result<[u8; N]> {
    let (v, next) = b
        .split_first_chunk()
        .ok_or_else(|| invalid("short object"))?;
    *b = next;
    Ok(*v)
}
fn point(b: &mut &[u8]) -> io::Result<[i128; 3]> {
    let mut out = [0; 3];
    for v in &mut out {
        *v = i128::from_le_bytes(take(b)?);
    }
    Ok(out)
}

impl Object {
    pub(crate) fn payload(bytes: &[u8]) -> io::Result<&[u8]> {
        bytes
            .strip_prefix(b"OXO\x01\x03")
            .filter(|b| !b.is_empty())
            .ok_or_else(|| invalid("expected band"))
    }
    pub fn links(&self) -> Vec<Digest> {
        match self {
            Self::Root { trees, .. } => trees.values().copied().collect(),
            Self::Node { children, .. } => children.values().copied().collect(),
            Self::Cube { bands, .. } => bands.iter().map(|b| b.1).collect(),
            Self::Values(_) => vec![],
        }
    }

    pub fn bands(&self) -> &[(Band, Digest)] {
        match self {
            Self::Cube { bands, .. } => bands,
            _ => &[],
        }
    }

    /// Validate user-built objects by the same rules as imported ones.
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        let bytes = self.canonical();
        Self::decode(&bytes)?;
        Ok(bytes)
    }

    pub(crate) fn canonical(&self) -> Vec<u8> {
        let mut out = b"OXO\x01".to_vec();
        match self {
            Self::Root {
                world,
                seed,
                generator,
                schema,
                trees,
            } => {
                out.push(0);
                out.extend(world.to_le_bytes());
                out.extend(seed.to_le_bytes());
                out.extend(generator.to_le_bytes());
                out.extend((schema.len() as u32).to_le_bytes());
                for q in schema {
                    out.extend(q.id.to_le_bytes());
                    out.push(q.merge as u8);
                }
                for (key, id) in trees {
                    out.extend(key);
                    out.extend(id);
                }
            }
            Self::Node {
                prefix,
                bit,
                children,
            } => {
                out.extend([1, *bit]);
                for x in prefix {
                    out.extend(x.to_le_bytes());
                }
                for (&side, id) in children {
                    out.push(side);
                    out.extend(id);
                }
            }
            Self::Cube { address, bands } => {
                out.push(2);
                out.extend(chart(*address));
                for x in address.ijh() {
                    out.extend(x.to_le_bytes());
                }
                for (band, id) in bands {
                    out.extend(band.quantity.to_le_bytes());
                    out.extend(band.step.to_le_bytes());
                    out.extend(id);
                }
            }
            Self::Values(bytes) => {
                out.push(3);
                out.extend(bytes);
            }
        }
        out
    }

    pub fn decode(mut bytes: &[u8]) -> io::Result<Self> {
        if take::<4>(&mut bytes)? != *b"OXO\x01" {
            return Err(invalid("object version"));
        }
        match take(&mut bytes)? {
            [0] => {
                let world = u64::from_le_bytes(take(&mut bytes)?);
                let seed = u64::from_le_bytes(take(&mut bytes)?);
                let generator = u32::from_le_bytes(take(&mut bytes)?);
                let mut schema = Vec::new();
                for _ in 0..u32::from_le_bytes(take(&mut bytes)?) {
                    let id = u16::from_le_bytes(take(&mut bytes)?);
                    let merge = Merge::decode(take::<1>(&mut bytes)?[0])?;
                    if schema.last().is_some_and(|q: &Quantity| q.id >= id) {
                        return Err(invalid("quantity order"));
                    }
                    schema.push(Quantity { id, merge });
                }
                let mut trees = BTreeMap::new();
                while !bytes.is_empty() {
                    let k = take(&mut bytes)?;
                    if (k[0] != 255 && (k[0] >= 6 || k[1] > 126))
                        || trees.last_key_value().is_some_and(|(old, _)| *old >= k)
                    {
                        return Err(invalid("chart order"));
                    }
                    trees.insert(k, take(&mut bytes)?);
                }
                Ok(Self::Root {
                    world,
                    seed,
                    generator,
                    schema,
                    trees,
                })
            }
            [1] => {
                let [bit] = take(&mut bytes)?;
                let at = point(&mut bytes)?;
                if bit >= 128 || prefix(at, bit) != at {
                    return Err(invalid("octree prefix"));
                }
                let mut children = BTreeMap::new();
                while !bytes.is_empty() {
                    let [side] = take(&mut bytes)?;
                    if side > 7
                        || children
                            .last_key_value()
                            .is_some_and(|(old, _)| *old >= side)
                    {
                        return Err(invalid("child order"));
                    }
                    children.insert(side, take(&mut bytes)?);
                }
                if children.len() < 2 {
                    return Err(invalid("uncompressed node"));
                }
                Ok(Self::Node {
                    prefix: at,
                    bit,
                    children,
                })
            }
            [2] => {
                let [face, level] = take(&mut bytes)?;
                let ijh = point(&mut bytes)?;
                let address = if face == 255 {
                    Address::flat(level, ijh)
                } else {
                    Address::planet(face, level, ijh).ok_or_else(|| invalid("cube address"))?
                };
                let mut bands = Vec::new();
                while !bytes.is_empty() {
                    let band = Band {
                        quantity: u16::from_le_bytes(take(&mut bytes)?),
                        step: u32::from_le_bytes(take(&mut bytes)?),
                    };
                    if !band.step.is_power_of_two() || bands.last().is_some_and(|(b, _)| *b >= band)
                    {
                        return Err(invalid("band order"));
                    }
                    bands.push((band, take(&mut bytes)?));
                }
                if bands.is_empty() {
                    return Err(invalid("empty cube"));
                }
                Ok(Self::Cube { address, bands })
            }
            [3] if !bytes.is_empty() => Ok(Self::Values(bytes.to_vec())),
            _ => Err(invalid("object kind")),
        }
    }
}
