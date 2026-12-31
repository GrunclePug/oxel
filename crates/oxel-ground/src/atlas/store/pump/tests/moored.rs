use super::*;
use crate::pressure::{Afloat, Floats};

const DEEP: f64 = 2.;

fn lake() -> Domain {
    let mut w = Domain::new_empty(|_: [f64; 2]| Column {
        height: -DEEP,
        water_level: Some(0.),
        ..soil([0.; 2])
    });
    assert!(w.set_resolution(single()));
    w
}

/// A lake with a wall in the first rows of tile A, saved, and gone from memory.
fn walled(path: &Path) -> io::Result<Domain> {
    let mut w = lake();
    w.open_store(path, 1, 42, 1)?;
    let map = &mut w.bed.map;
    visit(map, A);
    let (slot, serial) = (map.ids[&A], map.serial);
    let t = &mut map.patches[slot];
    let mut cells = Vec::new();
    for i in 0..3 * SIDE {
        let e = &mut t.data[i].env;
        (e.displacement, e.displacement_level_m, e.water.depth) = (DEEP, Some(0.), 0.);
        t.touch_cell(serial, i);
        cells.push(Afloat {
            cell: t.point(i).cell,
            depth: DEEP,
            level: 0.,
        });
    }
    cells.sort_unstable_by_key(|f| f.cell);
    map.floats = Floats::new(cells, Floats::default()).0;
    leave(map);
    assert!(!map.ids.contains_key(&A));
    map.flush()?;
    store(map).writer.state.lock().unwrap().recent.clear();
    Ok(w)
}

/// Highest and lowest surface in tile A, m.
fn surface(map: &Atlas) -> [f64; 2] {
    let heads = map.patches[map.ids[&A]].data.iter().map(|c| c.env.head());
    heads.fold([f64::MIN, f64::MAX], |[high, low], h| {
        [high.max(h), low.min(h)]
    })
}

/// The quay of a saved lake came back with a heap of 1.85 m on one side and a trough as deep
/// on the other, until the whole tile was read. That ran over the yard. The preview of a tile
/// knows how much of its water a body displaced, if not where.
#[test]
fn water_beside_a_wall_comes_back_level() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut w = walled(&dir.path().join("quay"))?;
    let map = &mut w.bed.map;
    let amount = |map: &Atlas| -> f64 {
        let cells = map.patches[map.ids[&A]].data.iter();
        cells.map(|c| c.env.water.depth).sum()
    };
    let rx = intercept(map);
    // Some time after the world has opened.
    map.now += 1.;
    visit(map, A);
    assert!(map.previews(A));
    let [high, low] = surface(map);
    assert!(
        high.abs().max(low.abs()) < 1e-9,
        "the lake at the wall lies between {low} and {high} m"
    );
    let cells = (SIDE * SIDE) as f64;
    let full = DEEP * (cells - 3. * SIDE as f64);
    assert!((amount(map) - full).abs() < 1e-9, "{} m", amount(map));
    accept(rx.recv_timeout(TIMEOUT).unwrap());
    *store(map).writer.deliver.lock().unwrap() = None;
    map.load_exact_at(at(A))?;
    assert!(!map.previews(A));
    let [high, low] = surface(map);
    assert!(high.abs().max(low.abs()) < 1e-9, "{low} to {high} m");
    let cells = &map.patches[map.ids[&A]].data;
    assert_eq!(cells[0].env.displacement, DEEP);
    assert_eq!(cells[SIDE * SIDE - 1].env.displacement, 0.);
    assert!((amount(map) - full).abs() < 1e-9, "{} m", amount(map));
    Ok(())
}

/// Nobody claims what a wall displaced while a world opens, for its body comes later. Tiles in
/// which something stands in the water are read in full at once, also those further out that
/// begin with wider cells.
#[test]
fn a_world_opens_with_the_water_level_at_its_walls() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("quay");
    drop(walled(&path)?);
    for level in 0..3 {
        let mut w = lake();
        let map = &mut w.bed.map;
        let slot = map.ensure(A, level);
        assert_eq!(map.patches[slot].level, level);
        assert!(map.floats.cells().is_empty());
        w.open_store(&path, 1, 42, 1)?;
        let map = &mut w.bed.map;
        assert!(!map.previews(A), "level {level}");
        let [high, low] = surface(map);
        assert!(
            high.abs().max(low.abs()) < 1e-9,
            "the lake lies between {low} and {high} m in cells of level {level}"
        );
        let slot = map.ids[&A];
        map.patches[slot].adapt(0);
        let cells = &map.patches[slot].data;
        assert_eq!(cells[0].env.displacement, DEEP);
        assert_eq!(cells[SIDE * SIDE - 1].env.displacement, 0.);
    }
    Ok(())
}

/// A boat gets its place after its world has opened, and the tile around it wakes only then.
/// Until time goes on, that one is read in full as well.
#[test]
fn a_tile_that_wakes_before_the_first_tick_ends_is_level_too() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("quay");
    drop(walled(&path)?);
    for (later, previews) in [(0., false), (1., true)] {
        let mut w = lake();
        w.open_store(&path, 1, 42, 1)?;
        let map = &mut w.bed.map;
        assert!(!map.ids.contains_key(&A));
        map.now += later;
        visit(map, A);
        assert_eq!(map.previews(A), previews, "{later} s after it opened");
        let [high, low] = surface(map);
        assert!(high.abs().max(low.abs()) < 1e-9, "{low} to {high} m");
    }
    Ok(())
}

/// Older records do not say how much was displaced, so each with standing water counts as one
/// in which there may be a wall. One without says so.
#[test]
fn an_older_record_with_water_may_have_a_wall_in_it() -> io::Result<()> {
    let site = lake().bed.map.site.clone();
    let mut patch = Patch::new(A, &site, 0);
    let e = &mut patch.data[0].env;
    (e.displacement, e.displacement_level_m, e.water.depth) = (DEEP, Some(0.), 0.);
    let tile = Tile {
        archive: Some(Archive::exact(&mut patch)),
        page: Default::default(),
        reliefs: Default::default(),
        fine: None,
        prints: None,
    };
    let base = bands::Original::new(&site.tile(A));
    let new = bands::encode(&base, &tile)?;
    let mut old = new.clone();
    assert!(old.remove(&far::HELD).is_some());
    // It opens as it did.
    let columns = |t: &Tile| {
        let exact = t.archive.as_ref().and_then(|a| a.exact.as_ref());
        exact.expect("exact").data.to_vec()
    };
    let opened = bands::decode(&site, A, old.clone())?;
    assert!(columns(&opened) == columns(&tile));
    let mut wrong = new.clone();
    wrong.insert(far::HELD, [1_f64; 4].map(f64::to_le_bytes).concat());
    assert!(bands::decode(&site, A, wrong).is_err());
    let stands = |mut bands: bands::Bands| {
        bands.retain(|b, _| b.step >= 8);
        far::Far::read(&site, A, bands).map(|far| far.stands)
    };
    assert!(stands(old)? && stands(new)?);
    // The same lake with a dent in its bed, and nothing in the water.
    let mut patch = Patch::new(A, &site, 0);
    patch.data[3].layer.rut = 0.25;
    let tile = Tile {
        archive: Some(Archive::exact(&mut patch)),
        page: Default::default(),
        ..tile
    };
    let new = bands::encode(&base, &tile)?;
    let mut old = new.clone();
    assert!(old.remove(&far::HELD).is_some());
    assert!(stands(old)? && !stands(new)?);
    Ok(())
}
