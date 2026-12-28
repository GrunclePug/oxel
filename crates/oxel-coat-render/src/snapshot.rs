//! Only the tiles that show. Each tick owns the tiles that changed and borrows the rest.
use super::{Coat, HashMap, LAYERS, TEXELS, Texel, texel};
use rayon::prelude::*;
use std::sync::Arc;

mod stains;

type Pixel = [Texel; LAYERS as usize];
const CLEAR: Pixel = [[half::f16::ZERO; 4]; LAYERS as usize];

#[derive(Debug)]
struct Tile {
    pixels: [Pixel; TEXELS],
}

#[derive(Default, Debug)]
struct Tiles {
    revision: u64,
    tiles: HashMap<u32, Arc<Tile>>,
}

/// Fewer tiles than this are not worth a second thread.
const SHARE: usize = 16;
/// The tiles that changed since a revision, as they look now.
fn drawn(coat: &Coat, since: u64) -> Vec<(u32, Arc<Tile>)> {
    let changed: Vec<_> = coat.changed(since).map(|(place, _)| place).collect();
    let draw = |&place: &u32| {
        let first = place * TEXELS as u32;
        let pixels = std::array::from_fn(|i| texel(coat, first + i as u32));
        (place, Arc::new(Tile { pixels }))
    };
    changed.par_iter().with_min_len(SHARE).map(draw).collect()
}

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
        let mut tiles = if self.0.revision > 0 && self.0.revision < revision {
            let mut tiles = self.0.tiles.clone();
            tiles.retain(|&place, _| coat.has_tile(place));
            tiles.extend(drawn(coat, self.0.revision));
            tiles
        } else {
            let mut tiles = HashMap::with_capacity(self.0.tiles.len().max(coat.stats().coated));
            tiles.extend(drawn(coat, 0));
            tiles
        };
        tiles.shrink_to(tiles.len() * 2);
        Self(Arc::new(Tiles { revision, tiles }))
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
    t: f32,
}

impl Sample {
    pub(super) fn next(&self, coat: &Coat) -> Self {
        self.to.next(coat).sample()
    }

    fn tiles(&self, place: u32) -> [&Tile; 2] {
        [&self.from, &self.to].map(|s| s.0.tiles.get(&place).map_or(&EMPTY, Arc::as_ref))
    }

    pub(super) fn pixel(&self, spot: u32) -> Pixel {
        let [a, b] = self.tiles(spot / TEXELS as u32);
        let i = spot as usize % TEXELS;
        let first = a.pixels[i];
        if self.t == 0. || std::ptr::eq(a, b) {
            return first;
        }
        let last = b.pixels[i];
        std::array::from_fn(|k| {
            std::array::from_fn(|j| {
                let x = first[k][j].to_f32();
                let y = last[k][j].to_f32();
                half::f16::from_f32(x + (y - x) * self.t)
            })
        })
    }

    /// Compare to the picture on the card, even when several ticks or pictures intervened.
    pub(super) fn changes(&self, old: &Self, due: &mut Vec<u32>) {
        let same = |a: &Snapshot, b: &Snapshot| Arc::ptr_eq(&a.0, &b.0);
        if same(&self.from, &old.from) && same(&self.to, &old.to) && self.t == old.t {
            return;
        }
        let snapshots = [&self.from, &self.to, &old.from, &old.to];
        for (i, s) in snapshots.iter().enumerate() {
            if snapshots[..i].iter().any(|prev| same(prev, s)) {
                continue;
            }
            for &place in s.0.tiles.keys() {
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
    }
}

static EMPTY: Tile = Tile {
    pixels: [CLEAR; TEXELS],
};

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_coat::{Base, Stuff, Surface, shapes::Mesh};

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
}
