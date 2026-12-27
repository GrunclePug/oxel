//! Step eight has four actual columns, the first four entries of the
//! Morton prefix. A separate balance accounts for matter between them.
//! No ground cell or material sample is stored a second time.
use super::*;
use oxel_chunks::Band;
use std::sync::OnceLock;

pub(super) const BAND: Band = Band {
    quantity: 0,
    step: 8,
};
const WIDTH: i128 = BAND.step as i128;
const AREA: f64 = CELL * CELL * (WIDTH * WIDTH) as f64;

pub(super) struct Far {
    // Signed displacement of the surface in metres, by quarter tile.
    rise: [f64; 4],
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
    fn measure(base: &[GroundCell], cells: &[GroundCell]) -> [Self; 4] {
        let mut sums = [Self::default(); 4];
        let area = CELL * CELL;
        for (i, (c, was)) in cells.iter().zip(base).enumerate() {
            let sum = &mut sums[quarter(i)];
            sum.surface_change += (c.env.water.bed - was.env.water.bed) * area;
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
}

impl Header {
    pub(super) fn measure(base: &[GroundCell], a: &Archive) -> Self {
        let e = a.exact.as_ref().expect("exact retirement");
        Self {
            stamp: a.stamp,
            sky: a.sky.clone(),
            amounts: e.difference,
            has_snow: a.has_snow,
            volumes: Volume::measure(base, &e.data),
        }
    }

    pub(super) fn take(bands: &mut bands::Bands) -> io::Result<Self> {
        let bytes = bands
            .remove(&BAND)
            .ok_or_else(|| invalid("missing ground balance"))?;
        let mut input = bytes.as_slice();
        let header: Self = crate::checkpoint::take(&mut input)?;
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
            || self.volumes != Volume::measure(base, &exact.data)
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
        for (v, c) in self.volumes.into_iter().zip(&mut cells) {
            v.apply(c);
        }
        Far {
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
    pub(super) fn reduce(base: &[GroundCell], a: &Archive) -> Self {
        Header::measure(base, a).sample(a)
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
            Far::reduce(&self.writer.site.tile(key), &tile.archive)
        })
    }

    pub(super) fn distant(&self, key: Key) -> Option<Arc<Archive>> {
        let page = self.far.get(key)?;
        Some(self.overview(key, page).land.clone())
    }
}

fn displacement(base: &[GroundCell], now: impl Fn(usize) -> GroundCell) -> [f64; 4] {
    let mut rise = [0.; 4];
    for (i, was) in base.iter().enumerate() {
        rise[quarter(i)] += (now(i).env.water.bed - was.env.water.bed) / (WIDTH * WIDTH) as f64;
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
                centre = self.full(c).env.water.bed - self.site.initial(c).env.water.bed;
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
                        displacement(&self.site.tile(t.key), |i| t.fine(i))
                    }),
                );
            }
        }
        *height += area / (2 * half).pow(2) as f64 - centre;
    }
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
        archive: Archive::exact(&mut patch),
        page: Default::default(),
        reliefs: Default::default(),
        fine: None,
    };
    let mut all = bands::encode(&site, key, &tile)?;
    let mut damaged = all.clone();
    let mut header = Header::measure(&site.tile(key), &tile.archive);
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
