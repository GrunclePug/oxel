//! Exercise real reader and writer replies across short visits.
use super::*;
use crate::{Column, Domain, Imprints, Texel};

mod edits;
mod errors;
mod moored;
mod stalls;
mod timing;

const TIMEOUT: Duration = Duration::from_secs(10);
const A: Key = [40, 0];
const B: Key = [-40, 0];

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

fn world(path: &Path) -> io::Result<Domain> {
    let mut w = Domain::new_empty(soil);
    assert!(w.set_resolution(single()));
    w.open_store(path, 1, 42, 1)?;
    Ok(w)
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

fn mark(map: &mut Atlas, key: Key, texel: usize, value: Texel) {
    prints::mark_cell(map, at(key).cell, texel, value);
}

fn tread(im: &Imprints, key: Key) -> [Texel; 3] {
    let out = prints::picture_at(im, key);
    [out[0], out[1], out[2]]
}

fn saved_tread(tile: &Tile, key: Key) -> [Texel; 3] {
    let mut im = Imprints::default();
    im.load(key, tile.prints.clone(), CellMask::default());
    tread(&im, key)
}

fn cells(tile: &Tile) -> &[GroundCell] {
    &tile.archive.as_ref().unwrap().exact.as_ref().unwrap().data
}

// A long contact can reach beyond the resident tiles. Flush saves such a
// print over the sleeping ground while the reader still owns an older copy.
fn overhang_after_prefetch(others: usize, in_flight: bool) -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("old-prefetch");
    let key = [-2, 0];
    drop(seeded(&path, [key])?);
    let mut w = world(&path)?;
    let map = &mut w.bed.map;
    let rx = intercept(map);
    let approach = at([-1, 0]);
    map.activate_around(approach);
    let reply = rx.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(reply.0, key);
    assert!(reply.1.as_ref().unwrap().prints.is_none());
    let mut held = Some(reply);
    if !in_flight {
        accept(held.take().unwrap());
    }
    *store(map).writer.deliver.lock().unwrap() = None;
    assert!(store(map).reads.preview.contains_key(&key));
    assert!(!map.ids.contains_key(&key));
    let live: Vec<_> = (0..others).map(|i| at([i as i128, 0])).collect();
    map.set_centres(&live);
    map.activate_around(approach);
    for p in &live {
        let t = &mut map.patches[map.ids[&tile(p.cell)]];
        t.data[3].layer.rut = 0.0125;
        t.touch_cell(map.serial, 3);
    }
    let print = Texel::new(-0.01, 0.75);
    mark(map, key, 0, print);
    map.flush()?;
    let writer = store(map).writer.clone();
    let saved = saved_tread(&writer.load(key)?, key)[0];
    assert_eq!(saved, print, "the first barrier must have saved the mark");
    assert_eq!(
        writer
            .state
            .lock()
            .unwrap()
            .recent
            .iter()
            .any(|(k, _)| *k == key),
        others < CACHE
    );
    if let Some(reply) = held {
        accept(reply);
    }
    map.activate_around(at(key));
    map.load_exact_at(at(key))?;
    assert_eq!(tread(&map.imprints, key)[0], print);
    assert_eq!(map.patches[map.ids[&key]].data[19].layer.rut, 0.03125);
    assert_eq!(store(map).stats.prefetched, 0);
    drop(writer);
    drop(w);
    let reopened = world(&path)?;
    assert_eq!(
        saved_tread(&store(&reopened.bed.map).writer.load(key)?, key)[0],
        print
    );
    Ok(())
}

#[test]
fn a_prefetch_cannot_undo_a_saved_overhanging_tyre_print() -> io::Result<()> {
    overhang_after_prefetch(CACHE - 1, false)?;
    overhang_after_prefetch(CACHE, false)?;
    overhang_after_prefetch(CACHE, true)
}

// A replacement discards the saved mark on its own base cell, as in
// prints_made_during_a_cold_read_overlay_only_their_own_texels.
fn replace_under_scuff(evict: bool, press: bool, overhang: bool) -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("replace");
    let mut w = world(&path)?;
    let map = &mut w.bed.map;
    visit(map, A);
    let old = Texel::new(-0.01, 0.75);
    mark(map, A, 0, old);
    map.sleep_tiles(Vec::new(), true);
    leave(map);
    store(map).flush()?;
    assert_eq!(saved_tread(&store(map).writer.load(A)?, A)[0], old);
    if evict {
        map.imprints.set_capacity(0);
    }
    crate::imprint::flush(map, None, 1. / 60., 1. / 60., 0.);
    assert_eq!(map.imprints.is_empty(), evict);
    let cell = at(A).cell;
    let other = Texel::new(-0.012, 0.5);
    if overhang {
        // A new mark on the sleeping tile keeps the display cache dirty.
        prints::mark_cell(map, add(cell, 1, 0), 0, other);
    } else {
        visit(map, A);
        assert!(!store(map).complete(A));
        assert!(!store(map).reads.active[&A].is_physical());
    }
    let mut replacement = w.physics_cell(cell);
    replacement.layer.soil[1] -= 0.125;
    replacement.sync();
    assert!(w.replace_cells(&[(cell, replacement)]));
    let mut new = Texel::default();
    if press {
        new = Texel::new(-0.015, 0.5);
        mark(&mut w.bed.map, A, 1, new);
    }
    w.flush_store()?;
    let current = tread(w.imprints(), A);
    drop(w);
    let w = world(&path)?;
    let disk = store(&w.bed.map).writer.load(A)?;
    assert_eq!(cells(&disk)[0], replacement);
    assert_eq!(current, [Texel::default(), new, Texel::default()]);
    assert_eq!(saved_tread(&disk, A), current);
    if overhang {
        let mut im = Imprints::default();
        im.load(A, disk.prints, CellMask::default());
        assert_eq!(
            prints::picture_at(&im, A)[crate::imprint::IMPRINT_TEXELS],
            other
        );
    }
    Ok(())
}

#[test]
fn replacing_soil_clears_a_cached_or_evicted_scuff_but_keeps_new_presses() -> io::Result<()> {
    for press in [false, true] {
        for evict in [false, true] {
            replace_under_scuff(evict, press, false)?;
            replace_under_scuff(evict, press, true)?;
        }
    }
    Ok(())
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
