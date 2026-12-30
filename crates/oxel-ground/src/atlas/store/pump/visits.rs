//! Exercise real reader and writer replies across short visits.
use super::*;
use crate::{Column, Domain};

mod timing;

const TIMEOUT: Duration = Duration::from_secs(10);
const A: Key = [40, 0];

fn soil(_: [f64; 2]) -> Column {
    Column {
        soil: [0., 0.5, 0., 0.],
        moisture: 0.,
        steepest: 0.,
        ..Default::default()
    }
}

fn at(key: Key) -> Location {
    Location::at_cell(key[0] * SIDE as i128, key[1] * SIDE as i128)
}

fn single() -> crate::Resolution {
    crate::Resolution {
        adaptive: true,
        fine: Default::default(),
        half: Default::default(),
        quarter: Default::default(),
        eighth: Default::default(),
    }
}

fn store(map: &Atlas) -> &Store {
    map.store.as_ref().expect("test store")
}

fn row(site: &Site, key: Key, rut: f64) -> (Key, Arc<Archive>) {
    let mut patch = Patch::new(key, site, 0);
    patch.data[19].layer.rut = rut;
    patch.data[19].sync();
    (key, Archive::exact(&mut patch))
}

fn seeded(path: &Path, keys: impl IntoIterator<Item = Key>) -> io::Result<Atlas> {
    let site = Site::new(Arc::new(soil));
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(site.clone(), path, 1, 42, 1)?);
    map.exact_retirement = true;
    map.imprints.attach(None, 0.);
    map.resolution.table = single();
    let tiles = keys.into_iter().map(|k| row(&site, k, 0.03125)).collect();
    map.sleep_tiles(tiles, false);
    map.flush()?;
    store(&map).writer.state.lock().unwrap().recent.clear();
    Ok(map)
}

type Delivery = (Key, io::Result<Tile>, Reply);

// Take a completed read off the worker. Returning immediately also frees the
// test-only shared disk gate so that the real writer continues to make progress.
fn intercept(map: &Atlas) -> mpsc::Receiver<Delivery> {
    let (tx, rx) = mpsc::channel();
    *store(map).writer.deliver.lock().unwrap() = Some(Arc::new(move |k, result, reply| {
        let _ = tx.send((k, result, reply));
    }));
    rx
}

fn accept((_, result, reply): Delivery) {
    assert!(result.is_ok());
    assert!(reply.set(result).is_ok());
}

fn visit(map: &mut Atlas, key: Key) {
    map.set_centres(&[at(key)]);
    map.activate_around(Location::ZERO);
    assert!(map.ids.contains_key(&key));
}

fn leave(map: &mut Atlas) {
    map.set_centres(&[]);
    map.activate_around(Location::ZERO);
}

fn cancelled(keys: i128, visits: usize) -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("cancel"), (0..keys).map(|i| add(A, i, 0)))?;
    let writer = store(&map).writer.clone();
    let gate = writer.disk.lock().unwrap();
    map.activate_around(Location::ZERO);
    let waits = store(&map).waits.load(Ordering::Relaxed);
    for i in 0..visits {
        let key = add(A, i as i128 % keys, 0);
        visit(&mut map, key);
        assert!(!store(&map).complete(key));
        map.now += 1. / 60.;
        leave(&mut map);
        assert!(!map.ids.contains_key(&key));
        let s = store(&map);
        let queued = s.reads.queue.state.lock().unwrap().active.len();
        assert!(queued <= SWEEP.max(2 * s.reads.active.len()));
        assert!(s.reads.active.is_empty());
    }
    assert_eq!(store(&map).waits.load(Ordering::Relaxed), waits);
    drop(gate);
    map.flush()
}

#[test]
fn cancelled_returns_to_one_tile_keep_the_queue_bounded() -> io::Result<()> {
    cancelled(1, 8 * SWEEP)
}

#[test]
fn cancelled_visits_along_a_route_keep_the_queue_bounded() -> io::Result<()> {
    cancelled(128, 2 * SWEEP)
}
