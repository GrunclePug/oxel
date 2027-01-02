//! What is there as soon as a world opens, or after somebody is put down elsewhere.
use super::*;
use std::sync::atomic::AtomicUsize;

/// Firm rock with a step of half a metre through one tile, so that the preview is 0.25 m off
/// under the wheels and no soft sand hides that.
#[test]
fn open_and_rescue_load_exact_ground_without_dropping_vehicle() {
    let (_dir, path) = place();
    let rock = |_: [f64; 2]| Column {
        soil: [0.; 4],
        steepest: 0.,
        ..Default::default()
    };
    let spot = Location::at_cell(24 * SIDE as i128 + 10, 8);
    let there = tile(spot.cell);
    let mut seed = Domain::new_empty(rock);
    seed.open_store(&path, 116, 42, 1).unwrap();
    let west = (0..SIDE * SIDE).filter(|i| i % SIDE < SIDE / 2);
    let cuts = west
        .map(|i| (there, i, 0.5))
        .chain((0..32).map(|i| (HOME, i, 0.4)));
    for (key, i, by) in cuts {
        seed.bed.map.ensure(key, 0);
        seed.bed.map.alter(key, i, |c| c.layer.bed -= by);
    }
    seed.close_store().unwrap();
    drop(seed);

    let mut w = Domain::new_with_pickup(rock);
    w.open_store(&path, 116, 42, 1).unwrap();
    for (place, key) in [(NOBODY, HOME), (spot, there)] {
        if key == HOME {
            assert!(w.saved().complete(key));
        }
        w.saved().state().recent.clear();
        w.relocate(place, 0.);
        assert!(w.saved().complete(key), "the pickup stands on a preview");
        let mut height_after = |ticks| {
            for _ in 0..ticks {
                let brake = true;
                w.step(
                    DT,
                    Controls {
                        brake,
                        ..Default::default()
                    },
                );
            }
            w.pose().position.local[1]
        };
        // The tiles further out are revealed between these two.
        let before = height_after((REVEAL_S / DT).floor() as usize - 2);
        let moved = height_after(6) - before;
        assert!(
            moved.abs() < 0.002,
            "the pickup moved by {moved} m at {key:?}"
        );
    }
    w.close_store().unwrap();
}

/// Trips a flag when it has made so many columns.
fn counted(calls: &Arc<AtomicUsize>, trip: usize, stop: &Arc<AtomicBool>) -> Domain {
    let (calls, stop) = (calls.clone(), stop.clone());
    Domain::new_empty(move |[x, z]: [f64; 2]| {
        if calls.fetch_add(1, Relaxed) + 1 >= trip {
            stop.store(true, Relaxed);
        }
        let height = 0.03 * x - 0.02 * z;
        Column {
            height,
            soil: [0.1, 0.25, 0.2, 0.15],
            water_level: (x > 20.).then_some(height + 0.35),
            snow_depth: if z > 10. { 0.18 } else { 0. },
            steepest: 0.05,
            ..Default::default()
        }
    })
}

