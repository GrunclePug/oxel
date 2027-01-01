//! Step eight has four actual columns, the first four entries of the
//! Morton prefix. A separate balance accounts for matter between them.
//! No ground cell or material sample is stored a second time.
use super::*;
use oxel_chunks::Band;
use std::sync::OnceLock;

// The header excludes the stocks now carried by the vehicle. Give each
// incompatible header its own quantity so the slot probe sees the change
// before it opens any tile. V1 shared quantity 0 with the fine metadata.
pub(super) const BAND: Band = Band {
    quantity: 0x4700 + crate::GROUND_ROW_VERSION,
    step: 8,
};
const WIDTH: i128 = BAND.step as i128;
/// What bodies displaced in each quarter, m³, written wherever water stands. A wet record
/// without it is an older one, and does not say whether a wall stood there. The same quantity
/// at another step, for another quantity would put every older world aside.
pub(super) const HELD: Band = Band {
    quantity: BAND.quantity,
    step: 16,
};
const AREA: f64 = CELL * CELL * (WIDTH * WIDTH) as f64;

pub(super) struct Far {
    // Signed displacement of the surface in metres, by quarter tile.
    rise: [f64; 4],
    // Water levels on the generated beds, before the mean change.
    // Derived only for a wet query. No fine columns or disk reads retained.
    levels: OnceLock<[f64; 4]>,
    // Mean depth in metres that bodies displaced in each quarter when the tile was written.
    held: [f64; 4],
    /// Whether anything displaced water in it, or may have done.
    pub(super) stands: bool,
    pub(super) land: Arc<Archive>,
}

// Cubic metres. The solver divides by the actual footprint, so e.g.
// one wet column between four dry sample points cannot vanish on a miss.
#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Volume {
    surface_change: f64,
    minerals: [f64; 4],
    water: f64,
    cargo: [f64; 16],
    pore: f64,
    snow: f64,
    ice: f64,
    liquid: f64,
}

impl Volume {
    fn measure(bed: impl Fn(usize) -> f64, cells: &[GroundCell]) -> [Self; 4] {
        let mut sums = [Self::default(); 4];
        let area = CELL * CELL;
        for (i, c) in cells.iter().enumerate() {
            let sum = &mut sums[quarter(i)];
            sum.surface_change += (c.env.water.bed - bed(i)) * area;
            for (v, depth) in sum.minerals.iter_mut().zip(c.layer.soil) {
                *v += depth * area;
            }
            for (v, depth) in sum.cargo.iter_mut().zip(c.env.water.cargo) {
                *v += depth * area;
            }
            sum.water += c.env.water.depth * area;
            sum.pore += c.env.pore_water * area;
            sum.snow += c.env.snow_depth * area;
            sum.ice += c.env.snow_swe * area;
            sum.liquid += c.env.snow_liquid * area;
        }
        sums
    }

