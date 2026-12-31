//! The fine band of a ground tile. Time and rain are measured from the
//! start of the slot, revisions and array indexes belong to a single visit.
use super::*;
use crate::checkpoint::{invalid, take};
use crate::imprint::Imprints;
use std::io;

const VERSION: u8 = 1;
const DEFLATED: u8 = 0x80;
// Header, then both possible layers, bounded metadata and a dense row.
const LIMIT: usize = 32 + 2 * CELLS * (32 + 1 + TEXELS * 2);

/// A mask against blank ground and one exact 11 + 5 bit word per difference.
/// Where a lug repeats, use the last texel or the row above in place of
/// blank. The dense case costs one more byte than the original.
pub(super) fn pack(texels: &[Texel; TEXELS], out: &mut Vec<u8>) {
    let mut masks = [[0_u64; 4]; 3];
    for (i, &t) in texels.iter().enumerate() {
        let word = i / 64;
        let bit = 1_u64 << (i % 64);
        if t.0 != 0 {
            masks[0][word] |= bit;
        }
        if t != texels.get(i.wrapping_sub(1)).copied().unwrap_or_default() {
            masks[1][word] |= bit;
        }
        if t != texels
            .get(i.wrapping_sub(IMPRINT_TEXELS))
            .copied()
            .unwrap_or_default()
        {
            masks[2][word] |= bit;
        }
    }
    let counts = masks.map(|words| words.iter().map(|w| w.count_ones()).sum::<u32>());
    let best = (0..3).min_by_key(|&i| counts[i]).expect("three masks");
    if counts[best] == 0 {
        out.push(0);
    } else if counts[best] as usize * 2 + 32 >= TEXELS * 2 {
        out.push(1);
        for t in texels {
            out.extend(t.0.to_le_bytes());
        }
    } else {
        out.push(2 + best as u8);
        for word in masks[best] {
            out.extend(word.to_le_bytes());
        }
        for (i, mut word) in masks[best].into_iter().enumerate() {
            while word != 0 {
                out.extend(
                    texels[64 * i + word.trailing_zeros() as usize]
                        .0
                        .to_le_bytes(),
                );
                word &= word - 1;
            }
        }
    }
}

pub(super) fn unpack(input: &mut &[u8]) -> io::Result<[Texel; TEXELS]> {
    let mut texels = [Texel::default(); TEXELS];
    let mode: u8 = take(input)?;
    let stride = match mode {
        0 => return Ok(texels),
        1 => {
            let bytes = input
                .split_off(..TEXELS * 2)
                .ok_or_else(|| invalid("short dense print"))?;
            for (t, &word) in texels.iter_mut().zip(bytes.as_chunks::<2>().0) {
                *t = Texel(u16::from_le_bytes(word));
            }
            return Ok(texels);
        }
        2 => TEXELS,
        3 => 1,
        4 => IMPRINT_TEXELS,
        _ => return Err(invalid("unknown print mask")),
    };
    let mask = input
        .split_off(..32)
        .ok_or_else(|| invalid("short print mask"))?;
    for i in 0..TEXELS {
        if mask[i / 8] & (1 << (i % 8)) != 0 {
            let (bytes, rest) = input
                .split_first_chunk::<2>()
                .ok_or_else(|| invalid("short print"))?;
            *input = rest;
            texels[i] = Texel(u16::from_le_bytes(*bytes));
        } else if i >= stride {
            texels[i] = texels[i - stride];
        }
    }
    Ok(texels)
}

/// A writer shares exactly the cells that were present when the atlas
/// captured the ground. Indexes, spans and the visible layer are derived.
#[derive(Clone)]
pub(crate) struct Saved {
    cells: Shared<Vec<Cell>>,
    followed: [f64; 2],
    saved_at: [f64; 2],
    origin: [f64; 2],
}

