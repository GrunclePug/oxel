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

fn dirty_preview(map: &mut Atlas, key: Key) -> Delivery {
    let reader = intercept(map);
    visit(map, key);
    let reply = reader.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(reply.0, key);
    assert!(reply.1.is_ok());
    let p = &mut map.patches[map.ids[&key]];
    p.data[1].layer.soil[1] -= 0.125;
    p.data[1].sync();
    p.touch_cell(map.serial, 1);
    leave(map);
    assert!(map.ids.contains_key(&key));
    assert!(!store(map).complete(key));
    *store(map).writer.deliver.lock().unwrap() = None;
    reply
}

#[test]
fn one_edited_preview_revisited_is_pinned_once_and_drains_after_release() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("pin");
    let mut map = seeded(&path, [A])?;
    let reply = dirty_preview(&mut map, A);
    for _ in 0..256 {
        map.now += 0.05;
        visit(&mut map, A);
        let t = &mut map.patches[map.ids[&A]];
        t.data[2].layer.rut += 1. / 16384.;
        t.touch_cell(map.serial, 2);
        leave(&mut map);
    }
    let s = store(&map);
    assert_eq!(s.stats.requests, 1);
    assert_eq!(s.reads.active.len(), 1);
    assert_eq!(s.staged_bytes, 0);
    assert_eq!(map.ids.len(), 2);
    accept(reply);
    map.activate_around(Location::ZERO);
    assert!(!map.ids.contains_key(&A));
    map.flush()?;
    drop(map);
    let w = world(&path)?;
    let saved = store(&w.bed.map).read(A)?.unwrap();
    assert_eq!(cells(&saved)[1].layer.soil[1], 0.375);
    assert_eq!(cells(&saved)[2].layer.rut, 256. / 16384.);
    assert_eq!(cells(&saved)[19].layer.rut, 0.03125);
    Ok(())
}

#[test]
fn an_unrelated_retirement_reaches_an_idle_writer_during_a_slow_read() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("unrelated"), [A])?;
    let reply = dirty_preview(&mut map, A);
    let writer = store(&map).writer.clone();
    for i in 1..=64 {
        visit(&mut map, B);
        map.now += REVEAL_S;
        map.activate_around(Location::ZERO);
        // Revealing B can itself publish a live snapshot. Finish that
        // write so the next retirement really finds an idle writer.
        store(&map).flush()?;
        assert!(store(&map).writer_ready());
        let t = &mut map.patches[map.ids[&B]];
        t.data[2].layer.rut = i as f64 / 2048.;
        t.touch_cell(map.serial, 2);
        leave(&mut map);
        assert!(!map.ids.contains_key(&B));
        // Wait for the writer alone. A full flush would finish A.
        store(&map).flush()?;
        assert!(!store(&map).complete(A));
        assert_eq!(cells(&writer.load(B)?)[2].layer.rut, i as f64 / 2048.);
    }
    accept(reply);
    map.activate_around(Location::ZERO);
    store(&map).flush()?;
    assert_eq!(cells(&writer.load(B)?)[2].layer.rut, 64. / 2048.);
    Ok(())
}

#[test]
fn a_dirty_preview_cannot_disable_the_hard_limit() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("blocked"), [A])?;
    let reply = dirty_preview(&mut map, A);
    map.store.as_mut().unwrap().hard_limit = 8 * tile_bytes(&map);
    for n in 1..=24 {
        let key = [-n, 0];
        map.now += 0.1;
        map.activate_around(at(key));
        let t = &mut map.patches[map.ids[&key]];
        t.data[19].layer.rut = 0.03125;
        t.touch_cell(map.serial, 19);
        let s = store(&map);
        assert!(s.staged_bytes + pending_bytes(s) <= s.hard_limit);
    }
    accept(reply);
    map.flush()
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
fn real_steps_never_wait_below_the_limit_with_both_workers_stalled() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slow");
    drop(seeded(&path, [A])?);
    let mut w = world(&path)?;
    let waits = w.loading().waits;
    let map = &mut w.bed.map;
    let bytes = tile_bytes(map);
    let s = map.store.as_mut().unwrap();
    s.staged_limit = 3 * bytes;
    s.hard_limit = 16 * bytes;
    let release = stop_disk(map);
    for i in 0..11 {
        map.sleep_tiles(vec![row(&map.site, add(B, i, 0), 0.03125)], false);
    }
    w.set_centres(&[at(A)]);
    while w.bed.map.now < 0.8 {
        w.step_empty(1. / 60., Location::ZERO);
    }
    let stats = w.loading();
    let s = store(&w.bed.map);
    assert_eq!(s.staged_bytes + pending_bytes(s), 11 * bytes);
    release();
    assert_eq!(stats.late_reads, 1);
    assert_eq!(stats.waits, waits);
    assert_eq!(stats.pending_writes, 11);
    w.flush_store()?;
    assert_eq!(w.loading().pending_writes, 0);
    assert_eq!(
        cells(&store(&w.bed.map).writer.load(B)?)[19].layer.rut,
        0.03125
    );
    Ok(())
}

