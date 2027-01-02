//! Stable identifiers in declaration order. New columns go at the end.
//! Each changed scalar is stored once, in the band that first samples it.
//! A sample is a Morton prefix index and eight little-endian bits-preserving
//! bytes. An absent sample gets the value at the site's signed generator key.
use super::*;
use oxel_chunks::{Layout, Merge, Quantity};

pub(super) type Bands = BTreeMap<Band, Vec<u8>>;
pub(super) const N: usize = SIDE * SIDE;
pub(super) const META: Band = Band {
    quantity: 0,
    step: 1,
};
// The schema is part of the immutable world identity. Step two of
// metadata was unused, and lies below the startup overview at step eight.
pub(super) const PRINTS: Band = Band {
    quantity: 0,
    step: 2,
};
// A generated tile can carry prints but no edits. Advertise this in
// the startup prefix so it never enters the distant physics index.
const SCUFF: Band = Band {
    quantity: 0,
    step: 16,
};

pub(super) fn is_scuff(prefix: &Bands) -> bool {
    prefix.len() == 1 && prefix.get(&SCUFF).is_some_and(|bytes| bytes == &[1])
}

pub(super) fn scuff(t: &Tile) -> io::Result<Bands> {
    let prints = t.prints.iter();
    let bands = prints.map(|p| Ok([(SCUFF, vec![1]), (PRINTS, p.encode()?)]));
    Ok(bands
        .collect::<io::Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect())
}

const STEPS: [u32; 5] = [16, 8, 4, 2, 1];

macro_rules! quantities {
    ($c:ident, $r:ident, $i:ident, $($name:ident = $field:expr),+ $(,)?) => {
        #[repr(u16)]
        #[derive(Clone,Copy)]
        pub enum GroundQuantity {
            DisplacementPresent = 1, DisplacementLevel,
            SlopeAndRest, BrokenDepthAndLoose, $($name,)+
        }

        pub(super) fn values($c:&GroundCell, $r:&Rubble, $i:usize) -> [u64; COUNT] {
            let stand = $r.2[$i];
            [
                u64::from($c.env.displacement_level_m.is_some()),
                $c.env.displacement_level_m.unwrap_or_default().to_bits(),
                pair(stand.steep, stand.rest), pair(stand.deep, stand.loose),
                $($field.to_bits(),)+
            ]
        }

        pub(super) fn restore($c:&mut GroundCell, $r:&mut Rubble, $i:usize, words:[u64; COUNT]) -> io::Result<()> {
            let [present, level, slope, depth, rest @ ..] = words;
            let mut lanes = rest.into_iter();
            $c.env.displacement_level_m = match present {
                0 if level == 0 => None, 1 => Some(f64::from_bits(level)),
                _ => return Err(invalid("ground displacement")),
            };
            let s = &mut $r.2[$i];
            (s.steep,s.rest) = unpair(slope);
            (s.deep,s.loose) = unpair(depth);
            $($field = f64::from_bits(lanes.next().expect("declared quantity"));)+
            Ok(())
        }
    };
}

pub(super) fn pair(a: f32, b: f32) -> u64 {
    u64::from(a.to_bits()) | (u64::from(b.to_bits()) << 32)
}
fn unpair(word: u64) -> (f32, f32) {
    (
        f32::from_bits(word as u32),
        f32::from_bits((word >> 32) as u32),
    )
}

