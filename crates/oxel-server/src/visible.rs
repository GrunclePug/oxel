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
    samples: std::collections::HashMap<Key, Surface>,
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
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(slot) => {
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

// Cells are sorted along Z. Most rows follow another in the same
// column, and a small rise or fall and a little runoff dominate motion.
pub(crate) mod deltas {
    use super::*;
    use serde::{Deserializer, Serializer, de::Error};

    fn small(v: Surface) -> Option<u8> {
        if v.snow == 0
            && v.pressed == 0
            && v.wet == 0
            && (-7..=7).contains(&v.bed)
            && (-2..=2).contains(&v.water)
            && (-1..=1).contains(&v.rut)
        {
            Some((1 + v.bed + 7 + 15 * (v.water + 2) + 75 * (v.rut + 1)) as u8)
        } else {
            None
        }
    }

    pub fn serialize<S: Serializer>(cells: &[Cell], s: S) -> Result<S::Ok, S::Error> {
        let mut last = [0_i128; 2];
        let mut steps = Vec::with_capacity(cells.len());
        let mut values = Vec::with_capacity(cells.len());
        let mut columns = Vec::new();
        let mut large = Vec::new();
        for &(key, value) in cells {
            let dz = key[1].wrapping_sub(last[1]);
            if key[0] == last[0] && (1..=255).contains(&dz) {
                steps.push(dz as u8);
            } else {
                steps.push(0);
                columns.push([key[0].wrapping_sub(last[0]), dz]);
            }
            values.push(value.map_or(0, |v| {
                small(v).unwrap_or_else(|| {
                    large.push(v);
                    255
                })
            }));
            last = key;
        }
        (steps, columns, values, large).serialize(s)
    }

    type Rows = (Vec<u8>, Vec<Key>, Vec<u8>, Vec<Surface>);
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Cell>, D::Error> {
        let (steps, columns, values, large): Rows = Deserialize::deserialize(d)?;
        if steps.len() != values.len() {
            return Err(D::Error::custom("missing ground sample"));
        }
        let mut columns = columns.into_iter();
        let mut large = large.into_iter();
        let mut last = [0_i128; 2];
        let mut out = Vec::with_capacity(steps.len());
        for (dz, value) in steps.into_iter().zip(values) {
            let gap = if dz == 0 {
                columns
                    .next()
                    .ok_or_else(|| D::Error::custom("missing ground column"))?
            } else {
                [0, i128::from(dz)]
            };
            last = [last[0].wrapping_add(gap[0]), last[1].wrapping_add(gap[1])];
            let next = match value {
                0 => None,
                255 => Some(
                    large
                        .next()
                        .ok_or_else(|| D::Error::custom("missing large change"))?,
                ),
                1..=225 => {
                    let n = i32::from(value) - 1;
                    Some(Surface {
                        bed: n % 15 - 7,
                        water: n / 15 % 5 - 2,
                        rut: n / 75 - 1,
                        snow: 0,
                        pressed: 0,
                        wet: 0,
                    })
                }
                _ => return Err(D::Error::custom("invalid ground change")),
            };
            out.push((last, next));
        }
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
    let input = Rows(rows);
    let stored = state::encode(*b"SURF", 1, &input)?;
    let decoded: Rows = state::decode(*b"SURF", 1, &stored)?;
    assert_eq!(input.0, decoded.0);
    Ok(())
}