#[test]
fn a_transfer_waits_for_its_preview_while_other_edits_reach_disk() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("transfer"), [A])?;
    let key = add(A, 1, 0);
    let mut other = Patch::new(key, &map.site, 0);
    other.data[0].env.water.depth = 0.25;
    other.data[0].env.snow_swe = 0.125;
    other.data[0].env.snow_depth = 0.5;
    other.data[0].sync();
    map.sleep_tiles(vec![(key, Archive::exact(&mut other))], false);
    store(&map).flush()?;
    let reply = dirty_preview(&mut map, A);
    let live = &mut map.patches[map.ids[&A]];
    live.data[15].env.water.depth += 0.125;
    live.data[15].env.snow_swe += 0.0625;
    live.data[15].env.snow_depth += 0.25;
    live.data[15].sync();
    live.touch_cell(map.serial, 15);
    other.data[0].layer.soil[1] += 0.125;
    other.data[0].env.water.depth -= 0.125;
    other.data[0].env.snow_swe -= 0.0625;
    other.data[0].env.snow_depth -= 0.25;
    other.data[0].sync();
    let mut independent = Patch::new(B, &map.site, 0);
    independent.data[19].layer.soil[1] -= 0.25;
    independent.data[19].sync();
    map.sleep_tiles(
        vec![
            (key, Archive::exact(&mut other)),
            (B, Archive::exact(&mut independent)),
        ],
        false,
    );
    let s = store(&map);
    s.flush()?;
    assert!(s.staged.contains_key(&key));
    assert_eq!(cells(&s.writer.load(key)?)[0].env.water.depth, 0.25);
    assert_eq!(cells(&s.writer.load(A)?)[1].layer.soil[1], 0.5);
    assert_eq!(cells(&s.writer.load(B)?)[19].layer.soil[1], 0.25);
    let before = s.writer.db.head()?;
    accept(reply);
    map.now += REVEAL_S;
    map.activate_around(Location::ZERO);
    let s = store(&map);
    s.flush()?;
    let after = s.writer.db.head()?;
    assert_eq!(after.parent, before.root);
    let a = s.writer.load(A)?;
    let b = s.writer.load(key)?;
    assert_eq!(cells(&a)[19].layer.rut, 0.03125);
    assert_eq!(cells(&a)[1].layer.soil[1], 0.375);
    assert_eq!(cells(&b)[0], other.data[0]);
    let mut total = a.difference();
    total.offset_bed(&b.difference(), 1.);
    assert_eq!(total.minerals_m3, [0.; 4]);
    assert_eq!(total.water_m3, 0.25 * CELL * CELL);
    assert_eq!(total.snow_swe_m3, 0.125 * CELL * CELL);
    Ok(())
}

