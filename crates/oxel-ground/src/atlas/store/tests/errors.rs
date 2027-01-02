//! A disk that is full or cannot be read.
use super::*;

const READ_ERROR: &str = "simulated one-shot disk read error";

fn report_on_drop(w: &mut Domain) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    w.on_store_close_error(move |e| {
        let _ = tx.send(e.to_string());
    });
    rx
}

/// The error comes out again on closing, which leaves the world open, and once when it goes.
fn closes_with(mut w: Domain, reports: &mpsc::Receiver<String>, error: &str) {
    assert_eq!(w.store_error().as_deref(), Some(error));
    assert_eq!(w.flush_store().unwrap_err().to_string(), error);
    assert_eq!(w.close_store().unwrap_err().to_string(), error);
    assert!(w.store_enabled());
    let started = Instant::now();
    drop(w);
    assert!(started.elapsed() < TIMEOUT);
    assert_eq!(reports.recv_timeout(TIMEOUT).unwrap(), error);
    assert!(reports.try_recv().is_err());
}

#[test]
fn a_full_slot_keeps_subsequent_edits_and_reports_once_on_close() {
    let (_dir, path) = place();
    let open = || {
        let mut w = Domain::new_empty(soil);
        assert!(w.set_resolution(single()));
        assert!(w.open_slot(&path, 1, 42, 1, 32 << 20).unwrap().is_none());
        w
    };
    let mut w = open();
    let reports = report_on_drop(&mut w);
    w.bed.map.alter(HOME, 19, |c| c.layer.rut = 0.03125);
    w.flush_store().unwrap();
    let version = w.saved().head().version;
    let limit = std::fs::metadata(&path).unwrap().len() - 1;
    w.set_store_limit(limit).unwrap();
    w.bed.map.alter(HOME, 19, |c| c.layer.rut = 0.0625);
    let first = w.flush_store().unwrap_err().to_string();
    assert!(first.contains("limit") || first.to_lowercase().contains("full"));
    let waits = w.loading().waits;
    let map = &mut w.bed.map;
    for n in 1..=64 {
        let n = f64::from(n);
        map.visit(A);
        map.reveal();
        map.alter(A, 19, |c| {
            c.env.water.depth += 1. / 512.;
            c.env.snow_swe += 1. / 1024.;
            c.env.snow_depth += 1. / 256.;
            c.layer.soil[1] -= 1. / 1024.;
        });
        map.mark(at(A).cell, 0, Texel::new(-0.01, 0.5));
        map.leave();
        let tile = map.saved().read(A).unwrap().unwrap();
        let c = &cells(&tile)[19];
        assert_eq!(c.env.water.depth, n / 512.);
        assert_eq!(c.env.snow_swe, n / 1024.);
        assert_eq!(c.layer.soil[1], 0.5 - n / 1024.);
        assert_eq!(saved_tread(&tile, A)[0], Texel::new(-0.01, 0.5));
    }
    assert_eq!(w.loading().waits, waits);
    assert_eq!(w.loading().pending_writes, 2);
    assert_eq!(w.physics_cell([3, 1]).layer.rut, 0.0625);
    closes_with(w, &reports, &first);
    let restored = open();
    assert_eq!(restored.saved().head().version, version);
    assert_eq!(restored.physics_cell([3, 1]).layer.rut, 0.03125);
    assert!(restored.saved().read(A).unwrap().is_none());
}

/// A world with a saved rut whose read fails, seen from its preview.
fn unreadable(path: &Path) -> (Domain, mpsc::Receiver<String>) {
    drop(seeded(path, [A]));
    let mut w = world(path);
    let reports = report_on_drop(&mut w);
    let map = &mut w.bed.map;
    let rx = map.saved().intercept();
    map.visit(A);
    let (key, result, reply) = rx.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(key, A);
    assert_eq!(cells(&result.unwrap())[19].layer.rut, 0.03125);
    map.saved().deliver();
    assert!(reply.set(Err(io::Error::other(READ_ERROR))).is_ok());
    assert_eq!(map.cell(A, 19).layer.rut, 0.);
    (w, reports)
}

#[test]
fn an_early_read_error_is_reported_even_if_the_visit_ends_before_reveal() {
    let (_dir, path) = place();
    let (mut w, reports) = unreadable(&path);
    w.bed.map.now += DT;
    w.bed.map.leave();
    assert!(!w.bed.map.ids.contains_key(&A));
    closes_with(w, &reports, READ_ERROR);
}

/// A return reads it again, even if replaced soil has kept the solver awake.
#[test]
fn a_transient_failure_does_not_promote_a_preview_to_a_new_exact_sheet() {
    for replace in [false, true] {
        let (_dir, path) = place();
        let (mut w, reports) = unreadable(&path);
        let mut cell = w.bed.map.cell(A, 35);
        cell.layer.rut = 0.0625;
        if replace {
            assert!(w.replace_cells(&[(add(at(A).cell, 3, 2), cell)]));
        } else {
            w.bed.map.alter(A, 35, |c| *c = cell);
        }
        let map = &mut w.bed.map;
        map.now += REVEAL_S;
        map.leave();
        let s = map.saved();
        assert!(!s.complete(A));
        assert_eq!(s.state().error.as_deref(), Some(READ_ERROR));
        let kept = s.read(A).unwrap().unwrap();
        assert_eq!(cells(&kept)[19].layer.rut, 0.03125);
        let rx = s.intercept();
        map.visit(A);
        let answer = rx.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(answer.0, A);
        accept(answer);
        map.reveal();
        assert!(map.saved().complete(A));
        assert_eq!(map.cell(A, 19).layer.rut, 0.03125);
        assert_eq!(map.cell(A, 35).layer.rut, 0.0625);
        closes_with(w, &reports, READ_ERROR);
        let durable = world(&path).saved().disk_cell(A, 19);
        assert_eq!(durable.layer.rut, 0.03125);
    }
}

