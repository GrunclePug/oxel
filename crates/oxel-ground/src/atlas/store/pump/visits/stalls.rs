use super::*;

fn tile_bytes(map: &Atlas) -> usize {
    let mut tile = Tile::scuff(None);
    tile.archive = Some(row(&map.site, A, 0.).1);
    tile.memory_bytes()
}

// Release the mutex before an assertion can unwind through store cleanup.
fn pending_bytes(store: &Store) -> usize {
    store.lock_state().pending_bytes
}

// A blocking regression must fail instead of leaving the test stuck in flush.
fn stop_disk(map: &Atlas) -> impl FnOnce() + use<> {
    let writer = store(map).writer.clone();
    let (release, resume) = mpsc::channel();
    let (locked, held) = mpsc::channel();
    let gate = thread::spawn(move || {
        let _gate = writer.disk.lock().unwrap();
        locked.send(()).unwrap();
        resume.recv_timeout(Duration::from_secs(2)).is_ok()
    });
    held.recv_timeout(TIMEOUT).unwrap();
    move || {
        let _ = release.send(());
        assert!(
            gate.join().unwrap(),
            "the disk had to resume before the step finished"
        );
    }
}

#[test]
fn replacing_a_staged_tile_does_not_wait_below_the_hard_limit() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut w = world(&dir.path().join("duplicate"))?;
    let map = &mut w.bed.map;
    let bytes = tile_bytes(map);
    let s = map.store.as_mut().unwrap();
    s.staged_limit = bytes * 2;
    s.hard_limit = bytes * 4;
    let waits = s.waits.load(Ordering::Relaxed);
    let release = stop_disk(map);
    map.sleep_tiles(
        vec![row(&map.site, B, 0.01), row(&map.site, add(B, 1, 0), 0.01)],
        false,
    );
    visit(map, A);
    let p = &mut map.patches[map.ids[&A]];
    p.data[19].layer.rut = 0.02;
    p.touch_cell(map.serial, 19);
    leave(map);
    visit(map, A);
    map.now += REVEAL_S;
    map.activate_around(Location::ZERO);
    let p = &mut map.patches[map.ids[&A]];
    p.data[19].layer.rut = 0.03;
    p.touch_cell(map.serial, 19);
    let s = store(map);
    assert_eq!(s.staged_bytes, bytes);
    assert_eq!(pending_bytes(s), 2 * bytes);
    assert_eq!(s.waits.load(Ordering::Relaxed), waits);
    assert!(s.staged.contains_key(&A));
    leave(map);
    release();
    let s = store(map);
    assert_eq!(s.waits.load(Ordering::Relaxed), waits);
    assert_eq!(s.staged_bytes, bytes);
    assert_eq!(cells(&s.read(A)?.unwrap())[19].layer.rut, 0.03);
    map.flush()
}

#[test]
fn merging_over_a_pending_key_charges_only_the_new_sheet() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut w = world(&dir.path().join("pending"))?;
    let map = &mut w.bed.map;
    let bytes = tile_bytes(map);
    let s = map.store.as_mut().unwrap();
    s.staged_limit = 1;
    s.hard_limit = 3 * bytes;
    let waits = s.waits.load(Ordering::Relaxed);
    let release = stop_disk(map);
    map.sleep_tiles(
        vec![row(&map.site, A, 0.01), row(&map.site, B, 0.02)],
        false,
    );
    map.sleep_tiles(vec![row(&map.site, A, 0.03)], false);
    let s = store(map);
    assert_eq!(pending_bytes(s), 2 * bytes);
    assert_eq!(s.stats.merged, 1);
    assert_eq!(s.waits.load(Ordering::Relaxed), waits);
    assert!(!s.warned_limit);
    release();
    s.flush()?;
    assert_eq!(cells(&s.writer.load(A)?)[19].layer.rut, 0.03);
    Ok(())
}

#[test]
fn live_edits_count_toward_the_hard_limit_of_the_first_batch() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut w = world(&dir.path().join("live-limit"))?;
    let map = &mut w.bed.map;
    map.store.as_mut().unwrap().hard_limit = 2 * tile_bytes(map);
    let waits = store(map).waits.load(Ordering::Relaxed);
    let t = &mut map.patches[map.ids[&[0, 0]]];
    t.data[2].layer.rut = 0.03125;
    t.touch_cell(map.serial, 2);
    map.sleep_tiles(vec![row(&map.site, B, 0.015625)], false);
    let s = store(map);
    assert!(s.warned_limit);
    assert_eq!(s.waits.load(Ordering::Relaxed), waits + 1);
    assert_eq!(s.staged_bytes + pending_bytes(s), 0);
    assert_eq!(cells(&s.writer.load(B)?)[19].layer.rut, 0.015625);
    assert_eq!(cells(&s.writer.load([0, 0])?)[2].layer.rut, 0.03125);
    Ok(())
}

#[test]
fn an_oversized_merge_waits_before_admitting_more_pending_sheets() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut w = world(&dir.path().join("peak"))?;
    let map = &mut w.bed.map;
    let bytes = tile_bytes(map);
    let s = map.store.as_mut().unwrap();
    s.staged_limit = 1;
    s.hard_limit = 3 * bytes;
    let waits = s.waits.clone();
    let before = waits.load(Ordering::Relaxed);
    let writer = s.writer.clone();
    let (ready, gate) = mpsc::channel();
    let peak = thread::spawn(move || {
        let _gate = writer.disk.lock().unwrap();
        ready.send(()).unwrap();
        let start = Instant::now();
        while waits.load(Ordering::Relaxed) == before && start.elapsed() < TIMEOUT {
            thread::yield_now();
        }
        let bytes = writer.state.lock().unwrap().pending_bytes;
        (waits.load(Ordering::Relaxed) > before, bytes)
    });
    gate.recv_timeout(TIMEOUT).unwrap();
    for x in [0, 2] {
        map.sleep_tiles(
            vec![
                row(&map.site, add(B, x, 0), 0.03125),
                row(&map.site, add(B, x + 1, 0), 0.03125),
            ],
            false,
        );
    }
    let (waited, held) = peak.join().unwrap();
    assert!(waited);
    assert!(held <= 3 * bytes);
    map.flush()?;
    for x in 0..4 {
        assert_eq!(
            cells(&store(map).writer.load(add(B, x, 0))?)[19].layer.rut,
            0.03125
        );
    }
    Ok(())
}
