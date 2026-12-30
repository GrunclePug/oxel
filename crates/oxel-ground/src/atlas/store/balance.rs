//! Per-tile stock changes from the generator, in nanolitres. There is one
//! conserved quantity for all water phases together and one per mineral.
//! Suspended sediment already belongs to its mineral. Count it only once.
use super::*;
use oxel_chunks::{Band, Merge, Quantity, Supply};

const SCALE: f64 = 1_000_000_000_000.;
const WATER: u16 = 128;
const LIVE_GROUND: u16 = 1;
const STOCKS: usize = 5;
pub(super) type Amounts = [i64; STOCKS];

pub(super) fn schema() -> impl Iterator<Item = Quantity> {
    (WATER..WATER + STOCKS as u16).map(|id| Quantity {
        id,
        merge: Merge::Add,
    })
}

fn quantities() -> impl Iterator<Item = Band> {
    schema().map(|q| Band {
        quantity: q.id,
        step: 16,
    })
}

pub(super) fn count(a: &crate::Inventory) -> io::Result<Amounts> {
    let [g, s, d, m] = a.minerals_m3;
    let mut out = [0; STOCKS];
    for (dst, value) in out.iter_mut().zip([a.water_equivalent_m3(), g, s, d, m]) {
        let n = (value * SCALE).round();
        if !n.is_finite() || n < i64::MIN as f64 || n >= -(i64::MIN as f64) {
            return Err(invalid("ground amount out of range"));
        }
        *dst = n as i64;
    }
    Ok(out)
}

pub(super) fn insert(bands: &mut bands::Bands, balance: &crate::Inventory) -> io::Result<()> {
    for (band, n) in quantities().zip(count(balance)?) {
        if n != 0 {
            bands.insert(band, n.to_le_bytes().to_vec());
        }
    }
    Ok(())
}

pub(super) fn verify(bands: &mut bands::Bands, balance: &crate::Inventory) -> io::Result<()> {
    for (band, n) in quantities().zip(count(balance)?) {
        let expected = (n != 0).then(|| n.to_le_bytes());
        if bands.remove(&band).as_deref() != expected.as_ref().map(|b| b.as_slice()) {
            return Err(invalid("ground amount does not match its quantities"));
        }
    }
    Ok(())
}

/// What belongs in a root, measured before choosing sheets for the writer.
pub(super) type Frame = KeyMap<crate::Inventory>;

/// Expand only the persisted columns and rubble to level 0 without cloning
/// solver-only patch buffers or mutating the live patch.
fn exact_columns(patch: &Patch) -> (Shared<Vec<GroundCell>>, Rubble) {
    if patch.level == 0 {
        return (patch.data.clone(), patch.rubble.clone());
    }
    let from = patch.level;
    let m = SIDE >> from;
    let pairs = (0..SIDE * SIDE).filter(|_| patch.soil_active).map(|k| {
        let (i, j) = (k % SIDE, k / SIDE);
        [(j >> from) * m + (i >> from), k]
    });
    let mut rubble = patch.rubble.at_level(SIDE * SIDE, pairs);
    rubble.grows_from(
        &patch.rubble,
        (0..SIDE * SIDE).map(|k| {
            let (i, j) = (k % SIDE, k / SIDE);
            [(j >> from) * m + (i >> from), k]
        }),
    );
    let mut data = patch.data.clone();
    let mut level = from;
    while level > 0 {
        let idx = level - 1;
        data = patch.finer[idx]
            .clone()
            .promote(&data, SIDE >> level, &patch.shapes[idx]);
        level -= 1;
    }
    (data, rubble)
}

struct Measured {
    key: Key,
    stocks: crate::Inventory,
    archive: Arc<Archive>,
    reliefs: Shapes,
}

