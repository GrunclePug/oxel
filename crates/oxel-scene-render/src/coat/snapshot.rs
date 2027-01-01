//! Only the tiles that show. Each tick owns the tiles that changed and borrows the rest.
use super::{Coat, LAYERS, TEXELS, Texel, visual_pixel};
use rayon::prelude::*;
use std::sync::Arc;

mod stains;

type Pixel = [Texel; LAYERS as usize];
// The unpacker reads one word across all lanes at a time. Clear
// water only needs the first word, containing height and free water.
const WORDS: usize = 6;
type Planes = [[u32; TEXELS]; WORDS];

fn put(planes: &mut Planes, i: usize, pixel: Pixel) {
    let words: [u32; WORDS] = bytemuck::cast(pixel);
    for (dest, word) in planes.iter_mut().zip(words) {
        dest[i] = word;
    }
}

#[derive(Debug)]
pub(super) struct Tile {
    planes: Planes,
    short: bool,
    lift: f32,
}

impl Tile {
    fn new(planes: Planes) -> Self {
        // Positive finite halves have the same order as their unsigned bits.
        let bits = planes[0]
            .iter()
            .map(|&w| bytemuck::cast::<_, [u16; 2]>(w)[0] & 0x7fff)
            .max()
            .unwrap_or(0);
        let short = planes[1..] == EMPTY.planes[1..];
        Self {
            planes,
            short,
            lift: half::f16::from_bits(bits).to_f32(),
        }
    }

    fn pixel(&self, i: usize) -> Pixel {
        let words: [u32; WORDS] = std::array::from_fn(|k| self.planes[k][i]);
        bytemuck::cast(words)
    }

    pub(super) fn bytes(&self) -> &[u8] {
        bytemuck::cast_slice(if self.short {
            &self.planes[..1]
        } else {
            &self.planes
        })
    }
}

/// Tiles grouped per shared chunk so incremental snapshots clone only dirty blocks.
pub(super) const CHUNK: usize = 64;

#[derive(Clone, Debug)]
pub(super) struct Chunk {
    pub(super) tiles: [Option<Arc<Tile>>; CHUNK],
    pub(super) lift: f32,
}

impl Default for Chunk {
    fn default() -> Self {
        Self {
            tiles: std::array::from_fn(|_| None),
            lift: 0.,
        }
    }
}

impl Chunk {
    fn recompute_lift(&mut self) -> bool {
        let mut lift = 0_f32;
        let mut any = false;
        for tile in self.tiles.iter().flatten() {
            lift = lift.max(tile.lift);
            any = true;
        }
        self.lift = lift;
        any
    }
}

#[derive(Default, Debug)]
struct Tiles {
    revision: u64,
    // Chunked index into shared, sparse pixel data. Unchanged chunks stay shared
    // across ticks with a single Arc pointer and skip change detection in O(1).
    chunks: Vec<Option<Arc<Chunk>>>,
    lift: f32,
}

impl Tiles {
    #[inline]
    fn get(&self, place: usize) -> Option<&Arc<Tile>> {
        self.chunks.get(place / CHUNK)?.as_deref()?.tiles[place % CHUNK].as_ref()
    }

    fn finish(mut self) -> Snapshot {
        self.lift = self
            .chunks
            .iter()
            .flatten()
            .map(|chunk| chunk.lift)
            .fold(0., f32::max);
        while self.chunks.last().is_some_and(Option::is_none) {
            self.chunks.pop();
        }
        Snapshot(Arc::new(self))
    }
}

/// Fewer tiles than this are not worth a second thread.
const SHARE: usize = 16;

/// The appearance of one coat at one tick, independent of later changes to the coat.
#[derive(Clone, Debug, Default)]
pub struct Snapshot(Arc<Tiles>);