quantities! { c,r,i,
    Rock = c.substrate[0], Joints = c.substrate[1],
    Bed = c.layer.bed,
    Gravel = c.layer.soil[0], Sand = c.layer.soil[1],
    Dirt = c.layer.soil[2], Mud = c.layer.soil[3],
    SoilX = c.layer.velocity[0], SoilZ = c.layer.velocity[1],
    TravelX = c.layer.travel[0], TravelY = c.layer.travel[1], TravelZ = c.layer.travel[2],
    Moisture = c.layer.moisture, Compaction = c.layer.compaction, Passes = c.layer.passes,
    Rut = c.layer.rut, Confinement = c.layer.confinement,
    WaterBed = c.env.water.bed, Water = c.env.water.depth,
    WaterX = c.env.water.vx, WaterZ = c.env.water.vz,
    Air = c.env.water.cargo[0], VisibleSand = c.env.water.cargo[1],
    VisibleSilt = c.env.water.cargo[2], VisibleClay = c.env.water.cargo[3],
    GravelSand = c.env.water.cargo[4], GravelSilt = c.env.water.cargo[5], GravelClay = c.env.water.cargo[6],
    SandSand = c.env.water.cargo[7], SandSilt = c.env.water.cargo[8], SandClay = c.env.water.cargo[9],
    DirtSand = c.env.water.cargo[10], DirtSilt = c.env.water.cargo[11], DirtClay = c.env.water.cargo[12],
    MudSand = c.env.water.cargo[13], MudSilt = c.env.water.cargo[14], MudClay = c.env.water.cargo[15],
    Displacement = c.env.displacement, PreviousDisplacement = c.env.previous_displacement,
    PoreGravel = c.env.soil[0], PoreSand = c.env.soil[1], PoreDirt = c.env.soil[2], PoreMud = c.env.soil[3],
    PoreWater = c.env.pore_water, Soak = c.env.soak, Front = c.env.front, Damp = c.env.damp,
    SnowDepth = c.env.snow_depth, Ice = c.env.snow_swe, Liquid = c.env.snow_liquid,
    Temperature = c.env.snow_temp_c, SnowX = c.env.snow_velocity[0], SnowZ = c.env.snow_velocity[1],
    Pressed = c.env.snow_pressed_m, Bond = c.env.snow_bond, Rested = c.env.snow_rested_s,
    Grain = c.env.snow_grain_m, Stress = c.env.stress_pa, PoreCompaction = c.env.compaction,
    Roughness = c.env.bare_rough, Asphalt = c.asphalt,
    Turf0 = c.turf[0], Turf1 = c.turf[1], Turf2 = c.turf[2], Turf3 = c.turf[3],
    Crowns = c.crowns, DriftX = c.snow_drift[0], DriftZ = c.snow_drift[1],
    Loose = r.0[i], BrokenBase = r.1[i],
    Firmness = c.layer.firmness,
}
pub(super) const COUNT: usize = GroundQuantity::Firmness as usize;

pub(super) fn schema() -> Vec<Quantity> {
    let merge = Merge::Replace;
    let replaced = (0..=COUNT as u16).chain([far::BAND.quantity]);
    let replaced = replaced.map(|id| Quantity { id, merge });
    replaced.chain(balance::schema()).collect()
}

pub(super) fn cells() -> &'static [(usize, u32); N] {
    static ORDER: OnceLock<[(usize, u32); N]> = OnceLock::new();
    ORDER.get_or_init(|| {
        let layout = Layout::new([16, 16, 1], 16, 1).expect("ground layout");
        let mut result = [(0, 0); N];
        for i in 0..N {
            let at = [(i % SIDE) as u32, (i / SIDE) as u32, 0];
            let index = layout.index(at).expect("in tile");
            let holds = |s: &u32| layout.band_range(*s).expect("band").contains(&index);
            result[index] = (i, STEPS.into_iter().find(holds).expect("covered"));
        }
        result
    })
}

/// Ground owned by a prediction sheet. The transport can page these bands
/// alongside its other rows. The prediction has no independent rubble layer.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct SheetBands {
    side: usize,
    pitch: f64,
    pub(super) amounts: crate::Inventory,
    pub(super) bands: Vec<(u16, u32, Vec<u8>)>,
}

impl SheetBands {
    /// Save a square sheet of up to 16 × 16 cells against its own generator.
    pub fn between(base: &[GroundCell], data: &[GroundCell], pitch: f64) -> io::Result<Self> {
        let side = sheet_side(base.len())?;
        if data.len() != base.len() || !pitch.is_finite() || pitch <= 0. {
            return Err(invalid("wrong ground sheet dimensions"));
        }
        let plain = Rubble::new(data.len());
        let bands = encode_columns(|i| values(&base[i], &plain, i), data, &plain, side);
        Ok(Self {
            side,
            pitch,
            amounts: crate::Inventory::from_cells(data, pitch * pitch),
            bands: bands
                .into_iter()
                .map(|(band, bytes)| (band.quantity, band.step, bytes))
                .collect(),
        })
    }

    pub fn unchanged(&self) -> bool {
        self.bands.is_empty()
    }

