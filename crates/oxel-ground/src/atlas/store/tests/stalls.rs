//! A read or a disk that holds up one tile, and what may go on meanwhile.
use super::*;

fn tile_bytes(map: &Atlas) -> usize {
    stored(rut(&map.site, A, 0.)).1.memory_bytes()
}

pub(super) fn limits(map: &mut Atlas, staged: usize, hard: usize) -> usize {
    let bytes = tile_bytes(map);
    let s = map.attached();
    (s.staged_limit, s.hard_limit) = (staged * bytes, hard * bytes);
    bytes
}

/// Visit a saved tile and hold its answer back.
fn hold(map: &mut Atlas, key: Key) -> Delivery {
    let reader = map.saved().intercept();
    map.visit(key);
    let reply = reader.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(reply.0, key);
    map.saved().deliver();
    reply
}

/// The same with soil taken from it, which keeps it there after the visit.
fn dirty_preview(map: &mut Atlas, key: Key) -> Delivery {
    let reply = hold(map, key);
    map.alter(key, 1, |c| c.layer.soil[1] -= 0.125);
    map.leave();
    assert!(map.ids.contains_key(&key) && !map.saved().complete(key));
    reply
}

#[test]
fn one_edited_preview_revisited_is_pinned_once_and_drains_after_release() {
    let (_dir, path) = place();
    let mut map = seeded(&path, [A]);
    let reply = dirty_preview(&mut map, A);
    for _ in 0..256 {
        map.now += 0.05;
        map.visit(A);
        map.alter(A, 2, |c| c.layer.rut += 1. / 16384.);
        map.leave();
    }
    let s = map.saved();
    assert_eq!((s.stats.requests, s.reads.active.len()), (1, 1));
    assert_eq!((s.staged.bytes, map.ids.len()), (0, 2));
    accept(reply);
    map.activate_around(NOBODY);
    assert!(!map.ids.contains_key(&A));
    map.flush().unwrap();
    drop(map);
    let w = world(&path);
    let saved = w.saved().read(A).unwrap().unwrap();
    assert_eq!(cells(&saved)[1].layer.soil[1], 0.375);
    assert_eq!(cells(&saved)[2].layer.rut, 256. / 16384.);
    assert_eq!(cells(&saved)[19].layer.rut, 0.03125);
}

#[test]
fn an_unrelated_retirement_reaches_an_idle_writer_during_a_slow_read() {
    let (_dir, path) = place();
    let mut map = seeded(&path, [A]);
    let reply = dirty_preview(&mut map, A);
    for i in 1..=64 {
        map.visit(B);
        map.reveal();
        // Revealing B can itself publish a live snapshot. Finish that
        // write so the next retirement really finds an idle writer.
        map.saved().flush().unwrap();
        assert!(map.saved().writer_ready());
        map.alter(B, 2, |c| c.layer.rut = f64::from(i) / 2048.);
        map.leave();
        assert!(!map.ids.contains_key(&B));
        // Wait for the writer alone. A full flush would finish A.
        map.saved().flush().unwrap();
        assert!(!map.saved().complete(A));
        assert_eq!(map.saved().disk_cell(B, 2).layer.rut, f64::from(i) / 2048.);
    }
    accept(reply);
    map.flush().unwrap();
}

#[test]
fn a_dirty_preview_cannot_disable_the_hard_limit() {
    let (_dir, path) = place();
    let mut map = seeded(&path, [A]);
    let reply = dirty_preview(&mut map, A);
    map.attached().hard_limit = 8 * tile_bytes(&map);
    for n in 1..=24 {
        let key = [-n, 0];
        map.now += 0.1;
        map.activate_around(at(key));
        map.alter(key, 19, |c| c.layer.rut = 0.03125);
        assert!(map.saved().unsaved() <= map.saved().hard_limit);
    }
    accept(reply);
    map.flush().unwrap();
}