impl Saved {
    #[cfg(feature = "store")]
    pub(crate) fn memory_bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.cells.len() * std::mem::size_of::<Cell>()
    }

    /// The ground can change after the last look. If it can now
    /// close or slide, it must not spend the whole dry interval doing
    /// that on return. Test the captured columns on the writer.
    pub(crate) fn on_ground(&self, ground: &[GroundCell]) -> io::Result<Vec<u8>> {
        let wears = |c: &Cell| c.held.wear(&ground[usize::from(c.at)], 1.) != [0.; 2];
        if self.saved_at != self.followed && self.cells.iter().any(wears) {
            return self.write(self.followed);
        }
        self.encode()
    }

    pub(crate) fn encode(&self) -> io::Result<Vec<u8>> {
        self.write(self.saved_at)
    }

    fn write(&self, [time, rain]: [f64; 2]) -> io::Result<Vec<u8>> {
        let clock = [time + self.origin[0], rain + self.origin[1]];
        let mut out = Vec::with_capacity(self.cells.len() * 256);
        out = postcard::to_extend(&(VERSION, clock, self.cells.len() as u16), out)
            .map_err(invalid)?;
        for c in &self.cells {
            let row = (c.at, c.shape, c.held, c.veil, c.pressed + self.origin[0]);
            out = postcard::to_extend(&row, out).map_err(invalid)?;
            pack(&c.texels, &mut out);
        }
        // Adjacent cells repeat marks and tread. Level three retains
        // these matches without the longer searches of high levels.
        if out.len() > 512 {
            let packed = miniz_oxide::deflate::compress_to_vec_zlib(&out[1..], 3);
            if packed.len() < out.len() - 1 {
                out.truncate(1);
                out[0] |= DEFLATED;
                out.extend_from_slice(&packed);
            }
        }
        Ok(out)
    }

    pub(crate) fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > LIMIT {
            return Err(invalid("oversized print band"));
        }
        let (&tag, payload) = bytes
            .split_first()
            .ok_or_else(|| invalid("missing print header"))?;
        if tag & !DEFLATED != VERSION {
            return Err(invalid("unknown print version"));
        }
        let decoded;
        let mut bytes = if tag & DEFLATED != 0 {
            decoded = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(payload, LIMIT - 1)
                .map_err(|_| invalid("invalid compressed print data"))?;
            &decoded[..]
        } else {
            payload
        };
        let (followed, count): ([f64; 2], u16) = take(&mut bytes)?;
        if !followed.into_iter().all(f64::is_finite)
            || !(1..=2 * CELLS).contains(&usize::from(count))
        {
            return Err(invalid("invalid print header"));
        }
        let mut taken = [CellMask::default(); 2];
        let mut cells = Vec::with_capacity(count.into());
        for _ in 0..count {
            let (at, shape, held, veil, pressed): (u8, bool, Held, Veil, f64) = take(&mut bytes)?;
            let layer = &mut taken[held.host as usize];
            if layer.contains(at.into()) || !pressed.is_finite() || !held.valid() {
                return Err(invalid("invalid print cell"));
            }
            layer.mark(at.into());
            let mut cell = Cell {
                held,
                at,
                veil,
                pressed,
                shape,
                pending_floor: false,
                stamp: 0,
                veiled: 0,
                span: [0; 2],
                texels: unpack(&mut bytes)?,
            };
            cell.recover_shape();
            cells.push(cell);
        }
        if !bytes.is_empty() {
            return Err(invalid("trailing print data"));
        }
        Ok(Self {
            cells: cells.into(),
            followed,
            saved_at: followed,
            origin: [0.; 2],
        })
    }
}

impl Imprints {
    pub(crate) fn capture(&mut self, key: Key) -> Option<Saved> {
        let changed = self.store.dirty.remove(&key);
        let tile = self.store.tiles.get_mut(&key)?;
        if changed || !self.store.attached {
            tile.saved_at = [tile.time, tile.rained];
        }
        Some(Saved {
            cells: tile.cells.clone(),
            followed: [tile.time, tile.rained],
            saved_at: tile.saved_at,
            origin: self.store.origin,
        })
    }

    pub(crate) fn attach(&mut self, clock: Option<[f64; 2]>, time: f64) {
        let store = &mut self.store;
        store.attached = true;
        store.now = time;
        if let Some([at, rain]) = clock {
            store.origin = [at - time, rain - store.rained];
        }
        store.dirty.extend(store.tiles.keys().copied());
    }

    pub(crate) fn detach(&mut self) {
        self.store.attached = false;
        self.store.dirty.clear();
        self.store.origin = [0.; 2];
    }

    pub(crate) fn clock(&self) -> [f64; 2] {
        let s = &self.store;
        [s.now + s.origin[0], s.rained + s.origin[1]]
    }

    pub(crate) fn dirty(&self, key: Key) -> bool {
        self.store.dirty.contains(&key)
    }

