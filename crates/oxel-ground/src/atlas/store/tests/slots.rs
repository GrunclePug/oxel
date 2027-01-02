//! The size and the history of a local slot, and the record that an application keeps in it.
use super::*;
use slot::Space;

const LIMIT: u64 = 16_000_000;

fn open(path: &Path) -> Domain {
    let mut w = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0., 0.35, 0., 0.],
        ..Default::default()
    });
    assert!(w.open_slot(path, 4, 2, 1, LIMIT).unwrap().is_none());
    w
}

fn height(w: &Domain) -> f64 {
    w.sample(NOBODY).height
}

fn record(w: &mut Domain) -> io::Result<Option<(u32, Vec<u8>)>> {
    w.load_world_record(|_, version, bytes| Ok((version, bytes.to_vec())))
}

#[test]
fn the_former_inventory_is_put_aside_before_reading_tiles() {
    let (_dir, path) = place();
    let mut previous = clouds::schema();
    previous.retain(|q| q.id != far::BAND.quantity);
    drop(WorldStore::open(&path, 4, 2, 1, &previous).unwrap());
    let bytes = std::fs::read(&path).unwrap();
    let mut world = Domain::new_empty(bare);
    let backup = world.open_slot(&path, 4, 2, 1, LIMIT).unwrap().unwrap();
    assert_eq!(std::fs::read(backup).unwrap(), bytes);
    world.close_store().unwrap();
    assert!(world.open_slot(&path, 4, 2, 1, LIMIT).unwrap().is_none());
}

/// A wet trail lets go of old roots before the next large allocation. On closing that waits
/// for another time if there is room, and a slot that was just swept has time as well.
#[test]
fn a_sweep_comes_when_the_next_save_could_fill_the_slot() {
    let due = |collected_at, written, version, bytes, limit, incoming, closing| {
        let space = Space {
            collected_at,
            written,
        };
        space.due(version, bytes, limit, incoming, closing)
    };
    let (small, large, save) = (68 << 20, 136 << 20, 6 << 20);
    for (collected_at, written, version, bytes, limit, closing, wanted) in [
        (0, 0, 17, small, 512_000_000, false, false),
        (0, 0, 18, large, 512_000_000, false, true),
        (large, 0, 19, large, 512_000_000, false, false),
        (large, 6 * save, 24, large, 512_000_000, false, true),
        (
            large,
            35_000_000,
            177,
            213_409_792,
            750_000_000,
            false,
            true,
        ),
        (
            large,
            35_000_000,
            177,
            213_409_792,
            750_000_000,
            true,
            false,
        ),
        (large, 35_000_000, 177, 213_409_792, 228_409_792, true, true),
        (0, 0, 109, 284_692_480, 2_000_000_000, false, false),
    ] {
        let found = due(collected_at, written, version, bytes, limit, save, closing);
        assert_eq!(found, wanted, "version {version} of {bytes} bytes");
    }
}

#[test]
fn pressure_releases_intermediate_ticks_before_the_first_64() {
    let (_dir, path) = place();
    let mut world = open(&path);
    for _ in 0..3 {
        world.dig(NOBODY);
        world.flush_store().unwrap();
    }
    let (db, head) = (&world.saved().writer.db, world.saved().head());
    assert!((2..64).contains(&head.version));
    let (bytes, _) = db.capacity().unwrap();
    db.set_limit(bytes * 3).unwrap();
    let mut space = Space::default();
    space.make_room(db, head.version, 1000, false).unwrap();
    assert_eq!(world.saved().head(), head);
    assert!(db.at(0).unwrap().is_some() && db.at(1).unwrap().is_none());
    db.set_limit(LIMIT).unwrap();
}

#[test]
fn a_wet_drive_reclaims_history_in_the_pause_between_saves() {
    let db = WorldStore::memory(4, 2, 1, &clouds::schema()).unwrap();
    for tick in 1..=3 {
        let clock = postcard::to_allocvec(&[f64::from(tick), 0.]).unwrap();
        let edit = Edit {
            address: WORLD_METADATA,
            band: bands::PRINTS,
            values: Some(&clock),
        };
        db.commit(db.head().unwrap(), &[edit], &[]).unwrap();
    }
    let mut space = Space::default();
    // A 272 MiB file doubled after just 49 MiB of changes. Check the
    // retained roots on arrival and the bytes between automatic saves.
    let bytes = 272 << 20;
    assert!(space.idle_due(&db, bytes).unwrap());
    assert!(!space.idle_due(&db, 68 << 20).unwrap());
    space.collect(&db, bytes).unwrap();
    assert!(!space.idle_due(&db, bytes).unwrap());
    space.written = 3 * (11 << 20);
    assert!(space.idle_due(&db, bytes).unwrap());
}

