//! Sheets that wait in memory for a busy writer, or for the next write to the slot.
use super::{stalls::limits, *};

const LEFT: Key = [-1, 0];

/// Lets go of the disk when `release` is dropped. After two seconds it does so by itself, so that
/// a tick which waits for it fails instead of hanging.
struct Held {
    release: mpsc::Sender<()>,
    holder: thread::JoinHandle<()>,
}

impl Held {
    /// The writer also seems to be at work, so nothing is published for its own sake.
    fn disk(store: &Store) -> Self {
        let (release, released) = mpsc::channel();
        let (locked, is_locked) = mpsc::channel();
        let writer = store.writer.clone();
        let holder = thread::spawn(move || {
            let _gate = writer.disk.lock().unwrap();
            locked.send(()).unwrap();
            let _ = released.recv_timeout(Duration::from_secs(2));
        });
        is_locked.recv().unwrap();
        store.cool_for(60);
        store.state().busy = true;
        Self { release, holder }
    }

    fn release(self) {
        drop(self.release);
        self.holder.join().unwrap();
    }
}

/// Moves water and soil across the border, out of a tile that leaves and into a live one.
fn hand_over(map: &mut Atlas, from: Sheet, water: f64, soil: f64) -> [GroundCell; 2] {
    let sent = from.1.sheet().data[15];
    map.alter(HOME, 0, |c| {
        c.env.water.depth += water;
        c.layer.soil[1] += soil;
    });
    map.sleep([from]);
    [sent, map.cell(HOME, 0)]
}

fn donor(site: &Site, bed: f64, water: f64, soil: f64) -> Sheet {
    sheet(site, LEFT, 15, |c| {
        c.layer.bed -= bed;
        c.env.water.depth -= water;
        c.layer.soil[1] -= soil;
    })
}

fn saved_pair(map: &Atlas) -> [GroundCell; 2] {
    [(LEFT, 15), (HOME, 0)].map(|(key, i)| map.saved().disk_cell(key, i))
}

#[test]
fn busy_writer_defers_live_captures_until_ready_or_retirement() {
    let (_dir, path) = place();
    let site = site(pond);
    let mut map = atlas(&site, &path);
    let writer = map.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    map.ensure(HOME, 0);
    let cut = |map: &mut Atlas, i, by| {
        map.serial += 1;
        map.alter(HOME, i, |c| c.layer.bed -= by);
        map.sleep_tiles(Vec::new(), true);
    };
    // The first cut is taken, for the writer is idle. More of them
    // must not clone the sheet again and again while it is stalled.
    cut(&mut map, 1, 0.05);
    for _ in 0..20 {
        cut(&mut map, 1, 0.005);
    }
    assert!(map.saved().deferred_live);
    // A donor that leaves then is staged, and goes out with the receiver.
    map.serial += 1;
    let pair = hand_over(
        &mut map,
        donor(&site, 0., 1. / 32., 1. / 64.),
        1. / 32.,
        1. / 64.,
    );
    assert!(map.saved().deferred_live);
    assert!(map.saved().staged.tiles.contains_key(&LEFT));
    assert_eq!(map.saved().stats.merged, 0);
    drop(gate);
    map.saved().flush().unwrap();
    assert_eq!(map.saved().head().version, 1);
    map.sleep([]);
    assert!(!map.saved().deferred_live);
    assert!(map.saved().staged.tiles.is_empty());
    map.saved().flush().unwrap();
    assert_eq!(map.saved().head().version, 2);
    assert_eq!(saved_pair(&map), pair);
    assert_eq!(map.saved().disk_cell(HOME, 1), map.cell(HOME, 1));

    // An edit during the cooldown goes out when that ends, without more movement.
    map.saved().cool_for(60);
    cut(&mut map, 2, 0.25);
    assert!(map.saved().deferred_live);
    map.saved().cool_for(0);
    map.sleep([]);
    assert!(!map.saved().deferred_live);
    map.saved().flush().unwrap();
    assert_eq!(map.saved().head().version, 3);
    assert_eq!(map.saved().disk_cell(HOME, 2), map.cell(HOME, 2));

    // Closing during a cooldown does not lose one either.
    map.saved().cool_for(60);
    cut(&mut map, 3, 0.375);
    assert!(map.saved().deferred_live);
    let last = map.cell(HOME, 3);
    drop(writer);
    map.finish_store();
    assert_eq!(store(&site, &path).disk_cell(HOME, 3), last);
}