/// A new sheet for a staged or a pending tile takes the place of the old one in the budget.
#[test]
fn a_replaced_sheet_is_charged_once() {
    let (_dir, path) = place();
    let mut w = world(&path);
    let map = &mut w.bed.map;
    let bytes = limits(map, 2, 4);
    let waits = map.saved().waited_for();
    let writer = map.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    map.sleep([rut(&map.site, B, 0.01), rut(&map.site, add(B, 1, 0), 0.01)]);
    for (i, rut) in [0.02, 0.03].into_iter().enumerate() {
        map.visit(A);
        if i == 1 {
            map.reveal();
        }
        map.alter(A, 19, |c| c.layer.rut = rut);
        map.leave();
        let s = map.saved();
        assert!(s.staged.tiles.contains_key(&A));
        assert_eq!([s.staged.bytes, s.pending()], [bytes, 2 * bytes]);
    }
    let kept = map.saved().read(A).unwrap().unwrap();
    assert_eq!(cells(&kept)[19].layer.rut, 0.03);
    limits(map, 0, 4);
    map.sleep([rut(&map.site, B, 0.04)]);
    let s = map.saved();
    assert_eq!([s.staged.bytes, s.pending()], [0, 3 * bytes]);
    assert_eq!((s.stats.merged, s.waited_for()), (1, waits));
    assert!(!s.warned_limit);
    drop(gate);
    map.flush().unwrap();
    assert_eq!(map.saved().disk_cell(A, 19).layer.rut, 0.03);
    assert_eq!(map.saved().disk_cell(B, 19).layer.rut, 0.04);
}

#[test]
fn real_steps_never_wait_below_the_limit_with_both_workers_stalled() {
    let (_dir, path) = place();
    drop(seeded(&path, [A]));
    let mut w = world(&path);
    let waits = w.loading().waits;
    let map = &mut w.bed.map;
    let bytes = limits(map, 3, 16);
    let writer = map.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    for i in 0..11 {
        map.sleep([rut(&map.site, add(B, i, 0), 0.03125)]);
    }
    w.set_centres(&[at(A)]);
    while w.bed.map.now < 0.8 {
        w.step_empty(DT, NOBODY);
    }
    let stats = w.loading();
    assert_eq!(w.saved().unsaved(), 11 * bytes);
    drop(gate);
    assert_eq!((stats.late_reads, stats.waits), (1, waits));
    assert_eq!(stats.pending_writes, 11);
    w.flush_store().unwrap();
    assert_eq!(w.loading().pending_writes, 0);
    assert_eq!(w.saved().disk_cell(B, 19).layer.rut, 0.03125);
}

