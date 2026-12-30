//! Bulk edit a compressed octree. Only paths to changed cubes are opened.
//! Use the most significant differing coordinate bit as the split plane.
use crate::{
    Address, Band, Digest, Edit, Merge, Object, Quantity, Supply,
    object::{chart, invalid, prefix},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

type Children = BTreeMap<u8, Digest>;
type Forest = BTreeMap<[u8; 2], Digest>;
type Balances = BTreeMap<u16, i128>;
pub(crate) type Objects = BTreeMap<Digest, Vec<u8>>;

fn octant(at: [i128; 3], bit: u8) -> u8 {
    at.into_iter()
        .enumerate()
        .fold(0, |n, (i, x)| n | (((x >> bit) & 1) as u8) << i)
}
fn height(a: [i128; 3], b: [i128; 3]) -> u32 {
    128 - (0..3)
        .map(|i| (a[i] ^ b[i]).leading_zeros())
        .min()
        .expect("three axes")
}

pub(crate) fn stage(objects: &mut Objects, o: Object) -> Digest {
    let bytes = o.canonical();
    let id = crate::digest(&bytes);
    objects.insert(id, bytes);
    id
}

/// Height zero denotes a cube, heights 1 through 128 are branching nodes.
struct Subtree {
    id: Digest,
    at: [i128; 3],
    height: u32,
    children: Children,
    bands: BTreeMap<Band, Digest>,
}
impl Subtree {
    fn load(id: Digest, o: Object, key: [u8; 2], limit: u32) -> io::Result<Self> {
        match o {
            Object::Node {
                prefix,
                bit,
                children,
            } if u32::from(bit) < limit => Ok(Self {
                id,
                at: prefix,
                height: u32::from(bit) + 1,
                children,
                bands: BTreeMap::new(),
            }),
            Object::Cube { address, bands } if chart(address) == key => Ok(Self {
                id,
                at: address.ijh(),
                height: 0,
                children: Children::new(),
                bands: bands.into_iter().collect(),
            }),
            _ => Err(invalid("invalid octree child")),
        }
    }
    fn split(self, bit: u8) -> Children {
        if self.height == u32::from(bit) + 1 {
            self.children
        } else {
            Children::from([(octant(self.at, bit), self.id)])
        }
    }
}

fn total(bytes: &[u8]) -> io::Result<i128> {
    let (values, rest) = bytes.as_chunks::<8>();
    if !rest.is_empty() {
        return Err(invalid("expected whole i64 amounts"));
    }
    Ok(values
        .iter()
        .map(|&v| i128::from(i64::from_le_bytes(v)))
        .sum())
}

struct Builder<'a, F> {
    load: F,
    schema: &'a [Quantity],
    balances: Balances,
    objects: Objects,
}