impl Atlas {
    pub(super) fn measure(
        &self,
        live: &[usize],
        retiring: impl Iterator<Item = (Key, crate::Inventory)>,
    ) -> (Frame, Vec<Arc<Archive>>, Vec<Shapes>) {
        let store = self.store.as_ref().expect("attached");
        #[cfg(test)]
        store.measurements.fetch_add(1, Ordering::Relaxed);
        let mut frame: Frame = store
            .staged
            .iter()
            .map(|(&k, t)| (k, t.difference()))
            .collect();
        frame.extend(retiring);
        let fine = self.site.is_fine();
        let mut built: Vec<Option<Measured>> = (0..live.len()).map(|_| None).collect();
        crate::workers::each(&mut built, 8, |n, out| {
            // Expand once without cloning solver-only buffers, count stocks once
            // and hand the very same columns and balance to the archive; the
            // writer still verifies them independently.
            let patch = &self.patches[live[n]];
            let (data, rubble) = exact_columns(patch);
            let mut stocks = crate::Inventory::from_cells(&data, CELL * CELL);
            stocks.offset_bed(&patch.baseline, -1.);
            let has_snow = data
                .iter()
                .any(|c| c.env.snow_swe > 0. || c.env.snow_liquid > 0.);
            let archive = Archive::from_columns(
                crate::archive::Exact {
                    data,
                    rubble,
                    difference: stocks,
                },
                has_snow,
                patch.stamp,
                patch.sky.as_ref().and_then(|s| s.keep()).map(Box::new),
            );
            let reliefs = if fine {
                Default::default()
            } else {
                self.shapes(patch.key)
            };
            *out = Some(Measured {
                key: patch.key,
                stocks,
                archive,
                reliefs,
            });
        });
        let mut sheets = Vec::with_capacity(live.len());
        let mut shapes = Vec::with_capacity(live.len());
        for entry in built {
            let Measured {
                key,
                stocks,
                archive,
                reliefs,
            } = entry.expect("measured live patch");
            frame.insert(key, stocks);
            sheets.push(archive);
            shapes.push(reliefs);
        }
        (frame, sheets, shapes)
    }
}

/// A retirement transfers stock between the live solver and its durable
/// sheets. The solver gives this account before encoding any fine samples.
#[derive(Default)]
pub(super) struct Transfer([i128; STOCKS]);

impl Transfer {
    pub(super) fn change(&mut self, before: Amounts, after: Amounts) {
        for ((n, was), now) in self.0.iter_mut().zip(before).zip(after) {
            *n += i128::from(now) - i128::from(was);
        }
    }

    pub(super) fn include(&mut self, other: Self) {
        for (n, change) in self.0.iter_mut().zip(other.0) {
            *n += change;
        }
    }

    pub(super) fn supplies(&self) -> Vec<Supply> {
        quantities()
            .zip(self.0)
            .filter(|(_, n)| *n != 0)
            .map(|(b, amount)| Supply {
                quantity: b.quantity,
                source: LIVE_GROUND,
                amount,
            })
            .collect()
    }
}

