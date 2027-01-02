//! Clouds share the roots of the ground.
use super::*;
use clouds::Snapshot;
use oxel_sky::{
    billows::{
        Cargo, Habit,
        bricks::{Changes, Key as Cube},
    },
    outlook::Clouds,
};

fn world() -> Domain {
    Domain::new_empty(bare)
}

fn open(path: &Path) -> Domain {
    let mut w = world();
    w.open_store(path, 1, 2, 3).unwrap();
    w
}

fn air(sky: &Clouds, x: f64) -> Arc<Changes> {
    let at = Location::new(x, 3000., 0.);
    let blow = sky.blow(at, [0., -4e6, 0.], 60., [9e10, 1500.]);
    let mut air = Changes::new(sky.pattern.age() - 21.);
    air.step(sky, &Habit::default(), 1., &[blow]);
    assert!(air.bricks.keys().next().is_some());
    Arc::new(air)
}

fn cubes(air: &Changes) -> BTreeMap<Cube, Vec<u8>> {
    let cube = |key| {
        let mut bytes = Vec::new();
        assert!(air.bricks.write(key, &mut bytes));
        (key, bytes)
    };
    air.bricks.keys().map(cube).collect()
}

/// What the store gives back for the clouds it got.
fn loaded(w: &mut Domain, sky: &Clouds) -> BTreeMap<Cube, Vec<u8>> {
    cubes(&w.load_clouds(sky).unwrap().unwrap())
}

#[test]
fn version_one_exhaust_survives_the_addition_of_smoke() {
    let at = [1_f64, 2., 3000.];
    let (still, calm) = ([0_f64; 2], [0_f64; 3]);
    let none = None::<f64>;
    let puff = (
        at, 3_f64, still, false, 5_f64, calm, 10_f64, 0_f64, 1_f64, none,
    );
    let row = (vec![puff], at, 0.1_f64, true);
    let old = (1_u8, [0_f64; 3], vec![row], Vec::<()>::new());
    let mut bytes = postcard::to_allocvec(&old).unwrap();
    let (stamp, wakes) = clouds::clock(&bytes).unwrap();
    let air = Changes::resume(stamp, wakes, &world().clouds()).unwrap();
    let puff = air.wakes.puffs().next().unwrap();
    assert_eq!((puff.at, puff.haze()), (at, 0.));
    bytes.push(0);
    assert!(clouds::clock(&bytes).is_err());
}

#[test]
fn deferred_air_retries_at_rest_and_a_failed_writer_releases_it() {
    let (_dir, path) = place();
    let mut w = open(&path);
    let sky = w.clouds();
    let first = air(&sky, 1.);
    let writer = w.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    // The read that held up publication has finished without a tile moving.
    w.bed.map.attached().air.latest = Some(Snapshot(Some(first.clone())));
    w.bed.map.sleep([]);
    assert!(writer.state().out.air.is_some());
    writer.state().fail("disk full");
    drop(gate);
    assert_eq!(Arc::strong_count(&first), 1);
    let next = air(&sky, 2.);
    w.save_clouds(Some(&next));
    assert_eq!(Arc::strong_count(&next), 1);
    assert!(w.flush_store().is_err());
}

#[test]
fn one_dirty_signal_publishes_the_air_and_the_ground_in_one_root() {
    let (_dir, path) = place();
    let mut w = open(&path);
    let sky = w.clouds();
    let before = w.saved().head();
    let key = [-1, 0];
    w.bed.map.ensure(key, 0);
    let writer = w.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    let mut last = None;
    for x in [-5000., 5000.] {
        w.bed.map.serial += 1;
        w.bed.map.alter(key, 0, |c| c.env.water.depth += 0.125);
        last = Some(air(&sky, x));
        w.save_clouds(last.as_ref());
    }
    drop(gate);
    let s = w.saved();
    s.flush().unwrap();
    assert_eq!(s.head().version, before.version + 1);
    assert_eq!(s.head().parent, before.root);
    assert_eq!(s.disk_cell(key, 0).env.water.depth, 0.25);
    let saved = writer.read_clouds(&sky).unwrap().unwrap();
    assert_eq!(cubes(&saved), cubes(&last.unwrap()));
}

