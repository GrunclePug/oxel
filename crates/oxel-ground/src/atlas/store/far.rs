//! Step eight has four actual columns, the first four entries of the
//! Morton prefix. A separate balance accounts for matter between them.
//! No ground cell or material sample is stored a second time.
use super::*;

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

pub(in crate::atlas) struct Far {
    // Signed displacement of the surface in metres, by quarter tile.
    pub(super) rise: [f64; 4],
    // Water levels on the generated beds, before the mean change.
    // Derived only for a wet query. No fine columns or disk reads retained.
    levels: OnceLock<[f64; 4]>,
    // Mean depth in metres that bodies displaced in each quarter when the tile was written.
    held: [f64; 4],
    /// Whether anything displaced water in it, or may have done.
    pub(super) stands: bool,
    pub(super) land: Arc<Archive>,
}

/// Cubic metres in a quarter: how much its surface rose, its four kinds of soil, water, what
/// that carries, pore water, and the depth, ice and water of its snow. The solver divides by the
/// actual footprint, so that one wet column between four dry samples cannot vanish on a miss.
type Volume = [f64; 26];
pub(super) const WATER: usize = 5;

fn volumes(bed: impl Fn(usize) -> f64, cells: &[GroundCell]) -> [Volume; 4] {
    let mut sums = [[0.; 26]; 4];
    for (i, c) in cells.iter().enumerate() {
        let e = &c.env;
        let lanes = [e.water.bed - bed(i)].into_iter().chain(c.layer.soil);
        let lanes = lanes.chain([e.water.depth]).chain(e.water.cargo);
        let snow = [e.snow_depth, e.snow_swe, e.snow_liquid];
        let lanes = lanes.chain([e.pore_water]).chain(snow);
        for (sum, depth) in sums[quarter(i)].iter_mut().zip(lanes) {
            *sum += depth * (CELL * CELL);
        }
    }
    sums
}

fn spread(volume: Volume, c: &mut GroundCell) {
    let e = &mut c.env;
    // The four columns are samples, and one that stands in a wall says nothing about the
    // rest of its quarter. Beside the mean of the water it would be a heap of metres.
    // `Far::fill` spreads the mean of what was displaced.
    (e.displacement, e.previous_displacement) = (0., 0.);
    e.displacement_level_m = None;
    let wet = [&mut e.water.depth].into_iter().chain(&mut e.water.cargo);
    let snow = [&mut e.snow_depth, &mut e.snow_swe, &mut e.snow_liquid];
    let lanes = c.layer.soil.iter_mut().chain(wet);
    let lanes = lanes.chain([&mut e.pore_water]).chain(snow);
    for (lane, v) in lanes.zip(&volume[1..]) {
        *lane = v / AREA;
    }
    e.soak = e.soak.min(e.pore_water);
    c.sync();
}

