//! Edits that merge on their way to the disk, and the prints that go with them.
use super::*;

fn change(t: &mut Patch, i: usize) {
    let c = &mut t.data[i];
    for (soil, by) in c.layer.soil.iter_mut().zip([2., -4., 1., 0.5]) {
        *soil += by / 64.;
    }
    c.env.water.cargo[7] += 1. / 128.;
    c.env.water.depth += 0.125;
    c.env.pore_water += 1. / 128.;
    c.layer.rut += 1. / 64.;
    c.layer.passes += 1.;
    let snow = &mut t.data[i + 128];
    snow.env.snow_swe += 1. / 32.;
    snow.env.snow_depth += 0.125;
    snow.env.snow_liquid += 1. / 1024.;
    for i in [i, i + 128] {
        t.data[i].sync();
        t.touch_cell(1, i);
    }
}

fn check_tile(tile: &Tile, expected: &Patch, prints: [Texel; 3]) {
    assert_eq!(cells(tile), expected.data.as_slice());
    let mut inv = crate::Inventory::from_cells(&expected.data, CELL * CELL);
    inv.offset_bed(&expected.baseline, -1.);
    assert_eq!(tile.difference(), inv);
    assert_eq!(saved_tread(tile, expected.key), prints);
}

/// The same tile is left three times before the first write. Its sheets merge if `merge`, and
/// with `quit` the world closes over the preview of the last return.
#[test]
fn staged_and_pending_edits_survive_returns_and_quit() {
    for (merge, quit) in [(false, false), (true, false), (false, true)] {
        let (_dir, path) = place();
        let mut w = world(&path);
        let map = &mut w.bed.map;
        let writer = map.saved().writer.clone();
        let gate = writer.disk.lock().unwrap();
        if merge {
            map.attached().staged_limit = 1;
        }
        let waits = map.saved().waited_for();
        let mut expected = Patch::new(A, &map.site, 0);
        let mut prints = [Texel::default(); 3];
        for (round, i) in [17, 20, 34].into_iter().enumerate() {
            map.visit(A);
            if round > 0 {
                let read = &map.saved().reads.active[&A];
                assert!(read.is_physical() && read.reply.get().is_some());
                assert_ne!(map.cell(A, 17), expected.data[17]);
            }
            change(map.patch(A), i);
            change(&mut expected, i);
            prints[round] = Texel::new(-0.01 * (round + 1) as f32, 0.75);
            map.mark(at(A).cell, round, prints[round]);
            map.leave();
            assert_eq!(map.saved().head().version, 0);
            if round > 0 {
                assert!(map.ids.contains_key(&A), "the preview keeps its change");
                if quit && round == 2 {
                    break;
                }
                map.reveal();
            }
            assert!(!map.ids.contains_key(&A));
            let s = map.saved();
            check_tile(&s.read(A).unwrap().unwrap(), &expected, prints);
            assert_eq!(s.staged.tiles.len(), usize::from(!merge && round > 0));
            let state = s.state();
            assert_eq!(state.pending.tiles.len(), 1);
            for sheets in [&s.staged, &state.pending] {
                let bytes = sheets.tiles.values().map(Tile::memory_bytes);
                assert_eq!(sheets.bytes, bytes.sum::<usize>());
            }
        }
        let s = map.saved();
        assert_eq!((s.waited_for(), s.stats.requests), (waits, 0));
        assert_eq!(s.head().version, 0);
        assert!(!merge || s.stats.merged == 2);
        drop(gate);
        drop(writer);
        drop(w);
        let mut reopened = world(&path);
        let map = &mut reopened.bed.map;
        let disk = map.saved().disk(A).unwrap();
        check_tile(&disk, &expected, prints);
        map.visit(A);
        map.load_exact_at(at(A)).unwrap();
        assert_eq!(tread(&map.imprints, A), prints);
        assert_eq!(map.patch(A).data.as_slice(), expected.data.as_slice());
        assert_eq!(reopened.inventory(), disk.difference());
    }
}