/// Soil, water and snow go from a retiring tile into a preview. A cut somewhere else, and a
/// puddle and a rut beside them, have nothing to do with that.
#[test]
fn a_transfer_waits_for_its_preview_while_other_edits_reach_disk() {
    let (_dir, path) = place();
    let mut map = seeded(&path, [A]);
    let [key, puddle, groove] = [[1, 0], [0, 1], [-1, 0]].map(|[x, z]| add(A, x, z));
    let move_wet = |c: &mut GroundCell, sign: f64| {
        c.env.water.depth += sign * 0.125;
        c.env.snow_swe += sign * 0.0625;
        c.env.snow_depth += sign * 0.25;
    };
    let wet = |c: &mut GroundCell| (0..2).for_each(|_| move_wet(c, 1.));
    map.sleep([sheet(&map.site, key, 0, wet)]);
    map.saved().flush().unwrap();
    let reply = dirty_preview(&mut map, A);
    map.alter(A, 15, |c| move_wet(c, 1.));
    let other = sheet(&map.site, key, 0, |c| {
        move_wet(c, 1.);
        c.layer.soil[1] += 0.125;
    });
    map.sleep([
        other.clone(),
        sheet(&map.site, B, 19, |c| c.layer.soil[1] -= 0.25),
        rut(&map.site, groove, 0.03125),
        sheet(&map.site, [0, 30], 0, |c| c.env.water.depth = 0.25),
    ]);
    let s = map.saved();
    s.flush().unwrap();
    assert!(!s.complete(A) && s.staged.tiles.contains_key(&key));
    assert_eq!(s.staged.tiles.len(), 1);
    assert_eq!(s.disk_cell(key, 0).env.water.depth, 0.25);
    assert_eq!(s.disk_cell(A, 1).layer.soil[1], 0.5);
    assert_eq!(s.disk_cell(B, 19).layer.soil[1], 0.25);
    assert_eq!(s.disk_cell(groove, 19).layer.rut, 0.03125);
    assert_eq!(s.disk_cell([0, 30], 0).env.water.depth, 0.25);
    let before = s.head();
    accept(reply);
    map.reveal();
    let s = map.saved();
    s.flush().unwrap();
    assert_eq!(s.head().parent, before.root);
    assert_eq!(s.disk_cell(A, 19).layer.rut, 0.03125);
    assert_eq!(s.disk_cell(A, 1).layer.soil[1], 0.375);
    assert_eq!(s.disk_cell(key, 0), other.1.sheet().data[0]);
    let mut total = s.disk(A).unwrap().difference();
    total.offset_bed(&s.disk(key).unwrap().difference(), 1.);
    assert_eq!(total.minerals_m3, [0.; 4]);
    assert_eq!(total.water_m3, 0.25 * CELL * CELL);
    assert_eq!(total.snow_swe_m3, 0.125 * CELL * CELL);

    // Water beside a transfer of soil alone is independent too.
    let reply = {
        map.saved().state().recent.clear();
        dirty_preview(&mut map, A)
    };
    map.sleep([
        sheet(&map.site, key, 0, |c| {
            move_wet(c, 1.);
            c.layer.soil[1] += 0.25;
        }),
        sheet(&map.site, puddle, 0, |c| c.env.water.depth = 0.25),
    ]);
    let s = map.saved();
    s.flush().unwrap();
    assert!(s.staged.tiles.contains_key(&key) && s.staged.tiles.len() == 1);
    assert_eq!(s.disk_cell(puddle, 0).env.water.depth, 0.25);
    accept(reply);
    map.flush().unwrap();
}

#[test]
fn a_blocking_preview_drains_at_the_hard_limit_even_with_an_idle_writer() {
    let (_dir, path) = place();
    let mut map = seeded(&path, [A, B]);
    let _held = dirty_preview(&mut map, A);
    let unrelated = dirty_preview(&mut map, B);
    let waits = map.saved().waited_for();
    let bytes = tile_bytes(&map);
    map.attached().hard_limit = 2 * bytes;
    let beside = [-1, 1].map(|x| add(A, x, 0));
    map.sleep([sand(&map.site, beside[0], 0.0625)]);
    assert_eq!(map.saved().waited_for(), waits);
    assert_eq!(map.saved().staged.bytes, bytes);
    map.sleep([sand(&map.site, beside[1], 0.0625)]);
    let s = map.saved();
    assert!(s.complete(A) && !s.complete(B));
    assert!(s.warned_limit && s.waited_for() > waits);
    assert!(s.unsaved() <= s.hard_limit);
    accept(unrelated);
    s.flush().unwrap();
    assert_eq!(s.disk_cell(A, 1).layer.soil[1], 0.375);
    for key in beside {
        assert_eq!(s.disk_cell(key, 0).layer.soil[1], 0.5625);
    }
}

