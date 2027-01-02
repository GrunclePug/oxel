//! Life on a tile whose ground is still being read, and the two queues behind it.
use super::*;

#[test]
fn a_deferred_change_above_a_permanent_leaf_is_saved() {
    let (_dir, path) = place();
    let open = || {
        let water = |_: [f64; 2]| Column {
            water_level: Some(0.2),
            ..Default::default()
        };
        let mut w = Domain::new_box_of(crate::Cells::Halved(1), water, [[-1.; 2], [1.; 2]]);
        w.open_store(&path, 1, 2, 3).unwrap();
        w
    };
    let seen = |w: &Domain| {
        let map = &w.bed.map;
        map.leaf_cell(map.leaf_ids[&HOME], 0)
    };
    let mut w = open();
    w.bed.map.alter(HOME, 0, |c| c.env.water.depth += 0.00005);
    let visible = seen(&w);
    let leaf = &w.bed.map.leaves[w.bed.map.leaf_ids[&HOME]];
    assert_ne!(visible.env.water.depth, leaf.data[0].env.water.depth);
    drop(w);
    assert_eq!(seen(&open()), visible);
}

/// A flush ends the wait of a slot, and so does the end of the channel. A slot that is leaving
/// waits for the last snapshot, but must not lose the queued edits if none comes.
#[test]
fn closing_and_explicit_saves_do_not_wait_for_the_slot_timer() {
    let later = Instant::now() + Duration::from_secs(60);
    for (closing, after) in [(false, Some(later)), (true, None)] {
        let closing = AtomicBool::new(closing);
        let (sender, rx) = mpsc::channel();
        let (done, _) = mpsc::channel();
        for work in [Work::Dirty, Work::Dirty, Work::Flush(done)] {
            sender.send(work).unwrap();
        }
        let next = || next_work(&rx, after, &closing);
        assert!(matches!(next(), Some(Work::Flush(_))));
        sender.send(Work::Dirty).unwrap();
        drop(sender);
        assert!(matches!(next(), Some(Work::Dirty)));
        assert!(next().is_none());
    }
}

#[test]
fn a_stopped_disk_cannot_hold_up_either_side_of_a_tick() {
    let (_dir, path) = place();
    let site = site(bare);
    let key = [-101, 7];
    let wet = sheet(&site, key, 53, |c| c.env.water.depth = 0.5);
    let whole = wet.1.sheet().data.clone();
    let mut map = atlas(&site, &path);
    map.sleep([wet]);
    map.flush().unwrap();
    map.saved().state().recent.clear();
    // Pause both workers before I/O. Receipt of any synchronous reply in
    // the following section would now be impossible.
    let writer = map.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    map.ensure(key, 0);
    assert_eq!(map.cell(key, 53).env.water.depth, 0.5 / 64.);
    // Edit a single unrelated column while the fine water is in flight.
    // The provisional water there must leave when the detail returns.
    let pit = map.patch(key);
    pit.data[0].layer.bed -= 0.125;
    pit.data[0].sync();
    pit.rubble.breaks(0, 0., 0.1);
    let mut cut = whole[0];
    cut.layer.bed -= 0.125;
    cut.sync();
    let other = [1, 0];
    let wide = |i: i32| move |c: &mut GroundCell| c.layer.rut = f64::from(i) / 2048.;
    for i in 1..=64 {
        map.sleep([sheet(&site, other, 17, wide(i))]);
    }
    let s = map.saved();
    assert_eq!((s.stats.requests, s.stats.merged), (1, 0));
    assert_eq!(s.staged.tiles.len(), 1);
    let staged = s.read(other).unwrap().unwrap();
    assert_eq!(cells(&staged)[17].layer.rut, 64. / 2048.);
    assert_eq!(s.waited_for(), 1);
    drop(gate);
    drop(writer);
    map.flush().unwrap();
    assert_eq!(map.cell(key, 53), whole[53]);
    drop(map);
    let store = store(&site, &path);
    let restored = store.disk(key).unwrap();
    assert_eq!(cells(&restored)[..2], [cut, whole[1]]);
    let rubble = &restored.archive.as_ref().unwrap().sheet().rubble;
    assert_eq!(rubble.broken(0, 0.), 0.1);
    assert_eq!(store.disk_cell(other, 17).layer.rut, 64. / 2048.);
}