    pub fn apply(self, base: &[GroundCell], pitch: f64) -> io::Result<Arc<[GroundCell]>> {
        use GroundQuantity as Q;
        if sheet_side(base.len())? != self.side || pitch != self.pitch {
            return Err(invalid("different ground sheet"));
        }
        let mut data = base.to_vec();
        let mut bands = Bands::new();
        let rubble = [
            Q::SlopeAndRest,
            Q::BrokenDepthAndLoose,
            Q::Loose,
            Q::BrokenBase,
        ];
        for (quantity, step, bytes) in self.bands {
            let twice = bands.insert(Band { quantity, step }, bytes).is_some();
            if twice || rubble.iter().any(|&q| q as u16 == quantity) {
                return Err(invalid("duplicate or unsupported sheet quantity"));
            }
        }
        decode_columns(&mut data, &mut Rubble::new(base.len()), bands, self.side)?;
        if crate::Inventory::from_cells(&data, pitch * pitch) != self.amounts {
            return Err(invalid("wrong ground sheet amounts"));
        }
        Ok(data.into())
    }
}

fn sheet_side(len: usize) -> io::Result<usize> {
    let side = len.isqrt();
    if side > SIDE || !side.is_power_of_two() || len != side * side {
        return Err(invalid("invalid ground sheet size"));
    }
    Ok(side)
}

// The prefix for a smaller square has the same indices, in units of its pitch.
fn sample(index: usize, side: usize) -> (usize, u32) {
    let stride = SIDE / side;
    let (i, step) = cells()[index];
    let at = (i / SIDE / stride) * side + i % SIDE / stride;
    (at, step / stride as u32)
}

// Morton prefixes visit samples in order. Append directly to the lane
// for a scalar at that pitch, then sort the occupied bands only once.
fn encode_columns(
    base: impl Fn(usize) -> [u64; COUNT],
    data: &[GroundCell],
    loose: &Rubble,
    side: usize,
) -> Bands {
    let mut lanes = [const { [const { Vec::new() }; STEPS.len()] }; COUNT];
    for index in 0..data.len() {
        let (i, step) = sample(index, side);
        let words = values(&data[i], loose, i).into_iter().zip(base(i));
        for (lane, (word, was)) in lanes.iter_mut().zip(words) {
            if word != was {
                let bytes = &mut lane[step.trailing_zeros() as usize];
                bytes.push(index as u8);
                bytes.extend(word.to_le_bytes());
            }
        }
    }
    let lanes = (1..).zip(lanes).flat_map(|(quantity, steps)| {
        let band = move |level| Band {
            quantity,
            step: 1_u32 << level,
        };
        (0_u32..).zip(steps).map(move |(level, v)| (band(level), v))
    });
    // Collecting would first make a list of them.
    let mut bands = Bands::new();
    bands.extend(lanes.filter(|(_, bytes)| !bytes.is_empty()));
    bands
}

fn decode_columns(
    data: &mut [GroundCell],
    rubble: &mut Rubble,
    bands: Bands,
    side: usize,
) -> io::Result<()> {
    let rows = data.iter().enumerate();
    let mut rows: Vec<_> = rows.map(|(i, c)| values(c, rubble, i)).collect();
    for (band, bytes) in bands {
        let (samples, rest) = bytes.as_chunks::<9>();
        let known = (1..=COUNT as u16).contains(&band.quantity);
        if !known || samples.is_empty() || !rest.is_empty() {
            return Err(invalid("invalid ground band"));
        }
        let mut previous = None;
        for &[index, ref word @ ..] in samples {
            if usize::from(index) >= data.len() {
                return Err(invalid("ground sample outside sheet"));
            }
            let (i, step) = sample(index.into(), side);
            if step != band.step || previous.is_some_and(|p| index <= p) {
                return Err(invalid("ground sample in wrong order or band"));
            }
            previous = Some(index);
            rows[i][band.quantity as usize - 1] = u64::from_le_bytes(*word);
        }
    }
    for (i, row) in rows.into_iter().enumerate() {
        restore(&mut data[i], rubble, i, row)?;
    }
    Ok(())
}

// The prefix keeps the same four indices at pitches 8 and 16, expressed
// in units of the wide cell here.
pub(super) fn decode_prefix(data: &mut [GroundCell; 4], bands: Bands) -> io::Result<()> {
    let narrow = bands.into_iter().map(|(b, bytes)| match b.step {
        8 | 16 => Ok((
            Band {
                step: b.step / 8,
                ..b
            },
            bytes,
        )),
        _ => Err(invalid("invalid ground prefix step")),
    });
    let prefix = narrow.collect::<io::Result<_>>()?;
    decode_columns(data, &mut Rubble::new(4), prefix, 2)
}

/// A generator usually leaves snow, motion and sediment constant across
/// a tile. Store those words once, preserving even the sign of zero.
pub(super) struct Original {
    first: [u64; COUNT],
    varying: Box<[(usize, [u64; N])]>,
    stocks: crate::Inventory,
}

