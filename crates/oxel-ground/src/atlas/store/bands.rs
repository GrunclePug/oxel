//! Stable identifiers in declaration order. New columns go at the end.
//! Each changed scalar is stored once, in the band that first samples it.
//! A sample is a Morton prefix index and eight little-endian bits-preserving
//! bytes. An absent sample gets the value at the site's signed generator key.
use super::*;
use oxel_chunks::{Band, Layout, Merge, Quantity};
use std::sync::OnceLock;

pub(super) type Bands = BTreeMap<Band, Vec<u8>>;
const N: usize = SIDE * SIDE;
const META: Band = Band {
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
    let Some(prints) = &t.prints else {
        return Ok(Bands::new());
    };
    Ok(Bands::from([(SCUFF, vec![1]), (PRINTS, prints.encode()?)]))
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

        fn values($c:&GroundCell, $r:&Rubble, $i:usize) -> [u64; COUNT] {
            let stand = $r.2[$i];
            [
                u64::from($c.env.displacement_level_m.is_some()),
                $c.env.displacement_level_m.unwrap_or_default().to_bits(),
                pair(stand.steep, stand.rest), pair(stand.deep, stand.loose),
                $($field.to_bits(),)+
            ]
        }

        fn restore($c:&mut GroundCell, $r:&mut Rubble, $i:usize, words:[u64; COUNT]) -> io::Result<()> {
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

fn pair(a: f32, b: f32) -> u64 {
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
const COUNT: usize = GroundQuantity::Firmness as usize;

pub(super) fn schema() -> Vec<Quantity> {
    (0..=COUNT as u16)
        .map(|id| Quantity {
            id,
            merge: Merge::Replace,
        })
        .chain(balance::schema())
        .chain([Quantity {
            id: far::BAND.quantity,
            merge: Merge::Replace,
        }])
        .collect()
}

fn cells() -> &'static [(usize, u32); N] {
    static ORDER: OnceLock<[(usize, u32); N]> = OnceLock::new();
    ORDER.get_or_init(|| {
        let layout = Layout::new([16, 16, 1], 16, 1).expect("ground layout");
        let mut result = [(0, 0); N];
        for i in 0..N {
            let index = layout
                .index([(i % SIDE) as u32, (i / SIDE) as u32, 0])
                .expect("in tile");
            let step = STEPS
                .into_iter()
                .find(|&s| layout.band_range(s).expect("band").contains(&index))
                .expect("covered");
            result[index] = (i, step);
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
    amounts: crate::Inventory,
    bands: Vec<(u16, u32, Vec<u8>)>,
}

impl SheetBands {
    /// Save a square sheet of up to 16 × 16 cells against its own generator.
    pub fn between(base: &[GroundCell], data: &[GroundCell], pitch: f64) -> io::Result<Self> {
        let side = sheet_side(base.len())?;
        if data.len() != base.len() || !pitch.is_finite() || pitch <= 0. {
            return Err(invalid("wrong ground sheet dimensions"));
        }
        let plain = Rubble::new(data.len());
        let bands = encode_columns(|i| values(&base[i], &plain, i), data, &plain, side)
            .into_iter()
            .map(|(band, bytes)| (band.quantity, band.step, bytes))
            .collect();
        Ok(Self {
            side,
            pitch,
            amounts: crate::Inventory::from_cells(data, pitch * pitch),
            bands,
        })
    }

    pub fn unchanged(&self) -> bool {
        self.bands.is_empty()
    }

    pub fn apply(self, base: &[GroundCell], pitch: f64) -> io::Result<Arc<[GroundCell]>> {
        if sheet_side(base.len())? != self.side || pitch != self.pitch {
            return Err(invalid("different ground sheet"));
        }
        let mut data = base.to_vec();
        let mut bands = Bands::new();
        for (quantity, step, bytes) in self.bands {
            let band = Band { quantity, step };
            if bands.insert(band, bytes).is_some()
                || quantity == GroundQuantity::SlopeAndRest as u16
                || quantity == GroundQuantity::BrokenDepthAndLoose as u16
                || quantity == GroundQuantity::Loose as u16
                || quantity == GroundQuantity::BrokenBase as u16
            {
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
    (
        (i / SIDE / stride) * side + i % SIDE / stride,
        step / stride as u32,
    )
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
        let level = step.trailing_zeros() as usize;
        let old = base(i);
        for (q, word) in values(&data[i], loose, i).into_iter().enumerate() {
            if word != old[q] {
                let bytes = &mut lanes[q][level];
                bytes.push(index as u8);
                bytes.extend(word.to_le_bytes());
            }
        }
    }
    let mut bands = Bands::new();
    for (q, steps) in lanes.into_iter().enumerate() {
        for (level, bytes) in steps.into_iter().enumerate() {
            if !bytes.is_empty() {
                bands.insert(
                    Band {
                        quantity: q as u16 + 1,
                        step: 1 << level,
                    },
                    bytes,
                );
            }
        }
    }
    bands
}

fn decode_columns(
    data: &mut [GroundCell],
    rubble: &mut Rubble,
    bands: Bands,
    side: usize,
) -> io::Result<()> {
    let mut rows: Vec<_> = data
        .iter()
        .enumerate()
        .map(|(i, c)| values(c, rubble, i))
        .collect();
    for (band, bytes) in bands {
        if !(1..=COUNT as u16).contains(&band.quantity)
            || bytes.is_empty()
            || !bytes.len().is_multiple_of(9)
        {
            return Err(invalid("invalid ground band"));
        }
        let mut previous = None;
        for chunk in bytes.as_chunks::<9>().0 {
            let index = chunk[0];
            if usize::from(index) >= data.len() {
                return Err(invalid("ground sample outside sheet"));
            }
            let (i, step) = sample(usize::from(index), side);
            if step != band.step || previous.is_some_and(|p| index <= p) {
                return Err(invalid("ground sample in wrong order or band"));
            }
            previous = Some(index);
            rows[i][band.quantity as usize - 1] =
                u64::from_le_bytes(chunk[1..].try_into().expect("eight bytes"));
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
    let mut prefix = Bands::new();
    for (mut b, bytes) in bands {
        if !matches!(b.step, 8 | 16) {
            return Err(invalid("invalid ground prefix step"));
        }
        b.step /= 8;
        prefix.insert(b, bytes);
    }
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
            .filter(|&q| rows.iter().skip(1).any(|r| r[q] != first[q]))
            .map(|q| (q, std::array::from_fn(|i| rows[i][q])))
            .collect();
        Self {
            first,
            varying,
            stocks: crate::Inventory::from_cells(data, CELL * CELL),
        }
    }

    pub(super) fn bytes(&self) -> usize {
        size_of::<Self>() + std::mem::size_of_val(&*self.varying)
    }

    fn at(&self, i: usize) -> [u64; COUNT] {
        let mut words = self.first;
        for (q, row) in &self.varying {
            words[*q] = row[i];
        }
        words
    }

    fn bed(&self) -> impl Fn(usize) -> f64 {
        let q = GroundQuantity::WaterBed as usize - 1;
        let varying = self.varying.iter().find(|(k, _)| *k == q);
        move |i| f64::from_bits(varying.map_or(self.first[q], |(_, row)| row[i]))
    }
}

pub(super) fn encode(base: &Original, saved: &Tile) -> io::Result<Bands> {
    let archive = saved
        .archive
        .as_ref()
        .ok_or_else(|| invalid("missing ground"))?;
    let exact = archive
        .exact
        .as_ref()
        .ok_or_else(|| invalid("expected exact ground"))?;
    let mut bands = encode_columns(|i| base.at(i), &exact.data, &exact.rubble, SIDE);
    let meta = postcard::to_allocvec(&(&saved.reliefs.resolve(), &saved.fine)).map_err(invalid)?;
    // The writer receives a separately measured inventory with the patch.
    // Count the actual cells here to catch a changed or dropped column.
    let mut stocks = crate::Inventory::from_cells(&exact.data, CELL * CELL);
    let initial = saved.fine.as_ref().map_or(base.stocks, |f| f.baseline);
    stocks.offset_bed(&initial, -1.);
    if stocks != exact.difference {
        return Err(invalid("ground stock changed during hand-off"));
    }
    balance::insert(&mut bands, &stocks)?;
    bands.insert(META, meta);
    if let Some(prints) = &saved.prints {
        bands.insert(PRINTS, prints.on_ground(&exact.data)?);
    }
    let header = far::Header::measure(base.bed(), archive);
    saved.page.get_or_init(|| header.sample(archive));
    bands.insert(far::BAND, postcard::to_allocvec(&header).map_err(invalid)?);
    Ok(bands)
}

pub(super) fn decode(site: &Site, key: Key, bands: Bands) -> io::Result<Tile> {
    decode_with_base(site, key, bands).map(|(tile, _)| tile)
}

pub(super) fn decode_with_base(
    site: &Site,
    key: Key,
    mut bands: Bands,
) -> io::Result<(Tile, Option<Vec<GroundCell>>)> {
    let prints = bands
        .remove(&PRINTS)
        .map(|v| crate::imprint::Saved::decode(&v))
        .transpose()?;
    if prints.is_some() && is_scuff(&bands) {
        return Ok((Tile::scuff(prints), None));
    }
    let header = far::Header::take(&mut bands)?;
    let meta = bands
        .remove(&META)
        .ok_or_else(|| invalid("ground tile header missing"))?;
    let mut input = &meta[..];
    let reliefs: leaf::Reliefs = crate::checkpoint::take(&mut input)?;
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
    Ok((
        Tile {
            page: Arc::new(OnceLock::from(overview)),
            archive: Some(archive),
            reliefs: Shapes {
                stored: reliefs,
                ..Default::default()
            },
            fine,
            prints,
        },
        Some(base),
    ))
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
    let preview = coarse.exact.as_ref().expect("coarse read");
    let exact = fine.exact.as_ref().expect("fine read");
    let mut data = exact.data.clone();
    let mut rubble = exact.rubble.clone();
    let before = |i| {
        &preview.data[if preview.data.len() == 4 {
            quarter(i)
        } else {
            i
        }]
    };
    // Clean stand-ins need no per-column merge.
    if !replaced.any()
        && t.data.iter().enumerate().all(|(i, c)| c == before(i))
        && t.rubble.0.iter().all(|&v| v == 0.)
        && t.rubble.1.iter().all(|v| v.is_infinite())
        && t.rubble
            .2
            .iter()
            .all(|v| v.steep == 0. && v.rest == 0. && v.deep == 0. && v.loose == 0.)
    {
        t.data = data;
        t.rubble = rubble;
        return Ok(());
    }
    let mut rows = Vec::new();
    let neutral = Rubble::new(1);
    for q in 0..4 {
        let index = |j: usize| (q / 2 * 8 + j / 8) * SIDE + q % 2 * 8 + j % 8;
        rows.clear();
        let mut deficit = [0.; COUNT];
        let mut changed = false;
        for i in (0..64).map(index) {
            let old = values(before(i), &neutral, 0);
            let mut row = values(&data[i], &rubble, i);
            let live = values(&t.data[i], &t.rubble, i);
            if replaced.contains(i) {
                changed = true;
                rows.push(live);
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
            for k in 2..COUNT {
                if old[k] == live[k] {
                    continue;
                }
                changed = true;
                let id = k + 1;
                // A tyre may cross the preview before the detailed
                // sheet arrives. Add its work to the history under that
                // wheel, preserving differences within the quarter.
                if [Q::Passes, Q::Rut, Q::Compaction, Q::Pressed, Q::TravelY]
                    .iter()
                    .any(|&v| v as usize == id)
                {
                    let detail = f64::from_bits(row[k]);
                    let before = f64::from_bits(old[k]);
                    let now = f64::from_bits(live[k]);
                    row[k] = if id == Q::Compaction as usize {
                        crate::ground::saturate(detail, before, now)
                    } else if id == Q::TravelY as usize {
                        detail + (now - before)
                    } else {
                        crate::ground::distribute(detail, before, now)
                    }
                    .to_bits();
                    continue;
                }
                if (Q::Gravel as usize..=Q::Mud as usize).contains(&id)
                    || (Q::Air as usize..=Q::MudClay as usize).contains(&id)
                    || (Q::SnowDepth as usize..=Q::Liquid as usize).contains(&id)
                    || [Q::Water, Q::PoreWater, Q::Bed]
                        .iter()
                        .any(|&v| v as usize == id)
                {
                    let delta = f64::from_bits(live[k]) - f64::from_bits(old[k]);
                    let mut next = f64::from_bits(row[k]) + delta;
                    if id != Q::Bed as usize && next < 0. {
                        deficit[k] -= next;
                        next = 0.;
                    }
                    row[k] = next.to_bits();
                } else {
                    row[k] = live[k];
                }
            }
            rows.push(row);
        }
        if !changed {
            continue;
        }
        for (k, missing) in deficit.into_iter().enumerate().filter(|(_, n)| *n > 0.) {
            let total: f64 = rows
                .iter()
                .enumerate()
                .filter(|(j, _)| !replaced.contains(index(*j)))
                .map(|(_, r)| f64::from_bits(r[k]))
                .sum();
            if total > 0. {
                let scale = (1. - missing / total).max(0.);
                for (_, row) in rows
                    .iter_mut()
                    .enumerate()
                    .filter(|(j, _)| !replaced.contains(index(*j)))
                {
                    row[k] = (f64::from_bits(row[k]) * scale).to_bits();
                }
            }
        }
        for (i, row) in (0..64).map(index).zip(rows.drain(..)) {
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
    t.data = data;
    t.rubble = rubble;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_on_a_loading_tile_adds_to_history_but_a_thaw_clears_it() -> io::Result<()> {
        let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column {
            snow_depth: 0.12,
            snow_density: 260.,
            steepest: 0.,
            ..Default::default()
        }));
        let mut t = Patch::new([0, 0], &site, 0);
        // The preview misses the tracks. Make the thawed patch thinner
        // than its quarter mean so no ice remains after redistribution.
        t.data[3].env.snow_depth *= 0.5;
        t.data[3].env.snow_swe *= 0.5;
        for i in [2, 3] {
            t.data[i].env.snow_pressed_m = 0.04;
            t.data[i].layer.passes = 2.;
        }
        let exact = Archive::exact(&mut t);
        let coarse = far::Far::reduce(&site.tile(t.key), &exact).land;
        coarse.clone().restore(&mut t);
        t.data[2].layer.passes += 0.5;
        t.data[2].env.snow_pressed_m += 0.01;
        t.data[3].env.snow_swe = 0.;
        t.data[3].env.snow_depth = 0.;
        t.data[3].env.snow_pressed_m = 0.;
        refine(&mut t, &coarse, &exact, CellMask::default())?;
        assert_eq!(t.data[2].layer.passes, 2.5);
        assert!((t.data[2].env.snow_pressed_m - 0.05).abs() < 1e-12);
        assert_eq!(t.data[3].env.snow_swe, 0.);
        assert_eq!(t.data[3].env.snow_pressed_m, 0.);
        Ok(())
    }

    #[test]
    fn a_new_displacement_over_an_empty_cell_keeps_its_level() -> io::Result<()> {
        let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column::default()));
        let mut t = Patch::new([0, 0], &site, 0);
        t.data[0].env.displacement = 0.5;
        t.data[0].env.displacement_level_m = Some(0.25);
        let exact = Archive::exact(&mut t);
        let coarse = far::Far::reduce(&site.tile(t.key), &exact).land;
        coarse.clone().restore(&mut t);
        // The sample of a quarter does not speak for the rest of it.
        assert!(t.data.iter().all(|c| c.env.displacement == 0.));
        assert!(t.data.iter().all(|c| c.env.displacement_level_m.is_none()));
        t.data[3].env.displacement = 0.5;
        t.data[3].env.displacement_level_m = Some(0.5);
        t.data[5].env.displacement = 0.125;
        t.data[5].env.displacement_level_m = Some(0.25);
        refine(&mut t, &coarse, &exact, CellMask::default())?;
        assert_eq!(t.data[3].env.displacement_level_m, Some(0.5));
        assert_eq!(t.data[3].env.displacement, 0.5);
        assert_eq!(t.data[0].env.displacement, 0.5);
        assert_eq!(t.data[0].env.displacement_level_m, Some(0.25));
        assert_eq!(t.data[4].env.displacement_level_m, None);
        assert_eq!(t.data[5].env.displacement_level_m, Some(0.25));
        assert_eq!(t.data[5].env.displacement, 0.125);
        Ok(())
    }

    #[test]
    fn a_dry_donor_cannot_leave_more_soak_than_pore_water() -> io::Result<()> {
        let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column {
            soil: [0., 0.5, 0., 0.],
            ..Default::default()
        }));
        let mut t = Patch::new([0, 0], &site, 0);
        t.data[0].env.pore_water = 0.064;
        t.data[0].env.soak = 0.064;
        let exact = Archive::exact(&mut t);
        let coarse = far::Far::reduce(&site.tile(t.key), &exact).land;
        coarse.clone().restore(&mut t);
        t.data[3].env.pore_water = 0.;
        t.data[3].env.soak = 0.;
        refine(&mut t, &coarse, &exact, CellMask::default())?;
        assert!((t.data[0].env.pore_water - 0.063).abs() < 1e-12);
        assert_eq!(t.data[0].env.soak, t.data[0].env.pore_water);
        Ok(())
    }

    #[test]
    fn prediction_sheets_use_the_same_nested_bands() -> io::Result<()> {
        for n in [1, 2, 4, 8, 16] {
            let base = vec![GroundCell::default(); n * n];
            let mut data = base.clone();
            for (i, c) in data.iter_mut().enumerate() {
                c.layer.rut = -(i as f64);
                c.env.water.depth = (i + 1) as f64 / 512.;
            }
            let encode = || SheetBands::between(&base, &data, 0.2);
            let bands = encode()?;
            assert!(!bands.unchanged());
            let restored = bands.apply(&base, 0.2)?;
            assert_eq!(&*restored, data);
            assert!(restored[0].layer.rut.is_sign_negative());
            assert!(encode()?.apply(&base, 0.1).is_err());
            let mut damaged = encode()?;
            damaged.amounts.water_m3 = 0.;
            assert!(damaged.apply(&base, 0.2).is_err());
            let mut damaged = encode()?;
            damaged.bands[0].1 = 32;
            assert!(damaged.apply(&base, 0.2).is_err());
        }
        Ok(())
    }

    #[test]
    fn a_generated_comparison_keeps_every_bit_of_the_ground() {
        use crate::divide::Scenario;
        let site = Site::divide(Scenario::ProvingGround, 42);
        for key in [[-1, -7], [0, 0], [15, 3]] {
            let mut cells = site.tile(key);
            cells[5].env.water.vz = -0.;
            let base = Original::new(&cells);
            let bed = base.bed();
            let plain = Rubble::new(N);
            for (i, cell) in cells.iter().enumerate() {
                assert_eq!(base.at(i), values(cell, &plain, i));
                assert_eq!(bed(i).to_bits(), cell.env.water.bed.to_bits());
            }
            assert!(base.bytes() * 1600 <= ORIGINAL_BYTES, "{}", base.bytes());
        }
    }

    #[test]
    fn signed_tile_preserves_all_columns_and_amounts() -> io::Result<()> {
        let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column::default()));
        let key = [-502, 1 << 80];
        let mut t = Patch::new(key, &site, 0);
        for i in 0..N {
            let mut row = std::array::from_fn(|q| ((COUNT * i + q + 1) as f64 / 65536.).to_bits());
            row[0] = u64::from(i % 2 == 1);
            row[1] = if i % 2 == 1 { (-0.0_f64).to_bits() } else { 0 };
            row[2] = pair(-1.0, 2.0);
            row[3] = pair(3.0, -0.0);
            restore(&mut t.data[i], &mut t.rubble, i, row)?;
        }
        let saved = Tile {
            page: Default::default(),
            archive: Some(Archive::exact(&mut t)),
            reliefs: Default::default(),
            fine: None,
            prints: None,
        };
        let bands = encode(&Original::new(&site.tile(key)), &saved)?;
        for step in STEPS {
            let band = Band {
                step,
                quantity: GroundQuantity::Ice as u16,
            };
            assert_eq!(
                bands[&band].len() / 9,
                cells().iter().filter(|(_, s)| *s == step).count()
            );
        }
        let back = decode(&site, key, bands.clone())?;
        let e = back.archive.as_ref().unwrap().exact.as_ref().unwrap();
        assert_eq!(
            postcard::to_allocvec(&(&t.data, &t.rubble)).unwrap(),
            postcard::to_allocvec(&(&e.data, &e.rubble)).unwrap()
        );
        assert_eq!(back.difference(), saved.difference());
        assert_eq!(encode(&Original::new(&site.tile(key)), &back)?, bands);
        let mut corrupt = bands;
        let band = Band {
            step: 1,
            quantity: GroundQuantity::Ice as u16,
        };
        let wrong = corrupt.remove(&band).unwrap();
        assert!(decode(&site, key, corrupt.clone()).is_err());
        corrupt.insert(band, [wrong.as_slice(), wrong.as_slice()].concat());
        assert!(decode(&site, key, corrupt).is_err());
        Ok(())
    }

    #[test]
    fn returning_a_quantity_to_the_site_removes_its_old_bands() -> io::Result<()> {
        let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column::default()));
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("world");
        let mut store = Store::open(site.clone(), &path, 37, 42, 1)?;
        let key = [-1, -2];
        let mut t = Patch::new(key, &site, 0);
        let initial = t.data[0];
        let mut last = initial;
        for i in 1..=32 {
            last.layer.rut = i as f64 / 1000.;
            last.env.water.depth = if i == 32 {
                initial.env.water.depth
            } else {
                0.5
            };
            t.data[0] = last;
            let archive = Archive::exact(&mut t);
            let frame = [(key, archive.difference())].into_iter().collect();
            store.batch(
                vec![(
                    key,
                    Tile {
                        page: Default::default(),
                        archive: Some(archive),
                        reliefs: Default::default(),
                        fine: None,
                        prints: None,
                    },
                )],
                frame,
                None,
            );
            assert_eq!(
                store.read(key)?.unwrap().archive.unwrap().point(initial, 0),
                last
            );
            if i == 31 {
                store.flush()?;
            }
        }
        store.flush()?;
        drop(store);
        assert!(Store::open(site.clone(), &path, 37, 43, 1).is_err());
        let store = Store::open(site, &path, 37, 42, 1)?;
        let db = &store.writer.db;
        let head = db.head()?;
        assert!((2..=32).contains(&head.version));
        let water = Band {
            step: 16,
            quantity: GroundQuantity::Water as u16,
        };
        assert!(db.read(head.root, address(key), water)?.is_none());
        assert!(db.read(head.parent, address(key), water)?.is_some());
        assert_eq!(
            store.read(key)?.unwrap().archive.unwrap().point(initial, 0),
            last
        );
        Ok(())
    }

    #[test]
    fn firmness_and_permanent_loosening_survive_the_store() -> io::Result<()> {
        let site = Site::new(Arc::new(|_: [f64; 2]| {
            let mut c = crate::Column {
                soil: [0., 0.36, 0.24, 0.],
                compaction: 0.3,
                moisture: 0.4,
                ..Default::default()
            };
            c.set_ground(crate::GroundKind::ForestFloor);
            c
        }));
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("firmness");
        let mut store = Store::open(site.clone(), &path, 19, 77, 1)?;
        let key = [2, -3];
        let mut t = Patch::new(key, &site, 0);
        let intact = t.data[0].layer.firmness;
        assert!(
            intact > 600_000.,
            "expected forest-floor firmness, got {intact}"
        );
        // Digging loosens cell 1 permanently; cell 0 remains untouched forest floor.
        t.data[1].cut_soil(0.15, crate::edit::Taken::default());
        let loosened = t.data[1].layer.firmness;
        assert!(
            loosened < intact * 0.45,
            "digging 15 cm should permanently loosen firmness: {intact} -> {loosened}"
        );
        let archive = Archive::exact(&mut t);
        let frame = [(key, archive.difference())].into_iter().collect();
        store.batch(
            vec![(
                key,
                Tile {
                    page: Default::default(),
                    archive: Some(archive),
                    reliefs: Default::default(),
                    fine: None,
                    prints: None,
                },
            )],
            frame,
            None,
        );
        store.flush()?;
        drop(store);

        let reopened = Store::open(site.clone(), &path, 19, 77, 1)?;
        let restored = reopened.read(key)?.expect("stored tile");
        let base = site.tile(key);
        let c0 = restored.archive.as_ref().unwrap().point(base[0], 0);
        let c1 = restored.archive.as_ref().unwrap().point(base[1], 1);
        assert_eq!(c0.layer.firmness.to_bits(), intact.to_bits());
        assert_eq!(c1.layer.firmness.to_bits(), loosened.to_bits());
        Ok(())
    }
}