impl<F: Fn(Digest) -> io::Result<Object>> Builder<'_, F> {
    fn rule(&self, q: u16) -> io::Result<Merge> {
        let i = self
            .schema
            .binary_search_by_key(&q, |v| v.id)
            .map_err(|_| invalid("unknown quantity"))?;
        Ok(self.schema[i].merge)
    }

    fn leaf(&mut self, old: Option<Subtree>, edits: &[Edit<'_>]) -> io::Result<Option<Digest>> {
        let address = edits[0].address;
        let mut bands = old.map_or_else(BTreeMap::new, |o| o.bands);
        for group in edits.chunk_by(|a, b| a.band.quantity == b.band.quantity) {
            if self.rule(group[0].band.quantity)? == Merge::RayReplace {
                crate::ray_store::validate(group)?;
            }
        }
        for edit in edits {
            let b = edit.band;
            let prev = bands.remove(&b);
            if self.rule(b.quantity)? == Merge::Add {
                let was = if let Some(id) = prev {
                    let Object::Values(bytes) = (self.load)(id)? else {
                        return Err(invalid("expected values"));
                    };
                    total(&bytes)?
                } else {
                    0
                };
                let now = total(edit.values.unwrap_or_default())?;
                let balance = self.balances.entry(b.quantity).or_default();
                *balance = balance
                    .checked_add(now - was)
                    .ok_or_else(|| invalid("balance overflow"))?;
            }
            if let Some(bytes) = edit.values {
                let id = stage(&mut self.objects, Object::Values(bytes.to_vec()));
                bands.insert(b, id);
            }
        }
        Ok((!bands.is_empty()).then(|| {
            stage(
                &mut self.objects,
                Object::Cube {
                    address,
                    bands: bands.into_iter().collect(),
                },
            )
        }))
    }

    fn patch(
        &mut self,
        id: Option<Digest>,
        edits: &[Edit<'_>],
        limit: u32,
    ) -> io::Result<Option<Digest>> {
        let a = edits[0].address;
        let old = id
            .map(|id| Subtree::load(id, (self.load)(id)?, chart(a), limit))
            .transpose()?;
        let mut h = old
            .as_ref()
            .map_or(0, |t| t.height.max(height(a.ijh(), t.at)));
        for e in edits {
            h = h.max(height(a.ijh(), e.address.ijh()));
        }
        if h > limit {
            return Err(invalid("misplaced child"));
        }
        if h == 0 {
            return self.leaf(old, edits);
        }
        let bit = (h - 1) as u8;
        let mut kids = old.map_or_else(Children::new, |t| t.split(bit));
        let mut groups: [Vec<Edit<'_>>; 8] = std::array::from_fn(|_| Vec::new());
        for e in edits {
            groups[octant(e.address.ijh(), bit) as usize].push(*e);
        }
        for (side, g) in groups.iter().enumerate().filter(|(_, g)| !g.is_empty()) {
            let side = side as u8;
            if let Some(child) = self.patch(kids.remove(&side), g, h - 1)? {
                kids.insert(side, child);
            }
        }
        Ok(match kids.len() {
            0 => None,
            1 => kids.into_values().next(),
            _ => Some(stage(
                &mut self.objects,
                Object::Node {
                    prefix: prefix(a.ijh(), bit),
                    bit,
                    children: kids,
                },
            )),
        })
    }
}

pub(crate) fn build(
    load: impl Fn(Digest) -> io::Result<Object>,
    schema: &[Quantity],
    trees: &mut Forest,
    edits: &[Edit<'_>],
    sources: &[Supply],
) -> io::Result<Objects> {
    let mut b = Builder {
        load,
        schema,
        balances: Balances::new(),
        objects: Objects::new(),
    };
    let mut sorted = edits.to_vec();
    sorted.sort_unstable_by_key(|e| (e.address, e.band));
    if sorted
        .windows(2)
        .any(|p| p[0].address == p[1].address && p[0].band == p[1].band)
        || sorted
            .iter()
            .any(|e| !e.band.step.is_power_of_two() || e.values.is_some_and(<[u8]>::is_empty))
    {
        return Err(invalid("invalid or duplicate band"));
    }
    for group in sorted.chunk_by(|a, b| chart(a.address) == chart(b.address)) {
        let key = chart(group[0].address);
        if let Some(id) = b.patch(trees.remove(&key), group, 128)? {
            trees.insert(key, id);
        }
    }
    for s in sources {
        if b.rule(s.quantity)? != Merge::Add {
            return Err(invalid("source on non-amount"));
        }
        let balance = b.balances.entry(s.quantity).or_default();
        *balance = balance
            .checked_sub(s.amount)
            .ok_or_else(|| invalid("source overflow"))?;
    }
    if b.balances.values().any(|&v| v != 0) {
        return Err(invalid("unbalanced world commit"));
    }
    Ok(b.objects)
}

pub(crate) fn bands(
    load: impl Fn(Digest) -> io::Result<Object>,
    trees: &Forest,
    a: Address,
) -> io::Result<Option<BTreeMap<Band, Digest>>> {
    let mut link = trees.get(&chart(a)).copied();
    let mut limit = 128;
    while let Some(id) = link {
        let t = Subtree::load(id, load(id)?, chart(a), limit)?;
        if t.height == 0 {
            if t.at != a.ijh() {
                return Ok(None);
            }
            return Ok(Some(t.bands));
        }
        limit = t.height - 1;
        let bit = limit as u8;
        if prefix(a.ijh(), bit) != t.at {
            return Ok(None);
        }
        link = t.children.get(&octant(a.ijh(), bit)).copied();
    }
    Ok(None)
}

pub(crate) struct Bounds {
    key: [u8; 2],
    low: [i128; 3],
    high: [i128; 3],
}

impl Bounds {
    pub(crate) fn new(low: Address, high: Address) -> io::Result<Self> {
        if chart(low) != chart(high) || (0..3).any(|i| low.ijh()[i] > high.ijh()[i]) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid change bounds",
            ));
        }
        Ok(Self {
            key: chart(low),
            low: low.ijh(),
            high: high.ijh(),
        })
    }

    pub(crate) fn around(origin: Address, radius: [u32; 3]) -> Self {
        Self {
            key: chart(origin),
            low: std::array::from_fn(|i| origin.ijh()[i].saturating_sub(radius[i].into())),
            high: std::array::from_fn(|i| origin.ijh()[i].saturating_add(radius[i].into())),
        }
    }

    pub(crate) fn contains(&self, at: [i128; 3]) -> bool {
        (0..3).all(|i| (self.low[i]..=self.high[i]).contains(&at[i]))
    }

    // Include the sign bit in the prefix. At the top split each child
    // spans half the signed axis, including i128::MIN or i128::MAX.
    pub(crate) fn intersects(&self, at: [i128; 3], bit: u8, child: u8) -> bool {
        let start = prefix(at, bit);
        let mask = ((1_u128 << bit) - 1) as i128;
        (0..3).all(|i| {
            let first = start[i] | (i128::from((child >> i) & 1) << bit);
            first <= self.high[i] && (first | mask) >= self.low[i]
        })
    }
}

