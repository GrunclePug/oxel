//! Only the tiles that show. Each tick owns the tiles that changed and borrows the rest.
use super::{Coat, LAYERS, TEXELS, Texel, texel};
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

#[derive(Default, Debug)]
struct Tiles {
    revision: u64,
    // Small dense index into the shared, sparse pixel data. A linear pass
    // compares even unrelated snapshots without hashing the same tile four times.
    tiles: Vec<Option<Arc<Tile>>>,
    lift: f32,
}

impl Tiles {
    fn finish(mut self) -> Snapshot {
        self.lift = self
            .tiles
            .iter()
            .flatten()
            .map(|tile| tile.lift)
            .fold(0., f32::max);
        while self.tiles.last().is_some_and(Option::is_none) {
            self.tiles.pop();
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
        let mut tiles = if since > 0 {
            self.0.tiles.clone()
        } else {
            vec![]
        };
        for (i, tile) in tiles.iter_mut().enumerate() {
            if tile.is_some() && !coat.has_tile(i as u32) {
                *tile = None;
            }
        }
        let changed: Vec<_> = coat.changed_spots(since).collect();
        let draw = |&(place, mut spots): &(u32, u64)| {
            let first = place * TEXELS as u32;
            let old = tiles.get(place as usize).and_then(Option::as_ref);
            let mut planes = if spots != u64::MAX {
                old.map_or(EMPTY.planes, |t| t.planes)
            } else {
                EMPTY.planes
            };
            while spots != 0 {
                let i = spots.trailing_zeros();
                spots &= spots - 1;
                put(&mut planes, i as usize, texel(coat, first + i));
            }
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
        let drawn: Vec<_> = changed.par_iter().with_min_len(SHARE).map(draw).collect();
        if !drawn.is_empty() {
            tiles.resize_with(coat.surface().tiles(), || None);
            for (place, tile) in drawn {
                tiles[place] = tile;
            }
        }
        Tiles {
            revision,
            tiles,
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
        [&self.from, &self.to].map(|s| {
            s.0.tiles
                .get(place as usize)
                .and_then(Option::as_deref)
                .unwrap_or(&EMPTY)
        })
    }

    // A bilinear sample of either endpoint or their blend cannot lift a corner farther.
    pub(super) fn lift(&self) -> f32 {
        self.from.0.lift.max(self.to.0.lift)
    }

    pub(super) fn clean(&self) -> bool {
        self.from.0.tiles.is_empty() && self.to.0.tiles.is_empty()
    }

    /// Compare to the picture on the card, even when several ticks or pictures intervened.
    pub(super) fn changes(&self, old: &Self, due: &mut Vec<u32>) {
        let same = |a: &Snapshot, b: &Snapshot| Arc::ptr_eq(&a.0, &b.0);
        if same(&self.from, &old.from) && same(&self.to, &old.to) && self.t == old.t {
            return;
        }
        let bound = |s: &Self| s.from.0.tiles.len().max(s.to.0.tiles.len());
        for place in 0..bound(self).max(bound(old)) as u32 {
            let [a, b] = self.tiles(place);
            let [c, d] = old.tiles(place);
            if !std::ptr::eq(a, c)
                || !std::ptr::eq(b, d)
                || (self.t != old.t && !std::ptr::eq(a, b))
            {
                due.push(place);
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