    fn apply(self, c: &mut GroundCell) {
        c.layer.soil = self.minerals.map(|v| v / AREA);
        c.env.water.cargo = self.cargo.map(|v| v / AREA);
        c.env.water.depth = self.water / AREA;
        // The four columns are samples, and one that stands in a wall says nothing about the
        // rest of its quarter. Beside the mean of the water it would be a heap of metres.
        // `Far::fill` spreads the mean of what was displaced.
        (c.env.displacement, c.env.previous_displacement) = (0., 0.);
        c.env.displacement_level_m = None;
        c.env.pore_water = self.pore / AREA;
        c.env.soak = c.env.soak.min(c.env.pore_water);
        c.env.snow_depth = self.snow / AREA;
        c.env.snow_swe = self.ice / AREA;
        c.env.snow_liquid = self.liquid / AREA;
        c.sync();
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Header {
    pub(super) stamp: u64,
    pub(super) sky: Option<Box<Kept>>,
    pub(super) amounts: crate::Inventory,
    has_snow: bool,
    volumes: [Volume; 4],
    // Has a band of its own.
    #[serde(skip)]
    held: [f64; 4],
    #[serde(skip)]
    tells: bool,
}

fn held(cells: &[GroundCell]) -> [f64; 4] {
    let mut sums = [0.; 4];
    for (i, c) in cells.iter().enumerate() {
        sums[quarter(i)] += c.env.displacement * CELL * CELL;
    }
    sums
}

impl Header {
    pub(super) fn measure(bed: impl Fn(usize) -> f64, a: &Archive) -> Self {
        let e = a.exact.as_ref().expect("exact retirement");
        Self {
            stamp: a.stamp,
            sky: a.sky.clone(),
            amounts: e.difference,
            has_snow: a.has_snow,
            volumes: Volume::measure(bed, &e.data),
            held: held(&e.data),
            tells: true,
        }
    }

    pub(super) fn insert(&self, bands: &mut bands::Bands) -> io::Result<()> {
        bands.insert(BAND, postcard::to_allocvec(self).map_err(invalid)?);
        if self.held != [0.; 4] || self.pools() {
            let bytes = self.held.iter().flat_map(|v| v.to_le_bytes()).collect();
            bands.insert(HELD, bytes);
        }
        Ok(())
    }

    fn pools(&self) -> bool {
        let mut volumes = self.volumes.iter();
        volumes.any(|v| v.water / AREA > crate::dynamics::STRIKES)
    }

    pub(super) fn take(bands: &mut bands::Bands) -> io::Result<Self> {
        let bytes = bands
            .remove(&BAND)
            .ok_or_else(|| invalid("missing ground balance"))?;
        let mut input = bytes.as_slice();
        let mut header: Self = crate::checkpoint::take(&mut input)?;
        if let Some(bytes) = bands.remove(&HELD) {
            header.tells = true;
            let (words, rest) = bytes.as_chunks::<8>();
            header.held = <[[u8; 8]; 4]>::try_from(words)
                .ok()
                .filter(|_| rest.is_empty())
                .map(|words| words.map(f64::from_le_bytes))
                .filter(|held| held.iter().all(|v| v.is_finite() && *v >= 0.))
                .ok_or_else(|| invalid("invalid displaced water"))?;
        }
        if !input.is_empty() || header.volumes.iter().any(|v| !v.surface_change.is_finite()) {
            return Err(invalid("invalid ground balance"));
        }
        balance::verify(bands, &header.amounts)?;
        Ok(header)
    }

    pub(super) fn check(&self, base: &[GroundCell], a: &Archive) -> io::Result<()> {
        let exact = a.exact.as_ref().expect("decoded exact ground");
        if self.has_snow != a.has_snow
            || self.amounts != exact.difference
            || self.volumes != Volume::measure(|i| base[i].env.water.bed, &exact.data)
            || self.tells && self.held != held(&exact.data)
        {
            return Err(invalid(
                "ground tile amounts disagree with regenerated site",
            ));
        }
        Ok(())
    }

    pub(super) fn sample(&self, a: &Archive) -> Far {
        let e = a.exact.as_ref().expect("exact retirement");
        self.apply([0, 8, 8 * SIDE, 8 * SIDE + 8].map(|i| e.data[i]))
    }

    fn apply(&self, mut cells: [GroundCell; 4]) -> Far {
        let stands = self.held != [0.; 4]
            || cells.iter().any(|c| c.env.displacement > 0.)
            || !self.tells && self.pools();
        for (v, c) in self.volumes.into_iter().zip(&mut cells) {
            v.apply(c);
        }
        Far {
            levels: OnceLock::new(),
            held: self.held.map(|v| v / AREA),
            stands,
            rise: self.volumes.map(|v| v.surface_change / AREA),
            land: Archive::from_columns(
                crate::archive::Exact {
                    data: cells.to_vec().into(),
                    rubble: Rubble::new(0),
                    difference: self.amounts,
                },
                self.has_snow,
                self.stamp,
                self.sky.clone(),
            ),
        }
    }
}

impl Far {
    /// A sleeping pool covers the low end of a sloping quarter. Spreading
    /// its mean depth up the bank makes the shoreline jump on reactivation.
    /// Use the same volume inversion as a live wide cell. The stored change
    /// in bed height is uniform over each quarter, so it shifts both levels.
    fn fill(&self, q: usize, bed: f64, cell: &mut GroundCell, level: impl FnOnce() -> f64) {
        // The stocks are means over the quarter. The rock below them
        // may be much higher at the sampled corner than under the sand.
        // Keep the generated profile plus the measured change on dry
        // ground too, without changing any stock.
        cell.layer.bed += bed + self.rise[q] - cell.env.water.bed;
        cell.sync();
        let water = &mut cell.env.water;
        let all = water.depth + self.held[q];
        // A residual film stays in the hollows of the bed. Pooling
        // it all on the lowest row would invent a ridge at each seam.
        if all <= crate::dynamics::STRIKES {
            if self.held[q] > 0. {
                cell.env.displacement = self.held[q];
                cell.env.displacement_level_m = Some(cell.env.head());
            }
            return;
        }
        let level = level();
        let deep = (level - bed).max(0.);
        // Which cells the bodies stood in only the whole record knows. Until that is here
        // each has its share of them, so that the surface is level and no water is made up.
        let part = self.held[q] / all;
        let depth = deep * (1. - part);
        if water.depth > 0. {
            water.cargo = water.cargo.map(|v| v * (depth / water.depth));
        }
        water.depth = depth;
        cell.env.displacement = deep * part;
        // The level counts from the bed as it was made, and the bed may have settled since.
        let level = level + self.rise[q];
        cell.env.displacement_level_m = (cell.env.displacement > 0.).then_some(level);
    }

    fn pools(&self) -> bool {
        let cells = &self.land.exact.as_ref().expect("four columns").data;
        (cells.iter().zip(self.held))
            .any(|(c, held)| c.env.water.depth + held > crate::dynamics::STRIKES)
    }

    fn levels(&self, base: &[GroundCell]) -> [f64; 4] {
        use oxel_hydro::Relief;
        let floor = |i: usize| base[i].env.water.bed;
        let origin = floor(0);
        let zero = |_| 0.;
        let two = Relief::reduce(SIDE / 2, |i| floor(i) - origin, zero, None);
        let four = Relief::reduce(SIDE / 4, zero, zero, Some(&two));
        let eight = Relief::reduce(SIDE / 8, zero, zero, Some(&four));
        let cells = &self.land.exact.as_ref().expect("four columns").data;
        std::array::from_fn(|i| origin + eight.level(i, cells[i].env.water.depth + self.held[i]))
    }

    /// The temporary solver sheet and the edits against it must start
    /// with the same shoreline as a query while the tile slept.
    pub(super) fn preview(&self, site: &Site, key: Key) -> Arc<Archive> {
        self.preview_with_base(site, key).0
    }

    pub(super) fn preview_with_base(
        &self,
        site: &Site,
        key: Key,
    ) -> (Arc<Archive>, Vec<GroundCell>) {
        let coarse = self.land.exact.as_ref().expect("four columns");
        let base = site.tile(key);
        let mut data = base.clone();
        let levels = (self.pools()).then(|| self.levels.get_or_init(|| self.levels(&data)));
        for (i, cell) in data.iter_mut().enumerate() {
            let bed = cell.env.water.bed;
            let q = quarter(i);
            *cell = coarse.data[q];
            self.fill(q, bed, cell, || levels.expect("a pool has a level")[q]);
        }
        (
            Archive::from_columns(
                crate::archive::Exact {
                    data: data.into(),
                    rubble: Rubble::new(SIDE * SIDE),
                    difference: coarse.difference,
                },
                self.land.has_snow,
                self.land.stamp,
                self.land.sky.clone(),
            ),
            base,
        )
    }

    pub(super) fn reduce(base: &[GroundCell], a: &Archive) -> Self {
        Header::measure(|i| base[i].env.water.bed, a).sample(a)
    }

    pub(super) fn read(site: &Site, key: Key, mut bands: bands::Bands) -> io::Result<Self> {
        let header = Header::take(&mut bands)?;
        let corner = key.map(|k| k * SIDE as i128);
        let mut cells = [[0, 0], [WIDTH, 0], [0, WIDTH], [WIDTH, WIDTH]]
            .map(|[x, z]| site.initial(add(corner, x, z)));
        bands::decode_prefix(&mut cells, bands)?;
        let far = header.apply(cells);
        if !far
            .land
            .exact
            .as_ref()
            .expect("four cells")
            .data
            .iter()
            .all(GroundCell::is_sound)
        {
            return Err(invalid("invalid ground prefix"));
        }
        Ok(far)
    }
}

pub(crate) fn quarter(i: usize) -> usize {
    (i / SIDE / 8) * 2 + i % SIDE / 8
}

pub(super) type Page = Arc<OnceLock<Far>>;

#[derive(Default)]
pub(super) struct Index(BTreeMap<i128, BTreeMap<i128, Page>>);

impl Index {
    pub(super) fn put(&mut self, [x, z]: Key, page: Page) {
        self.0.entry(x).or_default().insert(z, page);
    }

    pub(super) fn within(&self, [x0, z0]: Key, [x1, z1]: Key) -> impl Iterator<Item = Key> + '_ {
        self.0
            .range(x0..=x1)
            .flat_map(move |(&x, row)| row.range(z0..=z1).map(move |(&z, _)| [x, z]))
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = Key> + '_ {
        self.0
            .iter()
            .flat_map(|(&x, row)| row.keys().map(move |&z| [x, z]))
    }

    pub(super) fn get(&self, [x, z]: Key) -> Option<&Page> {
        self.0.get(&x)?.get(&z)
    }
}

impl Store {
    // Only a newly retired sheet can lack a published overview. It is
    // still in pending, so the picture never has to open its disk row.
    pub(super) fn overview<'a>(&self, key: Key, page: &'a Page) -> &'a Far {
        if let Some(far) = page.get() {
            return far;
        }
        let pending = self.staged.get(&key).cloned().or_else(|| {
            self.writer
                .state
                .lock()
                .expect("store lock")
                .pending
                .get(&key)
                .cloned()
        });
        page.get_or_init(|| {
            let tile = pending.expect("writer publishes the overview before releasing the sheet");
            Far::reduce(
                &self.writer.site.tile(key),
                tile.archive.as_ref().expect("a stored quarter"),
            )
        })
    }

    pub(in crate::atlas) fn surface(&self, c: Key, bed: f64, cell: &mut GroundCell) {
        let key = tile(c);
        let page = self.far.get(key).expect("a stored quarter has a page");
        let far = self.overview(key, page);
        let q = quarter(local(c));
        far.fill(q, bed, cell, || {
            far.levels
                .get_or_init(|| far.levels(&self.writer.site.tile(key)))[q]
        });
    }

    pub(super) fn distant(&self, key: Key) -> Option<Arc<Archive>> {
        let page = self.far.get(key)?;
        Some(self.overview(key, page).land.clone())
    }
}

