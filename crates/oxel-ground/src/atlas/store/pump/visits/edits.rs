use super::*;

fn change(t: &mut Patch, i: usize) {
    let c = &mut t.data[i];
    c.layer.soil[0] += 1. / 32.;
    c.layer.soil[1] -= 1. / 16.;
    c.layer.soil[2] += 1. / 64.;
    c.layer.soil[3] += 1. / 128.;
    c.env.water.cargo[7] += 1. / 128.;
    c.env.water.depth += 0.125;
    c.env.pore_water += 1. / 128.;
    c.layer.rut += 1. / 64.;
    c.layer.passes += 1.;
    c.sync();
    t.touch_cell(1, i);
    let snow = &mut t.data[i + 128];
    snow.env.snow_swe += 1. / 32.;
    snow.env.snow_depth += 0.125;
    snow.env.snow_liquid += 1. / 1024.;
    snow.sync();
    t.touch_cell(1, i + 128);
}

fn check_tile(tile: &Tile, expected: &Patch, prints: [Texel; 3]) {
    let data = cells(tile);
    assert_eq!(data.len(), SIDE * SIDE);
    for (i, (actual, want)) in data.iter().zip(expected.data.iter()).enumerate() {
        assert_eq!(actual, want, "physical column {i}");
    }
    let mut inv = crate::Inventory::from_cells(&expected.data, CELL * CELL);
    inv.offset_bed(&expected.baseline, -1.);
    assert_eq!(tile.difference(), inv);
    assert_eq!(saved_tread(tile, expected.key), prints);
}

fn preview_round_trip(force_merge: bool, quit_early: bool) -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("return");
    let mut w = world(&path)?;
    let map = &mut w.bed.map;
    let writer = store(map).writer.clone();
    let gate = writer.disk.lock().unwrap();
    if force_merge {
        // Exercise a full staging batch with one tile.
        map.store.as_mut().unwrap().staged_limit = 1;
    }
    let waits = store(map).waits.load(Ordering::Relaxed);
    let mut expected = Patch::new(A, &map.site, 0);
    let mut prints = [Texel::default(); 3];
    for (round, i) in [17, 20, 34].into_iter().enumerate() {
        visit(map, A);
        if round > 0 {
            let read = &store(map).reads.active[&A];
            assert!(read.is_physical() && read.reply.get().is_some());
            assert_ne!(map.patches[map.ids[&A]].data[17], expected.data[17]);
        }
        change(&mut map.patches[map.ids[&A]], i);
        change(&mut expected, i);
        prints[round] = Texel::new(-0.01 * (round + 1) as f32, 0.75);
        mark(map, A, round, prints[round]);
        leave(map);
        assert_eq!(writer.db.head()?.version, 0);
        if round > 0 {
            assert!(
                map.ids.contains_key(&A),
                "dirty preview must retain its delta"
            );
            if quit_early && round == 2 {
                break;
            }
            map.now += REVEAL_S;
            map.activate_around(Location::ZERO);
        }
        assert!(!map.ids.contains_key(&A));
        let s = store(map);
        check_tile(&s.read(A)?.unwrap(), &expected, prints);
        assert_eq!(s.staged.len(), usize::from(!force_merge && round > 0));
        let state = writer.state.lock().unwrap();
        assert_eq!(state.pending.len(), 1);
        assert_eq!(state.pending_bytes, state.pending[&A].memory_bytes());
        assert_eq!(
            s.staged_bytes,
            s.staged.values().map(Tile::memory_bytes).sum::<usize>()
        );
    }
    let s = store(map);
    assert_eq!(s.waits.load(Ordering::Relaxed), waits);
    assert_eq!(s.stats.requests, 0);
    assert_eq!(writer.db.head()?.version, 0);
    if force_merge {
        assert_eq!(s.stats.merged, 2);
    }
    drop(gate);
    drop(writer);
    drop(w);
    let mut reopened = world(&path)?;
    let map = &mut reopened.bed.map;
    let disk = store(map).writer.load(A)?;
    check_tile(&disk, &expected, prints);
    visit(map, A);
    map.load_exact_at(at(A))?;
    assert_eq!(tread(&map.imprints, A), prints);
    assert_eq!(
        map.patches[map.ids[&A]].data.as_slice(),
        expected.data.as_slice()
    );
    assert_eq!(reopened.inventory(), disk.difference());
    Ok(())
}

#[test]
fn staged_edits_survive_a_preview_return_and_quit() -> io::Result<()> {
    preview_round_trip(false, false)
}

#[test]
fn pending_edits_merge_twice_before_the_first_write_and_quit() -> io::Result<()> {
    preview_round_trip(true, false)
}

#[test]
fn quit_with_a_dirty_preview_over_a_staged_and_pending_tile() -> io::Result<()> {
    preview_round_trip(false, true)
}