impl Original {
    pub(super) fn new(data: &[GroundCell]) -> Self {
        let neutral = Rubble::new(1);
        let rows: Vec<_> = data.iter().map(|c| values(c, &neutral, 0)).collect();
        let first = rows[0];
        let varying = (0..COUNT)
            .filter(|&q| rows.iter().any(|r| r[q] != first[q]))
            .map(|q| (q, std::array::from_fn(|i| rows[i][q])))
            .collect();
        Self {
            first,
            varying,
            stocks: crate::Inventory::from_cells(data, CELL * CELL),
        }
    }

    pub(super) fn bytes(&self) -> usize {
        size_of::<Self>() + size_of_val(&*self.varying)
    }

    pub(super) fn at(&self, i: usize) -> [u64; COUNT] {
        let mut words = self.first;
        for (q, row) in &self.varying {
            words[*q] = row[i];
        }
        words
    }

    pub(super) fn bed(&self, i: usize) -> f64 {
        f64::from_bits(self.at(i)[GroundQuantity::WaterBed as usize - 1])
    }
}

pub(super) fn encode(base: &Original, saved: &Tile) -> io::Result<Bands> {
    let archive = saved.archive.as_ref();
    let archive = archive.ok_or_else(|| invalid("missing ground"))?;
    let exact = archive.exact.as_ref();
    let exact = exact.ok_or_else(|| invalid("expected exact ground"))?;
    let mut bands = encode_columns(|i| base.at(i), &exact.data, &exact.rubble, SIDE);
    // The writer receives a separately measured inventory with the patch.
    // Count the actual cells here to catch a changed or dropped column.
    let mut stocks = crate::Inventory::from_cells(&exact.data, CELL * CELL);
    let initial = saved.fine.as_ref().map_or(base.stocks, |f| f.baseline);
    stocks.offset_bed(&initial, -1.);
    if stocks != exact.difference {
        return Err(invalid("ground stock changed during hand-off"));
    }
    balance::insert(&mut bands, &stocks)?;
    let meta = postcard::to_allocvec(&(&saved.reliefs.resolve(), &saved.fine));
    bands.insert(META, meta.map_err(invalid)?);
    if let Some(prints) = &saved.prints {
        bands.insert(PRINTS, prints.on_ground(&exact.data)?);
    }
    let header = far::Header::measure(|i| base.bed(i), archive);
    saved.page.get_or_init(|| header.sample(archive));
    header.insert(&mut bands)?;
    Ok(bands)
}

/// The tile, and the ground as it was made if it was needed.
pub(super) fn decode(
    site: &Site,
    key: Key,
    mut bands: Bands,
) -> io::Result<(Tile, Option<Vec<GroundCell>>)> {
    let prints = bands.remove(&PRINTS);
    let prints = prints
        .map(|v| crate::imprint::Saved::decode(&v))
        .transpose()?;
    if prints.is_some() && is_scuff(&bands) {
        let scuff = Tile {
            prints,
            ..Default::default()
        };
        return Ok((scuff, None));
    }
    let header = far::Header::take(&mut bands)?;
    let meta = bands.remove(&META);
    let meta = meta.ok_or_else(|| invalid("ground tile header missing"))?;
    let mut input = &meta[..];
    let stored: leaf::Reliefs = crate::checkpoint::take(&mut input)?;
    let fine: Option<Arc<FineBox>> = crate::checkpoint::take(&mut input)?;
    if fine.is_some() != site.is_fine() {
        return Err(invalid("different ground refinement"));
    }
    if !input.is_empty() {
        return Err(invalid("trailing ground tile header"));
    }
    let base = site.tile(key);
    let mut t = Patch::of(key, site, base.clone(), 0);
    if let Some(f) = &fine {
        t.baseline = f.baseline;
    }
    decode_columns(&mut t.data, &mut t.rubble, bands, SIDE)?;
    t.stamp = header.stamp;
    let mut archive = Archive::exact(&mut t);
    header.check(&base, &archive)?;
    let overview = header.sample(&archive);
    Arc::get_mut(&mut archive).expect("new archive").sky = header.sky;
    let tile = Tile {
        page: Arc::new(OnceLock::from(overview)),
        archive: Some(archive),
        reliefs: Shapes {
            stored,
            ..Default::default()
        },
        fine,
        prints,
    };
    Ok((tile, Some(base)))
}