#[test]
fn a_blocking_preview_drains_at_the_hard_limit_even_with_an_idle_writer() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("limit"), [A, B])?;
    let held = dirty_preview(&mut map, A);
    let unrelated = dirty_preview(&mut map, B);
    let waits = store(&map).waits.load(Ordering::Relaxed);
    let bytes = tile_bytes(&map);
    map.store.as_mut().unwrap().hard_limit = 2 * bytes;
    for x in [-1, 1] {
        let k = add(A, x, 0);
        let mut p = Patch::new(k, &map.site, 0);
        p.data[0].layer.soil[1] += 0.0625;
        p.data[0].sync();
        map.sleep_tiles(vec![(k, Archive::exact(&mut p))], false);
        if x == -1 {
            assert_eq!(store(&map).waits.load(Ordering::Relaxed), waits);
            assert_eq!(store(&map).staged_bytes, bytes);
        }
    }
    let s = store(&map);
    assert!(s.complete(A));
    assert!(s.warned_limit);
    assert!(s.waits.load(Ordering::Relaxed) > waits);
    assert!(s.staged_bytes + pending_bytes(s) <= s.hard_limit);
    assert!(!s.complete(B));
    accept(unrelated);
    drop(held);
    s.flush()?;
    assert_eq!(cells(&s.writer.load(A)?)[1].layer.soil[1], 0.375);
    for x in [-1, 1] {
        assert_eq!(
            cells(&s.writer.load(add(A, x, 0))?)[0].layer.soil[1],
            0.5625
        );
    }
    Ok(())
}

#[test]
fn a_staged_gain_cannot_hide_a_transfer_out_of_its_preview() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("staged-donor"), [A])?;
    let mut donor = Patch::new(A, &map.site, 0);
    donor.data[1].layer.soil[1] += 0.25;
    donor.data[1].sync();
    store(&map).lock_state().next_due = Some(Instant::now() + TIMEOUT);
    map.sleep_tiles(vec![(A, Archive::exact(&mut donor))], false);
    assert!(store(&map).staged.contains_key(&A));
    visit(&mut map, A);
    let live = &mut map.patches[map.ids[&A]];
    live.data[1].layer.soil[1] -= 0.125;
    live.data[1].sync();
    live.touch_cell(map.serial, 1);
    let key = add(A, 1, 0);
    let mut receiver = Patch::new(key, &map.site, 0);
    receiver.data[0].layer.soil[1] += 0.125;
    receiver.data[0].sync();
    store(&map).lock_state().next_due = None;
    map.sleep_tiles(
        vec![
            (key, Archive::exact(&mut receiver)),
            row(&map.site, B, 0.03125),
        ],
        false,
    );
    let s = store(&map);
    s.flush()?;
    let writer = s.writer.clone();
    let before = writer.db.head()?;
    assert!(writer.db.read_cube(before.root, address(key))?.is_empty());
    assert_eq!(cells(&writer.load(B)?)[19].layer.rut, 0.03125);
    map.flush()?;
    assert_eq!(writer.db.head()?.parent, before.root);
    assert_eq!(cells(&writer.load(A)?)[1].layer.soil[1], 0.625);
    assert_eq!(cells(&writer.load(key)?)[0].layer.soil[1], 0.625);
    Ok(())
}

#[test]
fn a_transfer_across_a_live_neighbour_waits_for_the_donor() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("chain"), [A])?;
    let reply = dirty_preview(&mut map, A);
    let middle = add(A, 1, 0);
    let end = add(A, 2, 0);
    visit(&mut map, middle);
    let p = &mut map.patches[map.ids[&middle]];
    p.data[0].layer.soil[1] += 0.0625;
    p.data[0].sync();
    p.touch_cell(map.serial, 0);
    let mut last = Patch::new(end, &map.site, 0);
    last.data[0].layer.soil[1] += 0.0625;
    last.data[0].sync();
    map.sleep_tiles(
        vec![
            (end, Archive::exact(&mut last)),
            row(&map.site, B, 0.015625),
        ],
        false,
    );
    let writer = store(&map).writer.clone();
    store(&map).flush()?;
    let before = writer.db.head()?;
    for key in [middle, end] {
        assert!(writer.db.read_cube(before.root, address(key))?.is_empty());
    }
    assert_eq!(cells(&writer.load(B)?)[19].layer.rut, 0.015625);
    accept(reply);
    map.now += REVEAL_S;
    map.activate_around(Location::ZERO);
    store(&map).flush()?;
    assert_eq!(writer.db.head()?.parent, before.root);
    assert_eq!(cells(&writer.load(A)?)[1].layer.soil[1], 0.375);
    for key in [middle, end] {
        assert_eq!(cells(&writer.load(key)?)[0].layer.soil[1], 0.5625);
    }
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
fn a_failed_read_at_the_hard_limit_keeps_both_sides_in_memory() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("failed-limit"), [A])?;
    let (_, _, reply) = dirty_preview(&mut map, A);
    map.store.as_mut().unwrap().hard_limit = tile_bytes(&map);
    let failure = "failed to read the donor";
    assert!(reply.set(Err(io::Error::other(failure))).is_ok());
    let neighbour = add(A, 1, 0);
    let mut other = Patch::new(neighbour, &map.site, 0);
    other.data[0].layer.soil[1] += 0.125;
    other.data[0].sync();
    map.sleep_tiles(vec![(neighbour, Archive::exact(&mut other))], false);
    let s = store(&map);
    let error = s.lock_state().error.clone();
    assert_eq!(error.as_deref(), Some(failure));
    assert!(!s.complete(A));
    assert_eq!(map.patches[map.ids[&A]].data[1].layer.soil[1], 0.375);
    assert_eq!(cells(&s.read(neighbour)?.unwrap())[0].layer.soil[1], 0.625);
    assert_eq!(map.flush().unwrap_err().to_string(), failure);
    Ok(())
}