fn displacement(base: &[f64; SIDE * SIDE], t: &Patch) -> [f64; 4] {
    // Reduction order matters. Visit each family once, then add its
    // heights across the rows in the same order as a full tile.
    let mut beds = [0.; SIDE * SIDE];
    if t.level > 0 {
        for (i, cell) in t.data.iter().enumerate() {
            Residual::beds(i, cell, t.kept(), &t.shapes, &mut beds);
        }
    }
    let mut rise = [0.; 4];
    for (i, &was) in base.iter().enumerate() {
        let bed = if t.level == 0 {
            t.data[i].env.water.bed
        } else {
            beds[i]
        };
        rise[quarter(i)] += (bed - was) / (WIDTH * WIDTH) as f64;
    }
    rise
}

// Built once per picture, shared by all its readers. A second player
// may still be digging in a square that is distant for the first one.
type Row = BTreeMap<i128, OnceLock<[f64; 4]>>;
#[derive(Default)]
pub(crate) struct Active(OnceLock<BTreeMap<i128, Row>>);

impl Atlas {
    /// Integrate the displacement over the square of a mesh vertex. The
    /// generator still supplies its height at the centre. At the seam each
    /// neighbour contributes just the fraction that belongs to the square.
    pub(crate) fn distant_height(&self, active: &Active, c: Key, level: usize, height: &mut f64) {
        if level < 4 {
            return;
        }
        let Some(store) = &self.store else {
            return;
        };
        let live = active.0.get_or_init(|| {
            let mut index = BTreeMap::new();
            for t in self.patches.iter().filter(|t| t.altered) {
                let [x, z] = t.key;
                index
                    .entry(x)
                    .or_insert_with(BTreeMap::new)
                    .insert(z, OnceLock::new());
            }
            index
        });
        let half = 1_i128 << (level - 1);
        let [x0, z0] = c.map(|v| v - half);
        let [x1, z1] = c.map(|v| v + half);
        let mut area = 0.;
        let mut centre = 0.;
        let mut include = |[x, z]: Key, rise: &[f64; 4]| {
            if [x, z] == tile(c) {
                let original = self
                    .ids
                    .get(&[x, z])
                    .and_then(|&i| self.patches[i].original.get(&self.site, [x, z]))
                    .map_or_else(|| self.site.initial(c).env.water.bed, |beds| beds[local(c)]);
                centre = self.full(c).env.water.bed - original;
            }
            let overlap = |a: i128, b: i128, p: i128| (b.min(p + WIDTH) - a.max(p)).max(0);
            for q in 0..4 {
                let dx = overlap(x0, x1, x * 16 + (q % 2) * WIDTH);
                let dz = overlap(z0, z1, z * 16 + (q / 2) * WIDTH);
                area += (dx * dz) as f64 * rise[q as usize];
            }
        };
        let xs = (x0 >> 4)..=((x1 - 1) >> 4);
        let zs = (z0 >> 4)..=((z1 - 1) >> 4);
        for (&x, row) in store.far.0.range(xs.clone()) {
            for (&z, page) in row.range(zs.clone()) {
                if !self.ids.contains_key(&[x, z]) {
                    include([x, z], &store.overview([x, z], page).rise);
                }
            }
        }
        for (&x, row) in live.range(xs) {
            for (&z, rise) in row.range(zs.clone()) {
                include(
                    [x, z],
                    rise.get_or_init(|| {
                        let t = &self.patches[self.ids[&[x, z]]];
                        let generated;
                        let beds = if let Some(kept) = t.original.get(&self.site, t.key) {
                            kept
                        } else {
                            generated = crate::site::beds::heights(&self.site.tile(t.key));
                            &generated
                        };
                        displacement(beds, t)
                    }),
                );
            }
        }
        *height += area / (2 * half).pow(2) as f64 - centre;
    }
}

