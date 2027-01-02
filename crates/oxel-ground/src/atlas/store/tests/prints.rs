//! An old root, the pending snapshot, and the live atlas can be three
//! different moments. Each must show a matching surface and impression.
use super::*;

fn dirt(_: [f64; 2]) -> Column {
    Column {
        soil: [0., 0., 0.35, 0.],
        ..Default::default()
    }
}

fn world(path: &Path) -> Domain {
    let mut w = Domain::new_empty(dirt);
    w.open_store(path, 1, 42, 1).unwrap();
    w
}

/// The same, seen from far away.
fn from_afar(path: &Path) -> Domain {
    let mut w = Domain::new_empty(dirt);
    let far = Location::at_cell(1600, 0);
    w.bed.map.activate(far, far);
    w.open_store(path, 1, 42, 1).unwrap();
    assert!(!w.bed.map.ids.contains_key(&HOME));
    w
}

fn go_away(map: &mut Atlas) {
    let far = Location::at_cell(1600, 0);
    map.activate(far, far);
    assert!(!map.ids.contains_key(&HOME));
}

fn home(im: &Imprints) -> Vec<Texel> {
    picture(im, HOME)
}

/// A reopened world shows the prints, while the map goes on at home.
#[test]
fn a_scuff_returns_after_eviction_and_a_cold_read() {
    let (_dir, path) = place();
    let mut w = world(&path);
    let map = &mut w.bed.map;
    map.mark(HOME, 15, Texel::new(0., 0.4));
    let before = home(&map.imprints);
    assert!(!map.patch(HOME).altered);
    go_away(map);
    map.forget_prints();
    map.flush().unwrap();
    map.saved().state().recent.clear();
    let writer = map.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    map.activate(NOBODY, NOBODY);
    assert!(!map.saved().complete(HOME) && map.imprints.is_empty());
    drop(gate);
    drop(writer);
    map.flush().unwrap();
    assert_eq!(home(&map.imprints), before);
    assert!(!map.patch(HOME).altered, "a scuff became a physical edit");
    w.reset(dirt);
    assert!(w.imprints().is_empty());
    w.open_store(&path, 1, 42, 1).unwrap();
    assert_eq!(home(w.imprints()), before);
    assert!(!w.bed.map.patch(HOME).altered);
}

#[test]
fn the_buried_print_survives_the_snow_and_the_snow_print() {
    let (_dir, path) = place();
    let mut w = world(&path);
    let cell = [3, 5];
    let ground = w.physics_cell(cell);
    w.bed.map.mark(cell, 17, Texel::new(-0.01, 0.42));
    let bare = home(w.imprints());
    let replace = |w: &mut Domain, c, now| {
        assert!(w.replace_cells(&[(cell, c)]));
        imprint::flush(&mut w.bed.map, None, now, 1., 0.);
    };
    let mut snow = ground;
    snow.env.snow_depth = 0.5;
    snow.env.snow_swe = 0.15;
    replace(&mut w, snow, 1.);
    w.bed.map.mark(cell, 21, Texel::new(-0.185, 1.));
    let covered = home(w.imprints());
    assert_ne!(covered, bare);
    w.reset(dirt);
    w.open_store(&path, 1, 42, 1).unwrap();
    assert_eq!(home(w.imprints()), covered);
    replace(&mut w, ground, 1.);
    assert_eq!(home(w.imprints()), bare);
    let mut cut = ground;
    cut.layer.soil = [0.; 4];
    replace(&mut w, cut, 2.);
    assert!(w.imprints().is_empty());
    drop(w);
    assert!(world(&path).imprints().is_empty());
}

#[test]
fn a_stalled_writer_never_pairs_a_new_rut_with_an_old_print() {
    let (_dir, path) = place();
    let mut w = world(&path);
    let write = |w: &mut Domain, depth: f32| {
        let mut c = w.physics_cell(HOME);
        c.layer.rut = f64::from(depth);
        assert!(w.replace_cells(&[(HOME, c)]));
        w.bed.map.mark(HOME, 0, Texel::new(-depth, 0.5));
    };
    let check = |tile: &Tile, depth: f32| {
        assert_eq!(saved_tread(tile, HOME)[0], Texel::new(-depth, 0.5));
        assert_eq!(cells(tile)[0].layer.rut, f64::from(depth));
    };
    write(&mut w, 0.015);
    w.flush_store().unwrap();
    let writer = w.saved().writer.clone();
    let old = w.saved().head();
    let gate = writer.disk.lock().unwrap();
    write(&mut w, 0.025);
    w.bed.map.sleep_tiles(Vec::new(), true);
    let pending = w.saved().read(HOME).unwrap().unwrap();
    write(&mut w, 0.035);
    w.bed.map.sleep_tiles(Vec::new(), true);
    check(&pending, 0.025);
    drop(gate);
    w.flush_store().unwrap();
    let old = writer.db.read_cube(old.root, address(HOME)).unwrap();
    check(&bands::decode(&writer.site, HOME, old).unwrap().0, 0.015);
    check(&w.saved().disk(HOME).unwrap(), 0.035);
    let head = w.saved().head();
    w.flush_store().unwrap();
    assert_eq!(head, w.saved().head(), "nothing changed");
}