/// Transfer edits made while the reader worked. Non-stock lanes take the
/// latest edit. For a stock, keep the spatial pattern of the change against
/// the stand-in. If the real donor was drier, the rest of the same coarse
/// cell supplies the shortfall. Nothing crosses a coarse face here.
pub(super) fn refine(
    t: &mut Patch,
    coarse: &Archive,
    fine: &Archive,
    replaced: CellMask,
) -> io::Result<()> {
    use GroundQuantity as Q;
    let before = &coarse.sheet().data;
    let exact = fine.sheet();
    let (mut data, mut rubble) = (exact.data.clone(), exact.rubble.clone());
    // Clean stand-ins need no per-column merge.
    let clean = |i: usize| {
        let Rubble(loose, broken, stands) = &t.rubble;
        let s = stands[i];
        t.data[i] == before[i]
            && loose[i] == 0.
            && broken[i].is_infinite()
            && [s.steep, s.rest, s.deep, s.loose] == [0.; 4]
    };
    if !replaced.any() && (0..N).all(clean) {
        (t.data, t.rubble) = (data, rubble);
        return Ok(());
    }
    let neutral = Rubble::new(1);
    for q in 0..4 {
        let cells = (0..64).map(|j| (q / 2 * 8 + j / 8) * SIDE + q % 2 * 8 + j % 8);
        let mut rows = Vec::with_capacity(64);
        let mut deficit = [0.; COUNT];
        let mut changed = false;
        for i in cells {
            let old = values(&before[i], &neutral, 0);
            let mut row = values(&data[i], &rubble, i);
            let live = values(&t.data[i], &t.rubble, i);
            if replaced.contains(i) {
                changed = true;
                rows.push((i, live));
                continue;
            }
            // A new footprint may change only the displaced volume,
            // or only its level. Install the complete contact in both cases.
            let volume = Q::Displacement as usize - 1;
            if live[..2] != old[..2] || live[volume] != old[volume] {
                row[volume] = live[volume];
                row[..2].copy_from_slice(&live[..2]);
                changed = true;
            }
            for k in (2..COUNT).filter(|&k| old[k] != live[k]) {
                changed = true;
                let any = |lanes: &[Q]| lanes.iter().any(|&q| q as usize == k + 1);
                let within = |a: Q, b: Q| (a as usize..=b as usize).contains(&(k + 1));
                let [detail, was, now] = [row[k], old[k], live[k]].map(f64::from_bits);
                let sum = detail + (now - was);
                // A tyre may cross the preview before the detailed
                // sheet arrives. Add its work to the history under that
                // wheel, preserving differences within the quarter.
                let next = if any(&[Q::Compaction]) {
                    crate::ground::saturate(detail, was, now)
                } else if any(&[Q::Passes, Q::Rut, Q::Pressed]) {
                    crate::ground::distribute(detail, was, now)
                } else if any(&[Q::TravelY, Q::Bed]) {
                    sum
                } else if within(Q::Gravel, Q::Mud)
                    || within(Q::Air, Q::MudClay)
                    || within(Q::SnowDepth, Q::Liquid)
                    || any(&[Q::Water, Q::PoreWater])
                {
                    if sum < 0. {
                        deficit[k] -= sum;
                    }
                    if sum < 0. { 0. } else { sum }
                } else {
                    row[k] = live[k];
                    continue;
                };
                row[k] = next.to_bits();
            }
            rows.push((i, row));
        }
        if !changed {
            continue;
        }
        for (k, missing) in deficit.into_iter().enumerate().filter(|(_, n)| *n > 0.) {
            let lane = |(i, row): &(usize, [u64; COUNT])| {
                (!replaced.contains(*i)).then(|| f64::from_bits(row[k]))
            };
            let total: f64 = rows.iter().filter_map(lane).sum();
            let scale = (1. - missing / total).max(0.);
            for row in rows.iter_mut().filter(|_| total > 0.) {
                if let Some(held) = lane(row) {
                    row.1[k] = (held * scale).to_bits();
                }
            }
        }
        for (i, row) in rows {
            restore(&mut data[i], &mut rubble, i, row)?;
            if !replaced.contains(i) && data[i] != exact.data[i] {
                let e = &mut data[i].env;
                if e.snow_swe == 0. {
                    e.snow_pressed_m = 0.;
                }
                e.soak = e.soak.min(e.pore_water);
                if e.soak == 0. {
                    e.front = 0.;
                }
                data[i].sync();
            }
        }
    }
    (t.data, t.rubble) = (data, rubble);
    Ok(())
}