#[test]
fn a_staged_gain_cannot_hide_a_transfer_out_of_its_preview() {
    let (_dir, path) = place();
    let mut map = seeded(&path, [A]);
    map.saved().cool_for(10);
    map.sleep([sheet(&map.site, A, 1, |c| c.layer.soil[1] += 0.25)]);
    assert!(map.saved().staged.tiles.contains_key(&A));
    map.visit(A);
    map.alter(A, 1, |c| c.layer.soil[1] -= 0.125);
    let key = add(A, 1, 0);
    map.saved().cool_for(0);
    map.sleep([sand(&map.site, key, 0.125), rut(&map.site, B, 0.03125)]);
    let s = map.saved();
    s.flush().unwrap();
    let before = s.head();
    assert!(s.disk(key).is_none());
    assert_eq!(s.disk_cell(B, 19).layer.rut, 0.03125);
    map.flush().unwrap();
    let s = map.saved();
    assert_eq!(s.head().parent, before.root);
    assert_eq!(s.disk_cell(A, 1).layer.soil[1], 0.625);
    assert_eq!(s.disk_cell(key, 0).layer.soil[1], 0.625);
}

#[test]
fn a_transfer_across_a_live_neighbour_waits_for_the_donor() {
    let (_dir, path) = place();
    let mut map = seeded(&path, [A]);
    let reply = dirty_preview(&mut map, A);
    let [middle, end] = [1, 2].map(|x| add(A, x, 0));
    map.visit(middle);
    map.alter(middle, 0, |c| c.layer.soil[1] += 0.0625);
    map.sleep([sand(&map.site, end, 0.0625), rut(&map.site, B, 0.015625)]);
    map.saved().flush().unwrap();
    let before = map.saved().head();
    assert!([middle, end].iter().all(|k| map.saved().disk(*k).is_none()));
    assert_eq!(map.saved().disk_cell(B, 19).layer.rut, 0.015625);
    accept(reply);
    map.reveal();
    let s = map.saved();
    s.flush().unwrap();
    assert_eq!(s.head().parent, before.root);
    assert_eq!(s.disk_cell(A, 1).layer.soil[1], 0.375);
    for key in [middle, end] {
        assert_eq!(s.disk_cell(key, 0).layer.soil[1], 0.5625);
    }
}

#[test]
fn live_edits_count_toward_the_hard_limit_of_the_first_batch() {
    let (_dir, path) = place();
    let mut w = world(&path);
    let map = &mut w.bed.map;
    map.attached().hard_limit = 2 * tile_bytes(map);
    let waits = map.saved().waited_for();
    map.alter(HOME, 2, |c| c.layer.rut = 0.03125);
    map.sleep([rut(&map.site, B, 0.015625)]);
    let s = map.saved();
    assert!(s.warned_limit);
    assert_eq!((s.waited_for(), s.unsaved()), (waits + 1, 0));
    assert_eq!(s.disk_cell(B, 19).layer.rut, 0.015625);
    assert_eq!(s.disk_cell(HOME, 2).layer.rut, 0.03125);
}

#[test]
fn a_failed_read_at_the_hard_limit_keeps_both_sides_in_memory() {
    let (_dir, path) = place();
    let mut map = seeded(&path, [A]);
    let (_, _, reply) = dirty_preview(&mut map, A);
    map.attached().hard_limit = tile_bytes(&map);
    let failure = "failed to read the donor";
    assert!(reply.set(Err(io::Error::other(failure))).is_ok());
    let neighbour = add(A, 1, 0);
    map.sleep([sand(&map.site, neighbour, 0.125)]);
    let s = map.saved();
    let error = s.state().error.clone();
    assert_eq!(error.as_deref(), Some(failure));
    assert!(!s.complete(A));
    assert_eq!(map.cell(A, 1).layer.soil[1], 0.375);
    let kept = s.read(neighbour).unwrap().unwrap();
    assert_eq!(cells(&kept)[0].layer.soil[1], 0.625);
    assert_eq!(map.flush().unwrap_err().to_string(), failure);
}

