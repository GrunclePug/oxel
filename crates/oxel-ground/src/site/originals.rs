//! The authored ground under a mesh. Where rings cross or slopes share
//! neighbours, anybody who needs the same column reads it in place.
use super::{GroundCell, Key, OnceLock, Site};
use crate::atlas::{SIDE, local, tile};

type Raw = (GroundCell, f64);
const CELLS: usize = SIDE * SIDE;
const NEAR: usize = 32;
const FAR: usize = 88;
const _: () = assert!(
    CELLS * (NEAR * NEAR * size_of::<OnceLock<Raw>>() + FAR * FAR * size_of::<OnceLock<f64>>())
        <= 192 << 20
);

/// A square of tiles shared between the two halves of a picture. The
/// densely sampled rings need whole columns. On the next ring most of
/// the cells only tell the slope of the one beside them.
pub(crate) struct Originals {
    columns: Tiles<Raw>,
    heights: Option<Tiles<f64>>,
}

impl Originals {
    pub fn new(c: Key, radius_m: f64) -> Self {
        let near = if radius_m <= 8. { 14 } else { NEAR };
        Self {
            columns: Tiles::new(c, near),
            heights: (radius_m > 24.).then(|| Tiles::new(c, FAR)),
        }
    }

    pub fn follow(&mut self, c: Key) {
        self.columns.follow(c);
        if let Some(heights) = &mut self.heights {
            heights.follow(c);
        }
    }

    #[inline]
    pub(super) fn ground(&self, site: &Site, c: Key) -> Raw {
        if let Some(own) = self.columns.at(c) {
            return *own.get_or_init(|| site.ground(c));
        }
        let raw = site.ground(c);
        if let Some(h) = self.heights.as_ref().and_then(|heights| heights.at(c)) {
            h.get_or_init(|| raw.0.layer.height());
        }
        raw
    }

    /// Always the original height, before any flooding or settling. A
    /// passing truck, excavation or change of weather cannot alter it.
    #[inline]
    pub(super) fn height(&self, site: &Site, c: Key) -> f64 {
        if let Some(own) = self.columns.at(c) {
            return own.get_or_init(|| site.ground(c)).0.layer.height();
        }
        let read = || site.ground(c).0.layer.height();
        if let Some(h) = self.heights.as_ref().and_then(|heights| heights.at(c)) {
            *h.get_or_init(read)
        } else {
            read()
        }
    }
}

struct Tiles<T> {
    low: Key,
    start: [usize; 2],
    wide: usize,
    columns: Box<[OnceLock<T>]>,
}

impl<T> Tiles<T> {
    fn new(c: Key, wide: usize) -> Self {
        Self {
            low: tile(c).map(|k| k - (wide / 2) as i128),
            start: [0; 2],
            wide,
            columns: std::iter::repeat_with(OnceLock::new)
                .take(wide * wide * CELLS)
                .collect(),
        }
    }

    #[inline]
    fn at(&self, c: Key) -> Option<&OnceLock<T>> {
        let [x, z] = tile(c);
        let x = x - self.low[0];
        let z = z - self.low[1];
        if x as u128 >= self.wide as u128 || z as u128 >= self.wide as u128 {
            return None;
        }
        Some(&self.columns[self.row(x as usize, z as usize) + local(c)])
    }

    #[inline]
    fn row(&self, x: usize, z: usize) -> usize {
        let wrap = |i| if i < self.wide { i } else { i - self.wide };
        let x = wrap(x + self.start[0]);
        let z = wrap(z + self.start[1]);
        (z * self.wide + x) * CELLS
    }

    /// Only the strips leaving the square lose their keys. Tiles that
    /// stay never move, even across the end of the array.
    fn follow(&mut self, c: Key) {
        let wide = self.wide as i128;
        let low = tile(c).map(|k| k - wide / 2);
        if low == self.low {
            return;
        }
        let [dx, dz] = [0, 1].map(|i| low[i] - self.low[i]);
        let remain = |d: i128| d.clamp(0, wide) as usize..(wide + d).clamp(0, wide) as usize;
        let (xs, zs) = (remain(dx), remain(dz));
        for z in 0..self.wide {
            let stays = if zs.contains(&z) { xs.clone() } else { 0..0 };
            for x in (0..stays.start).chain(stays.end..self.wide) {
                let at = self.row(x, z);
                self.columns[at..at + CELLS].fill_with(OnceLock::new);
            }
        }
        self.start = std::array::from_fn(|i| {
            (self.start[i] as i128 + low[i] - self.low[i]).rem_euclid(wide) as usize
        });
        self.low = low;
    }
}