#[test]
fn prints_made_during_a_cold_read_overlay_only_their_own_texels() {
    let (_dir, path) = place();
    let mut w = world(&path);
    let (old, new) = (Texel::new(-0.01, 0.3), Texel::new(-0.02, 0.5));
    for (cell, texel) in [(HOME, 0), (HOME, 1), ([1, 0], 1)] {
        w.bed.map.mark(cell, texel, old);
    }
    drop(w);
    let mut w = from_afar(&path);
    let writer = w.saved().writer.clone();
    let gate = writer.disk.lock().unwrap();
    w.bed.map.activate(NOBODY, NOBODY);
    assert!(!w.saved().complete(HOME));
    w.bed.map.mark(HOME, 1, new);
    let same = w.physics_cell([1, 0]);
    assert!(w.replace_cells(&[([1, 0], same)]));
    drop(gate);
    drop(writer);
    w.flush_store().unwrap();
    let result = home(w.imprints());
    assert_eq!(&result[..2], &[old, new]);
    assert_eq!(result[17], Texel::default());
    drop(w);
    assert_eq!(home(world(&path).imprints()), result);
}

#[test]
fn rain_while_away_is_counted_once_after_reopening() {
    let (_dir, path) = place();
    let mut w = world(&path);
    let map = &mut w.bed.map;
    map.mark(HOME, 17, Texel::new(-0.01, 0.42));
    go_away(map);
    map.imprints.set_capacity(0);
    imprint::flush(map, None, 100., 100., 0.001);
    assert!(map.imprints.is_empty());
    drop(w);
    let [washed, again] = [(); 2].map(|()| {
        let mut w = world(&path);
        imprint::flush(&mut w.bed.map, None, 1., 1., 0.);
        let mut shown = [[0; 4]; SIDE * SIDE];
        w.imprints().veil(HOME, &mut shown);
        shown[0][0]
    });
    assert!((1..255).contains(&washed));
    assert_eq!(again, washed);
}

#[test]
fn closing_into_memory_keeps_a_cold_mark_and_an_old_unmarked_slot() {
    let (_dir, path) = place();
    let mut w = world(&path);
    let cell = [16, 0];
    let mut changed = w.physics_cell(cell);
    changed.layer.rut = 0.01;
    assert!(w.replace_cells(&[(cell, changed)]));
    drop(w);
    let mut w = world(&path);
    assert_eq!(w.physics_cell(cell), changed);
    assert!(w.imprints().is_empty());
    let value = Texel::new(-0.01, 0.42);
    let map = &mut w.bed.map;
    map.mark(HOME, 17, value);
    map.mark(cell, 9, value);
    go_away(map);
    map.forget_prints();
    w.close_store().unwrap();
    assert_eq!(home(w.imprints())[257], value);
    assert_eq!(picture(w.imprints(), tile(cell))[9], value);
}

#[test]
fn an_overhanging_mark_keeps_its_sleeping_ground() {
    let (_dir, path) = place();
    let mut w = world(&path);
    let mut cell = w.physics_cell(HOME);
    cell.layer.rut = 0.01;
    assert!(w.replace_cells(&[(HOME, cell)]));
    let (old, new) = (Texel::new(-0.01, 0.5), Texel::new(-0.02, 0.7));
    w.bed.map.mark(HOME, 0, old);
    drop(w);
    let mut w = from_afar(&path);
    w.bed.map.mark(HOME, 1, new);
    drop(w);
    let w = world(&path);
    assert_eq!(w.physics_cell(HOME), cell);
    assert_eq!(&home(w.imprints())[..2], &[old, new]);
}

#[test]
fn a_remote_picture_never_reaches_ground_or_either_save() {
    let (_dir, path) = place();
    let mut w = world(&path);
    let (here, away) = (Texel::new(-0.001, 0.25), Texel::new(-0.045, 0.9));
    w.bed.map.mark(HOME, 2, here);
    let ground = w.physics_cell(HOME);
    let before = w.checkpoint().unwrap();
    let mut remote = Imprints::default();
    remote.press_sample(HOME, &ground, 2, away);
    w.show_prints(Some(Arc::new(remote)));
    assert_eq!(home(w.imprints())[2], away);
    assert_eq!(home(&w.bed.map.imprints)[2], here);
    assert_eq!(w.physics_cell(HOME), ground);
    assert!(w.checkpoint().unwrap() == before);
    w.reset(dirt);
    assert!(w.imprints().is_empty());
    w.open_store(&path, 1, 42, 1).unwrap();
    assert_eq!(home(w.imprints())[2], here);
}