#[test]
fn a_crossing_requires_both_sides_in_one_root() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column {
        water_level: Some(1.),
        soil: [0., 0.5, 0., 0.],
        ..Default::default()
    }));
    let mut store = Store::open(site.clone(), &dir.path().join("border"), 1, 42, 7)?;
    let db = &store.writer.db;
    let parent = db.head()?;
    let left = [-1, 0];
    let right = [0, 0];
    let patch = |key, i: usize, sign: f64| {
        let mut p = Patch::new(key, &site, 0);
        let c = &mut p.data[i];
        c.layer.soil[1] += sign / 16.;
        c.env.water.depth += sign / 8.;
        c.sync();
        (
            key,
            Tile {
                page: Default::default(),
                archive: Some(Archive::exact(&mut p)),
                reliefs: Default::default(),
                fine: None,
                prints: None,
            },
        )
    };
    let pair = [patch(left, 15, -1.), patch(right, 0, 1.)];
    // No supply crosses the boundary of the pair.
    assert!(
        store
            .writer
            .commit(
                &pair[..1],
                Transfer::default(),
                None,
                None,
                &mut Writing::default()
            )
            .is_err()
    );
    assert_eq!(db.head()?, parent);
    store.writer.commit(
        &pair,
        Transfer::default(),
        None,
        None,
        &mut Writing::default(),
    )?;
    let next = db.head()?;
    assert_eq!(next.version, parent.version + 1);
    assert_eq!(next.parent, parent.root);
    for (key, saved) in pair.clone() {
        let old = db.read_cube(parent.root, address(key))?;
        assert!(old.is_empty());
        let mut new = db.read_cube(next.root, address(key))?;
        assert_eq!(
            bands::decode(&site, key, new.clone())?.difference(),
            saved.difference()
        );
        new.remove(&Band {
            quantity: WATER,
            step: 16,
        });
        assert!(bands::decode(&site, key, new).is_err());
    }
    let frame = pair.iter().map(|(k, t)| (*k, t.difference())).collect();
    store.batch(vec![pair[0].clone()], frame, None);
    assert!(store.flush().is_err());
    assert_eq!(store.writer.db.head()?, next);
    Ok(())
}

#[test]
fn retiring_donor_includes_the_live_recipient_even_if_saves_merge() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column {
        water_level: Some(1.),
        soil: [0., 0.5, 0., 0.],
        ..Default::default()
    }));
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(
        site.clone(),
        &dir.path().join("world"),
        3,
        2,
        1,
    )?);
    let writer = map.store.as_ref().unwrap().writer.clone();
    let gate = writer.disk.lock().unwrap();
    let left = [-1, 0];
    let right = [0, 0];
    let slot = map.ensure(right, 0);
    let mut donor = Patch::new(left, &site, 0);
    let mut recipient = site.tile(right)[0];
    for _ in 0..4 {
        donor.data[15].env.water.depth -= 1. / 32.;
        donor.data[15].layer.soil[1] -= 1. / 64.;
        donor.data[15].sync();
        recipient.env.water.depth += 1. / 32.;
        recipient.layer.soil[1] += 1. / 64.;
        recipient.sync();
        let live = &mut map.patches[slot];
        live.data[0] = recipient;
        live.touch_cell(map.serial, 0);
        assert_eq!(map.changed_live(), [slot]);
        map.store.as_mut().unwrap().air.force_due();
        map.sleep_tiles(vec![(left, Archive::exact(&mut donor))], false);
        assert!(map.changed_live().is_empty());
    }
    let store = map.store.as_ref().unwrap();
    assert_eq!(writer.db.head()?.version, 0);
    assert!(store.stats.merged > 0);
    assert!(store.stats.coalesced > 0);
    drop(gate);
    // Wait for the writer alone. A full atlas flush would hide a missing
    // recipient by submitting all live sheets a second time.
    store.flush()?;
    let next = writer.db.head()?;
    assert_eq!(next.version, 1);
    for (key, index, expected) in [(left, 15, donor.data[15]), (right, 0, recipient)] {
        let data = writer.db.read_cube(next.root, address(key))?;
        let t = bands::decode(&site, key, data)?;
        assert_eq!(
            t.archive.as_ref().unwrap().exact.as_ref().unwrap().data[index],
            expected
        );
    }
    Ok(())
}

#[test]
fn travel_submits_a_cut_before_it_retires() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column::default()));
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(site, &dir.path().join("trail"), 1, 42, 7)?);
    map.activate_around(Location::ZERO);
    let key = [0, 0];
    let slot = map.ids[&key];
    let cut = &mut map.patches[slot];
    cut.data[0].layer.bed -= 0.1;
    cut.data[0].sync();
    cut.touch_cell(map.serial, 0);
    map.activate_around(Location::at_cell(16, 0));
    assert!(map.ids.contains_key(&key));
    let store = map.store.as_ref().unwrap();
    store.flush()?;
    let first = store.writer.db.head()?;
    assert_eq!(first.version, 1);
    assert!(map.changed_live().is_empty());
    map.activate_around(Location::at_cell(32, 0));
    let store = map.store.as_ref().unwrap();
    store.flush()?;
    assert_eq!(store.writer.db.head()?, first);
    Ok(())
}