/// Moves soil from one cell of a leaf to the next, which leaves the cell above as it was.
fn groove(map: &mut Atlas, i: usize, depth: f64) {
    for (i, by) in [(i, -depth), (i + 1, depth)] {
        map.leaves[0].data[i].layer.bed += by;
        map.leaves[0].data[i].sync();
    }
}

#[test]
fn a_leaf_made_before_the_read_gets_its_saved_rut() {
    let (_dir, path) = place();
    let site = site(bare);
    let key = [48, -2];
    let mut map = atlas(&site, &path);
    assert_eq!(map.refine([key]), 1);
    groove(&mut map, 0, 0.125);
    map.patches[0].altered = true;
    drop(map);
    for visit in 0..2 {
        let mut map = atlas(&site, &path);
        let writer = map.saved().writer.clone();
        let gate = writer.disk.lock().unwrap();
        assert_eq!(map.refine([key]), 1);
        let bed = map.leaves[0].data[0].layer.bed;
        if visit == 0 {
            // A second cut in this leaf while the first one is on disk.
            groove(&mut map, 4, 0.0625);
            map.leaves[0].touch(map.serial);
            map.hand_up(0);
            let [x, z] = map.split.host(key);
            map.activate_around(Location::at_cell((x + 5) * 16, z * 16));
            assert!(map.leaf_ids.contains_key(&key));
        }
        drop(gate);
        map.flush().unwrap();
        let leaf = &map.leaves[map.leaf_ids[&key]];
        assert!((leaf.data[0].layer.bed - bed + 0.125).abs() < 1e-4);
        assert!((leaf.data[4].layer.bed - bed + 0.0625).abs() < 1e-4);
    }
}

#[test]
fn a_cut_during_loading_keeps_the_slope_across_a_late_neighbour() {
    let (_dir, path) = place();
    let site = site(bare);
    let mut map = atlas(&site, &path);
    map.sleep([0, 1].map(|x| {
        let mut t = Patch::new([x, 0], &site, 0);
        for (i, c) in t.data.iter_mut().enumerate() {
            c.layer.bed = (x as usize * SIDE + i % SIDE) as f64 / 8.;
            c.sync();
        }
        (t.key, Archive::exact(&mut t))
    }));
    drop(map);
    let mut map = atlas(&site, &path);
    let writer = map.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    assert_eq!(map.refine([[1, 0]]), 1);
    groove(&mut map, 0, 0.125);
    map.leaves[0].touch(map.serial);
    map.hand_up(0);
    drop(gate);
    map.flush().unwrap();
    let bed = |map: &Atlas, i: usize| map.leaves[0].data[i].layer.bed;
    assert!((bed(&map, 4) - (10. - 0.25) / 8.).abs() < 1e-8);
    map.ensure([1, 0], 0);
    map.flush().unwrap();
    assert!((bed(&map, 14) - (15. - 0.25) / 8.).abs() < 1e-8);
    assert!((bed(&map, 0) - (8. - 0.25) / 8. + 0.125).abs() < 1e-8);
}

#[test]
fn a_coasting_current_survives_a_cancelled_visit_during_a_read() {
    let (_dir, path) = place();
    let lake = |_: [f64; 2]| Column {
        height: -1.,
        water_level: Some(0.),
        ..Default::default()
    };
    let mut map = atlas(&site(lake), &path);
    map.exact_retirement = true;
    map.ensure(A, 0);
    let t = map.patch(A);
    for c in &mut t.data {
        c.env.water.vx = 0.04;
    }
    t.pace.trail.free = true;
    t.calm = Patch::AWAKE;
    t.touch_water(1, CellMask::ALL);
    map.activate_around(NOBODY);
    assert!(map.drifts.get(&A).is_some());
    map.flush().unwrap();
    map.saved().state().recent.clear();
    let writer = map.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    map.visit(A);
    assert!(!map.saved().complete(A));
    map.leave();
    drop(gate);
    map.flush().unwrap();
    map.ensure(A, 0);
    assert!((map.cell(A, 0).env.water.vx - 0.04).abs() < 1e-12);
}