#[test]
fn a_rut_beside_an_edited_preview_can_save_without_a_material_transfer() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("rut"), [A])?;
    let reply = dirty_preview(&mut map, A);
    let next = add(A, 1, 0);
    map.sleep_tiles(vec![row(&map.site, next, 0.03125)], false);
    let s = store(&map);
    s.flush()?;
    assert!(!s.complete(A));
    assert!(s.staged.is_empty());
    assert_eq!(cells(&s.writer.load(next)?)[19].layer.rut, 0.03125);
    accept(reply);
    map.flush()
}

#[test]
fn grading_across_untouched_ground_keeps_the_cut_and_fill_together() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("grade");
    drop(seeded(&path, [A])?);
    let mut w = world(&path)?;
    let map = &mut w.bed.map;
    let reader = intercept(map);
    visit(map, A);
    let reply = reader.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(reply.0, A);
    *store(map).writer.deliver.lock().unwrap() = None;
    let middle = add(A, 1, 0);
    let end = add(A, 2, 0);
    // The two full-weight cells straddle a completely level tile. A grade
    // pools material over the brush, without touching the cells at the mean.
    let high = 8 * SIDE + SIDE - 1;
    let low = 8 * SIDE;
    for (key, i, dy) in [(A, high, 0.25), (end, low, -0.25)] {
        let index = map.ensure(key, 0);
        let p = &mut map.patches[index];
        p.data[i].layer.bed += dy;
        p.data[i].sync();
        p.touch_cell(map.serial, i);
    }
    let [x, z] = add(at(middle).cell, 8, 8);
    w.brush(
        Location::at_cell(x, z),
        crate::Brush {
            tool: crate::Tool::Grade,
            radius: 2.25,
            strength: 1.,
            ..Default::default()
        },
        0.125,
    );
    let map = &mut w.bed.map;
    assert!(!map.patches[map.ids[&middle]].altered);
    assert_eq!(map.patches[map.ids[&A]].data[high].layer.soil[1], 0.375);
    assert_eq!(map.patches[map.ids[&end]].data[low].layer.soil[1], 0.625);
    map.sleep_tiles(vec![row(&map.site, B, 0.015625)], true);
    let writer = store(map).writer.clone();
    store(map).flush()?;
    let before = writer.db.head()?;
    assert!(writer.db.read_cube(before.root, address(end))?.is_empty());
    assert_eq!(cells(&writer.load(B)?)[19].layer.rut, 0.015625);
    accept(reply);
    map.flush()?;
    assert_eq!(writer.db.head()?.parent, before.root);
    assert_eq!(cells(&writer.load(A)?)[high].layer.soil[1], 0.375);
    assert_eq!(cells(&writer.load(end)?)[low].layer.soil[1], 0.625);
    Ok(())
}