pub(crate) fn difference(
    load: impl Fn(Digest) -> io::Result<Object>,
    old: &Forest,
    new: &Forest,
    bounds: Option<Bounds>,
    mut visit: impl FnMut(Address, BTreeMap<Band, Digest>, BTreeMap<Band, Digest>) -> io::Result<()>,
) -> io::Result<()> {
    for k in old
        .keys()
        .chain(new.keys())
        .copied()
        .collect::<BTreeSet<_>>()
    {
        if bounds.as_ref().is_some_and(|b| b.key != k) {
            continue;
        }
        let mut stack = vec![(old.get(&k).copied(), new.get(&k).copied(), 128)];
        while let Some((a, b, limit)) = stack.pop() {
            if a == b {
                continue;
            }
            let side = |id| Subtree::load(id, load(id)?, k, limit);
            let left = a.map(side).transpose()?;
            let right = b.map(side).transpose()?;
            let mut h = left
                .iter()
                .chain(&right)
                .map(|t| t.height)
                .max()
                .expect("different sides");
            if let (Some(l), Some(r)) = (&left, &right) {
                h = h.max(height(l.at, r.at));
            }
            if h > limit {
                return Err(invalid("misplaced subtree"));
            }
            let at = left
                .as_ref()
                .or(right.as_ref())
                .expect("at least one side")
                .at;
            if h == 0 {
                if bounds.as_ref().is_some_and(|b| !b.contains(at)) {
                    continue;
                }
                let address = if k[0] == 255 {
                    Address::flat(k[1], at)
                } else {
                    Address::planet(k[0], k[1], at).ok_or_else(|| invalid("invalid chart"))?
                };
                let bands = |t: Subtree| t.bands;
                visit(
                    address,
                    left.map(bands).unwrap_or_default(),
                    right.map(bands).unwrap_or_default(),
                )?;
            } else {
                let split = |t: Subtree| t.split((h - 1) as u8);
                let l = left.map_or_else(Children::new, split);
                let r = right.map_or_else(Children::new, split);
                for i in (0..8).rev() {
                    if l.get(&i) != r.get(&i)
                        && bounds
                            .as_ref()
                            .is_none_or(|b| b.intersects(at, (h - 1) as u8, i))
                    {
                        stack.push((l.get(&i).copied(), r.get(&i).copied(), h - 1));
                    }
                }
            }
        }
    }
    Ok(())
}