#[test]
fn a_distant_square_reads_each_family_once() -> io::Result<()> {
    use crate::ground::GROUP_READS;
    for water_only in [true, false] {
        let mut world = crate::Domain::new_empty(|[x, z]: [f64; 2]| crate::Column {
            height: (0.7 * x - z).sin(),
            soil: [0.1, 0.2, 0.14, 0.03],
            compaction: 0.4,
            water_level: Some(0.4),
            snow_depth: 0.15,
            ..Default::default()
        });
        let dir = tempfile::tempdir()?;
        world.open_store(dir.path().join("rise"), 7, 42, 1)?;
        let map = &mut world.bed.map;
        let key = [-47, 20];
        let slot = map.ensure(key, 0);
        let original = crate::site::beds::heights(&map.site.tile(key));
        let centre = key.map(|x| 16 * x + WIDTH);
        for level in [0, 1, 2, 3, 1, 3] {
            map.serial += 1;
            let patch = &mut map.patches[slot];
            patch.adapt(level);
            for (i, cell) in patch.data.iter_mut().enumerate() {
                if !water_only {
                    cell.layer.soil[i % 4] += 0.002;
                    cell.layer.compaction *= 0.93;
                    cell.env.snow_swe *= 0.9;
                    cell.env.snow_depth *= 0.87;
                }
                cell.env.water.depth += 0.01;
                cell.env.water.vx += 0.05;
                cell.sync();
            }
            patch.touch(map.serial);
            // The solver reads one column at a time, from left to right.
            let mut expected = [0.; 4];
            for (i, &bed) in original.iter().enumerate() {
                expected[quarter(i)] += (patch.fine(i).env.water.bed - bed) / 64.;
            }
            let mut shown = patch.fine(local(centre)).env.water.bed;
            let area = expected.into_iter().fold(0., |s, d| s + d * 64.);
            let wanted = shown + (area / 256. - (shown - original[local(centre)]));
            GROUP_READS.set(0);
            map.distant_height(&Active::default(), centre, 4, &mut shown);
            assert_eq!(
                shown.to_bits(),
                wanted.to_bits(),
                "water_only={water_only} level={level}"
            );
            let families: usize = if water_only {
                0
            } else {
                (1..=level).map(|l| (SIDE >> l).pow(2)).sum()
            };
            // A separate reading of the centre can descend one more path.
            let read = GROUP_READS.get();
            assert!(
                read <= families + level,
                "water_only={water_only}: {read} groups for {families} families at level {level}"
            );
        }
        // A water-only coarse edit on top of a lower-level solid edit must
        // keep exact beds without expanding unchanged solid families.
        if !water_only {
            map.serial += 1;
            let patch = &mut map.patches[slot];
            patch.adapt(0);
            patch.adapt(1);
            patch.data[0].layer.soil[0] += 0.003;
            patch.data[0].sync();
            patch.adapt(3);
            for cell in patch.data.iter_mut() {
                cell.env.water.depth += 0.02;
            }
            patch.touch(map.serial);
            let mut expected = [0.; 4];
            for (i, &bed) in original.iter().enumerate() {
                expected[quarter(i)] += (patch.fine(i).env.water.bed - bed) / 64.;
            }
            let mut shown = patch.fine(local(centre)).env.water.bed;
            let area = expected.into_iter().fold(0., |s, d| s + d * 64.);
            let wanted = shown + (area / 256. - (shown - original[local(centre)]));
            GROUP_READS.set(0);
            map.distant_height(&Active::default(), centre, 4, &mut shown);
            assert_eq!(shown.to_bits(), wanted.to_bits(), "mixed level 1->3");
            assert!(
                (1..=4).contains(&GROUP_READS.get()),
                "mixed level 1->3 read {} groups",
                GROUP_READS.get()
            );
        }
    }
    Ok(())
}

