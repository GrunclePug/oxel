//! Who lies beside whom. It changes only where chunks come, go or change their
//! shape.
use super::kernel::{FACES, SIDE, WIDE};
use super::{Chunk, Crew, Key, Place, Pool};
use std::collections::HashMap;

/// Cells of another chunk that stand around the own ones, in a row.
pub struct Fringe {
    /// First cell in the field, and how many.
    pub to: u16,
    pub count: u8,
    pub slot: u32,
    pub from: From,
}
#[derive(Clone, Copy)]
pub enum From {
    /// As many cells from this one on.
    Same(u8),
    /// One that is wider.
    Wide(u8),
    /// The mean of so many cells along each side.
    Fine(u8, u8),
}

/// Faces between this chunk and another one that this one works out.
#[derive(Default)]
pub struct Link {
    pub slot: u32,
    pub level: u8,
    /// How many ties stand in the links before this one.
    pub first: u32,
    pub faces: [Vec<Tie>; 2],
}
pub struct Tie {
    pub face: u16,
    /// Cell of the other one, and whether that is behind the face.
    pub cell: u8,
    pub behind: bool,
}

#[derive(Default)]
pub struct Ties {
    pub fringe: Vec<Fringe>,
    /// Cells of the field where nothing is.
    pub walls: Vec<u16>,
    pub links: Pool<Link>,
    /// Who works out faces with this one, and in which of its links.
    pub inbound: Vec<(u32, u32)>,
    /// Faces that others work out, or nobody.
    pub dark: [Vec<u16>; 2],
}
/// The own cells in front of a face and behind it.
pub fn beside(axis: usize, face: usize) -> [Option<usize>; 2] {
    if axis == 0 {
        let (row, i) = (face / (SIDE + 1), face % (SIDE + 1));
        [
            i.checked_sub(1).map(|i| row * SIDE + i),
            (i < SIDE).then_some(row * SIDE + i),
        ]
    } else {
        [face.checked_sub(SIDE), (face < SIDE * SIDE).then_some(face)]
    }
}