#[test]
fn print_only_preview_leaves_returns_and_becomes_physical_before_first_write() {
    let (_dir, path) = place();
    let mut w = world(&path);
    let map = &mut w.bed.map;
    let writer = map.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    let prints = [1., 2., 3.].map(|i| Texel::new(-0.005 * i, 0.3 * i));
    map.visit(A);
    map.mark(at(A).cell, 0, prints[0]);
    map.sleep_tiles(Vec::new(), true);
    assert!(map.saved().scuffs.contains(&A));
    assert!(map.saved().read(A).unwrap().unwrap().archive.is_none());
    map.leave();
    map.forget_prints();
    map.visit(A);
    let due = map.saved().reads.active[&A].due;
    map.mark(at(A).cell, 1, prints[1]);
    map.leave();
    assert!(!map.ids.contains_key(&A) && !map.saved().complete(A));
    map.now += 0.01;
    map.visit(A);
    assert_eq!(map.saved().reads.active[&A].due, due);
    map.mark(at(A).cell, 2, prints[2]);
    let mut expected = Patch::new(A, &map.site, 0);
    change(&mut expected, 19);
    change(map.patch(A), 19);
    map.leave();
    assert!(map.ids.contains_key(&A));
    map.now = due;
    map.activate_around(at(B));
    assert!(!map.ids.contains_key(&A) && map.saved().complete(A));
    assert_eq!(map.saved().head().version, 0);
    check_tile(&map.saved().read(A).unwrap().unwrap(), &expected, prints);
    drop(gate);
    drop(writer);
    drop(w);
    check_tile(&world(&path).saved().disk(A).unwrap(), &expected, prints);
}

/// Wait for the writer alone. A full flush would hide a missing receiver by submitting all
/// live sheets a second time.
#[test]
fn a_live_receiver_and_retiring_donor_balance_when_the_writer_merges() {
    let (_dir, path) = place();
    let mut w = world(&path);
    let map = &mut w.bed.map;
    let writer = map.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    map.attached().staged_limit = 1;
    let left = [-1, 0];
    let mut expected = [left, HOME].map(|key| Patch::new(key, &map.site, 0));
    for round in 0..5 {
        map.visit(left);
        if round != 0 {
            map.reveal();
        }
        for (p, i, sign) in [(0, 15, -1.), (1, 0, 1.)] {
            let key = expected[p].key;
            map.alter(key, i, |c| {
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
            });
            expected[p].data[i] = map.cell(key, i);
        }
        map.leave();
        assert!(!map.ids.contains_key(&left) && map.ids.contains_key(&HOME));
        assert!(map.changed_live().is_empty());
        assert_eq!(writer.state().pending.tiles.len(), 2);
    }
    let s = map.saved();
    assert!(s.stats.merged >= 8 && s.stats.coalesced > 0);
    assert_eq!(s.head().version, 0);
    drop(gate);
    s.flush().unwrap();
    assert_eq!(s.head().version, 1);
    let mut total = crate::Inventory::default();
    for p in expected {
        let tile = s.disk(p.key).unwrap();
        check_tile(&tile, &p, [Texel::default(); 3]);
        total.offset_bed(&tile.difference(), 1.);
    }
    assert_eq!(total.minerals_m3, [0.; 4]);
    assert_eq!(total.water_m3, 0.5 * CELL * CELL);
    assert_eq!(total.snow_swe_m3, 0.25 * CELL * CELL);
}

#[test]
fn a_transfer_link_goes_with_its_last_end() {
    let (_dir, path) = place();
    let mut map = seeded(&path, [A]);
    map.attached().link_transfer(A, B);
    map.sleep([rut(&map.site, B, 0.03125)]);
    map.saved().flush().unwrap();
    assert!(map.saved().transfer_links.is_empty(), "published");
    let rx = map.saved().intercept();
    map.visit(A);
    let _reply = rx.recv_timeout(TIMEOUT).unwrap();
    map.attached().link_transfer(A, B);
    assert_eq!(map.saved().transfer_links.len(), 2);
    map.leave();
    assert!(map.saved().complete(A));
    assert!(map.saved().transfer_links.is_empty(), "cancelled");
}

#[test]
fn a_rejected_frame_leaves_all_published_amounts_unchanged() {
    // Exercise both choices of invalid stock without assuming a map order.
    for bad in [A, B] {
        let (_dir, path) = place();
        let mut map = seeded(&path, [A, B]);
        let before = map.saved().amounts.clone();
        map.sleep([A, B].map(|key| {
            let depth = if key == bad { 1e9 } else { 0.125 };
            sheet(&map.site, key, 0, |c| c.env.water.depth = depth)
        }));
        let s = map.saved();
        assert!(s.flush().unwrap_err().to_string().contains("out of range"));
        assert_eq!(s.staged.tiles.len(), 2);
        assert_eq!(s.amounts, before);
    }
}

