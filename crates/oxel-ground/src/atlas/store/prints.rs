//! An old root, the pending snapshot, and the live atlas can be three
//! different moments. Each must show a matching surface and impression.
use super::*;
use crate::{Column, Domain, Imprints, Texel, imprint};

const KEY: Key = [0, 0];

fn dirt(_: [f64; 2]) -> Column {
    Column {
        soil: [0., 0., 0.35, 0.],
        ..Default::default()
    }
}

fn world(path: &Path) -> io::Result<Domain> {
    let mut w = Domain::new_empty(dirt);
    w.open_store(path, 1, 42, 1)?;
    Ok(w)
}

fn mark(w: &mut Domain, cell: Key, at: usize, value: Texel) {
    mark_cell(&mut w.bed.map, cell, at, value);
}

pub(super) fn mark_cell(map: &mut Atlas, cell: Key, at: usize, value: Texel) {
    let c = map.full(cell);
    map.imprints.press_sample(cell, &c, at, value);
}

fn picture(im: &Imprints) -> Vec<Texel> {
    picture_at(im, KEY)
}

pub(super) fn picture_at(im: &Imprints, key: Key) -> Vec<Texel> {
    let mut out = vec![Texel::default(); 256 * 256];
    im.read(key, &mut out);
    out
}

#[test]
fn a_scuff_returns_after_eviction_and_a_cold_read() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("tile");
    let mut w = world(&path)?;
    let value = Texel::new(0., 0.4);
    mark(&mut w, KEY, 15, value);
    let before = picture(w.imprints());
    let map = &mut w.bed.map;
    assert!(!map.patches[map.ids[&KEY]].altered);
    map.imprints.set_capacity(0);
    let far = Location::at_cell(1600, 0);
    map.activate(far, far);
    assert!(!map.ids.contains_key(&KEY));
    imprint::flush(map, None, 1., 1., 0.);
    assert!(map.imprints.is_empty());
    map.flush()?;
    let writer = map.store.as_ref().unwrap().writer.clone();
    writer.state.lock().unwrap().recent.clear();
    let gate = writer.disk.lock().unwrap();
    map.activate(Location::ZERO, Location::ZERO);
    assert!(!map.store.as_ref().unwrap().complete(KEY));
    assert!(map.imprints.is_empty());
    drop(gate);
    map.flush()?;
    assert_eq!(picture(&map.imprints), before);
    assert!(
        !map.patches[map.ids[&KEY]].altered,
        "a scuff became a physical edit"
    );
    drop(writer);
    w.reset(dirt);
    assert!(w.imprints().is_empty());
    w.open_store(&path, 1, 42, 1)?;
    assert_eq!(picture(w.imprints()), before);
    assert!(!w.bed.map.patches[w.bed.map.ids[&KEY]].altered);
    Ok(())
}

#[test]
fn the_buried_print_survives_the_snow_and_the_snow_print() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("snow");
    let mut w = world(&path)?;
    let cell = [3, 5];
    let ground = w.physics_cell(cell);
    mark(&mut w, cell, 17, Texel::new(-0.01, 0.42));
    let bare = picture(w.imprints());
    let mut snow = ground;
    snow.env.snow_depth = 0.5;
    snow.env.snow_swe = 0.15;
    assert!(w.replace_cells(&[(cell, snow)]));
    imprint::flush(&mut w.bed.map, None, 1., 1., 0.);
    mark(&mut w, cell, 21, Texel::new(-0.185, 1.));
    let covered = picture(w.imprints());
    assert_ne!(covered, bare);
    w.reset(dirt);
    w.open_store(&path, 1, 42, 1)?;
    assert_eq!(picture(w.imprints()), covered);
    assert!(w.replace_cells(&[(cell, ground)]));
    imprint::flush(&mut w.bed.map, None, 1., 1., 0.);
    assert_eq!(picture(w.imprints()), bare);
    let mut cut = ground;
    cut.layer.soil = [0.; 4];
    assert!(w.replace_cells(&[(cell, cut)]));
    imprint::flush(&mut w.bed.map, None, 2., 1., 0.);
    assert!(w.imprints().is_empty());
    drop(w);
    assert!(world(&path)?.imprints().is_empty());
    Ok(())
}