    pub(crate) fn dirty_tiles(&self) -> impl Iterator<Item = Key> + '_ {
        self.store.dirty.iter().copied()
    }

    /// A cached print must not sit on the lower resolution stand-in.
    /// Its exact counterpart comes back with the actual columns.
    pub(crate) fn preview(&mut self, key: Key) {
        if self.store.tiles.contains_key(&key) && !self.dirty(key) {
            self.revision += 1;
            self.store.remove(key, self.revision);
        }
    }

    // A new overhanging press can keep an older cached mark in the live
    // overlay. Remove just this cell now, before a later press can replace it.
    pub(crate) fn replace_preview_cell(&mut self, cell: Key) {
        let key = tile(cell);
        let s = &mut self.store;
        let Some(t) = s.tiles.get_mut(&key) else {
            return;
        };
        let next = self.revision + 1;
        let before = t.cells.len();
        for host in [Host::Ground, Host::Snow] {
            if let Some(i) = usize::from(t.slots[host as usize][local(cell)]).checked_sub(1) {
                t.drop_cell(i, next);
            }
        }
        if before != t.cells.len() {
            s.held -= before - t.cells.len();
            s.dirty.insert(key);
            s.last = next;
            self.revision = next;
            if t.cells.is_empty() {
                s.remove(key, next);
            }
        }
    }

    /// Install only with the exact columns. An immediate return may find
    /// the same tile still in the display cache. On a cold return new
    /// presses on the preview take precedence where they overlap.
    pub(crate) fn load(&mut self, key: Key, saved: Option<Saved>, replaced: CellMask) {
        let Some(saved) = saved else { return };
        let s = &mut self.store;
        if s.tiles.contains_key(&key) && !s.dirty.contains(&key) {
            return;
        }
        let next = self.revision + 1;
        let [dt, dr] = [0, 1].map(|i| saved.origin[i] - s.origin[i]);
        let mut tile = Tile::new(saved.followed[0] + dt, saved.followed[1] + dr);
        tile.cells = saved.cells;
        let live = s.tiles.remove(&key);
        if replaced.any() || live.is_some() {
            tile.cells.retain(|c| {
                let at = usize::from(c.at);
                // A contact reaching the ground punched through any old snow.
                !replaced.contains(at)
                    && !(c.held.host == Host::Snow
                        && live
                            .as_ref()
                            .is_some_and(|t| t.find(Host::Ground, at).is_some()))
            });
        }
        if dt != 0. {
            for c in &mut tile.cells {
                c.pressed += dt;
            }
        }
        tile.index();
        if let Some(live) = live {
            s.held -= live.cells.len();
            for new in &live.cells {
                let at = usize::from(new.at);
                let slot = &mut tile.slots[new.held.host as usize][at];
                if *slot == 0 {
                    tile.cells.push(new.clone());
                    *slot = tile.cells.len() as u16;
                } else {
                    let old = &mut tile.cells[usize::from(*slot) - 1];
                    let [height, mark] = old.shares();
                    let mut merged = new.clone();
                    for (t, &was) in merged.texels.iter_mut().zip(&old.texels) {
                        if t.0 == 0 {
                            *t = was.scaled(height, mark);
                            merged.pending_floor |= old.pending_floor && was.0 != 0;
                        }
                    }
                    merged.measure();
                    *old = merged;
                }
            }
        }
        if tile.cells.is_empty() {
            return;
        }
        tile.pending_floor = tile.cells.iter().any(|c| c.pending_floor);
        for c in &mut tile.cells {
            c.stamp = next;
            c.veiled = next;
        }
        for i in 0..tile.cells.len() {
            let at = tile.cells[i].at.into();
            tile.turn(at, next);
            if tile.cells[i].shape {
                tile.shapes.mark(at);
            }
        }
        (tile.stamp, tile.turned) = (next, next);
        s.held += tile.cells.len();
        s.tiles.insert(key, tile);
        s.removed.remove(&key);
        s.due.insert(key, s.now);
        s.last = next;
        self.revision = next;
    }
}