#[test]
fn an_independent_water_edit_can_save_beside_a_soil_transfer() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("adjacent"), [A])?;
    let reply = dirty_preview(&mut map, A);
    let receiver = add(A, 1, 0);
    let water = add(A, 0, 1);
    let rut = add(A, -1, 0);
    let mut soil = Patch::new(receiver, &map.site, 0);
    soil.data[0].layer.soil[1] += 0.125;
    soil.data[0].sync();
    let mut puddle = Patch::new(water, &map.site, 0);
    puddle.data[0].env.water.depth = 0.25;
    puddle.data[0].sync();
    map.sleep_tiles(
        vec![
            (receiver, Archive::exact(&mut soil)),
            (water, Archive::exact(&mut puddle)),
            row(&map.site, rut, 0.03125),
        ],
        false,
    );
    let s = store(&map);
    s.flush()?;
    assert!(!s.complete(A));
    assert_eq!(s.staged.len(), 1);
    assert!(s.staged.contains_key(&receiver));
    assert_eq!(cells(&s.writer.load(water)?)[0].env.water.depth, 0.25);
    assert_eq!(cells(&s.writer.load(rut)?)[19].layer.rut, 0.03125);
    accept(reply);
    map.flush()
}

#[test]
fn replacing_distant_cells_keeps_both_halves_of_a_soil_transfer_together() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("replace-pair");
    drop(seeded(&path, [A])?);
    let mut w = world(&path)?;
    let map = &mut w.bed.map;
    let rx = intercept(map);
    visit(map, A);
    let reply = rx.recv_timeout(TIMEOUT).unwrap();
    *store(map).writer.deliver.lock().unwrap() = None;
    let [donor, receiver] = [at(A).cell, at(B).cell];
    let mut high = w.physics_cell(donor);
    let mut low = w.physics_cell(receiver);
    high.layer.soil[1] -= 0.125;
    low.layer.soil[1] += 0.125;
    high.sync();
    low.sync();
    assert!(w.replace_cells(&[(donor, high), (receiver, low)]));
    let map = &mut w.bed.map;
    let print = Texel::new(-0.01, 0.5);
    mark(map, B, 0, print);
    let writer = store(map).writer.clone();
    for other in [[0, 30], [0, 31]] {
        map.sleep_tiles(vec![row(&map.site, other, 0.03125)], true);
        store(map).flush()?;
        assert!(writer.db.read_head_cube(address(B))?.is_empty());
        assert_eq!(cells(&writer.load(other)?)[19].layer.rut, 0.03125);
    }
    let before = writer.db.head()?;
    accept(reply);
    map.flush()?;
    assert_eq!(writer.db.head()?.parent, before.root);
    assert_eq!(cells(&writer.load(A)?)[0], high);
    let received = writer.load(B)?;
    assert_eq!(cells(&received)[0], low);
    assert_eq!(saved_tread(&received, B)[0], print);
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

fn measurements_during_preview(stage: bool, fail: bool) -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("deferred");
    drop(seeded(&path, [A])?);
    let mut w = world(&path)?;
    let map = &mut w.bed.map;
    let reply = dirty_preview(map, A);
    let receiver = add(A, 1, 0);
    map.set_centres(&[at(A), at(receiver)]);
    map.activate_around(Location::ZERO);
    let live = &mut map.patches[map.ids[&receiver]];
    live.data[0].layer.soil[1] += if stage { 0.0625 } else { 0.125 };
    live.data[0].sync();
    live.touch_cell(map.serial, 0);
    let mut retiring = Vec::new();
    if stage {
        let key = add(A, -1, 0);
        let mut p = Patch::new(key, &map.site, 0);
        p.data[0].layer.soil[1] += 0.0625;
        p.data[0].sync();
        retiring.push((key, Archive::exact(&mut p)));
    }
    let before = store(map).measurements.load(Ordering::Relaxed);
    map.sleep_tiles(retiring, true);
    let s = store(map);
    s.flush()?;
    assert!(s.writer_ready());
    assert_eq!(s.staged.len(), usize::from(stage));
    if fail {
        assert!(reply.2.set(Err(io::Error::other("read failed"))).is_ok());
    }
    let until = map.now + REVEAL_S;
    let dt = 1. / 120.;
    while w.bed.map.now + DUE_EPS_S < until {
        w.step_empty(dt, Location::ZERO);
    }
    let s = store(&w.bed.map);
    assert!(!s.complete(A));
    assert_eq!(s.measurements.load(Ordering::Relaxed) - before, 1);
    if fail {
        assert_eq!(w.store_error().as_deref(), Some("read failed"));
        return Ok(());
    }
    accept(reply);
    w.step_empty(dt, Location::ZERO);
    let s = store(&w.bed.map);
    s.flush()?;
    assert!(s.complete(A));
    assert!(s.staged.is_empty());
    assert_eq!(cells(&s.writer.load(A)?)[1].layer.soil[1], 0.375);
    let gain = if stage { 0.0625 } else { 0.125 };
    assert_eq!(
        cells(&s.writer.load(receiver)?)[0].layer.soil[1],
        0.5 + gain
    );
    Ok(())
}