#[test]
fn changed_cubes_live_wakes_and_clock_reopen_together() {
    let (_dir, path) = place();
    let mut w = open(&path);
    let mut sky = w.clouds();
    assert!(w.load_clouds(&sky).unwrap().is_none());
    sky.pattern.drift([15., -10.], 48.);
    let mut a = air(&sky, -5000.);
    w.save_clouds(Some(&a));
    w.flush_store().unwrap();
    let last = w.bed.map.attached().air.sent.as_mut().unwrap();
    last.at -= Duration::from_secs(6);
    assert!(!last.due(&a));
    let at = Location::new(1250., 3200., -2020.);
    let jet = sky.blow(at, [0., -4e6, 0.], 25., [1.2e10, 550.]);
    sky.pattern.drift([15., -10.], 0.2);
    let fire = sky.blow(at, [0.; 3], 3., [1e6, 0.]);
    let wash = sky.blow(at, [0., 500., 0.], 10., [0.; 2]);
    let blows = [
        (jet, Cargo::Exhaust),
        (fire, Cargo::Smoke(0.1)),
        (wash, Cargo::Dust(0.4)),
    ];
    Arc::make_mut(&mut a).stir(&sky, &Habit::default(), 0.2, blows.into_iter());
    assert!(a.wakes.puffs().any(|p| p.haze() > 0.));
    assert!(a.wakes.puffs().any(|p| p.haze() < 0.));
    assert!(last.due(&a));
    last.at = Instant::now();
    w.save_clouds(Some(&a));
    drop(w); // A final tick between autosaves must survive exit.
    assert!(world().open_store(&path, 1, 3, 3).is_err());
    let mut w = open(&path);
    let mut fresh = w.clouds();
    let mut b = w.load_clouds(&fresh).unwrap().unwrap();
    b.align(&mut fresh);
    assert_eq!(sky.within(at), fresh.within(at));
    assert_eq!(a.stamp(), b.stamp());
    assert!(a.wakes.puffs().eq(b.wakes.puffs()));
    assert_eq!(cubes(&a), cubes(&b));
    fresh.pattern.drift([15., -10.], 21.);
    Arc::make_mut(&mut b).step(&fresh, &Habit::default(), 21., &[]);
    assert!(b.wakes.puffs().next().is_none());
    assert!(b.bricks.keys().count() > a.bricks.keys().count());
    for air in [b, air(&fresh, 40_000.)] {
        w.save_clouds(Some(&air));
        assert_eq!(cubes(&air), loaded(&mut w, &fresh));
    }
    w.save_clouds(None);
    assert!(w.load_clouds(&fresh).unwrap().is_none());
}

#[test]
fn pre_cloud_world_can_keep_air_and_reject_a_broken_cube() {
    let (_dir, path) = place();
    drop(WorldStore::open(&path, 1, 2, 3, &bands::schema()).unwrap());
    let mut w = open(&path);
    let sky = w.clouds();
    let a = air(&sky, -5000.);
    w.save_clouds(Some(&a));
    w.close_store().unwrap();
    w.open_store(&path, 1, 2, 3).unwrap();
    assert_eq!(cubes(&a), loaded(&mut w, &sky));
    let writer = &w.saved().writer;
    let edit = Edit {
        address: clouds::address(a.bricks.keys().next().unwrap()),
        band: writer.cloud_band,
        values: Some(&[1, 2, 3]),
    };
    writer.db.commit(w.saved().head(), &[edit], &[]).unwrap();
    for _ in 0..2 {
        let error = w.load_clouds(&sky).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        w.save_clouds(None);
    }
}

#[test]
fn opening_a_slot_loads_clouds_without_waiting_for_background_collection() {
    let (_dir, path) = place();
    let open = || {
        let mut w = world();
        w.open_slot(&path, 1, 2, 3, 64 << 20).unwrap();
        w
    };
    let mut w = open();
    let sky = w.clouds();
    let a = air(&sky, -5000.);
    w.save_clouds(Some(&a));
    drop(w);

    let mut w = open();
    let writer = w.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    // Queue a background attachment check behind the locked disk gate,
    // mirroring a large slot collecting old roots right after open.
    w.saved().send(Work::Attached).unwrap();
    let (done, finished) = mpsc::channel();
    let reader = thread::spawn(move || {
        let found = loaded(&mut w, &sky);
        let _ = done.send(());
        (w, sky, found)
    });
    let finished = finished.recv_timeout(Duration::from_secs(1)).is_ok();
    drop(gate);
    let (mut w, sky, found) = reader.join().unwrap();
    assert!(finished, "load_clouds waited for the collection");
    assert_eq!(found, cubes(&a));
    // Saving new clouds or clearing them still flushes before reading back.
    let b = air(&sky, 40_000.);
    w.save_clouds(Some(&b));
    assert_eq!(loaded(&mut w, &sky), cubes(&b));
    w.save_clouds(None);
    assert!(w.load_clouds(&sky).unwrap().is_none());
}