#[test]
fn a_stalled_writer_never_pairs_a_new_rut_with_an_old_print() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut w = world(&dir.path().join("together"))?;
    let write = |w: &mut Domain, depth: f32| {
        let mut c = w.physics_cell(KEY);
        c.layer.rut = f64::from(depth);
        assert!(w.replace_cells(&[(KEY, c)]));
        mark(w, KEY, 0, Texel::new(-depth, 0.5));
    };
    let check = |tile: Tile, depth: f32| {
        let mut im = Imprints::default();
        im.load(KEY, tile.prints, CellMask::default());
        assert_eq!(picture(&im)[0], Texel::new(-depth, 0.5));
        assert_eq!(
            tile.archive.as_ref().unwrap().exact.as_ref().unwrap().data[0]
                .layer
                .rut,
            f64::from(depth)
        );
    };
    write(&mut w, 0.015);
    w.flush_store()?;
    let writer = w.bed.map.store.as_ref().unwrap().writer.clone();
    let db = &writer.db;
    let old = db.head()?;
    let gate = writer.disk.lock().unwrap();
    write(&mut w, 0.025);
    w.bed.map.sleep_tiles(Vec::new(), true);
    let pending = w.bed.map.store.as_ref().unwrap().read(KEY)?.unwrap();
    write(&mut w, 0.035);
    w.bed.map.sleep_tiles(Vec::new(), true);
    check(pending, 0.025);
    drop(gate);
    w.flush_store()?;
    check(
        bands::decode(&writer.site, KEY, db.read_cube(old.root, address(KEY))?)?,
        0.015,
    );
    check(
        bands::decode(&writer.site, KEY, db.read_head_cube(address(KEY))?)?,
        0.035,
    );
    let head = db.head()?;
    w.flush_store()?;
    assert_eq!(head, db.head()?, "an unchanged frame wrote another root");
    Ok(())
}

#[test]
fn prints_made_during_a_cold_read_overlay_only_their_own_texels() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("promotion");
    let mut w = world(&path)?;
    let old = Texel::new(-0.01, 0.3);
    let new = Texel::new(-0.02, 0.5);
    mark(&mut w, KEY, 0, old);
    mark(&mut w, KEY, 1, old);
    mark(&mut w, [1, 0], 1, old);
    drop(w);
    let mut w = Domain::new_empty(dirt);
    let far = Location::at_cell(1600, 0);
    w.bed.map.activate(far, far);
    w.open_store(&path, 1, 42, 1)?;
    let writer = w.bed.map.store.as_ref().unwrap().writer.clone();
    let gate = writer.disk.lock().unwrap();
    w.bed.map.activate(Location::ZERO, Location::ZERO);
    assert!(!w.bed.map.store.as_ref().unwrap().complete(KEY));
    mark(&mut w, KEY, 1, new);
    let cell = [1, 0];
    assert!(w.replace_cells(&[(cell, w.physics_cell(cell))]));
    drop(gate);
    w.flush_store()?;
    let result = picture(w.imprints());
    assert_eq!(&result[..2], &[old, new]);
    assert_eq!(result[17], Texel::default());
    drop(writer);
    drop(w);
    assert_eq!(picture(world(&path)?.imprints()), result);
    Ok(())
}

#[test]
fn rain_while_away_is_counted_once_after_reopening() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("rain");
    let mut w = world(&path)?;
    mark(&mut w, KEY, 17, Texel::new(-0.01, 0.42));
    let map = &mut w.bed.map;
    let far = Location::at_cell(1600, 0);
    map.activate(far, far);
    map.imprints.set_capacity(0);
    imprint::flush(map, None, 100., 100., 0.001);
    assert!(map.imprints.is_empty());
    drop(w);
    let mut w = world(&path)?;
    let relief = |w: &Domain| {
        let mut shown = [[0; 4]; SIDE * SIDE];
        w.imprints().veil(KEY, &mut shown);
        shown[0][0]
    };
    imprint::flush(&mut w.bed.map, None, 1., 1., 0.);
    let washed = relief(&w);
    assert!((1..255).contains(&washed));
    drop(w);
    let mut w = world(&path)?;
    imprint::flush(&mut w.bed.map, None, 1., 1., 0.);
    assert_eq!(relief(&w), washed);
    Ok(())
}