/// Until another visit, or until somebody is to be placed there.
#[test]
fn a_failed_preview_stays_unresolved() {
    for place_on_it in [false, true] {
        let (_dir, path) = place();
        let (mut w, reports) = unreadable(&path);
        let map = &mut w.bed.map;
        map.alter(A, 35, |c| c.layer.rut = 0.0625);
        for _ in 0..4 {
            map.reveal();
            assert!(!map.saved().complete(A));
            assert_eq!(map.saved().stats.requests, 1);
            assert_eq!(map.cell(A, 35).layer.rut, 0.0625);
        }
        if place_on_it {
            assert!(map.patch(A).near);
            let error = map.load_exact_at(at(A)).unwrap_err();
            assert_eq!(error.to_string(), READ_ERROR);
            assert!(map.saved().complete(A));
            assert_eq!(map.cell(A, 19).layer.rut, 0.03125);
            assert_eq!(map.cell(A, 35).layer.rut, 0.0625);
        } else {
            map.leave();
            assert!(map.ids.contains_key(&A));
            closes_with(w, &reports, READ_ERROR);
        }
    }
}

#[test]
fn returning_retries_a_detached_print_read_and_keeps_new_presses() {
    let (_dir, path) = place();
    let (old, new) = (Texel::new(-0.01, 0.75), Texel::new(-0.015, 0.5));
    let mut w = world(&path);
    w.bed.map.visit(A);
    w.bed.map.mark(at(A).cell, 0, old);
    drop(w);
    let mut w = world(&path);
    let reports = report_on_drop(&mut w);
    let map = &mut w.bed.map;
    let rx = map.saved().intercept();
    map.visit(A);
    let (key, saved, reply) = rx.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(key, A);
    assert!(saved.unwrap().archive.is_none());
    assert!(reply.set(Err(io::Error::other(READ_ERROR))).is_ok());
    map.mark(at(A).cell, 1, new);
    map.now += REVEAL_S;
    map.leave();
    assert!(!map.ids.contains_key(&A) && !map.saved().complete(A));
    let none = Texel::default();
    assert_eq!(tread(&map.imprints, A), [none, new, none]);
    map.visit(A);
    accept(rx.recv_timeout(TIMEOUT).unwrap());
    map.reveal();
    assert!(map.saved().complete(A));
    assert_eq!(tread(&map.imprints, A), [old, new, none]);
    closes_with(w, &reports, READ_ERROR);
}

/// The index can list ground or a print that the disk lacks. That ground is as it was made, and
/// one can play on it, save, and open the world again.
#[test]
fn a_listed_tile_that_is_not_on_the_disk_is_skipped() {
    const UNDER_A_PRINT: Key = [0, 40];
    for (print, coarse) in [(false, false), (false, true), (true, false), (true, true)] {
        let (_dir, path) = place();
        drop(seeded(&path, [B]));
        let mut w = Domain::new_empty(soil);
        w.bed.map.ensure(HOME, 0);
        w.bed.map.ensure(B, 0);
        if coarse {
            w.bed.map.ensure(A, 1);
        }
        let made = w.bed.map.cell(HOME, 19);
        let mut store = store(&w.bed.map.site, &path);
        let (page, amounts) = (store.far.get(B).unwrap().clone(), store.amounts[&B]);
        for key in [HOME, A, UNDER_A_PRINT] {
            if print {
                store.scuffs.insert(key);
            } else {
                store.far.put(key, page.clone());
                store.amounts.insert(key, amounts);
            }
        }
        w.attach_store(store, &AtomicBool::default()).unwrap();
        assert!(w.saved().read(UNDER_A_PRINT).unwrap().is_none());
        let map = &mut w.bed.map;
        map.ensure(A, 0);
        map.flush().unwrap();
        assert!(map.saved().reads.active.is_empty());
        let fresh = Texel::new(-0.01, 0.5);
        map.mark(at(UNDER_A_PRINT).cell, 0, fresh);
        for key in [HOME, A] {
            assert_eq!(map.cell(key, 19), made);
            map.alter(key, 19, |c| c.layer.rut = 0.0625);
        }
        map.flush().unwrap();
        assert_eq!(w.store_error(), None);
        drop(w);
        let w = world(&path);
        let saved = [HOME, A, B].map(|key| w.saved().disk_cell(key, 19).layer.rut);
        assert_eq!(saved, [0.0625, 0.0625, 0.03125]);
        let print = w.saved().disk(UNDER_A_PRINT).unwrap();
        assert_eq!(saved_tread(&print, UNDER_A_PRINT)[0], fresh);
    }
}