#[test]
fn an_open_preview_needs_only_one_measurement_of_live_ground() -> io::Result<()> {
    measurements_during_preview(false, false)
}

#[test]
fn a_staged_transfer_waits_for_reveal_without_repeating_measurements() -> io::Result<()> {
    measurements_during_preview(true, false)
}

fn stage_two_receivers(map: &mut Atlas, hard: usize) {
    let bytes = tile_bytes(map);
    let s = map.store.as_mut().unwrap();
    s.staged_limit = 2 * bytes;
    s.hard_limit = hard * bytes;
    s.lock_state().next_due = Some(Instant::now() + TIMEOUT);
    let receivers = [-1, 1].map(|x| {
        let key = add(A, x, 0);
        let mut p = Patch::new(key, &map.site, 0);
        p.data[0].layer.soil[1] += 0.0625;
        p.data[0].sync();
        (key, Archive::exact(&mut p))
    });
    map.sleep_tiles(receivers.into(), false);
    assert_eq!(store(map).staged_bytes, 2 * bytes);
}

#[test]
fn held_transfers_count_once_toward_the_soft_limit() -> io::Result<()> {
    for hard in [8, 3] {
        let dir = tempfile::tempdir()?;
        let mut map = seeded(&dir.path().join("held"), [A])?;
        let reply = dirty_preview(&mut map, A);
        let bytes = tile_bytes(&map);
        let waits = store(&map).waits.load(Ordering::Relaxed);
        stage_two_receivers(&mut map, hard);
        let measured = store(&map).measurements.load(Ordering::Relaxed);

        // The two receivers already triggered a handoff. While the writer
        // cools down, try again at two more sheets or the hard limit.
        map.sleep_tiles(Vec::new(), true);
        map.sleep_tiles(vec![row(&map.site, B, 0.03125)], false);
        if hard == 8 {
            let s = store(&map);
            assert_eq!(s.measurements.load(Ordering::Relaxed), measured);
            assert_eq!(s.staged_bytes, 3 * bytes);
            map.sleep_tiles(vec![row(&map.site, add(B, 1, 0), 0.03125)], false);
        }
        let s = store(&map);
        assert_eq!(s.measurements.load(Ordering::Relaxed), measured + 1);
        assert_eq!(
            s.waits.load(Ordering::Relaxed),
            waits + u64::from(hard == 3)
        );
        assert_eq!(s.staged_bytes, 2 * bytes);
        assert!(!s.complete(A));
        s.flush()?;
        assert_eq!(cells(&s.writer.load(B)?)[19].layer.rut, 0.03125);
        accept(reply);
        map.flush()?;
        assert!(store(&map).staged.is_empty());
    }
    Ok(())
}

