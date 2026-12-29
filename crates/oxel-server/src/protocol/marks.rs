//! Per-connection print stream. The tick shares the visible tile arrays
//! with the worker already writing this view. The worker keeps a cursor
//! per tile and at most one compressed tile, even across a long stall.
use crate::{Key, Window};
use oxel_ground::{ContactEnd, Domain, Imprints, PrintReader, PrintTile, Strokes, systems::state};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, sync::Arc};

const BYTES_PER_SECOND: f64 = 96_000.;
const BURST: f64 = BYTES_PER_SECOND * 0.1;
const SNAPSHOT_AFTER: f64 = 1.;
const MIN_PART: usize = 64;
const BLOCK: usize = PrintTile::LIMIT + 1;
const EDGE: usize = crate::visible::WINDOW_TILES;
const TILES: usize = EDGE * EDGE;
const _: () = assert!(TILES <= 128);

impl Window {
    fn slot(self, key: Key) -> u8 {
        debug_assert!(self.contains(key));
        let [x, z] = self.corners()[0];
        ((key[0] - x) + (key[1] - z) * EDGE as i128) as u8
    }

    fn at_slot(self, slot: u8) -> io::Result<Key> {
        let i = usize::from(slot);
        if i >= TILES {
            return Err(state::invalid("outside print window"));
        }
        let [x, z] = self.corners()[0];
        Ok([x + (i % EDGE) as i128, z + (i / EDGE) as i128])
    }
}

/// Immutable part of the same host view as its ground changes.
pub(super) struct Plan {
    time: f64,
    input_bytes: usize,
    tiles: BTreeMap<Key, PrintTile>,
    ends: Vec<ContactEnd>,
}

