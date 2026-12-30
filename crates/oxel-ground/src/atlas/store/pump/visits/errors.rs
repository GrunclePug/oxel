use super::*;

fn report_on_drop(w: &mut Domain) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    w.on_store_close_error(move |e| {
        let _ = tx.send(e.to_string());
    });
    rx
}

#[test]
fn a_full_slot_keeps_subsequent_edits_and_reports_once_on_close() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("full");
    let open = || -> io::Result<Domain> {
        let mut w = Domain::new_empty(soil);
        assert!(w.set_resolution(single()));
        assert!(w.open_slot(&path, 1, 42, 1, 32 << 20)?.is_none());
        Ok(w)
    };
    let mut w = open()?;
    let reports = report_on_drop(&mut w);
    let map = &mut w.bed.map;
    let origin = map.ids[&[0, 0]];
    map.patches[origin].data[19].layer.rut = 0.03125;
    map.patches[origin].touch_cell(map.serial, 19);
    w.flush_store()?;
    let version = store(&w.bed.map).writer.db.head()?.version;
    let limit = std::fs::metadata(&path)?.len() - 1;
    w.set_store_limit(limit)?;
    let map = &mut w.bed.map;
    map.patches[origin].data[19].layer.rut = 0.0625;
    map.patches[origin].touch_cell(map.serial, 19);
    let first = w.flush_store().unwrap_err().to_string();
    assert_eq!(w.store_error().as_deref(), Some(first.as_str()));
    assert!(first.contains("limit") || first.to_lowercase().contains("full"));
    let waits = w.loading().waits;
    let map = &mut w.bed.map;
    for n in 1..=64 {
        visit(map, A);
        map.now += REVEAL_S;
        map.activate_around(Location::ZERO);
        let t = &mut map.patches[map.ids[&A]];
        t.data[19].env.water.depth += 1. / 512.;
        t.data[19].env.snow_swe += 1. / 1024.;
        t.data[19].env.snow_depth += 1. / 256.;
        t.data[19].layer.soil[1] -= 1. / 1024.;
        t.data[19].sync();
        t.touch_cell(map.serial, 19);
        mark(map, A, 0, Texel::new(-0.01, 0.5));
        leave(map);
        let tile = store(map).read(A)?.unwrap();
        assert_eq!(cells(&tile)[19].env.water.depth, n as f64 / 512.);
        assert_eq!(cells(&tile)[19].env.snow_swe, n as f64 / 1024.);
        assert_eq!(cells(&tile)[19].layer.soil[1], 0.5 - n as f64 / 1024.);
        assert_eq!(saved_tread(&tile, A)[0], Texel::new(-0.01, 0.5));
    }
    assert_eq!(w.loading().waits, waits);
    assert_eq!(w.loading().pending_writes, 2);
    assert_eq!(w.close_store().unwrap_err().to_string(), first);
    assert!(w.store_enabled());
    assert_eq!(w.physics_cell([3, 1]).layer.rut, 0.0625);
    let started = Instant::now();
    drop(w);
    let elapsed = started.elapsed();
    assert!(elapsed < TIMEOUT);
    assert_eq!(reports.recv_timeout(TIMEOUT).unwrap(), first);
    assert!(reports.try_recv().is_err());
    let restored = open()?;
    assert_eq!(store(&restored.bed.map).writer.db.head()?.version, version);
    assert_eq!(restored.physics_cell([3, 1]).layer.rut, 0.03125);
    assert!(store(&restored.bed.map).read(A)?.is_none());
    Ok(())
}

const READ_ERROR: &str = "simulated one-shot disk read error";

fn fail_read(map: &mut Atlas) {
    let rx = intercept(map);
    visit(map, A);
    let (key, result, reply) = rx.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(key, A);
    assert_eq!(cells(&result.unwrap())[19].layer.rut, 0.03125);
    *store(map).writer.deliver.lock().unwrap() = None;
    assert!(reply.set(Err(io::Error::other(READ_ERROR))).is_ok());
}

#[test]
fn an_early_read_error_is_reported_even_if_the_visit_ends_before_reveal() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("cancel-error");
    drop(seeded(&path, [A])?);
    let mut w = world(&path)?;
    let reports = report_on_drop(&mut w);
    let map = &mut w.bed.map;
    fail_read(map);
    map.now += 1. / 60.;
    leave(map);
    assert!(!map.ids.contains_key(&A));
    assert_eq!(w.store_error().as_deref(), Some(READ_ERROR));
    assert_eq!(w.flush_store().unwrap_err().to_string(), READ_ERROR);
    assert_eq!(w.close_store().unwrap_err().to_string(), READ_ERROR);
    drop(w);
    assert_eq!(reports.recv_timeout(TIMEOUT).unwrap(), READ_ERROR);
    assert!(reports.try_recv().is_err());
    Ok(())
}