#[test]
fn a_crossing_requires_both_sides_in_one_root() {
    let (_dir, path) = place();
    let site = site(pond);
    let mut store = store(&site, &path);
    let parent = store.head();
    let pair = [([-1, 0], 15, -1.), (HOME, 0, 1.)].map(|(key, i, sign)| {
        stored(sheet(&site, key, i, |c| {
            c.layer.soil[1] += sign / 16.;
            c.env.water.depth += sign / 8.;
        }))
    });
    let commit = |store: &Store, dirty| {
        let (out, mut work) = (Outbox::default(), Writing::default());
        store.writer.commit(dirty, out, &mut work)
    };
    // No supply crosses the boundary of the pair.
    assert!(commit(&store, &pair[..1]).is_err());
    assert_eq!(store.head(), parent);
    commit(&store, &pair).unwrap();
    let next = store.head();
    assert_eq!(next.version, parent.version + 1);
    assert_eq!(next.parent, parent.root);
    for (key, saved) in &pair {
        let db = &store.writer.db;
        assert!(db.read_cube(parent.root, address(*key)).unwrap().is_empty());
        let mut new = db.read_cube(next.root, address(*key)).unwrap();
        let back = bands::decode(&site, *key, new.clone()).unwrap().0;
        assert_eq!(back.difference(), saved.difference());
        new.retain(|band, _| *band != balance::band(0));
        assert!(bands::decode(&site, *key, new).is_err());
    }
    let frame = pair.iter().map(|(k, t)| (*k, t.difference())).collect();
    store.batch(vec![pair[0].clone()], frame, None);
    assert!(store.flush().is_err());
    assert_eq!(store.head(), next);
}

#[test]
fn travel_submits_a_cut_before_it_retires() {
    let (_dir, path) = place();
    let mut map = atlas(&site(bare), &path);
    map.activate_around(NOBODY);
    map.alter(HOME, 0, |c| c.layer.bed -= 0.1);
    map.activate_around(Location::at_cell(16, 0));
    assert!(map.ids.contains_key(&HOME));
    map.saved().flush().unwrap();
    let first = map.saved().head();
    assert_eq!(first.version, 1);
    assert!(map.changed_live().is_empty());
    map.activate_around(Location::at_cell(32, 0));
    map.saved().flush().unwrap();
    assert_eq!(map.saved().head(), first);
}

#[test]
fn live_capture_matches_full_clone_and_expand_at_every_level() {
    let (_dir, path) = place();
    let wavy = |[x, z]: [f64; 2]| Column {
        water_level: Some(0.4 + 0.05 * (x * 0.3).sin()),
        soil: [0.1, 0.3, 0.2, 0.1],
        snow_depth: if z > 0. { 0.15 } else { 0. },
        ..Default::default()
    };
    let mut map = atlas(&site(wavy), &path);
    let mut slots = Vec::new();
    for level in 0..4 {
        let key = [level as i128, 1];
        slots.push(map.ensure(key, 0));
        map.alter(key, 17, |c| {
            c.layer.bed -= 0.125 * (level + 1) as f64;
            c.layer.rut = 0.04;
            c.env.water.depth += 0.2;
            c.env.snow_swe += 0.03;
        });
        let p = map.patch(key);
        p.soil_active = true;
        p.rubble.0[17] = 0.05;
        let height = p.data[17].layer.height();
        p.rubble.breaks(17, height, 0.08);
        p.adapt(level);
        if level > 0 {
            map.alter(key, 0, |c| c.env.water.depth += 0.05);
        }
    }
    let (frame, sheets) = map.measure(&slots, std::iter::empty());
    assert_eq!(sheets.len(), slots.len());
    for (&slot, got) in slots.iter().zip(&sheets) {
        let mut whole = map.patches[slot].clone();
        let expected = Archive::exact(&mut whole);
        let got = got.archive.as_ref().unwrap();
        let mut stocks = crate::Inventory::from_cells(&whole.data, CELL * CELL);
        stocks.offset_bed(&whole.baseline, -1.);
        assert_eq!(frame[&whole.key], stocks);
        assert_eq!([got.difference(), expected.difference()], [stocks; 2]);
        assert_eq!(got.has_snow, expected.has_snow);
        assert_eq!(got.stamp, expected.stamp);
        assert_eq!(*got.sheet().data, *expected.sheet().data);
        assert!(got.sheet().rubble.eq_bits(&expected.sheet().rubble));
    }
}
