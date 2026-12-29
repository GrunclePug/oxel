//! What a guest can see of a tile. Send only the exposed layer. A change
//! of layer or a deletion starts from blank, otherwise a veil can travel
//! without repeating its shape. A copy never participates in ground work.
mod local;
use super::*;
use crate::{Imprints, checkpoint::invalid};
pub use local::LocalTracks;
use std::{io, sync::Arc};

const SNOW: u8 = 1;
const SHAPE: u8 = 2;
const COVER: u8 = 4;
const SAME: u8 = 8;
const DETAIL: u8 = 2;

// Nine possible quarter-millimetre steps around the nearest centre.
// The extremes of the representable range also round to a valid centre.
impl Texel {
    fn steps(self) -> i32 {
        i32::from(self.0 >> 5 ^ Self::DEEP as u16) - Self::DEEP
    }

    fn height_at(self, steps: i32) -> Self {
        let level = ((steps + Self::DEEP) ^ Self::DEEP) as u16;
        Self((level << 5) | (self.0 & 31))
    }

    fn broad(self) -> Self {
        self.height_at((self.steps() + 4).div_euclid(9) * 9)
    }

    fn detail(self) -> Self {
        let d = self.steps() - self.broad().steps();
        Self(((d << 1) ^ (d >> 31)) as u16)
    }

    fn refine(&mut self, detail: Self) -> io::Result<()> {
        let n = i32::from(detail.0);
        let steps = self.broad().steps() + ((n >> 1) ^ -(n & 1));
        if n > 8 || !(0..2048).contains(&(steps + Self::DEEP)) {
            return Err(invalid("invalid print detail"));
        }
        *self = self.height_at(steps);
        Ok(())
    }
}

/// A cheap immutable handle to one revision, for a connection worker.
#[derive(Clone)]
pub struct PrintTile {
    cells: Shared<Vec<Cell>>,
    front: [u64; 4],
    stamp: u64,
    turned: u64,
}

impl Imprints {
    pub fn print_tile(&self, key: Key) -> Option<PrintTile> {
        let t = self.store.tiles.get(&key)?;
        Some(PrintTile {
            cells: t.cells.clone(),
            front: t.front,
            stamp: t.stamp,
            turned: t.turned,
        })
    }
}

impl PrintTile {
    /// The most a full tile can occupy, including every dense cell.
    pub const LIMIT: usize = 1 + CELLS * (2 + 4 + 1 + TEXELS * 2);

    pub fn revision(&self) -> u64 {
        self.stamp
    }

    /// Pass zero for a new subscription or when the base is missing.
    pub fn changes(&self, since: u64) -> Vec<u8> {
        self.write(since, false)
    }

    /// Exact marks and cover. Every height is within a millimetre.
    pub fn broad(&self, since: u64) -> Vec<u8> {
        self.write(since, true)
    }

    /// Complete an already installed view of this revision. Low bits
    /// are relative to its transmitted centres, never to contact replay.
    pub fn detail(&self, since: u64) -> Vec<u8> {
        let mut out = vec![DETAIL];
        for c in &self.cells {
            let i = usize::from(c.at);
            let snow = c.held.host == Host::Snow;
            if (self.front[i / 64] >> (i % 64) & 1 == 1) != snow {
                continue;
            }
            if self.turned > since || c.stamp > since {
                out.extend([c.at, u8::from(snow) * SNOW]);
                packed::pack(&c.texels.map(Texel::detail), &mut out);
            }
        }
        out
    }

    pub fn is_detail(data: &[u8]) -> bool {
        data.first() == Some(&DETAIL)
    }

    /// Size of the affected patch since the last confirmed view.
    pub fn changed_shapes(&self, since: u64) -> usize {
        if self.turned > since {
            self.cells.len()
        } else {
            self.cells.iter().filter(|c| c.stamp > since).count()
        }
    }