impl Snapshot {
    /// Start with the clean snapshot (Default). Keep the result for the next tick of
    /// the same coat. Tiles no longer present disappear, including their aliases.
    pub fn next(&self, coat: &Coat) -> Self {
        let revision = coat.revision();
        if revision == self.0.revision {
            return self.clone();
        }
        let since = if self.0.revision < revision {
            self.0.revision
        } else {
            0
        };
        let mut chunks = if since > 0 {
            self.0.chunks.clone()
        } else {
            vec![]
        };
        if since == 0 || coat.swept_revision() > since {
            for (ci, slot) in chunks.iter_mut().enumerate() {
                let Some(chunk) = slot else { continue };
                let base = ci * CHUNK;
                let removed = chunk
                    .tiles
                    .iter()
                    .enumerate()
                    .any(|(o, t)| t.is_some() && !coat.has_tile((base + o) as u32));
                if removed {
                    let c = Arc::make_mut(chunk);
                    for (o, t) in c.tiles.iter_mut().enumerate() {
                        if t.is_some() && !coat.has_tile((base + o) as u32) {
                            *t = None;
                        }
                    }
                    if !c.recompute_lift() {
                        *slot = None;
                    }
                }
            }
        }
        let changed: Vec<_> = coat.changed_spots(since).collect();
        let draw = |&(place, spots): &(u32, u64)| {
            let old = chunks
                .get(place as usize / CHUNK)
                .and_then(Option::as_deref)
                .and_then(|c| c.tiles[place as usize % CHUNK].as_ref());
            if let Some((water_heaps, occupied)) = coat.tile_clear_water(place) {
                // Fast single-plane path for clear-water tiles: only word 0 changes,
                // lift is 0, and `planes[1..]` stay empty.
                let mut plane0 = if spots != u64::MAX {
                    old.map_or(EMPTY.planes[0], |t| t.planes[0])
                } else {
                    EMPTY.planes[0]
                };
                let first = place as usize * TEXELS;
                let mut rem = if spots == u64::MAX { occupied } else { spots };
                while rem != 0 {
                    let i = rem.trailing_zeros() as usize;
                    rem &= rem - 1;
                    let w = coat.water_from_heap(first + i, water_heaps[i]);
                    let word = if w > 0. {
                        bytemuck::cast::<[u16; 2], u32>([0, half::f16::from_f32(w).to_bits()])
                    } else {
                        0
                    };
                    plane0[i] = word;
                }
                let tile = if let Some(old) = old.filter(|t| t.short && t.planes[0] == plane0) {
                    Some(old.clone())
                } else if plane0 == EMPTY.planes[0] {
                    None
                } else {
                    let mut planes = EMPTY.planes;
                    planes[0] = plane0;
                    Some(Arc::new(Tile {
                        planes,
                        short: true,
                        lift: 0.,
                    }))
                };
                return (place as usize, tile);
            }
            let mut planes = if spots != u64::MAX {
                old.map_or(EMPTY.planes, |t| t.planes)
            } else {
                EMPTY.planes
            };
            coat.visit_tile_visuals(place, spots, |i, vis| {
                put(&mut planes, i, visual_pixel(vis));
            });
            // The half floats are sent as bits. Compare exactly those bytes
            // without widening all the channels back into full floats.
            let same = |tile: &Tile| tile.planes == planes;
            let tile = if let Some(old) = old.filter(|t| same(t)) {
                Some(old.clone())
            } else if same(&EMPTY) {
                None
            } else {
                Some(Arc::new(Tile::new(planes)))
            };
            (place as usize, tile)
        };
        let mut drawn: Vec<_> = if changed.len() >= SHARE {
            changed.par_iter().with_min_len(SHARE).map(draw).collect()
        } else {
            changed.iter().map(draw).collect()
        };
        if !drawn.is_empty() {
            drawn.sort_unstable_by_key(|&(place, _)| place);
            let total_chunks = coat.surface().tiles().div_ceil(CHUNK);
            if chunks.len() < total_chunks {
                chunks.resize_with(total_chunks, || None);
            }
            for run in drawn.chunk_by(|a, b| a.0 / CHUNK == b.0 / CHUNK) {
                let ci = run[0].0 / CHUNK;
                let any_change = run.iter().any(|(place, tile)| {
                    let old = chunks[ci]
                        .as_deref()
                        .and_then(|c| c.tiles[*place % CHUNK].as_ref());
                    match (old, tile.as_ref()) {
                        (None, None) => false,
                        (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
                        _ => true,
                    }
                });
                if !any_change {
                    continue;
                }
                let slot = &mut chunks[ci];
                let chunk = Arc::make_mut(slot.get_or_insert_with(|| Arc::new(Chunk::default())));
                for (place, tile) in run {
                    chunk.tiles[*place % CHUNK] = tile.clone();
                }
                if !chunk.recompute_lift() {
                    *slot = None;
                }
            }
        }
        Tiles {
            revision,
            chunks,
            lift: 0.,
        }
        .finish()
    }

    /// Is this still the latest revision of this coat?
    pub fn current(&self, coat: &Coat) -> bool {
        self.0.revision == coat.revision()
    }

    pub fn towards(&self, next: &Self, t: f32) -> Sample {
        if t <= 0. || Arc::ptr_eq(&self.0, &next.0) {
            return self.sample();
        }
        if t >= 1. {
            return next.sample();
        }
        Sample {
            from: self.clone(),
            to: next.clone(),
            t,
        }
    }

    pub fn sample(&self) -> Sample {
        Sample {
            from: self.clone(),
            to: self.clone(),
            t: 0.,
        }
    }
}

/// The moment between two ticks to show.
#[derive(Clone)]
pub struct Sample {
    from: Snapshot,
    to: Snapshot,
    pub(super) t: f32,
}

impl Sample {
    pub(super) fn next(&self, coat: &Coat) -> Self {
        self.to.next(coat).sample()
    }