#[test]
fn a_late_open_over_the_bed_budget_matches_uncached_ground() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut w = crate::Domain::new_empty(|[x, z]: [f64; 2]| crate::Column {
        height: 0.03 * x - 0.05 * z,
        ..Default::default()
    });
    let map = &mut w.bed.map;
    for x in -32..32 {
        for z in -17..17 {
            let slot = map.ensure([x, z], 0);
            let t = &mut map.patches[slot];
            t.data[136].layer.bed += (2 * x + z) as f64 * 0.001;
            t.data[136].sync();
            t.touch(map.serial);
        }
    }
    w.open_store(dir.path().join("wide"), 7, 42, 1)?;
    let map = &mut w.bed.map;
    let read = |map: &Atlas| {
        let active = Active::default();
        // One square across all 2,176 tiles, then centres at opposite ends.
        [([0, 0], 11), ([-504, -264], 4), ([504, 264], 4)].map(|(c, level)| {
            let mut height = map.full(c).env.water.bed;
            map.distant_height(&active, c, level, &mut height);
            height
        })
    };
    let mixed = read(map);
    let kept = map
        .patches
        .iter()
        .filter(|t| t.altered && t.original.get(&map.site, t.key).is_some())
        .count();
    assert_eq!(kept, 2048);
    map.site.beds = None;
    for t in &mut map.patches {
        t.original = Default::default();
    }
    assert_eq!(read(map), mixed);
    Ok(())
}