#[test]
fn staged_retirements_defer_live_captures_and_stay_reachable() {
    let (_dir, path) = place();
    let site = site(pond);
    let mut map = atlas(&site, &path);
    map.sleep([donor(&site, 0.1, 0., 0.)]);
    map.flush().unwrap();
    assert_eq!(map.saved().head().version, 1);
    map.ensure(HOME, 0);
    (map.driver, map.replan) = (HOME, false);
    map.saved().cool_for(60);
    map.serial += 1;
    let staged = donor(&site, 0.25, 1. / 32., 1. / 64.);
    let [sent, received] = hand_over(&mut map, staged, 1. / 32., 1. / 64.);
    // The disk still holds the first version. The picture, the list
    // for clients and the reader all see the staged one.
    let s = map.saved();
    assert!(s.staged.tiles.contains_key(&LEFT) && s.deferred_live);
    assert_eq!((s.stats.merged, s.head().version), (0, 1));
    assert_eq!(cells(&s.read(LEFT).unwrap().unwrap())[15], sent);
    assert!(map.sleeping_keys().contains(&LEFT));
    let moved = map.archived(LEFT).unwrap().difference().water_m3;
    assert!((moved + CELL * CELL / 32.).abs() < 1e-6);

    // Driving back shows its preview, then reveals it without the disk.
    let waits = map.saved().waited_for();
    map.ensure(LEFT, 0);
    assert!(!map.saved().complete(LEFT));
    map.now += REVEAL_S;
    map.finish_reads();
    assert!(map.saved().complete(LEFT));
    assert_eq!(map.saved().waited_for(), waits);
    assert_eq!(map.cell(LEFT, 15), sent);
    // Another edit there goes out with the receiver once the writer is ready.
    map.serial += 1;
    map.alter(LEFT, 15, |c| c.layer.bed -= 0.125);
    map.saved().cool_for(0);
    map.replan = false;
    map.activate_around(NOBODY);
    assert!(map.saved().staged.tiles.is_empty() && !map.saved().deferred_live);
    map.saved().flush().unwrap();
    assert_eq!(map.saved().head().version, 2);
    assert_eq!(saved_pair(&map), [map.cell(LEFT, 15), received]);
}

#[test]
fn killing_between_staging_and_publishing_keeps_balanced_disk_and_publishes_after_interval() {
    const CHILD: &str = "OXEL_STAGE_CRASH_CHILD";
    let site = site(pond);
    let open = |path: &Path| {
        let (db, _) =
            WorldStore::open_slot(path, 3, 2, 1, &clouds::schema(), 1 << 20, 64 << 20).unwrap();
        let mut map = Atlas::new(site.clone());
        let store = Store::from_db(site.clone(), db, clouds::CLOUD, &AtomicBool::default());
        map.store = Some(store.unwrap());
        map.ensure(HOME, 0);
        map
    };
    if let Ok(path) = std::env::var(CHILD) {
        let mut map = open(path.as_ref());
        map.serial += 1;
        hand_over(&mut map, donor(&site, 0., 1. / 32., 0.), 1. / 32., 0.);
        map.flush().unwrap();
        let due = map.saved().state().next_due;
        assert!(due.is_some(), "a commit to a slot must arm the cooldown");
        map.saved().cool_for(60);
        map.serial += 1;
        let second = donor(&site, 0., 3. / 32., 1. / 32.);
        hand_over(&mut map, second, 1. / 16., 1. / 32.);
        assert!(map.saved().staged.tiles.contains_key(&LEFT));
        std::process::exit(137);
    }
    let (_dir, path) = place();
    let name = concat!(
        module_path!(),
        "::killing_between_staging_and_publishing_keeps_balanced_disk_and_publishes_after_interval"
    );
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name.split_once("::").unwrap().1, "--nocapture"])
        .env(CHILD, &path)
        .status();
    assert_eq!(status.unwrap().code(), Some(137));

    // The first transfer is there, and neither half of the second one.
    let mut map = open(&path);
    let holds = |map: &Atlas, version, moved: f64| {
        assert_eq!(map.saved().head().version, version);
        let depths = saved_pair(map).map(|c| c.env.water.depth);
        let wanted = [1. - moved, 1. + moved];
        assert!(
            depths
                .iter()
                .zip(wanted)
                .all(|(d, w)| (d - w).abs() < 1e-12)
        );
    };
    holds(&map, 1, 1. / 32.);

    // A staged sheet goes out at the first tick in which the writer is ready.
    map.arrive(true).unwrap();
    (map.driver, map.replan) = (HOME, false);
    map.saved().cool_for(60);
    map.saved().state().busy = true;
    map.serial += 1;
    hand_over(&mut map, donor(&site, 0., 3. / 32., 0.), 1. / 16., 0.);
    assert!(map.saved().staged.tiles.contains_key(&LEFT));
    assert_eq!(map.saved().head().version, 1);
    map.saved().cool_for(0);
    map.saved().state().busy = false;
    map.replan = false;
    map.activate_around(NOBODY);
    assert!(map.saved().staged.tiles.is_empty());
    map.saved().flush().unwrap();
    holds(&map, 2, 3. / 32.);
}

fn dug(site: &Site, x: i128) -> Sheet {
    let by = 0.01 * (x as f64 + 1.);
    sheet(site, [x, 0], 0, |c| c.layer.bed -= by)
}