/// The cells with weight straddle a completely level tile. A grade pools
/// material over the brush without touching the cells at the mean.
#[test]
fn grading_across_untouched_ground_keeps_the_cut_and_fill_together() {
    let (_dir, path) = place();
    drop(seeded(&path, [A]));
    let mut w = world(&path);
    let map = &mut w.bed.map;
    let reply = hold(map, A);
    let [middle, end] = [1, 2].map(|x| add(A, x, 0));
    let (high, low) = (8 * SIDE + SIDE - 1, 8 * SIDE);
    for (key, i, dy) in [(A, high, 0.25), (end, low, -0.25)] {
        map.ensure(key, 0);
        map.alter(key, i, |c| c.layer.bed += dy);
    }
    let [x, z] = add(at(middle).cell, 8, 8);
    let brush = Brush {
        tool: Tool::Grade,
        radius: 2.25,
        strength: 1.,
        ..Default::default()
    };
    w.brush(Location::at_cell(x, z), brush, 0.125);
    let map = &mut w.bed.map;
    assert!(!map.patch(middle).altered);
    assert_eq!(map.cell(A, high).layer.soil[1], 0.375);
    assert_eq!(map.cell(end, low).layer.soil[1], 0.625);
    map.sleep_tiles(vec![rut(&map.site, B, 0.015625)], true);
    map.saved().flush().unwrap();
    let before = map.saved().head();
    assert!(map.saved().disk(end).is_none());
    assert_eq!(map.saved().disk_cell(B, 19).layer.rut, 0.015625);
    accept(reply);
    map.flush().unwrap();
    let s = map.saved();
    assert_eq!(s.head().parent, before.root);
    assert_eq!(s.disk_cell(A, high).layer.soil[1], 0.375);
    assert_eq!(s.disk_cell(end, low).layer.soil[1], 0.625);
}

#[test]
fn replacing_distant_cells_keeps_both_halves_of_a_soil_transfer_together() {
    let (_dir, path) = place();
    drop(seeded(&path, [A]));
    let mut w = world(&path);
    let reply = hold(&mut w.bed.map, A);
    let moved = [(A, -0.125), (B, 0.125)].map(|(key, more)| {
        let mut c = w.physics_cell(at(key).cell);
        c.layer.soil[1] += more;
        c.sync();
        (at(key).cell, c)
    });
    assert!(w.replace_cells(&moved));
    let map = &mut w.bed.map;
    let print = Texel::new(-0.01, 0.5);
    map.mark(at(B).cell, 0, print);
    for other in [[0, 30], [0, 31]] {
        map.sleep_tiles(vec![rut(&map.site, other, 0.03125)], true);
        let s = map.saved();
        s.flush().unwrap();
        assert!(s.disk(B).is_none());
        assert_eq!(s.disk_cell(other, 19).layer.rut, 0.03125);
    }
    let before = map.saved().head();
    accept(reply);
    map.flush().unwrap();
    let s = map.saved();
    assert_eq!(s.head().parent, before.root);
    assert_eq!([A, B].map(|k| s.disk_cell(k, 0)), moved.map(|(_, c)| c));
    assert_eq!(saved_tread(&s.disk(B).unwrap(), B)[0], print);
}

#[test]
fn an_oversized_merge_waits_before_admitting_more_pending_sheets() {
    let (_dir, path) = place();
    let mut w = world(&path);
    let map = &mut w.bed.map;
    let bytes = limits(map, 0, 3);
    let s = map.saved();
    let (waits, before, writer) = (s.waits.clone(), s.waited_for(), s.writer.clone());
    let (ready, gate) = mpsc::channel();
    let peak = thread::spawn(move || {
        let _gate = writer.disk.lock().unwrap();
        ready.send(()).unwrap();
        let start = Instant::now();
        while waits.load(Relaxed) == before && start.elapsed() < TIMEOUT {
            thread::yield_now();
        }
        (waits.load(Relaxed) > before, writer.state().pending.bytes)
    });
    gate.recv_timeout(TIMEOUT).unwrap();
    for x in [0, 2] {
        map.sleep([x, x + 1].map(|x| rut(&map.site, add(B, x, 0), 0.03125)));
    }
    let (waited, held) = peak.join().unwrap();
    assert!(waited && held <= 3 * bytes);
    map.flush().unwrap();
    for x in 0..4 {
        let saved = map.saved().disk_cell(add(B, x, 0), 19);
        assert_eq!(saved.layer.rut, 0.03125);
    }
}