#[test]
fn distant_cuts_keep_the_settled_bed_across_restriction_and_a_late_open() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut w = crate::Domain::new_empty(|[x, z]: [f64; 2]| crate::Column {
        height: (x * 2.).sin() + (z * 1.1).cos(),
        soil: [0., 0.3, 0., 0.],
        snow_depth: 0.12,
        water_level: Some(0.3),
        ..Default::default()
    });
    let key = [-23, 32];
    let slot = w.bed.map.ensure(key, 0);
    let expected = crate::site::beds::heights(&w.bed.map.site.tile(key));
    w.open_store(dir.path().join("late"), 7, 42, 1)?;
    let map = &mut w.bed.map;
    let t = &mut map.patches[slot];
    assert_eq!(t.key, key);
    t.data[136].layer.bed -= 0.25;
    t.data[136].sync();
    t.touch(map.serial);
    let c = t.point(136).cell;
    t.adapt(2);
    assert_eq!(t.original.get(&map.site, key).unwrap(), &expected);
    let read = |map: &Atlas| {
        let mut height = map.full(c).env.water.bed;
        map.distant_height(&Active::default(), c, 4, &mut height);
        height
    };
    let kept = read(map);
    // The uncached path is also the reference when the budget is full.
    map.patches[slot].original = Default::default();
    map.site.beds = None;
    assert_eq!(read(map), kept);
    Ok(())
}