#[test]
fn closing_into_memory_keeps_a_cold_mark_and_an_old_unmarked_slot() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("older");
    let mut w = world(&path)?;
    let cell = [16, 0];
    let mut changed = w.physics_cell(cell);
    changed.layer.rut = 0.01;
    assert!(w.replace_cells(&[(cell, changed)]));
    drop(w);
    let mut w = world(&path)?;
    assert_eq!(w.physics_cell(cell), changed);
    assert!(w.imprints().is_empty());
    let value = Texel::new(-0.01, 0.42);
    mark(&mut w, KEY, 17, value);
    mark(&mut w, cell, 9, value);
    let map = &mut w.bed.map;
    let far = Location::at_cell(1600, 0);
    map.activate(far, far);
    map.imprints.set_capacity(0);
    imprint::flush(map, None, 1., 1., 0.);
    assert!(map.imprints.is_empty());
    w.close_store()?;
    let mut out = vec![Texel::default(); 256 * 256];
    assert!(w.imprints().read(KEY, &mut out));
    assert_eq!(out[257], value);
    assert!(w.imprints().read([1, 0], &mut out));
    assert_eq!(out[9], value);
    Ok(())
}

#[test]
fn an_overhanging_mark_keeps_its_sleeping_ground() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("outside");
    let mut w = world(&path)?;
    let mut cell = w.physics_cell(KEY);
    cell.layer.rut = 0.01;
    assert!(w.replace_cells(&[(KEY, cell)]));
    let old = Texel::new(-0.01, 0.5);
    mark(&mut w, KEY, 0, old);
    drop(w);
    let mut w = Domain::new_empty(dirt);
    let far = Location::at_cell(1600, 0);
    w.bed.map.activate(far, far);
    w.open_store(&path, 1, 42, 1)?;
    assert!(!w.bed.map.ids.contains_key(&KEY));
    let new = Texel::new(-0.02, 0.7);
    mark(&mut w, KEY, 1, new);
    w.flush_store()?;
    drop(w);
    let w = world(&path)?;
    assert_eq!(w.physics_cell(KEY), cell);
    assert_eq!(&picture(w.imprints())[..2], &[old, new]);
    Ok(())
}

/// Equal physical sheets and batch sizes for the two slot measurements.
pub(crate) fn print_slot(
    path: std::path::PathBuf,
    rows: &[(Key, crate::imprint::Saved)],
    tread: bool,
) -> io::Result<u64> {
    let mut w = Domain::new_empty(dirt);
    w.open_slot(&path, 1, 42, 1, 2_000_000_000)?;
    let store = w.bed.map.store.as_ref().unwrap();
    let mut writing = Writing::default();
    for group in rows.chunks(64) {
        let mut batch = Vec::new();
        for (key, prints) in group {
            let mut patch = Patch::new(*key, &store.writer.site, 0);
            patch.data[0].layer.rut = 0.015;
            batch.push((
                *key,
                Tile {
                    page: Default::default(),
                    archive: Some(Archive::exact(&mut patch)),
                    reliefs: Default::default(),
                    fine: None,
                    prints: tread.then(|| prints.clone()),
                },
            ));
        }
        batch.sort_unstable_by_key(|&(k, _)| k);
        store.writer.commit(
            &batch,
            Default::default(),
            tread.then_some([230., 0.]),
            None,
            &mut writing,
        )?;
    }
    drop(w);
    Ok(std::fs::metadata(path)?.len())
}

#[test]
fn a_remote_picture_never_reaches_ground_or_either_save() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("visitor");
    let mut w = world(&path)?;
    let home = Texel::new(-0.001, 0.25);
    let away = Texel::new(-0.045, 0.9);
    mark(&mut w, KEY, 2, home);
    let ground = w.physics_cell(KEY);
    let before = w.checkpoint()?;
    let mut remote = Imprints::default();
    remote.press_sample(KEY, &ground, 2, away);
    w.show_prints(Some(Arc::new(remote)));
    assert_eq!(picture(w.imprints())[2], away);
    assert_eq!(picture(&w.bed.map.imprints)[2], home);
    assert_eq!(w.physics_cell(KEY).layer.height(), ground.layer.height());
    assert!(w.checkpoint()? == before);
    w.reset(dirt);
    assert!(w.imprints().is_empty());
    w.open_store(&path, 1, 42, 1)?;
    assert_eq!(picture(w.imprints())[2], home);
    Ok(())
}