/// Water flows from a tile that leaves into the live one beside it.
fn drain(map: &mut Atlas, x: i128) -> Sheet {
    map.ensure([x + 1, 0], 0);
    map.alter([x + 1, 0], 0, |c| c.env.water.depth += 0.125);
    sheet(&map.site, [x, 0], 15, |c| c.env.water.depth -= 0.125)
}

/// Every cut is there, and the water of the last two tiles adds up.
fn all_saved(site: &Site, path: &Path, cuts: i128) {
    let store = store(site, path);
    for x in 0..cuts {
        assert_eq!(store.disk_cell([x, 0], 0), dug(site, x).1.sheet().data[0]);
    }
    let flow = [cuts, cuts + 1].map(|x| store.disk([x, 0]).unwrap().difference().water_m3);
    assert!(
        flow[0] < 0. && (flow[0] + flow[1]).abs() < 1e-12,
        "{flow:?}"
    );
}

/// Each time the staged sheets reach their limit they join what waits for
/// the disk, and no call waits for that.
#[test]
fn staged_retirements_merge_without_waiting_while_disk_stalls() {
    let (_dir, path) = place();
    let site = site(pond);
    let mut map = atlas(&site, &path);
    limits(&mut map, 3, 32);
    let held = Held::disk(map.saved());
    let fast = |map: &mut Atlas, tile| {
        let start = Instant::now();
        map.sleep([tile]);
        assert!(start.elapsed() < Duration::from_millis(200));
    };
    let merged = |map: &Atlas, tiles: &[i128]| {
        let s = map.saved();
        assert_eq!((s.staged.tiles.len(), s.staged.bytes), (0, 0));
        assert!(s.waited_for() == 0 && !s.warned_limit);
        let waiting: BTreeSet<_> = s.state().pending.tiles.keys().map(|k| k[0]).collect();
        assert!(waiting.iter().eq(tiles));
    };
    (0..3).for_each(|x| fast(&mut map, dug(&site, x)));
    merged(&map, &[0, 1, 2]);
    // Both sides of a transfer must be in the same batch.
    let border = drain(&mut map, 5);
    for tile in [dug(&site, 3), dug(&site, 4), border] {
        fast(&mut map, tile);
    }
    merged(&map, &[0, 1, 2, 3, 4, 5, 6]);
    map.saved().state().busy = false;
    held.release();
    map.finish_store();
    all_saved(&site, &path, 5);
}

#[test]
fn staged_retirements_wait_only_at_hard_pending_limit() {
    const HOLD: Duration = Duration::from_millis(120);
    let (_dir, path) = place();
    let site = site(soil);
    let mut map = atlas(&site, &path);
    limits(&mut map, 2, 6);
    let held = Held::disk(map.saved());
    for x in 0..5 {
        let start = Instant::now();
        map.sleep([dug(&site, x)]);
        assert!(start.elapsed() < HOLD / 2);
    }
    let s = map.saved();
    assert!(s.waited_for() == 0 && !s.warned_limit);
    assert_eq!(s.state().pending.tiles.len(), 4);
    s.state().busy = false;
    let waits = s.waits.clone();
    let start = Instant::now();
    thread::scope(|scope| {
        scope.spawn(move || {
            while waits.load(Relaxed) == 0 && start.elapsed() < TIMEOUT {
                thread::yield_now();
            }
            thread::sleep(HOLD);
            held.release();
        });
        map.sleep([dug(&site, 5)]);
    });
    let s = map.saved();
    assert!(s.staged.tiles.is_empty() && s.warned_limit);
    assert_eq!(s.waited_for(), 1);
    let waited = Duration::from_nanos(s.wait_ns.load(Relaxed));
    assert!(waited >= HOLD - Duration::from_millis(20), "{waited:?}");
    map.flush().unwrap();
    for x in 0..6 {
        let saved = map.saved().disk_cell([x, 0], 0);
        assert_eq!(saved, dug(&site, x).1.sheet().data[0]);
    }
}

#[test]
fn stalled_pending_and_staged_tiles_all_save_on_quit() {
    let (_dir, path) = place();
    let site = site(pond);
    let mut map = atlas(&site, &path);
    limits(&mut map, 2, 32);
    let held = Held::disk(map.saved());
    map.sleep([dug(&site, 0), dug(&site, 1)]);
    let border = drain(&mut map, 2);
    map.sleep([border]);
    let s = map.saved();
    assert_eq!(s.waited_for(), 0);
    assert_eq!(
        (s.staged.tiles.len(), s.state().pending.tiles.len()),
        (1, 2)
    );
    s.state().busy = false;
    thread::scope(|scope| {
        scope.spawn(move || {
            thread::sleep(Duration::from_millis(60));
            held.release();
        });
        map.finish_store();
    });
    all_saved(&site, &path, 2);
}