#[test]
fn clean_reads_leave_the_window_even_if_the_disk_stops() {
    use oxel_sky::{Planet, Sky, Spell, Stations};
    let (_dir, path) = place();
    let site = site(bare);
    let mut map = atlas(&site, &path);
    map.sleep((0..96).map(|x| rut(&site, [x, 0], 0.01)));
    map.flush().unwrap();
    map.saved().state().recent.clear();
    let writer = map.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    for sky in [false, true] {
        if sky {
            let spell = Spell::fair(0., 18.);
            let sky = Sky::new(Planet::earth(), Default::default(), 0., spell);
            map.begin_weather(Stations::new(&sky, [0., 1.]).first().clone());
        }
        for i in (0..96).step_by(6) {
            map.activate_around(Location::at_cell(16 * i, 0));
            assert!(map.saved().reads.active.len() <= 19);
            assert!(map.patches.len() <= 361);
            assert!(map.saved().state().pending.tiles.is_empty());
        }
    }
    drop(gate);
}

#[test]
fn observer_and_replacement_survive_a_cold_promotion() {
    let (_dir, path) = place();
    let open = || {
        let mut w = Domain::new_empty(bare);
        w.open_store(&path, 1, 42, 1).unwrap();
        w
    };
    let at = Location::at_cell(1600, 0);
    let adjacent = add(at.cell, 1, 0);
    let mut w = open();
    let dry = w.physics_cell(at.cell);
    let mut wet = dry;
    wet.env.water.depth = 0.5;
    assert!(w.replace_cells(&[(at.cell, wet), (adjacent, wet)]));
    drop(w);

    let mut w = open();
    let writer = w.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    w.bed.map.activate(NOBODY, at);
    w.bed.map.activate(Location::at_cell(32, 0), at);
    assert!(!w.saved().complete(tile(at.cell)));
    assert!(w.replace_cells(&[(at.cell, dry)]));
    let cursor = w.visit_edits(0, |_, _| {});
    drop(gate);
    drop(writer);
    w.flush_store().unwrap();
    let mut seen = BTreeMap::new();
    w.visit_edits(cursor, |k, c| {
        seen.insert(k, c);
    });
    assert_eq!(seen.get(&adjacent), Some(&wet));
    assert_eq!(w.physics_cell(at.cell), dry);
    drop(w);
    let mut w = open();
    w.bed.map.ensure(tile(at.cell), 0);
    w.flush_store().unwrap();
    assert_eq!(w.physics_cell(at.cell), dry);
    assert_eq!(w.physics_cell(adjacent), wet);
}

/// A pulse has just entered the first half of a previously dry
/// receiver. Its upstream neighbour no longer requests this guard.
#[test]
fn a_flood_keeps_crossing_a_guard_when_the_last_donor_sleeps() {
    let (_dir, path) = place();
    let mut world = Domain::new_empty(|[x, z]: [f64; 2]| {
        let channel = (0. ..4. * TILE).contains(&x) && (0. ..TILE).contains(&z);
        Column {
            height: if channel { 0. } else { 2. },
            hardness: 1.,
            ..Default::default()
        }
    });
    world.open_store(&path, 7, 42, 1).unwrap();
    world.bed.map.ensure(HOME, 0);
    let t = world.bed.map.patch(HOME);
    for row in t.data.chunks_mut(SIDE) {
        for c in &mut row[..SIDE / 2] {
            c.env.water.depth = 0.25;
            c.env.water.vx = 1.;
        }
    }
    t.wet = true;
    t.front = TILE / 2.;
    t.touch_water(1, CellMask::ALL);
    let volume = world.inventory().water_equivalent_m3();
    let away = Location::new(300., 0., 0.);
    let gauge = Location::new(2.5 * TILE, 0., 0.5 * TILE);
    assert_eq!(world.sample(gauge).liquid, 0.);
    let mut passed = false;
    for tick in 0..75 {
        world.step_empty(crate::LONGEST_TICK, away);
        assert!(tick > 0 || world.active_pitch(NOBODY).is_some());
        passed |= world.sample(gauge).liquid > 0.01;
    }
    assert!(passed, "the pulse stopped when its donor left");
    assert!((world.inventory().water_equivalent_m3() - volume).abs() < 1e-10);
    world.close_store().unwrap();
}