    fn write(&self, since: u64, broad: bool) -> Vec<u8> {
        // A tile can vanish and fill again between two observations.
        // With no surviving shape the delta already contains every row.
        let full = since == 0 || self.turned > since || self.cells.iter().all(|c| c.stamp > since);
        let mut out = vec![u8::from(full)];
        for c in &self.cells {
            let i = usize::from(c.at);
            let snow = c.held.host == Host::Snow;
            if (self.front[i / 64] >> (i % 64) & 1 == 1) != snow {
                continue;
            }
            let same = !full && c.stamp <= since;
            if same && c.veiled <= since {
                continue;
            }
            let flags = u8::from(snow) * SNOW
                | u8::from(c.shape) * SHAPE
                | u8::from(c.veil != Veil::NONE) * COVER
                | u8::from(same) * SAME;
            out.extend([c.at, flags]);
            if c.veil != Veil::NONE {
                let Veil {
                    relief,
                    blur,
                    over,
                    mark,
                } = c.veil;
                out.extend([relief, blur, over, mark]);
            }
            if !same {
                if broad {
                    packed::pack(&c.texels.map(Texel::broad), &mut out);
                } else {
                    packed::pack(&c.texels, &mut out);
                }
            }
        }
        out
    }
}

/// The client keeps the accepted cells separate from the display. The
/// next correction starts from those host samples, never a prediction.
#[derive(Default)]
pub struct PrintReader {
    base: BTreeMap<Key, Shared<Vec<Cell>>>,
    shown: Arc<Imprints>,
}

impl PrintReader {
    /// The newest complete display can replace any older mailbox entry.
    pub fn picture(&self) -> Arc<Imprints> {
        self.shown.clone()
    }

