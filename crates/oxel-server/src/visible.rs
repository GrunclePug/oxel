//! Values visible at the scale of a tyre. The server's terrain solver and
//! exact checkpoint never read these rounded values.
use oxel_ground::{GroundCell, Location};
use serde::{Deserialize, Serialize};
pub type Key = [i128; 2];
pub type Cell = (Key, Option<Surface>);

/// Half-width, in 16-cell tiles. Only the server chooses the centre.
const REACH: i128 = 5;
pub(crate) const WINDOW_TILES: usize = (REACH * 2 + 1) as usize;
pub fn tile(key: Key) -> Key {
    key.map(|n| n.div_euclid(16))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub centre: Key,
    pub root: oxel_chunks::Digest,
}
impl Window {
    pub fn new(at: Location, root: oxel_chunks::Digest) -> Self {
        Self {
            centre: tile(at.cell),
            root,
        }
    }
    pub fn contains(&self, key: Key) -> bool {
        key.into_iter()
            .zip(self.centre)
            .all(|(x, y)| x.abs_diff(y) <= REACH as u128)
    }
    pub fn corners(&self) -> [Key; 2] {
        [-REACH, REACH].map(|d| self.centre.map(|x| x + d))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Surface {
    bed: i32,
    water: i32,
    snow: i32,
    rut: i32,
    pressed: i16,
    wet: i16,
}

// Round the difference from the unedited generator. A uniformly sloped
// beach must not turn into a staircase just because a wheel passed.
const UNITS_PER_METRE: f64 = 500.;
const LEVELS: f64 = 32.;
/// Unrounded generator values used to project a cell. A host needs only
/// these six numbers when a wheel or wave returns to the same cell.
#[derive(Clone, Copy)]
pub(crate) struct Base {
    height: f64,
    water: f64,
    snow: f64,
    rut: f64,
    compaction: f64,
    moisture: f64,
}

impl Base {
    pub fn read(cell: &GroundCell) -> Self {
        Self {
            height: cell.layer.height(),
            water: cell.env.water.depth,
            snow: cell.env.snow_depth,
            rut: cell.layer.rut,
            compaction: cell.layer.compaction,
            moisture: cell.layer.moisture,
        }
    }

    pub fn difference(self, cell: &GroundCell) -> Option<Surface> {
        let mm = |d: f64| (d * UNITS_PER_METRE).round() as i32;
        let fraction = |d: f64| (d * LEVELS).round() as i16;
        let p = Surface {
            bed: mm(cell.layer.height() - self.height),
            water: mm(cell.env.water.depth - self.water),
            snow: mm(cell.env.snow_depth - self.snow),
            rut: mm(cell.layer.rut - self.rut),
            pressed: fraction(cell.layer.compaction - self.compaction),
            wet: fraction(cell.layer.moisture - self.moisture),
        };
        (p.bed != 0 || p.water != 0 || p.snow != 0 || p.rut != 0 || p.pressed != 0 || p.wet != 0)
            .then_some(p)
    }
}

impl Surface {
    pub fn between(base: &GroundCell, cell: &GroundCell) -> Option<Self> {
        Base::read(base).difference(cell)
    }

    pub fn apply(self, mut base: GroundCell) -> GroundCell {
        let layer = &mut base.layer;
        let height = layer.height() + f64::from(self.bed) / UNITS_PER_METRE;
        layer.compaction = (layer.compaction + f64::from(self.pressed) / LEVELS).clamp(0., 1.);
        layer.moisture = (layer.moisture + f64::from(self.wet) / LEVELS).clamp(0., 1.);
        layer.rut += f64::from(self.rut) / UNITS_PER_METRE;
        let depth = layer.depth();
        if depth > 0. {
            let share = (height - layer.bed).max(0.) / depth;
            layer.soil = layer.soil.map(|v| v * share);
        }
        layer.bed = height - layer.depth();
        base.env.water.depth =
            (base.env.water.depth + f64::from(self.water) / UNITS_PER_METRE).max(0.);
        base.env.snow_depth =
            (base.env.snow_depth + f64::from(self.snow) / UNITS_PER_METRE).max(0.);
        base.sync();
        base
    }
}

// Keep this cache on each end of the one outstanding request. The
// simulation, saves and mailbox continue to use absolute generator deltas.
#[derive(Default)]
pub(crate) struct Previous {
    centre: Option<Key>,
    samples: std::collections::BTreeMap<Key, Surface>,
}

impl Previous {
    pub(crate) fn convert(&mut self, cells: &mut [Cell], area: Window, reset: bool, send: bool) {
        if reset {
            self.samples.clear();
        } else if self.centre != Some(area.centre) {
            self.samples.retain(|&key, _| area.contains(tile(key)));
        }
        self.centre = Some(area.centre);
        for (key, sample) in cells {
            let Some(value) = sample else {
                self.samples.remove(key);
                continue;
            };
            // With no previous row both ends receive the absolute value.
            let old = match self.samples.entry(*key) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert(*value);
                    continue;
                }
            };
            // Even the largest signed displacements round-trip by wrapping.
            if send {
                let before = std::mem::replace(old, *value);
                value.bed = value.bed.wrapping_sub(before.bed);
                value.water = value.water.wrapping_sub(before.water);
                value.snow = value.snow.wrapping_sub(before.snow);
                value.rut = value.rut.wrapping_sub(before.rut);
                value.pressed = value.pressed.wrapping_sub(before.pressed);
                value.wet = value.wet.wrapping_sub(before.wet);
            } else {
                value.bed = value.bed.wrapping_add(old.bed);
                value.water = value.water.wrapping_add(old.water);
                value.snow = value.snow.wrapping_add(old.snow);
                value.rut = value.rut.wrapping_add(old.rut);
                value.pressed = value.pressed.wrapping_add(old.pressed);
                value.wet = value.wet.wrapping_add(old.wet);
                *old = *value;
            }
        }
    }
}