type Chunks = [Option<Box<Chunk>>];
#[derive(Clone, Copy)]
struct Finder<'a> {
    chunks: &'a Chunks,
    places: &'a HashMap<Place, u32>,
    /// Bit per level that is in use.
    levels: u32,
    /// Finest cells after which Z begins again.
    endless: Option<i128>,
}
/// Finds who holds the water around one chunk, and remembers which chunks lie there.
struct Near<'a> {
    all: Finder<'a>,
    /// For each level, where its table begins, how many chunks that has along a side
    /// and the key of the first one.
    levels: [(usize, usize, Key); 32],
    slots: [u32; MOST],
}
/// Entries that the tables need if all levels are in use. Chunks of up to four finer
/// levels lie beside one, and of all coarser ones.
const MOST: usize = 20 * 20 + 12 * 12 + 8 * 8 + 6 * 6 + 32 * 5 * 5;
/// Nobody has asked for it yet, and nothing is there.
const UNKNOWN: u32 = u32::MAX;
const NOTHING: u32 = u32::MAX - 1;
impl<'a> Near<'a> {
    fn new(all: Finder<'a>, me: Place) -> Self {
        let (mut levels, mut end) = ([(0, 0, [0; 2]); 32], 0);
        for level in (me.level.saturating_sub(4)..32).filter(|l| all.levels >> l & 1 != 0) {
            // Two rings of cells reach two chunks of the finest level.
            let (across, key) = if level < me.level {
                (
                    1 << (me.level - level),
                    me.key.map(|k| k << (me.level - level)),
                )
            } else {
                (1, me.key.map(|k| k >> (level - me.level)))
            };
            let side = across + 4;
            levels[usize::from(level)] = (end, side, key.map(|k| k - 2));
            end += side * side;
        }
        Self {
            all,
            levels,
            slots: [UNKNOWN; MOST],
        }
    }
    /// The chunk of a level around a cell of that level.
    fn chunk(&mut self, level: u8, cell: Key) -> Option<(u32, &'a Chunk)> {
        let key = cell.map(|c| c >> 4);
        let ask = || {
            self.all
                .places
                .get(&Place { level, key })
                .copied()
                .unwrap_or(NOTHING)
        };
        let slot = if self.all.endless.is_some() {
            ask()
        } else {
            let (first, side, low) = self.levels[usize::from(level)];
            let [x, z] = [0, 1].map(|k| (key[k] - low[k]) as usize);
            let at = first + z * side + x;
            if self.slots[at] == UNKNOWN {
                self.slots[at] = ask();
            }
            self.slots[at]
        };
        (slot != NOTHING).then(|| {
            (
                slot,
                self.all.chunks[slot as usize]
                    .as_deref()
                    .expect("it has a place"),
            )
        })
    }
    /// Who holds the water at a cell of this level.
    fn find(&mut self, level: u8, mut cell: Key) -> Option<(u32, From)> {
        let i = |c: Key| ((c[1] & 15) << 4 | c[0] & 15) as u8;
        if let Some(long) = self.all.endless {
            cell[1] = cell[1].rem_euclid(long >> level);
        }
        if let Some((slot, _)) = self
            .chunk(level, cell)
            .filter(|(_, c)| c.mine.has(i(cell).into()))
        {
            return Some((slot, From::Same(i(cell))));
        }
        let levels = self.all.levels;
        let used = |l: &u8| levels >> l & 1 != 0;
        for up in (level + 1..32).filter(used) {
            let cell = cell.map(|c| c >> (up - level));
            if let Some((slot, _)) = self
                .chunk(up, cell)
                .filter(|(_, c)| c.mine.has(i(cell).into()))
            {
                return Some((slot, From::Wide(i(cell))));
            }
        }
        for down in (level.saturating_sub(4)..level).rev().filter(used) {
            // All of them lie in one chunk.
            let across = 1 << (level - down);
            let first = cell.map(|c| c << (level - down));
            let [x, z] = first.map(|c| (c & 15) as usize);
            let bits = (((1_u32 << across) - 1) << x) as u16;
            let holds = |c: &Chunk| c.mine.0[z..z + across].iter().any(|row| row & bits != 0);
            if let Some((slot, _)) = self.chunk(down, first).filter(|(_, c)| holds(c)) {
                return Some((slot, From::Fine(i(first), across as u8)));
            }
        }
        None
    }
}

/// Corners in finest cells.
fn spans(p: &Place) -> [[i128; 2]; 2] {
    p.key
        .map(|k| [k << (4 + p.level), (k + 1) << (4 + p.level)])
}
fn meet(a: &Place, b: &Place) -> bool {
    let near = 2_i128 << a.level.max(b.level);
    spans(a)
        .iter()
        .zip(spans(b))
        .all(|(a, b)| a[0] - near < b[1] && b[0] - near < a[1])
}

/// Look around again wherever a chunk changed its shape.
pub fn renew(
    ties: &mut Vec<Ties>,
    chunks: &Chunks,
    places: &HashMap<Place, u32>,
    changed: &[Place],
    endless: Option<i128>,
    crew: &impl Crew,
) {
    ties.resize_with(chunks.len(), Ties::default);
    let levels = chunks
        .iter()
        .flatten()
        .fold(0, |all, c| all | 1 << c.place.level);
    let mut stale: Vec<_> = ties
        .iter_mut()
        .zip(chunks)
        .filter_map(|(ties, chunk)| {
            ties.inbound.clear();
            let Some(c) = chunk else {
                *ties = Ties::default();
                return None;
            };
            (endless.is_some() || changed.iter().any(|p| meet(p, &c.place))).then_some((ties, &**c))
        })
        .collect();
    let all = Finder {
        chunks,
        places,
        levels,
        endless,
    };
    crew.each(&mut stale, |(ties, chunk)| {
        ties.look(chunk, Near::new(all, chunk.place))
    });
    for owner in 0..ties.len() {
        for k in 0..ties[owner].links.len() {
            let to = ties[owner].links[k].slot as usize;
            ties[to].inbound.push((owner as u32, k as u32));
        }
    }
    // Sums run in this order, so it may not tell who was loaded first.
    let place = |slot: u32| chunks[slot as usize].as_ref().map(|c| c.place);
    ties.iter_mut()
        .for_each(|t| t.inbound.sort_by_key(|&(owner, _)| place(owner)));
}