/// An open preview holds up a live receiver, and a staged one if `stage`. Neither is measured
/// again in each step, also not after its read has failed.
#[test]
fn a_transfer_waits_for_reveal_without_repeating_measurements() {
    for (stage, fail) in [(false, false), (true, false), (true, true)] {
        let (_dir, path) = place();
        drop(seeded(&path, [A]));
        let mut w = world(&path);
        let map = &mut w.bed.map;
        let reply = dirty_preview(map, A);
        let receiver = add(A, 1, 0);
        map.set_centres(&[at(A), at(receiver)]);
        map.activate_around(NOBODY);
        let gain = if stage { 0.0625 } else { 0.125 };
        map.alter(receiver, 0, |c| c.layer.soil[1] += gain);
        let retiring = stage.then(|| sand(&map.site, add(A, -1, 0), 0.0625));
        let before = map.saved().measurements.load(Relaxed);
        map.sleep_tiles(retiring.into_iter().collect(), true);
        let s = map.saved();
        s.flush().unwrap();
        assert!(s.writer_ready());
        assert_eq!(s.staged.tiles.len(), usize::from(stage));
        if fail {
            assert!(reply.2.set(Err(io::Error::other("read failed"))).is_ok());
        }
        let until = map.now + REVEAL_S;
        while w.bed.map.now + DUE_EPS_S < until {
            w.step_empty(DT / 2., NOBODY);
        }
        assert!(!w.saved().complete(A));
        assert_eq!(w.saved().measurements.load(Relaxed) - before, 1);
        if fail {
            assert_eq!(w.store_error().as_deref(), Some("read failed"));
            continue;
        }
        accept(reply);
        w.step_empty(DT / 2., NOBODY);
        let s = w.saved();
        s.flush().unwrap();
        assert!(s.complete(A) && s.staged.tiles.is_empty());
        assert_eq!(s.disk_cell(A, 1).layer.soil[1], 0.375);
        assert_eq!(s.disk_cell(receiver, 0).layer.soil[1], 0.5 + gain);
    }
}

fn stage_two_receivers(map: &mut Atlas, hard: usize) {
    let bytes = limits(map, 2, hard);
    map.saved().cool_for(10);
    map.sleep([-1, 1].map(|x| sand(&map.site, add(A, x, 0), 0.0625)));
    assert_eq!(map.saved().staged.bytes, 2 * bytes);
}

#[test]
fn held_transfers_count_once_toward_the_soft_limit() {
    for hard in [8, 3] {
        let (_dir, path) = place();
        let mut map = seeded(&path, [A]);
        let reply = dirty_preview(&mut map, A);
        let bytes = tile_bytes(&map);
        let waits = map.saved().waited_for();
        stage_two_receivers(&mut map, hard);
        let measured = map.saved().measurements.load(Relaxed);
        // The two receivers already triggered a handoff. While the writer
        // cools down, try again at two more sheets or the hard limit.
        map.sleep_tiles(Vec::new(), true);
        map.sleep([rut(&map.site, B, 0.03125)]);
        if hard == 8 {
            let s = map.saved();
            assert_eq!(s.measurements.load(Relaxed), measured);
            assert_eq!(s.staged.bytes, 3 * bytes);
            map.sleep([rut(&map.site, add(B, 1, 0), 0.03125)]);
        }
        let s = map.saved();
        assert_eq!(s.measurements.load(Relaxed), measured + 1);
        assert_eq!(s.waited_for(), waits + u64::from(hard == 3));
        assert_eq!(s.staged.bytes, 2 * bytes);
        assert!(!s.complete(A));
        s.flush().unwrap();
        assert_eq!(s.disk_cell(B, 19).layer.rut, 0.03125);
        accept(reply);
        map.flush().unwrap();
        assert!(map.saved().staged.tiles.is_empty());
    }
}