#[cfg(test)]
impl Imprints {
    pub(crate) fn press_sample(
        &mut self,
        at: Key,
        ground: &GroundCell,
        texel: usize,
        value: Texel,
    ) {
        self.revision += 1;
        self.store
            .press(at, ground, self.store.now, self.revision, |c| {
                c.shape = true;
                c.texels[texel] = value;
                true
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_words_and_bounded_masks() -> io::Result<()> {
        let mut modes = [false; 5];
        let mut check = |row: [Texel; TEXELS]| -> io::Result<()> {
            let mut bytes = Vec::new();
            pack(&row, &mut bytes);
            modes[usize::from(bytes[0])] = true;
            assert!(bytes.len() <= 1 + TEXELS * 2);
            let mut input = &bytes[..];
            assert_eq!(unpack(&mut input)?, row);
            assert!(input.is_empty());
            assert!(unpack(&mut &bytes[..bytes.len() - 1]).is_err());
            Ok(())
        };
        check([Texel(0); TEXELS])?;
        check([Texel(1); TEXELS])?;
        check(std::array::from_fn(|i| Texel((i % IMPRINT_TEXELS) as u16)))?;
        check(std::array::from_fn(|i| Texel(u16::from(i % 9 == 0))))?;
        for upper in 0..=255 {
            check(std::array::from_fn(|i| Texel(upper * 256 + i as u16)))?;
        }
        assert_eq!(modes, [true; 5]);
        assert!(unpack(&mut &[5][..]).is_err());
        Ok(())
    }

    #[test]
    fn reject_unknown_truncated_or_ambiguous_print_rows() -> io::Result<()> {
        let mut im = Imprints::default();
        let ground = GroundCell {
            layer: oxel_soil::Layer {
                soil: [0.4, 0., 0., 0.],
                ..Default::default()
            },
            ..Default::default()
        };
        im.press_sample([3, 5], &ground, 255, Texel(0xffff));
        let mut saved = im.capture([0, 0]).unwrap();
        let mut bytes = saved.encode()?;
        assert_eq!(Saved::decode(&bytes)?.encode()?, bytes);
        for i in 0..bytes.len() {
            assert!(Saved::decode(&bytes[..i]).is_err());
        }
        bytes.push(1);
        assert!(Saved::decode(&bytes).is_err());
        bytes.pop();
        bytes[0] += 1;
        assert!(Saved::decode(&bytes).is_err());
        let duplicate = saved.cells[0].clone();
        saved.cells.push(duplicate);
        assert!(Saved::decode(&saved.encode()?).is_err());
        saved.cells.pop();
        saved.cells[0].pressed = f64::NAN;
        assert!(Saved::decode(&saved.encode()?).is_err());
        Ok(())
    }

    #[test]
    fn a_saved_shape_loses_only_the_recess_below_its_old_bed() -> io::Result<()> {
        let mut im = Imprints::default();
        let ground = GroundCell {
            layer: oxel_soil::Layer {
                soil: [0.02, 0., 0., 0.],
                ..Default::default()
            },
            ..Default::default()
        };
        let key = [0, 0];
        for (at, height) in [(0, -0.19), (10, -0.009), (17, 0.006)] {
            im.press_sample(key, &ground, at, Texel::new(height, 0.5));
        }
        let saved = im.capture(key).unwrap().encode()?;
        let clean = Saved::decode(&saved)?;
        assert_eq!(clean.cells[0].texels[0], Texel::new(-0.02, 0.5));
        assert_eq!(clean.cells[0].texels[10], Texel::new(-0.009, 0.5));
        assert_eq!(clean.cells[0].texels[17], Texel::new(0.006, 0.5));
        assert_eq!(clean.cells[0].span[0], 10);
        let healed = clean.encode()?;
        assert_eq!(Saved::decode(&healed)?.encode()?, healed);
        Ok(())
    }

    #[test]
    fn a_saved_shape_respects_the_packed_bed() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("compacted");
        let open = || -> io::Result<_> {
            let mut world = crate::Domain::new_empty(|_: [f64; 2]| crate::Column {
                soil: [0., 0., 0., 0.10],
                compaction: 1.,
                ..Default::default()
            });
            world.open_store(&path, 1, 42, 1)?;
            Ok(world)
        };
        let key = [0, 0];
        let mut made = open()?;
        let ground = made.physics_cell(key);
        let depth = ground.layer.depth();
        assert!(
            (depth - 0.077).abs() < 1e-6,
            "the packed mud is {depth} m deep"
        );
        for (at, height) in [(0, -0.09), (10, -0.009), (17, 0.006)] {
            made.bed
                .map
                .imprints
                .press_sample(key, &ground, at, Texel::new(height, 0.5));
        }
        made.flush_store()?;
        drop(made);

        let mut opened = open()?;
        let live = [1, 0];
        let live_ground = opened.physics_cell(live);
        let live_texel = Texel::new(-0.08, 0.4);
        // A legacy load is unrelated to an imprint already written in this
        // session, even when they share the same tile.
        opened
            .bed
            .map
            .imprints
            .press_sample(live, &live_ground, 0, live_texel);
        opened.step_empty(1. / 60., crate::Location::ZERO);
        opened.flush_store()?;
        opened.step_empty(1. / 60., crate::Location::ZERO);
        let saved = opened
            .bed
            .map
            .imprints
            .capture(key)
            .expect("the print was loaded");
        let cell = saved.cells.iter().find(|cell| cell.at == 0).unwrap();
        let texels = &cell.texels;
        let actual = f64::from(texels[0].height());
        assert!(
            actual + depth >= -1e-7 && actual + depth < f64::from(Texel::STEP) + 1e-7,
            "imprint {actual:.6} m, packed floor {:.6} m",
            -depth
        );
        assert_eq!(texels[0].mark(), Texel::new(0., 0.5).mark());
        assert_eq!(texels[10], Texel::new(-0.009, 0.5));
        assert_eq!(texels[17], Texel::new(0.006, 0.5));
        let live = saved
            .cells
            .iter()
            .find(|cell| usize::from(cell.at) == local(live))
            .unwrap();
        assert_eq!(live.texels[0], live_texel);
        Ok(())
    }

    #[test]
    fn dry_checks_keep_the_last_print_band_and_its_cells() -> io::Result<()> {
        let mut w = crate::Domain::new_empty(|_: [f64; 2]| crate::Column {
            soil: [0., 0., 0.35, 0.],
            ..Default::default()
        });
        let key = [0, 0];
        let ground = w.physics_cell(key);
        let map = &mut w.bed.map;
        map.imprints.attach(None, 0.);
        map.imprints
            .press_sample(key, &ground, 17, Texel::new(-0.01, 0.4));
        let first = map.imprints.capture(key).unwrap();
        // A new ground edit can ask for this same band after many dry
        // checks, while the writer still has the previous snapshot.
        for t in 1..=60 {
            map.imprints.store.due.insert(key, f64::from(t));
            crate::imprint::flush(map, None, f64::from(t), 1., 0.);
            assert!(!map.imprints.dirty(key));
        }
        assert_eq!(map.imprints.clock(), [60., 0.]);
        let dry = map.imprints.capture(key).unwrap();
        assert_eq!(first.cells.as_ptr(), dry.cells.as_ptr());
        assert_eq!(first.encode()?, dry.encode()?);
        // A small amount of rain matters before it changes the veil.
        map.imprints.store.due.insert(key, 61.);
        crate::imprint::flush(map, None, 61., 1., 1e-6);
        assert!(map.imprints.dirty(key));
        let wet = map.imprints.capture(key).unwrap();
        assert_eq!(dry.cells[0].veil, wet.cells[0].veil);
        assert_ne!(first.encode()?, wet.encode()?);
        assert_eq!(first.encode()?, dry.encode()?);
        Ok(())
    }

    // Save between a long unchanged interval and the first look at the
    // new surface. Only the next second belongs to that surface.
    fn exposure(shelter: bool, reopen: bool) -> io::Result<[u8; 4]> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("interval");
        let open = || -> io::Result<_> {
            let mut w = crate::Domain::new_empty(move |_: [f64; 2]| crate::Column {
                soil: if shelter {
                    [0., 0., 0.35, 0.]
                } else {
                    [0., 0., 0., 0.35]
                },
                moisture: 0.1,
                ..Default::default()
            });
            w.open_store(&path, 1, 42, 1)?;
            Ok(w)
        };
        let key = [0, 0];
        let mut w = open()?;
        let mut bare = w.physics_cell(key);
        w.bed
            .map
            .imprints
            .press_sample(key, &bare, 17, Texel::new(-0.01, 0.4));
        if shelter {
            let mut snow = bare;
            snow.env.snow_depth = 0.5;
            snow.env.snow_swe = 0.15;
            assert!(w.replace_cells(&[(key, snow)]));
        }
        let check = |w: &mut crate::Domain, t, dt, rain| {
            w.bed.map.imprints.store.due.insert(key, t);
            crate::imprint::flush(&mut w.bed.map, None, t, dt, rain);
        };
        check(&mut w, 1., 1., 0.);
        w.flush_store()?;
        check(
            &mut w,
            3601.,
            3600.,
            if shelter { 0.01 / 3600. } else { 0. },
        );
        if !shelter {
            bare.layer.moisture = 1.;
        }
        assert!(w.replace_cells(&[(key, bare)]));
        if reopen {
            drop(w);
            w = open()?;
        }
        check(&mut w, if reopen { 1. } else { 3602. }, 1., 0.);
        let mut veil = [[0; 4]; CELLS];
        w.imprints().veil(key, &mut veil);
        Ok(veil[0])
    }

    #[test]
    fn rain_during_burial_stays_off_the_uncovered_print() -> io::Result<()> {
        let bare = exposure(true, false)?;
        assert_eq!(bare[0], 255);
        assert_eq!(exposure(true, true)?, bare);
        Ok(())
    }

    #[test]
    fn dry_time_cannot_close_a_print_in_newly_wet_mud() -> io::Result<()> {
        let bare = exposure(false, false)?;
        assert_eq!(bare[0], 255);
        assert_eq!(exposure(false, true)?, bare);
        Ok(())
    }
}