// A sorted column usually continues one cell ahead. A new column
// usually begins about as far back as the last. The physical state and
// the mailbox continue to use exact absolute differences.
pub(crate) mod deltas {
    use super::*;
    use oxel_ground::systems::state::range::{Code, Decoder, Encoder};
    use serde::{Deserializer, Serializer, de::Error};

    const MODELS: usize = 15;
    // Two reserved bed values distinguish an exceptional full sample
    // and a return to generated ground. The same escape accommodates
    // a column on a remote chart or across either integer limit.
    const ESCAPE: i32 = -8191;
    const EMPTY: i32 = -8190;
    type Packet<'a> = (usize, &'a [u8], Vec<Key>, Vec<Surface>);

    #[derive(Default)]
    struct Column {
        previous_step: i32,
        bed: i32,
    }

    impl Column {
        fn step<const READ: bool>(&mut self, code: &mut Code<READ>, gap: Key) -> Option<Key> {
            let [dx, dz] = gap;
            let send = if dx.unsigned_abs() > 8190 || dz.unsigned_abs() > 4095 {
                ESCAPE
            } else {
                dx as i32
            };
            let x = code.delta(0, send);
            if x == ESCAPE {
                return None;
            }
            let pred = if x == 0 { 1 } else { self.previous_step };
            let z = pred + code.delta(if x == 0 { 1 } else { 2 }, dz as i32 - pred);
            if x != 0 {
                self.previous_step = z.clamp(-4095, 4095);
            }
            Some([i128::from(x), i128::from(z)])
        }

        fn surface<const READ: bool>(
            &mut self,
            code: &mut Code<READ>,
            close: bool,
            v: Option<Surface>,
        ) -> Option<Surface> {
            let mut sample = v.unwrap_or(Surface {
                bed: EMPTY,
                water: 0,
                snow: 0,
                rut: 0,
                pressed: 0,
                wet: 0,
            });
            if v.is_some()
                && [
                    sample.bed,
                    sample.water,
                    sample.snow,
                    sample.rut,
                    i32::from(sample.pressed),
                    i32::from(sample.wet),
                ]
                .into_iter()
                .any(|v| v.unsigned_abs() > 8189)
            {
                sample.bed = ESCAPE;
            }
            let ctx = if close { 2 + self.bed.signum() } else { 0 };
            let bed = code.delta(3 + ctx as usize, sample.bed);
            self.bed = bed;
            if bed == EMPTY {
                return None;
            }
            sample.bed = bed;
            if bed != ESCAPE {
                sample.water = code.delta(7 + usize::from(bed.abs() > 1), sample.water);
                sample.snow = code.delta(9, sample.snow);
                sample.rut = code.delta((11 + bed.signum()) as usize, sample.rut);
                sample.pressed = code.delta(13, i32::from(sample.pressed)) as i16;
                sample.wet = code.delta(14, i32::from(sample.wet)) as i16;
            }
            Some(sample)
        }
    }

    pub fn serialize<S: Serializer>(cells: &[Cell], s: S) -> Result<S::Ok, S::Error> {
        let mut pos = [0_i128; 2];
        let mut code = Encoder::writer(MODELS);
        let mut columns = Vec::new();
        let mut large = Vec::new();
        let mut col = Column::default();
        for &(key, value) in cells {
            let gap = [key[0].wrapping_sub(pos[0]), key[1].wrapping_sub(pos[1])];
            if col.step(&mut code, gap).is_none() {
                columns.push(gap);
            }
            if col
                .surface(&mut code, gap == [0, 1], value)
                .is_some_and(|v| v.bed == ESCAPE)
            {
                large.push(value.expect("large sample"));
            }
            pos = key;
        }
        (cells.len(), code.finish(), columns, large).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Cell>, D::Error> {
        let (n, bytes, columns, large): Packet<'de> = Deserialize::deserialize(d)?;
        if n > crate::protocol::PAGE_CELLS || columns.len() > n || large.len() > n {
            return Err(D::Error::custom("oversized ground view"));
        }
        let mut out = Vec::with_capacity(n);
        let mut columns = columns.into_iter();
        let mut large = large.into_iter();
        let mut code = Decoder::reader(bytes, MODELS);
        let mut col = Column::default();
        let mut pos = [0_i128; 2];
        for _ in 0..n {
            let gap = col
                .step(&mut code, [0; 2])
                .or_else(|| columns.next())
                .ok_or_else(|| D::Error::custom("missing ground column"))?;
            pos = [pos[0].wrapping_add(gap[0]), pos[1].wrapping_add(gap[1])];
            let mut value = col.surface(&mut code, gap == [0, 1], None);
            if value.is_some_and(|v| v.bed == ESCAPE) {
                value = Some(
                    large
                        .next()
                        .ok_or_else(|| D::Error::custom("missing ground sample"))?,
                );
            }
            out.push((pos, value));
        }
        code.finish().map_err(D::Error::custom)?;
        if columns.len() + large.len() != 0 {
            return Err(D::Error::custom("extra ground data"));
        }
        Ok(out)
    }
}

