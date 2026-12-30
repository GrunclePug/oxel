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

impl Atlas {
    pub(super) fn measure(
        &self,
        live: &[usize],
        retiring: impl Iterator<Item = (Key, crate::Inventory)>,
    ) -> (Frame, Vec<Arc<Archive>>) {
        let store = self.store.as_ref().expect("attached");
        let mut frame: Frame = store
            .staged
            .iter()
            .map(|(&k, t)| (k, t.difference()))
            .collect();
        frame.extend(retiring);
        let mut sheets = Vec::with_capacity(live.len());
        for &i in live {
            // Expand once. Measure before choosing bands and hand the very
            // same columns to the writer, which counts them independently.
            let mut columns = self.patches[i].clone();
            columns.adapt(0);
            let mut stocks = crate::Inventory::from_cells(&columns.data, CELL * CELL);
            stocks.offset_bed(&columns.baseline, -1.);
            frame.insert(columns.key, stocks);
            sheets.push(Archive::exact(&mut columns));
        }
        (frame, sheets)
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