/// A long contact can reach beyond the resident tiles. Flush saves such a
/// print over the sleeping ground while the reader still owns an older copy.
#[test]
fn a_prefetch_cannot_undo_a_saved_overhanging_tyre_print() {
    for (others, in_flight) in [(CACHE - 1, false), (CACHE, false), (CACHE, true)] {
        let (_dir, path) = place();
        let key = [-2, 0];
        drop(seeded(&path, [key]));
        let mut w = super::world(&path);
        let map = &mut w.bed.map;
        let rx = map.saved().intercept();
        let approach = at([-1, 0]);
        map.activate_around(approach);
        let reply = rx.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(reply.0, key);
        assert!(reply.1.as_ref().unwrap().prints.is_none());
        let mut held = Some(reply);
        if !in_flight {
            accept(held.take().unwrap());
        }
        map.saved().deliver();
        assert!(map.saved().reads.preview.contains_key(&key));
        assert!(!map.ids.contains_key(&key));
        let live = (0..others as i128).map(|i| [i, 0]);
        map.set_centres(&live.clone().map(at).collect::<Vec<_>>());
        map.activate_around(approach);
        for key in live {
            map.alter(key, 3, |c| c.layer.rut = 0.0125);
        }
        let print = Texel::new(-0.01, 0.75);
        map.mark(at(key).cell, 0, print);
        map.flush().unwrap();
        let on_disk = |map: &Atlas| saved_tread(&map.saved().disk(key).unwrap(), key)[0];
        assert_eq!(on_disk(map), print, "the first barrier saves the mark");
        let cached = map.saved().state().find(key).is_some();
        assert_eq!(cached, others < CACHE);
        if let Some(reply) = held {
            accept(reply);
        }
        map.activate_around(at(key));
        map.load_exact_at(at(key)).unwrap();
        assert_eq!(tread(&map.imprints, key)[0], print);
        assert_eq!(map.cell(key, 19).layer.rut, 0.03125);
        assert_eq!(map.saved().stats.prefetched, 0);
        drop(w);
        assert_eq!(on_disk(&super::world(&path).bed.map), print);
    }
}

/// A replacement discards the saved mark on its own base cell, whether the picture still has
/// it or not. In the last case a new mark on the sleeping tile keeps that picture.
#[test]
fn replacing_soil_clears_a_cached_or_evicted_scuff_but_keeps_new_presses() {
    for case in 0..8 {
        let [evict, press, overhang] = [1, 2, 4].map(|bit| case & bit != 0);
        let (_dir, path) = place();
        let mut w = super::world(&path);
        let map = &mut w.bed.map;
        map.visit(A);
        let old = Texel::new(-0.01, 0.75);
        let cell = at(A).cell;
        map.mark(cell, 0, old);
        map.sleep_tiles(Vec::new(), true);
        map.leave();
        map.saved().flush().unwrap();
        assert_eq!(saved_tread(&map.saved().disk(A).unwrap(), A)[0], old);
        if evict {
            map.forget_prints();
        } else {
            imprint::flush(map, None, DT, DT, 0.);
            assert!(!map.imprints.is_empty());
        }
        let other = Texel::new(-0.012, 0.5);
        if overhang {
            map.mark(add(cell, 1, 0), 0, other);
        } else {
            map.visit(A);
            assert!(!map.saved().complete(A));
            assert!(!map.saved().reads.active[&A].is_physical());
        }
        let mut replacement = w.physics_cell(cell);
        replacement.layer.soil[1] -= 0.125;
        replacement.sync();
        assert!(w.replace_cells(&[(cell, replacement)]));
        let mut new = Texel::default();
        if press {
            new = Texel::new(-0.015, 0.5);
            w.bed.map.mark(cell, 1, new);
        }
        w.flush_store().unwrap();
        let current = tread(w.imprints(), A);
        assert_eq!(current, [Texel::default(), new, Texel::default()]);
        drop(w);
        let disk = super::world(&path).saved().disk(A).unwrap();
        assert_eq!(cells(&disk)[0], replacement);
        assert_eq!(saved_tread(&disk, A), current);
        if overhang {
            let mut im = Imprints::default();
            im.load(A, disk.prints, CellMask::default());
            assert_eq!(picture(&im, A)[imprint::IMPRINT_TEXELS], other);
        }
    }
}

/// Equal physical sheets and batch sizes for the two slot measurements.
pub(crate) fn print_slot(
    path: PathBuf,
    rows: &[(Key, imprint::Saved)],
    tread: bool,
) -> io::Result<u64> {
    let mut w = Domain::new_empty(dirt);
    w.open_slot(&path, 1, 42, 1, 2_000_000_000)?;
    let writer = &w.saved().writer;
    let mut writing = Writing::default();
    for group in rows.chunks(64) {
        let mut batch: Vec<_> = group
            .iter()
            .map(|(key, prints)| {
                let (key, mut tile) = stored(sheet(&writer.site, *key, 0, |c| c.layer.rut = 0.015));
                tile.prints = tread.then(|| prints.clone());
                (key, tile)
            })
            .collect();
        batch.sort_unstable_by_key(|&(k, _)| k);
        let out = Outbox {
            clock: tread.then_some([230., 0.]),
            ..Default::default()
        };
        writer.commit(&batch, out, &mut writing)?;
    }
    drop(w);
    Ok(std::fs::metadata(path)?.len())
}