#[test]
fn print_only_preview_leaves_returns_and_becomes_physical_before_first_write() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("print");
    let mut w = world(&path)?;
    let map = &mut w.bed.map;
    let writer = store(map).writer.clone();
    let gate = writer.disk.lock().unwrap();
    let prints = [
        Texel::new(-0.005, 0.3),
        Texel::new(-0.01, 0.6),
        Texel::new(-0.015, 0.9),
    ];
    visit(map, A);
    mark(map, A, 0, prints[0]);
    map.sleep_tiles(Vec::new(), true);
    assert!(store(map).scuffs.contains(&A));
    assert!(store(map).read(A)?.unwrap().archive.is_none());
    leave(map);
    map.imprints.set_capacity(0);
    crate::imprint::flush(map, None, 0., 0., 0.);
    assert!(map.imprints.is_empty());
    visit(map, A);
    let due = store(map).reads.active[&A].due;
    mark(map, A, 1, prints[1]);
    leave(map);
    assert!(!map.ids.contains_key(&A));
    assert!(!store(map).complete(A));
    map.now += 0.01;
    visit(map, A);
    assert_eq!(store(map).reads.active[&A].due, due);
    mark(map, A, 2, prints[2]);
    let mut expected = Patch::new(A, &map.site, 0);
    change(&mut expected, 19);
    change(&mut map.patches[map.ids[&A]], 19);
    leave(map);
    assert!(map.ids.contains_key(&A));
    map.now = due;
    map.activate_around(at(B));
    assert!(!map.ids.contains_key(&A));
    assert!(store(map).complete(A));
    assert_eq!(writer.db.head()?.version, 0);
    check_tile(&store(map).read(A)?.unwrap(), &expected, prints);
    drop(gate);
    drop(writer);
    drop(w);
    let w = world(&path)?;
    check_tile(&store(&w.bed.map).writer.load(A)?, &expected, prints);
    Ok(())
}

#[test]
fn a_live_receiver_and_retiring_donor_balance_when_the_writer_merges() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("pair");
    let mut w = world(&path)?;
    let map = &mut w.bed.map;
    let writer = store(map).writer.clone();
    let gate = writer.disk.lock().unwrap();
    map.store.as_mut().unwrap().staged_limit = 1;
    let left = [-1, 0];
    let right = [0, 0];
    let mut expected = [
        Patch::new(left, &map.site, 0),
        Patch::new(right, &map.site, 0),
    ];
    for round in 0..5 {
        visit(map, left);
        if round != 0 {
            map.now += REVEAL_S;
            map.activate_around(Location::ZERO);
        }
        for (k, key, i, sign) in [(0, left, 15, -1.), (1, right, 0, 1.)] {
            let p = &mut map.patches[map.ids[&key]];
            let mut c = p.data[i];
            if round == 0 {
                c.env.water.depth = 0.25;
                c.env.snow_swe = 0.125;
                c.env.snow_depth = 0.5;
            } else {
                c.layer.soil[1] += sign / 32.;
                c.env.water.depth += sign / 32.;
                c.env.snow_swe += sign / 64.;
                c.env.snow_depth += sign / 16.;
            }
            c.sync();
            p.data[i] = c;
            p.touch_cell(round + 1, i);
            expected[k].data[i] = c;
        }
        leave(map);
        assert!(!map.ids.contains_key(&left));
        assert!(map.ids.contains_key(&right));
        assert_eq!(writer.state.lock().unwrap().pending.len(), 2);
    }
    let s = store(map);
    assert!(s.stats.merged >= 8);
    assert_eq!(writer.db.head()?.version, 0);
    drop(gate);
    s.flush()?;
    let root = writer.db.head()?;
    assert_eq!(root.version, 1);
    let mut total = crate::Inventory::default();
    for p in expected {
        let tile = bands::decode(
            &writer.site,
            p.key,
            writer.db.read_cube(root.root, address(p.key))?,
        )?;
        check_tile(&tile, &p, [Texel::default(); 3]);
        total.offset_bed(&tile.difference(), 1.);
    }
    assert_eq!(total.minerals_m3, [0.; 4]);
    assert_eq!(total.water_m3, 0.5 * CELL * CELL);
    assert_eq!(total.snow_swe_m3, 0.25 * CELL * CELL);
    Ok(())
}

#[test]
fn publishing_a_peer_removes_empty_transfer_links() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("publish-link"), [A])?;
    map.store.as_mut().unwrap().link_transfer(A, B);
    assert_eq!(store(&map).transfer_links.len(), 2);
    map.sleep_tiles(vec![row(&map.site, B, 0.03125)], false);
    store(&map).flush()?;
    assert!(store(&map).transfer_links.is_empty());
    Ok(())
}

#[test]
fn cancelling_a_preview_removes_its_transfer_links() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut map = seeded(&dir.path().join("cancel-link"), [A])?;
    let rx = intercept(&map);
    visit(&mut map, A);
    let reply = rx.recv_timeout(TIMEOUT).unwrap();
    map.store.as_mut().unwrap().link_transfer(A, B);
    assert_eq!(store(&map).transfer_links.len(), 2);
    leave(&mut map);
    assert!(store(&map).complete(A));
    assert!(store(&map).transfer_links.is_empty());
    drop(reply);
    Ok(())
}

#[test]
fn a_rejected_frame_leaves_all_published_amounts_unchanged() -> io::Result<()> {
    // Exercise both choices of invalid stock without assuming a map order.
    for bad in [A, B] {
        let dir = tempfile::tempdir()?;
        let mut map = seeded(&dir.path().join("bad-stock"), [A, B])?;
        let before = store(&map).amounts.clone();
        let tiles = [A, B].map(|key| {
            let mut p = Patch::new(key, &map.site, 0);
            p.data[0].env.water.depth = if key == bad { 1e9 } else { 0.125 };
            p.data[0].sync();
            (key, Archive::exact(&mut p))
        });
        map.sleep_tiles(tiles.into(), false);
        let s = store(&map);
        assert!(s.flush().unwrap_err().to_string().contains("out of range"));
        assert_eq!(s.staged.len(), 2);
        assert_eq!(s.amounts, before);
    }
    Ok(())
}