fn held(cells: &[GroundCell]) -> [f64; 4] {
    let mut sums = [0.; 4];
    for (i, c) in cells.iter().enumerate() {
        sums[quarter(i)] += c.env.displacement * CELL * CELL;
    }
    sums
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Header {
    pub(super) stamp: u64,
    pub(super) sky: Option<Box<Kept>>,
    amounts: crate::Inventory,
    has_snow: bool,
    pub(super) volumes: [Volume; 4],
    // Has a band of its own, which older records lack.
    #[serde(skip)]
    held: Option<[f64; 4]>,
}

impl Header {
    pub(super) fn measure(bed: impl Fn(usize) -> f64, a: &Archive) -> Self {
        let e = a.sheet();
        Self {
            stamp: a.stamp,
            sky: a.sky.clone(),
            amounts: e.difference,
            has_snow: a.has_snow,
            volumes: volumes(bed, &e.data),
            held: Some(held(&e.data)),
        }
    }

    pub(super) fn insert(&self, bands: &mut bands::Bands) -> io::Result<()> {
        bands.insert(BAND, postcard::to_allocvec(self).map_err(invalid)?);
        if let Some(held) = self.held.filter(|held| *held != [0.; 4] || self.pools()) {
            bands.insert(HELD, held.map(f64::to_le_bytes).concat());
        }
        Ok(())
    }

    fn pools(&self) -> bool {
        let mut volumes = self.volumes.iter();
        volumes.any(|v| v[WATER] / AREA > crate::dynamics::STRIKES)
    }

    pub(super) fn take(bands: &mut bands::Bands) -> io::Result<Self> {
        let bytes = bands.remove(&BAND);
        let bytes = bytes.ok_or_else(|| invalid("missing ground balance"))?;
        let mut input = bytes.as_slice();
        let mut header: Self = crate::checkpoint::take(&mut input)?;
        if let Some(bytes) = bands.remove(&HELD) {
            let (words, rest) = bytes.as_chunks::<8>();
            let held = <[_; 4]>::try_from(words).map(|words| words.map(f64::from_le_bytes));
            let sound = |held: &[f64; 4]| held.iter().all(|v| v.is_finite() && *v >= 0.);
            header.held = held.ok().filter(|held| rest.is_empty() && sound(held));
            if header.held.is_none() {
                return Err(invalid("invalid displaced water"));
            }
        }
        if !input.is_empty() || header.volumes.iter().any(|[rise, ..]| !rise.is_finite()) {
            return Err(invalid("invalid ground balance"));
        }
        balance::verify(bands, &header.amounts)?;
        Ok(header)
    }

    pub(super) fn check(&self, base: &[GroundCell], a: &Archive) -> io::Result<()> {
        let now = Self::measure(|i| base[i].env.water.bed, a);
        if self.has_snow != now.has_snow
            || self.amounts != now.amounts
            || self.volumes != now.volumes
            || self.held.is_some() && self.held != now.held
        {
            return Err(invalid(
                "ground tile amounts disagree with regenerated site",
            ));
        }
        Ok(())
    }

    pub(super) fn sample(&self, a: &Archive) -> Far {
        let data = &a.sheet().data;
        self.apply([0, 8, 8 * SIDE, 8 * SIDE + 8].map(|i| data[i]))
    }

    fn apply(&self, mut cells: [GroundCell; 4]) -> Far {
        let held = self.held.unwrap_or_default();
        let stands = held != [0.; 4]
            || cells.iter().any(|c| c.env.displacement > 0.)
            || self.held.is_none() && self.pools();
        for (v, c) in self.volumes.into_iter().zip(&mut cells) {
            spread(v, c);
        }
        let exact = crate::archive::Exact {
            data: cells.to_vec().into(),
            rubble: Rubble::new(0),
            difference: self.amounts,
        };
        Far {
            levels: OnceLock::new(),
            held: held.map(|v| v / AREA),
            stands,
            rise: self.volumes.map(|[rise, ..]| rise / AREA),
            land: Archive::from_columns(exact, self.has_snow, self.stamp, self.sky.clone()),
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

    fn levels(&self, base: &[GroundCell]) -> &[f64; 4] {
        use oxel_hydro::Relief;
        self.levels.get_or_init(|| {
            let origin = base[0].env.water.bed;
            let floor = |i: usize| base[i].env.water.bed - origin;
            let zero = |_| 0.;
            let two = Relief::reduce(SIDE / 2, floor, zero, None);
            let four = Relief::reduce(SIDE / 4, zero, zero, Some(&two));
            let eight = Relief::reduce(SIDE / 8, zero, zero, Some(&four));
            let cells = &self.land.sheet().data;
            let depth = |i: usize| cells[i].env.water.depth + self.held[i];
            std::array::from_fn(|i| origin + eight.level(i, depth(i)))
        })
    }

    /// The temporary solver sheet and the edits against it must start
    /// with the same shoreline as a query while the tile slept.
    /// Comes with the ground as it was made.
    pub(super) fn preview(&self, site: &Site, key: Key) -> (Arc<Archive>, Vec<GroundCell>) {
        let coarse = self.land.sheet();
        let base = site.tile(key);
        let fill = |(i, made): (usize, &GroundCell)| {
            let q = quarter(i);
            let mut cell = coarse.data[q];
            self.fill(q, made.env.water.bed, &mut cell, || self.levels(&base)[q]);
            cell
        };
        let data: Vec<_> = base.iter().enumerate().map(fill).collect();
        let exact = crate::archive::Exact {
            data: data.into(),
            rubble: Rubble::new(SIDE * SIDE),
            difference: coarse.difference,
        };
        let a = &self.land;
        let sheet = Archive::from_columns(exact, a.has_snow, a.stamp, a.sky.clone());
        (sheet, base)
    }

    pub(super) fn read(site: &Site, key: Key, mut bands: bands::Bands) -> io::Result<Self> {
        let header = Header::take(&mut bands)?;
        let corner = key.map(|k| k * SIDE as i128);
        let mut cells = [[0, 0], [WIDTH, 0], [0, WIDTH], [WIDTH, WIDTH]]
            .map(|[x, z]| site.initial(add(corner, x, z)));
        bands::decode_prefix(&mut cells, bands)?;
        let far = header.apply(cells);
        if !far.land.sheet().data.iter().all(GroundCell::is_sound) {
            return Err(invalid("invalid ground prefix"));
        }
        Ok(far)
    }
}

pub(crate) fn quarter(i: usize) -> usize {
    (i / SIDE / 8) * 2 + i % SIDE / 8
}

pub(in crate::atlas) type Page = Arc<OnceLock<Far>>;

/// Values by tile that can be found in a rectangle, in the order of their places.
pub(super) struct Index<V>(BTreeMap<i128, BTreeMap<i128, V>>);

impl<V> Default for Index<V> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<V> Index<V> {
    pub(super) fn put(&mut self, [x, z]: Key, value: V) {
        self.0.entry(x).or_default().insert(z, value);
    }

    pub(super) fn remove(&mut self, [x, z]: Key) {
        if let Some(row) = self.0.get_mut(&x) {
            row.remove(&z);
        }
    }

    pub(super) fn within(&self, [x0, z0]: Key, [x1, z1]: Key) -> impl Iterator<Item = (Key, &V)> {
        let rows = self.0.range(x0..=x1);
        rows.flat_map(move |(&x, row)| row.range(z0..=z1).map(move |(&z, v)| ([x, z], v)))
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = Key> {
        self.within([i128::MIN; 2], [i128::MAX; 2]).map(|(k, _)| k)
    }

    pub(super) fn get(&self, [x, z]: Key) -> Option<&V> {
        self.0.get(&x)?.get(&z)
    }
}

impl Store {
    /// Whether a body stood in the water of a tile, or may have done.
    pub(super) fn stands(&self, key: Key) -> bool {
        let page = self.far.get(key).and_then(|page| page.get());
        page.is_some_and(|far| far.stands)
    }

    // Only a newly retired sheet can lack a published overview. It is
    // still in pending, so the picture never has to open its disk row.
    pub(super) fn overview<'a>(&self, key: Key, page: &'a Page) -> &'a Far {
        page.get_or_init(|| {
            let staged = self.staged.tiles.get(&key).cloned();
            let tile = staged.or_else(|| self.writer.state().pending.tiles.get(&key).cloned());
            let tile = tile.expect("the writer publishes an overview before it lets go");
            let archive = tile.archive.as_ref().expect("a stored quarter");
            let base = self.writer.site.tile(key);
            Header::measure(|i| base[i].env.water.bed, archive).sample(archive)
        })
    }

    pub(in crate::atlas) fn surface(&self, c: Key, bed: f64, cell: &mut GroundCell) {
        let key = tile(c);
        let page = self.far.get(key).expect("a stored quarter has a page");
        let far = self.overview(key, page);
        let q = quarter(local(c));
        far.fill(q, bed, cell, || match far.levels.get() {
            Some(levels) => levels[q],
            None => far.levels(&self.writer.site.tile(key))[q],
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
    for (i, cell) in t.data.iter().enumerate() {
        if t.level > 0 {
            Residual::beds(i, cell, t.kept(), &t.shapes, &mut beds);
        } else {
            beds[i] = cell.env.water.bed;
        }
    }
    let mut rise = [0.; 4];
    for (i, (bed, was)) in beds.iter().zip(base).enumerate() {
        rise[quarter(i)] += (bed - was) / (WIDTH * WIDTH) as f64;
    }
    rise
}

// Built once per picture, shared by all its readers. A second player
// may still be digging in a square that is distant for the first one.
#[derive(Default)]
pub(crate) struct Active(OnceLock<Index<OnceLock<[f64; 4]>>>);

impl Atlas {
    /// Integrate the displacement over the square of a mesh vertex. The
    /// generator still supplies its height at the centre. At the seam each
    /// neighbour contributes just the fraction that belongs to the square.
    pub(crate) fn distant_height(&self, active: &Active, c: Key, level: usize, height: &mut f64) {
        let Some(store) = self.store.as_ref().filter(|_| level >= 4) else {
            return;
        };
        let live = active.0.get_or_init(|| {
            let mut index = Index::default();
            for t in self.patches.iter().filter(|t| t.altered) {
                index.put(t.key, OnceLock::new());
            }
            index
        });
        let half = 1_i128 << (level - 1);
        let (low, high) = (c.map(|v| v - half), c.map(|v| v + half));
        let (mut area, mut centre) = (0., 0.);
        let mut include = |key: Key, rise: &[f64; 4]| {
            if key == tile(c) {
                let slot = self.ids.get(&key);
                let original = slot.and_then(|&i| self.patches[i].original.get(&self.site, key));
                let original = original
                    .map_or_else(|| self.site.initial(c).env.water.bed, |beds| beds[local(c)]);
                centre = self.full(c).env.water.bed - original;
            }
            for (q, rise) in (0..).zip(rise) {
                let [dx, dz] = [(0, q % 2), (1, q / 2)].map(|(i, side)| {
                    let from = key[i] * 16 + side * WIDTH;
                    (high[i].min(from + WIDTH) - low[i].max(from)).max(0)
                });
                area += (dx * dz) as f64 * rise;
            }
        };
        let (lo, hi) = (low.map(|v| v >> 4), high.map(|v| (v - 1) >> 4));
        for (key, page) in store.far.within(lo, hi) {
            if !self.ids.contains_key(&key) {
                include(key, &store.overview(key, page).rise);
            }
        }
        for (key, rise) in live.within(lo, hi) {
            let rise = rise.get_or_init(|| {
                let t = &self.patches[self.ids[&key]];
                match t.original.get(&self.site, key) {
                    Some(kept) => displacement(kept, t),
                    None => displacement(&crate::site::beds::heights(&self.site.tile(key)), t),
                }
            });
            include(key, rise);
        }
        *height += area / (2 * half).pow(2) as f64 - centre;
    }
}