#[test]
fn distant_physics_reads_real_samples_and_accounts_for_off_grid_stock() -> io::Result<()> {
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column::default()));
    let key = [-5, 12];
    let mut patch = Patch::new(key, &site, 0);
    for (q, i) in [0, 8, 128, 136].into_iter().enumerate() {
        patch.data[i].layer.rut = (q + 1) as f64 / 1024.;
        patch.data[i + 1].layer.rut = 0.125;
        patch.data[i + 1].env.water.depth = 0.5;
        patch.data[i + 1].env.water.cargo[5] = 0.0625;
        patch.data[i + 1].layer.soil[2] = 0.25;
        patch.data[i + 1].sync();
    }
    let tile = Tile {
        archive: Some(Archive::exact(&mut patch)),
        page: Default::default(),
        reliefs: Default::default(),
        fine: None,
        prints: None,
    };
    let base = site.tile(key);
    let mut all = bands::encode(&bands::Original::new(&base), &tile)?;
    let mut damaged = all.clone();
    let mut header = Header::measure(|i| base[i].env.water.bed, tile.archive.as_ref().unwrap());
    header.volumes[0].water += 1.;
    damaged.insert(BAND, postcard::to_allocvec(&header).unwrap());
    assert!(bands::decode(&site, key, damaged).is_err());
    all.retain(|b, _| b.step >= 8);
    let distant = Far::read(&site, key, all)?;
    let resident = tile.page.get().unwrap();
    assert_eq!(distant.rise, resident.rise);
    for (q, i) in [0, 8, 128, 136].into_iter().enumerate() {
        let c = distant.land.point(GroundCell::default(), i);
        assert_eq!(c, resident.land.point(GroundCell::default(), i));
        assert_eq!(c.layer.rut, patch.data[i].layer.rut);
        assert_eq!(c.env.water.depth, 0.5 / 64.);
        assert_eq!(c.env.water.cargo[5], 0.0625 / 64.);
        assert_eq!(c.layer.soil[2], 0.25 / 64.);
        assert!(distant.rise[q] > 0.);
    }
    Ok(())
}

#[test]
fn a_dry_beach_keeps_its_profile_when_the_rock_under_it_changes() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("beach");
    let site = Site::new(Arc::new(|[x, z]: [f64; 2]| crate::Column {
        height: 1. + 0.05 * z,
        // The coarse column is a rock outcrop in a deep bed of sand.
        soil: [0., if x < CELL { 0.1 } else { 2.5 }, 0., 0.],
        ..Default::default()
    }));
    let key = [0, 0];
    let mut tile = Patch::new(key, &site, 0);
    for cell in &mut tile.data {
        cell.layer.bed += 0.025;
        cell.sync();
    }
    let open = || Store::open(site.clone(), &path, 7, 42, 1);
    let mut map = Atlas::new(site.clone());
    map.store = Some(open()?);
    map.sleep_tiles(vec![(key, Archive::exact(&mut tile))], false);
    map.flush()?;
    drop(map);
    let mut map = Atlas::new(site.clone());
    map.store = Some(open()?);
    let writer = map.store.as_ref().unwrap().writer.clone();
    let gate = writer.disk.lock().unwrap();
    let check = |map: &Atlas| {
        let mut sand = 0.;
        for (i, c) in tile.data.iter().enumerate() {
            let p = tile.point(i).cell;
            let got = map.full(p);
            sand += got.layer.soil[1];
            let error = got.env.water.bed - c.env.water.bed;
            assert!(error.abs() < 1e-10, "{p:?} rose by {error} m");
        }
        let exact: f64 = tile.data.iter().map(|c| c.layer.soil[1]).sum();
        assert!((sand - exact).abs() < 1e-9);
    };
    check(&map);
    map.ensure(key, 0);
    check(&map);
    drop(gate);
    map.flush()?;
    check(&map);
    Ok(())
}