/// Tiles around the camera are read at once, wider cells in the background, and each is made
/// only once. A world that is closed while it opens stays as it was.
#[test]
fn parallel_store_open_matches_saved_ground_and_stops_on_close() {
    const LIMIT: u64 = 64 << 20;
    let (_dir, path) = place();
    let around = (-2..=2).flat_map(|x| (-2..=2).map(move |z| [x, z]));
    let (outer, near): (Vec<Key>, Vec<Key>) =
        around.partition(|[x, z]: &Key| x.abs().max(z.abs()) == 2);
    let all: Vec<Key> = near.iter().chain(&outer).copied().collect();
    let distant: Vec<Key> = (20..44).map(|x| [x, 0]).collect();
    let never = Arc::<AtomicBool>::default;
    let calls = Arc::new(AtomicUsize::default());

    let mut source = counted(&calls, usize::MAX, &never());
    source.open_slot(&path, 9, 42, 1, LIMIT).unwrap();
    let map = &mut source.bed.map;
    for (n, &key) in all.iter().enumerate() {
        let i = n * 7 % (SIDE * SIDE);
        map.ensure(key, 0);
        map.patch(key).rubble.0[i] = 0.03;
        map.alter(key, i, |c| {
            c.layer.bed -= 0.12 + 0.005 * n as f64;
            c.layer.rut += 0.04;
        });
    }
    for &key in &outer {
        map.patch(key).adapt(1);
    }
    let site = map.site.clone();
    map.sleep(distant.iter().enumerate().map(|(n, &key)| {
        sheet(&site, key, n * 11 % (SIDE * SIDE), |c| {
            c.layer.bed += 0.08 + 0.002 * n as f64;
            c.env.water.depth += 0.05;
        })
    }));
    source.flush_store().unwrap();
    let resident = |w: &Domain, keys: &[Key]| -> Vec<_> {
        let tiles = keys
            .iter()
            .map(|key| &w.bed.map.patches[w.bed.map.ids[key]]);
        let bytes = |t: &Patch| postcard::to_allocvec(&t.rubble).unwrap();
        tiles
            .map(|t| (t.data.to_vec(), bytes(t), t.baseline))
            .collect()
    };
    let afar = |w: &Domain| -> Vec<_> {
        let s = w.saved();
        let page = |key| s.far.get(key).unwrap().get().unwrap();
        let tiles = distant
            .iter()
            .map(|&k| (s.amounts[&k], page(k).land.sheet().data.clone()));
        tiles.collect()
    };
    let expected = [&near, &outer].map(|keys| resident(&source, keys));
    let expected_afar = afar(&source);
    drop(source);

    // What one corner and one tile cost.
    let probe = counted(&calls, usize::MAX, &never());
    probe.bed.map.site.forget();
    calls.store(0, Relaxed);
    let _ = probe.bed.map.site.initial(HOME);
    let corner = calls.swap(0, Relaxed);
    let _ = probe.bed.map.site.tile(HOME);
    let whole = calls.swap(0, Relaxed);
    assert!(corner > 0 && whole > 0);
    let far_calls = (all.len() + distant.len()) * 4 * corner;
    let most = far_calls + all.len() * whole;

    let prepared = |trip, level, stop: &Arc<AtomicBool>| {
        let mut w = counted(&calls, trip, stop);
        near.iter().for_each(|&k| _ = w.bed.map.ensure(k, 0));
        outer.iter().for_each(|&k| _ = w.bed.map.ensure(k, level));
        w.bed.map.site.forget();
        calls.store(0, Relaxed);
        stop.store(false, Relaxed);
        w
    };
    let mut w = prepared(usize::MAX, 1, &never());
    w.open_slot(&path, 9, 42, 1, LIMIT).unwrap();
    assert!(calls.load(Relaxed) <= most + outer.len() * whole);
    let loading = w.loading();
    assert_eq!(loading.waits, near.len() as u64);
    assert_eq!(loading.pending_reads, outer.len());
    assert!(resident(&w, &near) == expected[0]);
    assert!(afar(&w) == expected_afar);
    w.flush_store().unwrap();
    assert_eq!(w.loading().pending_reads, 0);
    assert!(resident(&w, &outer) == expected[1]);
    drop(w);

    // Nothing is left for the background here, so the count is exact.
    let mut w = prepared(usize::MAX, 0, &never());
    w.open_slot(&path, 9, 42, 1, LIMIT).unwrap();
    assert_eq!(calls.load(Relaxed), most);
    drop(w);

    // Once while the overviews are read, once while the tiles are.
    for trip in [2 * corner, far_calls + whole] {
        let stop = never();
        let mut w = prepared(trip, 1, &stop);
        let before = resident(&w, &all);
        let error = w
            .open_slot_until(&path, 9, 42, 1, LIMIT, &stop)
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert!(!w.store_enabled());
        assert!(calls.load(Relaxed) < most, "{trip} did not stop it early");
        assert!(resident(&w, &all) == before);
    }
}

/// The ground goes first, though the print is nearer.
#[test]
fn an_opening_reads_ground_before_tiles_with_only_prints() {
    let (_dir, path) = place();
    let mut map = seeded(&path, [A]);
    map.ensure(B, 0);
    map.mark(at(B).cell, 0, Texel::new(-0.01, 0.75));
    drop(map);
    let mut w = Domain::new_empty(soil);
    w.bed.map.ensure(A, 2);
    w.bed.map.ensure(B, 1);
    let store = store(&w.bed.map.site, &path);
    assert!(store.scuffs.contains(&B));
    let reader = store.intercept();
    w.attach_store(store, &AtomicBool::default()).unwrap();
    for key in [A, B] {
        let answer = reader.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(answer.0, key);
        accept(answer);
    }
}