#[test]
fn a_lost_request_releases_the_waiter() {
    let queue = Queue::default();
    let mut read = Read::default();
    read.offer([1, 2], &queue);
    let taken = queue.pop().unwrap();
    read.offer([1, 2], &queue);
    assert!(read.reply.get().is_none());
    drop(taken);
    read.offer([1, 2], &queue);
    assert!(read.reply.get().is_some_and(Result::is_err));
    // A promoted request leaves the other queue, and goes when that one closes.
    let mut read = Read::default();
    read.sent = queue.push(([3, 4], read.reply.clone()), true);
    assert!(read.sent && queue.push(([3, 4], read.reply.clone()), false));
    {
        let s = queue.state.lock().unwrap();
        assert_eq!((s.ahead.len(), s.active.len()), (0, 1));
    }
    assert_eq!(Arc::strong_count(&read.reply), 2);
    queue.close();
    assert!(queue.pop().is_none());
    read.offer([3, 4], &queue);
    assert!(read.reply.get().is_some_and(Result::is_err));
}

#[test]
fn cancelled_reads_do_not_pile_up_behind_a_stopped_reader() {
    let queue = Queue::default();
    let mut wanted = Vec::new();
    for i in 0..20 * SWEEP {
        let mut read = Read::default();
        read.offer([i as i128, 0], &queue);
        if i % 40 == 0 {
            wanted.push(read);
        }
    }
    let mut waiting = queue.state.lock().unwrap();
    assert!(waiting.active.len() <= SWEEP.max(2 * wanted.len()));
    // None of those that somebody waits for is lost, and they keep their order.
    waiting.active.retain(|(_, r)| Arc::strong_count(r) > 1);
    let left = waiting.active.iter().map(|(key, _)| key[0]);
    assert!(left.eq((0..wanted.len()).map(|n| 40 * n as i128)));
}

#[test]
fn cancelled_visits_keep_the_queue_bounded() {
    for (keys, visits) in [(1, 8 * SWEEP), (128, 2 * SWEEP)] {
        let (_dir, path) = place();
        let mut map = seeded(&path, (0..keys).map(|i| add(A, i, 0)));
        let writer = map.saved().writer.clone();
        let gate = writer.disk.lock().unwrap();
        let waits = map.saved().waited_for();
        for i in 0..visits {
            let key = add(A, i as i128 % keys, 0);
            map.visit(key);
            assert!(!map.saved().complete(key));
            map.now += DT;
            map.leave();
            assert!(!map.ids.contains_key(&key));
            let reads = &map.saved().reads;
            assert!(reads.active.is_empty());
            assert!(reads.queue.state.lock().unwrap().active.len() <= SWEEP);
        }
        assert_eq!(map.saved().waited_for(), waits);
        drop(gate);
        map.flush().unwrap();
    }
}