#[test]
fn live_capture_matches_full_clone_and_expand_at_every_level() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let site = Site::new(Arc::new(|[x, z]: [f64; 2]| crate::Column {
        water_level: Some(0.4 + 0.05 * (x * 0.3).sin()),
        soil: [0.1, 0.3, 0.2, 0.1],
        snow_depth: if z > 0. { 0.15 } else { 0. },
        ..Default::default()
    }));
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(site, &dir.path().join("snap"), 1, 42, 7)?);
    let mut slots = Vec::new();
    for (idx, level) in [0usize, 1, 2, 3].into_iter().enumerate() {
        let key = [idx as i128, 1];
        let slot = map.ensure(key, 0);
        {
            let p = &mut map.patches[slot];
            p.data[17].layer.bed -= 0.125 * (idx + 1) as f64;
            p.data[17].layer.rut = 0.04;
            p.data[17].env.water.depth += 0.2;
            p.data[17].env.snow_swe += 0.03;
            p.data[17].sync();
            p.soil_active = true;
            p.rubble.0[17] = 0.05;
            p.rubble.breaks(17, p.data[17].layer.height(), 0.08);
            p.touch_cell(idx as u64 + 1, 17);
            p.adapt(level);
            if level > 0 {
                p.data[0].env.water.depth += 0.05;
                p.data[0].sync();
                p.touch_cell(idx as u64 + 10, 0);
            }
        }
        slots.push(slot);
    }

    let (frame, sheets, _) = map.measure(&slots, std::iter::empty());
    assert_eq!(sheets.len(), slots.len());
    for (&slot, got) in slots.iter().zip(&sheets) {
        let mut legacy = map.patches[slot].clone();
        legacy.adapt(0);
        let mut expected_stocks = crate::Inventory::from_cells(&legacy.data, CELL * CELL);
        expected_stocks.offset_bed(&legacy.baseline, -1.);
        let expected = Archive::exact(&mut legacy);
        assert_eq!(frame[&legacy.key], expected_stocks);
        assert_eq!(got.difference(), expected.difference());
        assert_eq!(got.has_snow, expected.has_snow);
        assert_eq!(got.stamp, expected.stamp);
        let got_ex = got.exact.as_ref().expect("exact");
        let exp_ex = expected.exact.as_ref().expect("exact");
        assert_eq!(*got_ex.data, *exp_ex.data);
        assert!(
            got_ex
                .rubble
                .0
                .iter()
                .zip(&exp_ex.rubble.0)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        assert!(
            got_ex
                .rubble
                .1
                .iter()
                .zip(&exp_ex.rubble.1)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        assert_eq!(got_ex.difference, exp_ex.difference);
    }

    // Paired micro-benchmark of live capture on fine + coarse patches.
    let rounds = 80;
    let t0 = std::time::Instant::now();
    for _ in 0..rounds {
        let mut legacy_sheets = Vec::with_capacity(slots.len());
        for &i in &slots {
            let mut columns = map.patches[i].clone();
            columns.adapt(0);
            let mut stocks = crate::Inventory::from_cells(&columns.data, CELL * CELL);
            stocks.offset_bed(&columns.baseline, -1.);
            std::hint::black_box(stocks);
            legacy_sheets.push(Archive::exact(&mut columns));
        }
        std::hint::black_box(legacy_sheets);
    }
    let old_us = t0.elapsed().as_micros();

    let t1 = std::time::Instant::now();
    for _ in 0..rounds {
        let out = map.measure(&slots, std::iter::empty());
        std::hint::black_box(out);
    }
    let new_us = t1.elapsed().as_micros();
    eprintln!("capture_bench rounds={rounds} old_us={old_us} new_us={new_us}");
    Ok(())
}