#[test]
fn short_visits_cannot_keep_every_old_root_alive() {
    let (_dir, path) = place();
    let mut last = None;
    for tick in 1..=67 {
        let mut world = Domain::new_empty(bare);
        let schema = clouds::schema();
        let (db, old) = WorldStore::open_slot(&path, 4, 2, 1, &schema, 1 << 20, LIMIT).unwrap();
        assert!(old.is_none());
        let stop = AtomicBool::new(false);
        let site = world.bed.map.site.clone();
        let store = Store::from_db(site, db, clouds::CLOUD, &stop).unwrap();
        assert_eq!(store.clock, last);
        // The preview may still be cancelled. Even a barrier here must
        // leave its history alone. Then stall the writer through the real
        // attachment and the next tick's hand-off.
        store.flush().unwrap();
        let writer = store.writer.clone();
        let gate = writer.disk.lock().unwrap();
        world.attach_store(store, &stop).unwrap();
        writer.closing.store(true, Relaxed);
        last = Some([f64::from(tick), 0.]);
        let store = world.bed.map.attached();
        store.batch(Vec::new(), Default::default(), last);
        let waiting = writer.state().out.clock;
        let first = writer.db.at(1).unwrap();
        drop(gate);
        assert_eq!(waiting, last);
        assert!(tick != 66 || first.is_some());
        store.flush().unwrap();
        assert_eq!(store.head().version, tick as u64);
        assert!(writer.db.at(0).unwrap().is_some());
        assert!(tick != 67 || writer.db.at(1).unwrap().is_none());
        world.bed.map.store.take();
    }
}

#[test]
fn a_world_record_shares_the_slot_limit_and_survives_an_unreadable_payload() {
    let (_dir, path) = place();
    let mut w = open(&path);
    let first = w.dig(NOBODY);
    drop(w);

    let mut w = open(&path);
    assert!(record(&mut w).unwrap().is_none());
    assert!((height(&w) - first).abs() < 1e-4);
    w.save_world_record(7, b"earlier");
    w.save_world_record(8, b"later");
    drop(w);
    let mut w = open(&path);
    let blocked = w.load_world_record::<()>(|_, _, _| Err(invalid("unknown record")));
    assert!(blocked.unwrap_err().to_string().contains("unknown record"));
    w.save_world_record(9, b"overwritten");
    assert!(w.dig(NOBODY) < first);
    let error = w.flush_store().unwrap_err().to_string();
    assert!(error.contains("unknown record"), "the ground stays with it");
    drop(w);

    let kept = Some((8, b"later".to_vec()));
    let mut w = open(&path);
    assert_eq!(record(&mut w).unwrap(), kept);
    assert!((height(&w) - first).abs() < 1e-4);
    w.set_store_limit(0).unwrap();
    w.save_world_record(10, b"cannot fit");
    assert!(!w.flush_store().unwrap_err().to_string().is_empty());
    assert!(record(&mut w).is_err(), "stale after a failed write");
    drop(w);

    let mut w = open(&path);
    assert_eq!(record(&mut w).unwrap(), kept);
    assert!((height(&w) - first).abs() < 1e-4);
}

#[test]
fn a_world_record_holds_terrain_until_the_end_of_the_step() {
    let (_dir, path) = place();
    let mut w = open(&path);
    w.save_world_record(1, b"stood");
    w.flush_store().unwrap();
    let before = height(&w);
    w.saved().cool_for(0);
    let head = w.saved().head();
    w.with_world_record(|world| {
        assert!(world.dig(NOBODY) < before - 1e-3);
        // The pickup can activate its new tile after another component
        // has already changed this one.
        world.bed.map.sleep_tiles(Vec::new(), true);
        world.saved().flush()?;
        assert_eq!(world.saved().head(), head);
        Ok(Some((2, b"lifted".to_vec())))
    })
    .unwrap();
    w.flush_store().unwrap();
    let after = height(&w);
    drop(w);
    let mut w = open(&path);
    assert_eq!(record(&mut w).unwrap(), Some((2, b"lifted".to_vec())));
    assert!((height(&w) - after).abs() < 1e-4);
}