#[test]
fn relative_ground_survives_exits_resets_and_the_integer_limits() {
    let mut sender = Previous::default();
    let mut viewer = Previous::default();
    let origin = Window::new(Location::ZERO, [1; 32]);
    let away = Window::new(Location::at_cell(16 * 20, 0), [2; 32]);
    let point = [-1, 1];
    let low = Surface {
        bed: i32::MIN,
        water: i32::MAX,
        snow: -1,
        rut: 0,
        pressed: i16::MIN,
        wet: i16::MAX,
    };
    let high = Surface {
        bed: i32::MAX,
        water: i32::MIN,
        snow: 1,
        rut: 17,
        pressed: i16::MAX,
        wet: i16::MIN,
    };
    let mut send = |area: Window, reset: bool, rows: &[Cell]| {
        let mut predicted = rows.to_vec();
        sender.convert(&mut predicted, area, reset, true);
        let mut received = predicted.clone();
        viewer.convert(&mut received, area, reset, false);
        assert_eq!(received, rows);
        predicted
    };
    let a = [(point, Some(low))];
    let b = [(point, Some(high))];
    assert_eq!(send(origin, true, &a), a);
    let delta = send(origin, false, &b)[0].1.unwrap();
    assert_eq!([delta.bed, delta.water, delta.snow], [-1, 1, 2]);
    send(origin, false, &[(point, None)]);
    assert_eq!(send(origin, false, &b), b);
    send(away, false, &[]);
    assert_eq!(send(origin, false, &a), a);
    assert_eq!(send(origin, true, &b), b);
}

#[test]
fn every_small_code_and_large_ground_sample_round_trips() -> std::io::Result<()> {
    use oxel_ground::systems::state;
    #[derive(Serialize, Deserialize)]
    struct Rows(#[serde(with = "deltas")] Vec<Cell>);
    let mut rows = vec![([i128::MIN, i128::MAX], None)];
    for bed in -8..=8 {
        for water in -3..=3 {
            for rut in -2..=2 {
                rows.push((
                    [i128::from(bed), rows.len() as i128],
                    Some(Surface {
                        bed,
                        water,
                        rut,
                        snow: 0,
                        pressed: 0,
                        wet: 0,
                    }),
                ));
            }
        }
    }
    rows.push((
        [i128::MAX, i128::MIN],
        Some(Surface {
            bed: 0,
            water: 0,
            rut: 0,
            snow: -1,
            pressed: i16::MAX,
            wet: i16::MIN,
        }),
    ));
    for k in [
        -8192,
        -8191,
        -8190,
        -8189,
        8189,
        8190,
        8191,
        8192,
        i32::MIN,
        i32::MAX,
    ] {
        rows.push((
            [i128::from(k), -i128::from(k)],
            Some(Surface {
                bed: k,
                water: k,
                snow: k,
                rut: k,
                pressed: k as i16,
                wet: k as i16,
            }),
        ));
    }
    let input = Rows(rows);
    let stored = state::encode(*b"SURF", 1, &input)?;
    let decoded: Rows = state::decode(*b"SURF", 1, &stored)?;
    assert_eq!(input.0, decoded.0);
    // Damage only the inner stream. Rewrap each case in an intact row
    // with its own checksum to exercise the actual page decoder.
    type Tape = (usize, Vec<u8>, Vec<Key>, Vec<Surface>);
    let (n, mut bytes, columns, large): Tape = state::decode(*b"SURF", 1, &stored)?;
    let bad = |n: usize, body: &[u8], keys: &[Key], big: &[Surface]| -> std::io::Result<()> {
        let tape = state::encode(*b"SURF", 1, &(n, body, keys, big))?;
        assert!(state::decode::<Rows>(*b"SURF", 1, &tape).is_err());
        Ok(())
    };
    bad(crate::protocol::PAGE_CELLS + 1, &bytes, &columns, &large)?;
    bad(n, &bytes, &[], &large)?;
    bad(n, &bytes, &columns, &[])?;
    for end in [0, 1, 2, 3, bytes.len() / 2, bytes.len() - 1] {
        bad(n, &bytes[..end], &columns, &large)?;
    }
    bytes.push(0);
    bad(n, &bytes, &columns, &large)?;
    Ok(())
}