#[test]
fn restaging_a_receiver_keeps_its_gain_until_the_donor_arrives() {
    let (_dir, path) = place();
    let mut map = seeded(&path, [A, B]);
    let first = dirty_preview(&mut map, A);
    let donor = dirty_preview(&mut map, B);
    stage_two_receivers(&mut map, 8);
    // A separate cut is still staged when this sheet receives B's soil.
    // Relative to disk both sheets have lost soil.
    let key = add(B, 1, 0);
    map.sleep([sheet(&map.site, key, 1, |c| c.layer.soil[1] -= 0.25)]);
    assert!(map.saved().staged.tiles.contains_key(&key));
    map.visit(key);
    map.reveal();
    assert_eq!(map.cell(key, 1).layer.soil[1], 0.25);
    map.alter(key, 1, |c| c.layer.soil[1] += 0.125);
    map.leave();
    assert!(!map.ids.contains_key(&key));

    map.saved().cool_for(0);
    map.drain_deferred();
    map.saved().flush().unwrap();
    assert!(map.saved().disk(key).is_none());
    let other = [0, 30];
    map.sleep([rut(&map.site, other, 0.03125)]);
    let s = map.saved();
    s.flush().unwrap();
    let before = s.head();
    assert!(s.disk(key).is_none());
    assert_eq!(s.disk_cell(other, 19).layer.rut, 0.03125);

    accept(donor);
    map.activate_around(NOBODY);
    let s = map.saved();
    s.flush().unwrap();
    assert_eq!(s.head().parent, before.root);
    assert_eq!(
        [B, key].map(|k| s.disk_cell(k, 1).layer.soil[1]),
        [0.375; 2]
    );
    assert!(s.staged_reversals.is_empty());
    accept(first);
    map.flush().unwrap();
}

#[test]
fn an_empty_handoff_does_not_wake_the_writer() {
    let (_dir, path) = place();
    let mut map = seeded(&path, [A]);
    let reply = dirty_preview(&mut map, A);
    let key = add(A, 1, 0);
    // Observe the notification directly, before a worker could consume it.
    let (tx, rx) = mpsc::sync_channel(1);
    let writer = map.attached().tx.replace(tx);
    map.sleep([sand(&map.site, key, 0.125)]);
    let message = rx.try_recv();
    map.attached().tx = writer;
    assert!(map.saved().staged.tiles.contains_key(&key));
    assert!(matches!(message, Err(mpsc::TryRecvError::Empty)));
    accept(reply);
    map.flush().unwrap();
}

#[test]
fn cancelling_a_return_keeps_the_staged_transfer_in_one_root() {
    let (_dir, path) = place();
    let mut map = seeded(&path, [A]);
    let reply = dirty_preview(&mut map, A);
    map.attached().link_transfer(A, B);
    map.sleep([sand(&map.site, B, 0.125)]);
    map.saved().flush().unwrap();
    assert!(map.saved().staged.tiles.contains_key(&B));
    map.visit(B);
    assert!(!map.saved().complete(B));
    map.leave();
    assert!(map.saved().complete(B));

    let other = [0, 30];
    map.sleep([rut(&map.site, other, 0.03125)]);
    let s = map.saved();
    s.flush().unwrap();
    let before = s.head();
    assert_eq!(s.disk_cell(other, 19).layer.rut, 0.03125);
    assert!(s.disk(B).is_none());
    assert_eq!(s.disk_cell(A, 1).layer.soil[1], 0.5);

    accept(reply);
    map.reveal();
    let s = map.saved();
    s.flush().unwrap();
    assert_eq!(s.head().parent, before.root);
    assert_eq!(s.disk_cell(A, 1).layer.soil[1], 0.375);
    assert_eq!(s.disk_cell(B, 0).layer.soil[1], 0.625);
    assert!(s.transfer_links.is_empty());
}