impl Plan {
    pub fn capture(world: &Domain, area: Window, input_bytes: usize) -> Self {
        let im = world.imprints();
        let mut tiles = BTreeMap::new();
        if !im.is_empty() {
            let [[x0, z0], [x1, z1]] = area.corners();
            for z in z0..=z1 {
                for x in x0..=x1 {
                    let key = [x, z];
                    if let Some(t) = im.print_tile(key) {
                        tiles.insert(key, t);
                    }
                }
            }
        }
        Self {
            time: world.diagnostics().time,
            input_bytes,
            tiles,
            ends: im
                .contact_ends()
                .filter(|e| area.contains(e.tile()))
                .take(64)
                .collect(),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Motion {
    pub sequence: u64,
    time: f64,
    ends: Vec<ContactEnd>,
    // Paint only where the host has reported a changed tile.
    pending: u128,
    clear: u128,
}

#[derive(Default)]
struct Cursor {
    revision: u64,
    fine: u64,
    since: Option<f64>,
    shapes: usize,
    snapshot: bool,
}

struct Sending {
    key: Key,
    revision: u64,
    time: f64,
    data: Vec<u8>,
    offset: usize,
    fine: u64,
    snapshot: bool,
}

#[derive(Serialize, Deserialize)]
struct Part {
    slot: u8,
    start: Option<(u64, f64)>,
    /// Whether this finishes the tile and, if so, the sample is still current.
    last: Option<bool>,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Sender {
    known: BTreeMap<Key, Cursor>,
    sending: Option<Sending>,
    last: Option<f64>,
    credit: f64,
}

impl Sender {
    pub fn begin(&mut self, plan: &mut Plan, area: Window, seq: u64, reset: bool) -> Motion {
        if reset {
            *self = Self::default();
        }
        let elapsed = self
            .last
            .replace(plan.time)
            .map_or(0.05, |last| (plan.time - last).max(0.));
        self.credit =
            (self.credit + elapsed * BYTES_PER_SECOND).min(BURST) - plan.input_bytes as f64;
        let mut m = Motion {
            sequence: seq,
            time: plan.time,
            ends: std::mem::take(&mut plan.ends),
            ..Default::default()
        };
        self.known.retain(|&key, _| {
            if !area.contains(key) {
                return false;
            }
            if plan.tiles.contains_key(&key) {
                return true;
            }
            m.clear |= 1 << area.slot(key);
            false
        });
        if let Some(s) = &self.sending {
            if !self.known.contains_key(&s.key) {
                self.sending = None;
            } else if !s.snapshot && plan.time - s.time >= SNAPSHOT_AFTER {
                // Replace a stalled delta with one snapshot of the latest
                // state. Even a slow reader can finish that snapshot.
                self.known.get_mut(&s.key).expect("visible ticket").snapshot = true;
                self.sending = None;
            }
        }
        for (&key, tile) in &plan.tiles {
            let c = self.known.entry(key).or_default();
            if c.revision != tile.revision() {
                m.pending |= 1 << area.slot(key);
                c.since.get_or_insert(plan.time);
                c.shapes = tile.changed_shapes(c.revision);
            }
        }
        m
    }

    fn choose(&self, plan: &Plan, area: Window) -> Option<Sending> {
        // One ticket per visible tile. A wrong mark or cover takes
        // priority over the last millimetre. A change near its deadline
        // outranks a new one to keep distant tracks from starving.
        let (&key, c) = self
            .known
            .iter()
            .filter(|(_, c)| c.since.is_some() || c.fine != c.revision)
            .min_by_key(|&(key, c)| {
                let age = c.since.map_or(0., |t| plan.time - t);
                let dx = key[0] - area.centre[0];
                let dz = key[1] - area.centre[1];
                (
                    c.since.is_none(),
                    if age >= SNAPSHOT_AFTER {
                        -(age * 10.) as i64
                    } else {
                        0
                    },
                    dx * dx + dz * dz,
                    std::cmp::Reverse(c.shapes),
                )
            })?;
        let tile = &plan.tiles[&key];
        // A small or stationary contact often fits exactly in one reply.
        let revision = tile.revision();
        let (mut data, fine) = if c.snapshot && c.since.is_some() {
            (tile.broad(0), 0)
        } else if c.since.is_none() {
            (tile.detail(c.fine), revision)
        } else if c.fine == c.revision && c.shapes <= 4 {
            (tile.changes(c.revision), revision)
        } else {
            (tile.broad(c.revision), c.fine)
        };
        if data.len() > 128 {
            let packed = miniz_oxide::deflate::compress_to_vec_zlib(&data, 3);
            if packed.len() < data.len() {
                data = packed;
                data.push(1);
            } else {
                data.push(0);
            }
        } else {
            data.push(0);
        }
        Some(Sending {
            key,
            revision: tile.revision(),
            time: plan.time,
            data,
            offset: 0,
            fine,
            snapshot: c.snapshot,
        })
    }

    /// Debit the actual input and compressed view before offering space
    /// to repairs. A large view defers work rather than adding a burst.
    pub fn finish(&mut self, plan: &Plan, area: Window, base_bytes: usize) -> io::Result<Vec<u8>> {
        self.credit = (self.credit - base_bytes as f64).max(-BURST);
        let mut available = (self.credit as usize).saturating_sub(16);
        let mut parts = Vec::new();
        while available > MIN_PART {
            if self.sending.is_none() {
                self.sending = self.choose(plan, area);
            }
            let Some(s) = &mut self.sending else { break };
            let n = (available - 32).min(s.data.len() - s.offset);
            let end = s.offset + n;
            let last = end == s.data.len();
            parts.push(Part {
                slot: area.slot(s.key),
                last: last.then(|| plan.tiles[&s.key].revision() == s.revision),
                start: (s.offset == 0).then_some((s.revision, s.time)),
                bytes: s.data[s.offset..end].to_vec(),
            });
            s.offset = end;
            available -= n + 32;
            if last {
                let c = self.known.get_mut(&s.key).expect("visible ticket");
                c.revision = s.revision;
                c.fine = s.fine;
                c.snapshot = false;
                c.since = (plan.tiles[&s.key].revision() != s.revision).then_some(s.time);
                self.sending = None;
                if c.since.is_some() {
                    break;
                }
            }
        }
        if parts.is_empty() {
            return Ok(Vec::new());
        }
        let tail = state::encode(*b"INKS", 1, &parts)?;
        self.credit -= tail.len() as f64;
        Ok(tail)
    }
}

#[derive(Default)]
pub(super) struct Receiver {
    pub sequence: u64,
    time: f64,
    revisions: BTreeMap<Key, u64>,
    tile: Option<Incoming>,
    marks: PrintReader,
    strokes: Strokes,
}

struct Incoming {
    key: Key,
    revision: u64,
    sampled: f64,
    data: Vec<u8>,
}

impl Receiver {
    pub fn apply(
        &mut self,
        area: Window,
        reset: bool,
        m: Motion,
        tail: &[u8],
    ) -> io::Result<Arc<Imprints>> {
        if m.sequence <= self.sequence
            || !reset && m.sequence != self.sequence + 1
            || !m.time.is_finite()
            || m.time < self.time
            || m.pending & m.clear != 0
            || (m.pending | m.clear) >> TILES != 0
            || area
                .centre
                .iter()
                .any(|c| c.unsigned_abs() > i128::MAX as u128 / 16 + 1)
            || m.ends
                .iter()
                .any(|e| !area.contains(e.tile()) || e.time() > m.time + 1e-6)
            || tail.len() > BURST as usize
        {
            return Err(state::invalid("invalid print view"));
        }
        if reset {
            *self = Self::default();
        }
        let keep = |key| area.contains(key) && m.clear & (1 << area.slot(key)) == 0;
        self.revisions.retain(|&key, _| keep(key));
        self.marks.retain(keep);
        if self.tile.as_ref().is_some_and(|t| !keep(t.key)) {
            self.tile = None;
        }
        let pending = |key| area.contains(key) && m.pending & (1 << area.slot(key)) != 0;
        self.strokes.replay(&mut self.marks, &m.ends, pending)?;
        if !tail.is_empty() {
            let parts: Vec<Part> = state::decode(*b"INKS", 1, tail)?;
            for part in parts {
                let key = area.at_slot(part.slot)?;
                if part.bytes.is_empty() || m.clear & (1 << area.slot(key)) != 0 {
                    return Err(state::invalid("unexpected print fragment"));
                }
                if let Some((revision, sampled)) = part.start {
                    if !sampled.is_finite()
                        || sampled < 0.
                        || sampled > m.time
                        || revision == 0
                        || revision < self.revisions.get(&key).copied().unwrap_or_default()
                        || !pending(key) && self.revisions.get(&key) != Some(&revision)
                    {
                        return Err(state::invalid("old print revision"));
                    }
                    self.tile = Some(Incoming {
                        key,
                        revision,
                        sampled,
                        data: Vec::new(),
                    });
                }
                let t = self
                    .tile
                    .as_mut()
                    .filter(|t| t.key == key)
                    .ok_or_else(|| state::invalid("missing first print fragment"))?;
                if t.data.len() + part.bytes.len() > BLOCK {
                    return Err(state::invalid("oversized print fragments"));
                }
                t.data.extend(part.bytes);
                if let Some(current) = part.last {
                    let t = self.tile.take().expect("last print fragment");
                    let (&coding, bytes) = t.data.split_last().expect("nonempty print fragment");
                    let expanded;
                    let data = match coding {
                        0 => bytes,
                        1 => {
                            expanded = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(
                                bytes,
                                PrintTile::LIMIT,
                            )
                            .map_err(|_| state::invalid("invalid print compression"))?;
                            &expanded
                        }
                        _ => return Err(state::invalid("invalid print coding")),
                    };
                    if PrintTile::is_detail(data) != (self.revisions.get(&key) == Some(&t.revision))
                    {
                        return Err(state::invalid("wrong print detail base"));
                    }
                    let sampled = if current { m.time } else { t.sampled };
                    self.marks.install_at(key, data, sampled)?;
                    self.revisions.insert(key, t.revision);
                }
            }
        }
        self.sequence = m.sequence;
        self.time = m.time;
        Ok(self.marks.picture())
    }
}

#[cfg(test)]
mod tests;