/// Saves that the timer asks for leave the preview alone, so the real ground comes at the same
/// time at each frame rate. Asking for a save in words installs it at once.
#[test]
fn periodic_and_cloud_saves_do_not_install_before_due() {
    let (dir, path) = place();
    let open = |path: &Path| {
        let mut w = Domain::new_empty(bare);
        w.open_store(path, 116, 42, 1).unwrap();
        w
    };
    let mut w = open(&path);
    w.bed.map.ensure(A, 0);
    w.bed.map.alter(A, 53, |c| {
        c.layer.bed -= 0.25;
        c.env.water.depth = 0.5;
    });
    w.close_store().unwrap();
    drop(w);
    let arrived = |w: &Domain| {
        let cell = w.bed.map.cell(A, 53);
        assert!((cell.layer.bed + 0.25).abs() < 1e-6, "{}", cell.layer.bed);
        assert!(cell.env.water.depth > 0.1);
        let water = w.inventory().water_equivalent_m3();
        assert!((water - 0.5 * CELL * CELL).abs() < 1e-6, "{water} m³");
    };
    for hz in [30, 60, 144] {
        let copy = dir.path().join(format!("due-{hz}"));
        std::fs::copy(&path, &copy).unwrap();
        let mut w = open(&copy);
        let dt = 1. / f64::from(hz);
        w.step_empty(dt, at(A));
        let start = Instant::now();
        while w.saved().reads.active[&A].reply.get().is_none() {
            assert!(start.elapsed() < TIMEOUT);
            thread::sleep(Duration::from_millis(1));
        }
        w.bed.map.sleep_tiles(Vec::new(), true);
        let air = &mut w.bed.map.attached().air;
        (air.latest, air.sent) = (Some(clouds::Snapshot(None)), None);
        w.save_clouds(None);
        w.bed.map.drain_deferred();
        assert!(!w.saved().complete(A), "{hz} Hz: a save installed the tile");
        let preview = w.bed.map.cell(A, 53).layer.bed;
        assert!((preview + 0.25 / 64.).abs() < 1e-6, "{hz} Hz: {preview}");
        let mut elapsed = 0.;
        while !w.saved().complete(A) {
            w.step_empty(dt, at(A));
            elapsed += dt;
            assert!(elapsed <= REVEAL_S + dt + 1e-9, "{hz} Hz: {elapsed} s");
        }
        assert!(elapsed + 1e-9 >= REVEAL_S, "{hz} Hz: {elapsed} s");
        arrived(&w);
    }
    {
        let copy = dir.path().join("due-flush");
        std::fs::copy(&path, &copy).unwrap();
        let mut w = open(&copy);
        w.step_empty(DT, at(A));
        assert!(!w.saved().complete(A));
        w.flush_store().unwrap();
        assert!(w.saved().complete(A));
        arrived(&w);
    }
    // A world record waits for edits made to a preview in its frame, and
    // an independent exact sheet must not escape the same frame.
    let separate = [74, 1];
    let mut w = open(&path);
    w.step_empty(DT, at(A));
    w.bed.map.alter(A, 2, |c| c.layer.bed -= 0.125);
    w.bed.map.ensure(separate, 0);
    w.bed.map.alter(separate, 7, |c| c.layer.bed -= 0.35);
    w.saved().flush().unwrap();
    let before = w.saved().head();
    w.save_world_record(1, b"edited");
    let s = w.saved();
    s.flush().unwrap();
    assert!(!s.complete(A));
    assert_eq!(s.head(), before);
    let record = s.writer.db.read_head_cube(WORLD_METADATA).unwrap();
    assert!(!record.contains_key(&WORLD_RECORD));
    w.flush_store().unwrap();
    drop(w);
    let mut w = open(&path);
    let record = w.load_world_record(|_, _, bytes| Ok(bytes.to_vec()));
    assert_eq!(record.unwrap(), Some(b"edited".to_vec()));
    w.step_empty(DT, at(A));
    w.flush_store().unwrap();
    assert!((w.bed.map.cell(A, 2).layer.bed + 0.125).abs() < 1e-5);
    w.bed.map.ensure(separate, 0);
    w.bed.map.arrive(true).unwrap();
    assert!((w.bed.map.cell(separate, 7).layer.bed + 0.35).abs() < 1e-5);
}

/// A world in which the first cell of this tile was changed in an earlier visit.
fn changed(
    path: &Path,
    ground: fn([f64; 2]) -> Column,
    key: Key,
    change: impl FnOnce(&mut GroundCell),
) {
    let mut w = Domain::new_empty(ground);
    w.open_store(path, 116, 42, 1).unwrap();
    w.bed.map.ensure(key, 0);
    w.bed.map.alter(key, 0, change);
    w.close_store().unwrap();
}