    pub(super) fn tiles(&self, place: u32) -> [&Tile; 2] {
        [&self.from, &self.to].map(|s| s.0.get(place as usize).map_or(&EMPTY, Arc::as_ref))
    }

    // A bilinear sample of either endpoint or their blend cannot lift a corner farther.
    pub(super) fn lift(&self) -> f32 {
        self.from.0.lift.max(self.to.0.lift)
    }

    pub(super) fn clean(&self) -> bool {
        self.from.0.chunks.is_empty() && self.to.0.chunks.is_empty()
    }

    /// Compare to the picture on the card, even when several ticks or pictures intervened.
    pub(super) fn changes(&self, old: &Self, due: &mut Vec<u32>) {
        let same = |a: &Snapshot, b: &Snapshot| Arc::ptr_eq(&a.0, &b.0);
        if same(&self.from, &old.from) && same(&self.to, &old.to) && self.t == old.t {
            return;
        }
        let same_chunk = |a: Option<&Arc<Chunk>>, b: Option<&Arc<Chunk>>| match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        fn chunk_at(s: &Snapshot, ci: usize) -> Option<&Arc<Chunk>> {
            s.0.chunks.get(ci).and_then(Option::as_ref)
        }
        let bound = |s: &Self| s.from.0.chunks.len().max(s.to.0.chunks.len());
        for ci in 0..bound(self).max(bound(old)) {
            let [ca, cb] = [chunk_at(&self.from, ci), chunk_at(&self.to, ci)];
            let [cc, cd] = [chunk_at(&old.from, ci), chunk_at(&old.to, ci)];
            if same_chunk(ca, cc) && same_chunk(cb, cd) && (self.t == old.t || same_chunk(ca, cb)) {
                continue;
            }
            let base = (ci * CHUNK) as u32;
            for o in 0..CHUNK {
                let a = ca.and_then(|c| c.tiles[o].as_deref()).unwrap_or(&EMPTY);
                let b = cb.and_then(|c| c.tiles[o].as_deref()).unwrap_or(&EMPTY);
                let c = cc.and_then(|c| c.tiles[o].as_deref()).unwrap_or(&EMPTY);
                let d = cd.and_then(|c| c.tiles[o].as_deref()).unwrap_or(&EMPTY);
                if !std::ptr::eq(a, c)
                    || !std::ptr::eq(b, d)
                    || (self.t != old.t && !std::ptr::eq(a, b))
                {
                    due.push(base + o as u32);
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) fn pixel(&self, spot: u32) -> Pixel {
        let [a, b] = self.tiles(spot / TEXELS as u32);
        let i = spot as usize % TEXELS;
        let first = a.pixel(i);
        let last = b.pixel(i);
        std::array::from_fn(|k| {
            std::array::from_fn(|j| {
                let x = first[k][j].to_f32();
                let y = last[k][j].to_f32();
                half::f16::from_f32(x + (y - x) * self.t)
            })
        })
    }
}

pub(super) static EMPTY: Tile = Tile {
    planes: [[0; TEXELS]; WORDS],
    short: true,
    lift: 0.,
};

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_coat::{Base, Stuff, Surface, shapes::Mesh};

    #[test]
    fn a_frame_touches_each_changing_tile_once() {
        let mesh = Mesh::block([0.3; 3], 0.1);
        let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.03));
        let mut coat = Coat::new(surface, Base::PAINT);
        coat.spread(Stuff::Water, 0.1, 1., |_| true);
        let damp = Snapshot::default().next(&coat);
        coat.spread(Stuff::Water, 0.1, 1., |_| true);
        let wet = damp.next(&coat);
        let mut due = vec![];
        damp.towards(&wet, 0.75)
            .changes(&damp.towards(&wet, 0.25), &mut due);
        assert_eq!(due.len(), coat.places().count());
        due.sort_unstable();
        assert!(due.windows(2).all(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn later_ticks_cannot_change_a_picture_or_erase_its_fading_tiles() {
        let mesh = Mesh::block([0.3; 3], 0.1);
        let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.03));
        let spot = surface.spots.iter().position(|s| s.area > 0.).unwrap() as u32;
        let mut coat = Coat::new(surface, Base::PAINT);
        let clean = Snapshot::default();
        coat.spread(Stuff::Dirt, 8., 0.5, |_| true);
        let full = clean.next(&coat);
        let halfway = clean.towards(&full, 0.5);
        let depth = |sample: &Sample| sample.pixel(spot)[0][0].to_f32();
        let high = depth(&full.sample());
        assert!(high > 0.);
        coat.take(spot, Stuff::Dirt, u32::MAX);
        coat.spread(Stuff::Dirt, 0., 0.5, |_| false);
        let after = full.next(&coat);
        assert_eq!(depth(&after.sample()), 0.);
        assert_eq!(depth(&full.sample()), high);
        assert_eq!(depth(&halfway), high * 0.5);
        assert_eq!(depth(&full.towards(&after, 0.75)), high * 0.25);
        let mut due = vec![];
        halfway.changes(&halfway, &mut due);
        assert!(due.is_empty());
        clean.towards(&full, 0.8).changes(&halfway, &mut due);
        assert!(due.contains(&(spot / TEXELS as u32)));
        due.clear();
        clean.sample().changes(&halfway, &mut due);
        assert!(due.contains(&(spot / TEXELS as u32)));
    }

    #[test]
    fn spot_edits_match_rebuilding_the_whole_picture() {
        use oxel_coat::{Air, Motion};
        let mesh = Mesh::block([0.3; 3], 0.1);
        let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.03));
        let mut c = Coat::new(surface.clone(), Base::PAINT);
        let spots: Vec<_> = surface
            .spots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.area > 0. && s.out[1] > 0.99)
            .map(|(i, _)| i as u32)
            .collect();
        c.spread(Stuff::Water, 0.027, 1., |p| p[1] > 0.14);
        let saved = Snapshot::default().next(&c);
        let mut latest = saved.clone();
        let mut gone = vec![];
        let air = Air {
            humidity: 1.,
            ..Air::default()
        };
        for i in 0..8 {
            let edit = spots[i];
            c.take(edit, Stuff::Water, u32::MAX);
            c.put(spots[8 + i], Stuff::Mud, 100, 0.55);
            c.step(&Motion::default(), &air, 1. / 60., &mut gone);
            latest = latest.next(&c);
            let fresh = Snapshot::default().next(&c).sample();
            let stale = saved.next(&c).sample();
            let live = latest.sample();
            for &spot in &spots {
                assert_eq!(fresh.pixel(spot), live.pixel(spot));
                assert_eq!(fresh.pixel(spot), stale.pixel(spot));
            }
        }
    }
}