#[test]
fn restaging_a_receiver_keeps_its_gain_until_the_donor_arrives() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("restage"), [A, B])?;
    let first = dirty_preview(&mut map, A);
    let donor = dirty_preview(&mut map, B);
    stage_two_receivers(&mut map, 8);

    // A separate cut is still staged when this sheet receives B's soil.
    // Relative to disk both sheets have lost soil.
    let key = add(B, 1, 0);
    let mut p = Patch::new(key, &map.site, 0);
    p.data[1].layer.soil[1] -= 0.25;
    p.data[1].sync();
    map.sleep_tiles(vec![(key, Archive::exact(&mut p))], false);
    assert!(store(&map).staged.contains_key(&key));
    visit(&mut map, key);
    map.now += REVEAL_S;
    map.activate_around(Location::ZERO);
    let live = &mut map.patches[map.ids[&key]];
    assert_eq!(live.data[1].layer.soil[1], 0.25);
    live.data[1].layer.soil[1] += 0.125;
    live.data[1].sync();
    live.touch_cell(map.serial, 1);
    leave(&mut map);
    assert!(!map.ids.contains_key(&key));

    let writer = store(&map).writer.clone();
    store(&map).lock_state().next_due = None;
    map.drain_deferred();
    store(&map).flush()?;
    assert!(writer.db.read_head_cube(address(key))?.is_empty());
    let other = [0, 30];
    map.sleep_tiles(vec![row(&map.site, other, 0.03125)], false);
    store(&map).flush()?;
    let before = writer.db.head()?;
    assert!(writer.db.read_cube(before.root, address(key))?.is_empty());
    assert_eq!(cells(&writer.load(other)?)[19].layer.rut, 0.03125);

    accept(donor);
    map.activate_around(Location::ZERO);
    store(&map).flush()?;
    assert_eq!(writer.db.head()?.parent, before.root);
    assert_eq!(cells(&writer.load(B)?)[1].layer.soil[1], 0.375);
    assert_eq!(cells(&writer.load(key)?)[1].layer.soil[1], 0.375);
    assert!(store(&map).staged_reversals.is_empty());
    accept(first);
    map.flush()
}

#[test]
fn a_failed_read_does_not_repeat_measurements_each_step() -> io::Result<()> {
    measurements_during_preview(true, true)
}

#[test]
fn an_empty_handoff_does_not_wake_the_writer() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("nothing-ready"), [A])?;
    let reply = dirty_preview(&mut map, A);
    let key = add(A, 1, 0);
    let mut p = Patch::new(key, &map.site, 0);
    p.data[0].layer.soil[1] += 0.125;
    p.data[0].sync();
    // Observe the notification directly, before a worker could consume it.
    let (tx, rx) = mpsc::sync_channel(1);
    let writer = map.store.as_mut().unwrap().tx.replace(tx);
    map.sleep_tiles(vec![(key, Archive::exact(&mut p))], false);
    let message = rx.try_recv();
    map.store.as_mut().unwrap().tx = writer;
    assert!(store(&map).staged.contains_key(&key));
    assert!(matches!(message, Err(mpsc::TryRecvError::Empty)));
    accept(reply);
    map.flush()
}

#[test]
fn cancelling_a_return_keeps_the_staged_transfer_in_one_root() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("return-link"), [A])?;
    let reply = dirty_preview(&mut map, A);
    let mut receiver = Patch::new(B, &map.site, 0);
    receiver.data[0].layer.soil[1] += 0.125;
    receiver.data[0].sync();
    map.store.as_mut().unwrap().link_transfer(A, B);
    map.sleep_tiles(vec![(B, Archive::exact(&mut receiver))], false);
    store(&map).flush()?;
    assert!(store(&map).staged.contains_key(&B));
    visit(&mut map, B);
    assert!(!store(&map).complete(B));
    leave(&mut map);
    assert!(store(&map).complete(B));

    let other = [0, 30];
    map.sleep_tiles(vec![row(&map.site, other, 0.03125)], false);
    let s = store(&map);
    s.flush()?;
    let writer = s.writer.clone();
    let before = writer.db.head()?;
    assert_eq!(cells(&writer.load(other)?)[19].layer.rut, 0.03125);
    assert!(writer.db.read_cube(before.root, address(B))?.is_empty());
    assert_eq!(cells(&writer.load(A)?)[1].layer.soil[1], 0.5);

    accept(reply);
    map.now += REVEAL_S;
    map.activate_around(Location::ZERO);
    let s = store(&map);
    s.flush()?;
    assert_eq!(writer.db.head()?.parent, before.root);
    assert_eq!(cells(&writer.load(A)?)[1].layer.soil[1], 0.375);
    assert_eq!(cells(&writer.load(B)?)[0].layer.soil[1], 0.625);
    assert!(s.transfer_links.is_empty());
    Ok(())
}