/// The rolling pickup enters a tile that it has woken only just before.
#[test]
fn a_tyre_rut_on_a_preview_survives_the_reveal() {
    let (_dir, path) = place();
    let key = [0, 14];
    let ground = |at: [f64; 2]| Column {
        soil: [0., 0.35, 0., 0.],
        moisture: 0.2,
        ..soil(at)
    };
    changed(&path, ground, key, |c| c.layer.soil[1] -= 0.1);
    let mut w = Domain::new_with_pickup(ground);
    let near = crate::Reach {
        x: TILE,
        z: TILE,
        ..Default::default()
    };
    w.set_resolution(crate::Resolution {
        adaptive: true,
        fine: near,
        half: near,
        quarter: near,
        eighth: near,
    });
    w.open_store(&path, 116, 42, 1).unwrap();
    let before = w.inventory();
    let controls = Controls {
        throttle: 0.9,
        four_wheel_drive: true,
        ..Default::default()
    };
    let [mut pressed, mut revealed] = [false; 2];
    for _ in 0..360 {
        w.step(DT, controls);
        let waits = !w.saved().complete(key);
        let map = &w.bed.map;
        pressed |= waits
            && map.ids.get(&key).is_some_and(|&slot| {
                let cells = &map.patches[slot].data;
                cells
                    .iter()
                    .any(|c| c.layer.rut > 1e-4 && c.layer.passes > 0.)
            });
        revealed = pressed && !waits;
        if revealed {
            break;
        }
    }
    assert!(
        pressed && revealed,
        "pressed {pressed}, revealed {revealed}"
    );
    w.bed.map.ensure(key, 0);
    let t = w.bed.map.patch(key);
    assert!(t.data.iter().any(|c| c.layer.rut > 1e-4), "the rut is lost");
    let corner = t.data[0].layer.soil[1];
    assert!((corner - 0.25).abs() < 0.02, "{corner} m in the old cut");
    let after = w.inventory();
    for (a, b) in after.minerals_m3.iter().zip(before.minerals_m3) {
        assert!((a - b).abs() < 1e-5, "{b} m³ of a mineral became {a}");
    }
    w.close_store().unwrap();
}

#[test]
fn soil_dug_and_water_poured_on_a_preview_balance_on_reveal() {
    let key = [20, 0];
    let bank = |at: [f64; 2]| Column {
        moisture: 0.15,
        ..soil(at)
    };
    let slope = |[x, _]: [f64; 2]| Column {
        height: 0.05 * x,
        steepest: 0.,
        ..Default::default()
    };
    let work = |ground: fn([f64; 2]) -> Column, x, saved: fn(&mut GroundCell), brush, dt| {
        let (_dir, path) = place();
        changed(&path, ground, key, saved);
        let mut w = Domain::new_empty(ground);
        w.open_store(&path, 116, 42, 1).unwrap();
        let at = Location::at_cell(key[0] * SIDE as i128 + x, 8);
        w.step_empty(DT, at);
        assert!(!w.saved().complete(key));
        let (before, height) = (w.inventory(), w.sample(at).height);
        w.brush(at, brush, dt);
        let dug = height - w.sample(at).height;
        assert!(!w.saved().complete(key));
        for _ in 0..(REVEAL_S / DT).ceil() as usize + 2 {
            w.step_empty(DT, at);
        }
        assert!(w.saved().complete(key));
        let (after, d) = (w.inventory(), w.diagnostics());
        let sand = after.minerals_m3[1] - before.minerals_m3[1] - d.edit_minerals_m3[1];
        let water = after.water_equivalent_m3() - before.water_equivalent_m3() - d.edit_water_m3;
        assert!(sand.abs() < 1e-6 && water.abs() < 1e-6, "{sand} {water} m³");
        let kept = height - w.sample(at).height;
        let moved = (d.edit_water_m3, d.transferred_m3);
        w.close_store().unwrap();
        (dug, kept, moved)
    };
    let dig = Brush {
        tool: Tool::Excavate,
        radius: 0.45,
        strength: 1.,
        ..Default::default()
    };
    let (dug, kept, _) = work(bank, 8, |c| c.layer.soil[1] -= 0.15, dig, DT);
    assert!(dug > 0.005 && kept > 0.004, "{dug} m, then {kept} m");
    let pour = Brush {
        tool: Tool::PourWater,
        radius: 0.6,
        strength: 1.5,
        ..Default::default()
    };
    let wet = |c: &mut GroundCell| c.env.water.depth = 0.2;
    let (.., (poured, flowed)) = work(slope, 10, wet, pour, 0.05);
    assert!(poured > 1e-4 && flowed > 0., "{poured} m³, {flowed} m³");
}