impl Ties {
    fn look(&mut self, c: &Chunk, mut near: Near) {
        let level = c.place.level;
        let corner = c.place.key.map(|k| k << 4);
        self.fringe.clear();
        self.walls.clear();
        self.links.used = 0;
        self.dark.iter_mut().for_each(Vec::clear);
        let own = |x: i128, z: i128| {
            (0..16).contains(&x) && (0..16).contains(&z) && c.mine.has((z * 16 + x) as usize)
        };
        let mut around = [None; WIDE * WIDE];
        for (to, found) in around.iter_mut().enumerate() {
            let [x, z] = [to % WIDE, to / WIDE].map(|v| v as i128 - 2);
            if own(x, z) {
                continue;
            }
            *found = near.find(level, [corner[0] + x, corner[1] + z]);
            let Some((slot, from)) = *found else {
                self.walls.push(to as u16);
                continue;
            };
            let row = to % WIDE != 0;
            match (self.fringe.last_mut().filter(|_| row), from) {
                (
                    Some(Fringe {
                        to: t,
                        count,
                        slot: s,
                        from: From::Same(first),
                    }),
                    From::Same(i),
                ) if *s == slot
                    && usize::from(*t) + usize::from(*count) == to
                    && *first + *count == i =>
                {
                    *count += 1;
                }
                _ => self.fringe.push(Fringe {
                    to: to as u16,
                    count: 1,
                    slot,
                    from,
                }),
            }
        }
        for axis in 0..2 {
            for face in 0..FACES {
                let sides = beside(axis, face).map(|c_| c_.filter(|&i| c.mine.has(i)));
                let behind = match sides {
                    [None, None] => {
                        self.dark[axis].push(face as u16);
                        continue;
                    }
                    [Some(_), Some(_)] => continue,
                    [front, _] => front.is_some(),
                };
                // The other cell in the field.
                let (row, i) = if axis == 0 {
                    (face / (SIDE + 1), face % (SIDE + 1))
                } else {
                    (face / SIDE, face % SIDE)
                };
                let back = (row + 2) * WIDE + i + 2;
                let other = if behind { back } else { back - [1, WIDE][axis] };
                let (slot, cell) = match around[other] {
                    None => continue,
                    Some((_, From::Fine(..))) => {
                        self.dark[axis].push(face as u16);
                        continue;
                    }
                    Some((_, From::Same(_))) if !behind => {
                        self.dark[axis].push(face as u16);
                        continue;
                    }
                    Some((slot, From::Same(i) | From::Wide(i))) => (slot, i),
                };
                let tie = Tie {
                    face: face as u16,
                    cell,
                    behind,
                };
                let known = self.links.iter().position(|l| l.slot == slot);
                let link = match known {
                    Some(k) => &mut self.links[k],
                    None => {
                        let link = self.links.next();
                        let other = near.all.chunks[slot as usize]
                            .as_ref()
                            .expect("it was found");
                        (link.slot, link.level) = (slot, other.place.level);
                        link.faces.iter_mut().for_each(Vec::clear);
                        link
                    }
                };
                link.faces[axis].push(tie);
            }
        }
        let mut first = 0;
        for link in self.links.iter_mut() {
            link.first = first;
            first += (link.faces[0].len() + link.faces[1].len()) as u32;
        }
    }
}