    pub(in crate::imprint) fn edit(&mut self) -> &mut Imprints {
        if Arc::get_mut(&mut self.shown).is_none() {
            let was = &self.shown;
            // Share cells with the old picture. Do not clone the solver's
            // contacts, track history, fine surface or deferred work.
            self.shown = Arc::new(Imprints {
                owner: was.owner,
                revision: was.revision,
                store: Store {
                    tiles: was.store.tiles.clone(),
                    removed: was.store.removed.clone(),
                    held: was.store.held,
                    last: was.store.last,
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        Arc::get_mut(&mut self.shown).expect("private display")
    }

    pub fn retain(&mut self, inside: impl Fn(Key) -> bool) {
        let gone: Vec<_> = self
            .shown
            .store
            .tiles
            .keys()
            .copied()
            .filter(|&key| !inside(key))
            .collect();
        for key in gone {
            self.clear(key);
        }
    }

    pub fn clear(&mut self, key: Key) {
        self.base.remove(&key);
        let im = self.edit();
        im.revision += 1;
        im.store.remove(key, im.revision);
        // A complete display can reset an arbitrarily late renderer.
        if im.store.removed.len() > 256 {
            im.owner = crate::imprint::fresh_owner();
            im.store.removed.clear();
        }
    }

    #[cfg(test)]
    pub(crate) fn install(&mut self, key: Key, bytes: &[u8]) -> io::Result<()> {
        self.install_at(key, bytes, f64::INFINITY)
    }

    /// Install a host revision atomically. A large tile can take several
    /// views to arrive. Keep only provisional paint newer than its sample,
    /// and only in the picture, never in the base of the next correction.
    pub fn install_at(&mut self, key: Key, bytes: &[u8], sampled: f64) -> io::Result<()> {
        if bytes.len() > PrintTile::LIMIT {
            return Err(invalid("oversized print tile"));
        }
        let Some((&full, mut input)) = bytes.split_first() else {
            return Err(invalid("missing print tile"));
        };
        if full == DETAIL && input.is_empty() {
            return Err(invalid("missing print detail"));
        }
        let revision = self.shown.revision + 1;
        let mut tile = Tile::new(0., 0.);
        if full == 0 || full == DETAIL {
            tile.cells = self
                .base
                .get(&key)
                .ok_or_else(|| invalid("missing print base"))?
                .clone();
            tile.index();
        } else if full != 1 {
            return Err(invalid("unknown print tile"));
        }
        let mut seen = CellMask::default();
        while !input.is_empty() {
            let (&[at, flags], rest) = input
                .split_first_chunk::<2>()
                .ok_or_else(|| invalid("short print row"))?;
            input = rest;
            let i = usize::from(at);
            if seen.contains(i) || flags & !(SNOW | SHAPE | COVER | SAME) != 0 {
                return Err(invalid("invalid print row"));
            }
            seen.mark(i);
            let veil = if flags & COVER == 0 {
                Veil::NONE
            } else {
                let (&[relief, blur, over, mark], rest) = input
                    .split_first_chunk::<4>()
                    .ok_or_else(|| invalid("short print veil"))?;
                input = rest;
                Veil {
                    relief,
                    blur,
                    over,
                    mark,
                }
            };
            let mut held = Held::new(&GroundCell::default());
            let other = if flags & SNOW == 0 {
                Host::Snow
            } else {
                held.host = Host::Snow;
                Host::Ground
            };
            if tile.find(other, i).is_some() {
                return Err(invalid("changed print layer without a full tile"));
            }
            let slot = &mut tile.slots[held.host as usize][i];
            if full == DETAIL {
                if flags & !SNOW != 0 {
                    return Err(invalid("invalid print detail flags"));
                }
                let j = usize::from(*slot)
                    .checked_sub(1)
                    .ok_or_else(|| invalid("missing print centre"))?;
                let cell = &mut tile.cells[j];
                for (t, d) in cell.texels.iter_mut().zip(packed::unpack(&mut input)?) {
                    t.refine(d)?;
                }
                cell.measure();
                cell.stamp = revision;
                continue;
            }
            let shape = flags & SHAPE != 0;
            if flags & SAME != 0 {
                let j = usize::from(*slot)
                    .checked_sub(1)
                    .ok_or_else(|| invalid("missing veil base"))?;
                tile.cells[j].veil = veil;
                tile.cells[j].veiled = revision;
                continue;
            }
            let mut cell = Cell {
                at,
                shape,
                held,
                veil,
                pressed: 0.,
                stamp: revision,
                veiled: revision,
                span: [0; 2],
                texels: packed::unpack(&mut input)?,
            };
            cell.measure();
            if *slot == 0 {
                tile.cells.push(cell);
                *slot = tile.cells.len() as u16;
            } else {
                tile.cells[usize::from(*slot) - 1] = cell;
            }
        }
        if tile.cells.is_empty() {
            return Err(invalid("empty print tile"));
        }
        self.base.insert(key, tile.cells.clone());
        let old = self.shown.store.tiles.get(&key);
        tile.stamp = revision;
        tile.turned = old.filter(|_| full != 1).map_or(revision, |t| t.turned);
        if let Some(old) = old {
            for c in old
                .cells
                .iter()
                .filter(|c| c.pressed > 0. && old.is_front(c))
            {
                let i = usize::from(c.at);
                let at = tile
                    .slots
                    .iter()
                    .find_map(|s| usize::from(s[i]).checked_sub(1));
                if c.pressed > sampled + 1e-6 {
                    if let Some(j) = at {
                        tile.cells[j] = c.clone();
                    } else {
                        tile.cells.push(c.clone());
                    }
                } else if let Some(j) = at {
                    // Even a delta that omits this cell can undo a preview.
                    if tile.cells[j].stamp != revision {
                        tile.cells[j].stamp = revision;
                    }
                } else {
                    tile.turned = revision;
                }
            }
            tile.index();
        }
        for c in &tile.cells {
            let i = usize::from(c.at);
            if c.held.host == Host::Snow {
                tile.front[i / 64] |= 1 << (i % 64);
            }
        }
        if old.is_some_and(|t| t.front != tile.front) {
            tile.turned = revision;
        }
        let im = self.edit();
        im.store.held += tile.cells.len();
        if let Some(old) = im.store.tiles.insert(key, tile) {
            im.store.held -= old.cells.len();
        }
        im.store.removed.remove(&key);
        im.store.last = revision;
        im.revision = revision;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(im: &Imprints) -> (Vec<Texel>, [[u8; 4]; CELLS]) {
        let mut texels = vec![Texel::default(); AREA];
        im.read([0, 0], &mut texels);
        let mut veil = [[0; 4]; CELLS];
        im.veil([0, 0], &mut veil);
        (texels, veil)
    }

    #[test]
    fn a_display_revision_can_switch_layer_change_veil_or_leave() -> io::Result<()> {
        let mut im = Imprints::default();
        let key = [0, 0];
        let ground = GroundCell::default();
        im.press_sample(key, &ground, 15, Texel::new(-0.014, 0.7));
        let mut reader = PrintReader::default();
        let first = im.print_tile(key).unwrap();
        reader.install(key, &first.changes(0))?;
        let held = reader.picture();
        let old = picture(&im);
        assert_eq!(picture(&held), old);
        im.press_sample([7, 8], &ground, 87, Texel::new(-0.022, 0.9));
        let second = im.print_tile(key).unwrap();
        let delta = second.changes(first.revision());
        assert!(delta.len() < second.changes(0).len());
        reader.install(key, &delta)?;
        assert!(picture(&reader.picture()) == picture(&im));
        let mut snow = ground;
        snow.env.snow_depth = 0.15;
        snow.env.snow_swe = 0.06;
        im.press_sample(key, &snow, 17, Texel::new(-0.1, 0.8));
        let third = im.print_tile(key).unwrap();
        reader.install(key, &third.changes(second.revision()))?;
        assert!(picture(&reader.picture()) == picture(&im));
        // A changing cover needs only the four veil bytes.
        let t = im.store.tiles.get_mut(&key).unwrap();
        t.stamp += 1;
        t.cells[2].veiled = t.stamp;
        t.cells[2].veil.mark = 44;
        let veil = im.print_tile(key).unwrap().changes(third.revision());
        assert_eq!(veil.len(), 7);
        let since = reader.picture().revision();
        reader.install(key, &veil)?;
        assert!(reader.picture().reshaped(key, since).is_none());
        assert!(picture(&reader.picture()) == picture(&im));
        assert_eq!(picture(&held), old);
        reader.retain(|_| false);
        assert!(reader.picture().is_empty());
        assert!(reader.install(key, &veil).is_err());
        reader.install(key, &im.print_tile(key).unwrap().changes(0))?;
        assert!(picture(&reader.picture()) == picture(&im));
        Ok(())
    }

    #[test]
    fn a_tile_recreated_between_views_has_no_old_rows() -> io::Result<()> {
        let key = [0, 0];
        let mut im = Imprints::default();
        let ground = GroundCell::default();
        im.press_sample(key, &ground, 7, Texel::new(-0.014, 0.7));
        let first = im.print_tile(key).unwrap();
        let mut reader = PrintReader::default();
        reader.install(key, &first.changes(0))?;
        im.clear();
        im.press_sample([3, 4], &ground, 5, Texel::new(-0.01, 0.5));
        let next = im.print_tile(key).unwrap().changes(first.revision());
        reader.install(key, &next)?;
        assert!(picture(&reader.picture()) == picture(&im));
        Ok(())
    }

    #[test]
    fn a_late_tile_keeps_only_newer_paint_until_the_next_revision() -> io::Result<()> {
        let key = [0, 0];
        let mut im = Imprints::default();
        let ground = GroundCell::default();
        im.press_sample(key, &ground, 7, Texel::new(-0.014, 0.7));
        let first = im.print_tile(key).unwrap();
        let mut reader = PrintReader::default();
        let mut viewer = Imprints::default();
        let update = |viewer: &mut Imprints, reader: &PrintReader| {
            viewer.apply(reader.picture().patch_since(viewer.owner, viewer.revision));
            assert!(picture(viewer) == picture(&reader.picture()));
        };
        reader.install(key, &first.changes(0))?;
        update(&mut viewer, &reader);
        let pen = reader.edit();
        pen.store.now = 0.1 + 0.2;
        pen.press_sample(key, &ground, 5, Texel::new(-0.12, 0.9));
        pen.press_sample([3, 4], &ground, 3, Texel::new(-0.01, 0.5));
        let provisional = picture(&reader.picture());
        reader.install_at(key, &first.changes(0), 0.25)?;
        assert!(picture(&reader.picture()) == provisional);
        update(&mut viewer, &reader);
        im.press_sample([10, 11], &ground, 17, Texel::new(-0.01, 0.5));
        let next = im.print_tile(key).unwrap().changes(first.revision());
        assert_eq!(next[0], 0);
        reader.install_at(key, &next, 0.30)?;
        assert!(picture(&reader.picture()) == picture(&im));
        update(&mut viewer, &reader);
        Ok(())
    }

    #[test]
    fn a_bad_update_leaves_the_last_good_picture_intact() -> io::Result<()> {
        let key = [0, 0];
        let mut im = Imprints::default();
        im.press_sample(key, &GroundCell::default(), 15, Texel::new(-0.014, 0.7));
        let mut reader = PrintReader::default();
        let bytes = im.print_tile(key).unwrap().changes(0);
        reader.install(key, &bytes)?;
        let before = reader.picture();
        for n in 0..bytes.len() {
            assert!(reader.install(key, &bytes[..n]).is_err());
        }
        for bad in [
            &[2][..],
            &[1, 0, SAME],
            &[0, 0, SAME | SNOW],
            &[1, 0, 128],
            &[0, 0, COVER],
        ] {
            assert!(reader.install(key, bad).is_err());
        }
        let mut duplicate = bytes.clone();
        duplicate.extend_from_slice(&bytes[1..]);
        assert!(reader.install(key, &duplicate).is_err());
        assert_eq!(before.revision(), reader.picture().revision());
        assert_eq!(picture(&before), picture(&reader.picture()));
        Ok(())
    }
    #[test]
    fn first_layer_keeps_every_mark_and_is_within_one_millimetre() -> io::Result<()> {
        for u in 0..=u16::MAX {
            let t = Texel(u);
            let mut broad = t.broad();
            assert_eq!(broad.mark(), t.mark());
            assert!((broad.steps() - t.steps()).abs() <= 4);
            broad.refine(t.detail())?;
            assert_eq!(t, broad);
        }
        assert!(Texel::default().refine(Texel(9)).is_err());
        Ok(())
    }

    #[test]
    fn fine_changes_apply_to_host_centres_after_a_cover_and_a_new_contact() -> io::Result<()> {
        let key = [0, 0];
        let ground = GroundCell::default();
        let mut im = Imprints::default();
        let mut reader = PrintReader::default();
        im.press_sample(key, &ground, 27, Texel::new(-0.013, 0.68));
        let a = im.print_tile(key).unwrap();
        reader.install(key, &a.broad(0))?;
        let first = reader.picture();
        assert!(picture(&first) != picture(&im));
        // More of the same tile, before the first detail pass had time.
        im.press_sample([0, 2], &ground, 37, Texel::new(0.006, 0.47));
        let b = im.print_tile(key).unwrap();
        reader.install(key, &b.broad(a.revision()))?;
        let tile = im.store.tiles.get_mut(&key).unwrap();
        tile.stamp += 1;
        tile.cells[0].veiled = tile.stamp;
        tile.cells[0].veil.mark = 17;
        let c = im.print_tile(key).unwrap();
        reader.install(key, &c.broad(b.revision()))?;
        let (target, cover) = picture(&im);
        let (rough, shade) = picture(&reader.picture());
        assert_eq!(cover, shade);
        for (a, b) in target.iter().zip(&rough) {
            assert_eq!(a.mark(), b.mark());
            assert!((a.steps() - b.steps()).abs() <= 4);
        }
        reader.edit().store.now = 0.3;
        reader
            .edit()
            .press_sample([0, 2], &ground, 37, Texel::new(0.014, 0.7));
        reader.install(key, &c.detail(0))?;
        assert!(picture(&reader.picture()) == picture(&im));
        let held = reader.picture();
        let mut invalid = c.detail(0);
        invalid.truncate(invalid.len() - 1);
        assert!(reader.install(key, &invalid).is_err());
        assert_eq!(held.revision(), reader.picture().revision());
        assert!(picture(&held) == picture(&im));
        assert!(picture(&first) != picture(&im));
        Ok(())
    }
}
