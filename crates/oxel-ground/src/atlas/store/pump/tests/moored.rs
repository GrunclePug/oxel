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

/// What a system of bodies does with the ground.
fn on<R>(mut w: Domain, act: impl FnOnce(&mut crate::Land) -> R) -> (Domain, R) {
    let mut land = crate::Land(w.bed);
    let answer = act(&mut land);
    w.bed = land.0;
    (w, answer)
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

/// A quay is laid piece by piece while somebody comes nearer. The first piece in a tile took all
/// that was displaced there for its own, so the lake fell into the places of the others, and
/// they threw it out again.
#[test]
fn a_saved_wall_keeps_its_place_until_all_of_it_has_come() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("quay");
    drop(walled(&path)?);
    let mut w = lake();
    w.open_store(&path, 1, 42, 1)?;
    visit(&mut w.bed.map, A);
    let slot = w.bed.map.ids[&A];
    let cells: Vec<_> = {
        let t = &w.bed.map.patches[slot];
        (0..4 * SIDE).map(|i| t.point(i).cell).collect()
    };
    let depths = |w: &Domain| {
        let t = &w.bed.map.patches[w.bed.map.ids[&A]];
        [0, SIDE, 2 * SIDE, 3 * SIDE].map(|i| t.data[i].env.displacement)
    };
    let kept =
        |land: &crate::Land| [0, SIDE, 2 * SIDE, 3 * SIDE].map(|i| land.0.map.kept.at(cells[i]));
    let wall = |rows: &[f64]| -> Vec<Afloat> {
        let row = |(k, depth): (usize, &f64)| {
            let place = |&cell: &Key| Afloat {
                cell,
                depth: *depth,
                level: 0.,
            };
            cells[k * SIDE..][..SIDE].iter().map(place).collect()
        };
        let mut all: Vec<_> = rows.iter().enumerate().flat_map::<Vec<_>, _>(row).collect();
        all.sort_unstable_by_key(|f| f.cell);
        all
    };
    // One piece comes, and half of the next one.
    let (mut w, left) = on(w, |land| {
        land.float(wall(&[DEEP, 0.5 * DEEP]));
        kept(land)
    });
    assert_eq!(left, [0., 0.5 * DEEP, DEEP, 0.]);
    for tick in 0..30 {
        assert_eq!(depths(&w), [DEEP, DEEP, DEEP, 0.], "tick {tick}");
        w.step_empty(1. / 60., at(A));
    }
    let [high, low] = surface(&w.bed.map);
    assert!(high.abs().max(low.abs()) < 1e-6, "{low} to {high} m");
    // The rest comes.
    let (w, left) = on(w, |land| {
        land.float(wall(&[DEEP; 3]));
        kept(land)
    });
    assert_eq!(depths(&w), [DEEP, DEEP, DEEP, 0.]);
    assert_eq!(left, [0.; 4]);
    // Nothing of that is left for anybody else.
    let (w, again) = on(w, |land| {
        let wall = cells[..3 * SIDE].iter();
        wall.map(|c| land.claim(*c, DEEP)).sum::<f64>()
    });
    assert_eq!(again, 0.);
    // They go, and nothing holds the water back any more.
    let (w, ()) = on(w, |land| land.float(Vec::new()));
    assert_eq!(depths(&w), [0.; 4]);
    Ok(())
}

/// The world puts a body away while the lake is there in wider cells, and each is half yard.
/// Their mean does not tell how much belongs in the place of the body, so less came back than
/// went when somebody was near again.
#[test]
fn a_body_that_goes_from_wide_cells_leaves_its_place_free() {
    let bank = |[x, _]: [f64; 2]| (x / CELL).floor() as i64 & 1 == 1;
    let mut w = Domain::new_empty(move |at: [f64; 2]| Column {
        height: if bank(at) { 1. } else { -DEEP },
        water_level: Some(0.),
        ..soil([0.; 2])
    });
    assert!(w.set_resolution(single()));
    visit(&mut w.bed.map, A);
    let slot = w.bed.map.ids[&A];
    let t = &mut w.bed.map.patches[slot];
    let i = (0..SIDE).find(|&i| t.point(i).cell[0] & 1 == 0);
    let i = i.expect("every other column is lake");
    let e = &mut t.data[i].env;
    assert_eq!(e.water.depth, DEEP);
    (e.displacement, e.displacement_level_m, e.water.depth) = (DEEP, Some(0.), 0.);
    let cell = t.point(i).cell;
    t.adapt(1);
    let place = Afloat {
        cell,
        depth: DEEP,
        level: 0.,
    };
    w.bed.map.floats = Floats::new(vec![place], Floats::default()).0;
    w.put_away(&[(cell, DEEP)]);
    assert_eq!(w.bed.trace.edit_water_m3, 0., "m³ came into wide cells");
    assert_eq!(w.bed.map.kept.at(cell), DEEP);
    let t = &mut w.bed.map.patches[slot];
    t.adapt(0);
    let beside = t.point(i + SIDE).cell;
    // Somebody drives by before it is back, and what is left over near them was their own.
    w.bed.map.driver = A;
    let (_, found) = on(w, |land| {
        land.claim(beside, DEEP);
        land.arrived();
        land.claim(cell, DEEP)
    });
    assert_eq!(found, DEEP, "the body finds its place taken");
}

/// A car is parked on the quay of a saved lake. Pieces of the wall that came a tick later had
/// lost their places to it, and threw as much water out again.
#[test]
fn a_car_beside_a_saved_wall_takes_no_place_of_what_is_to_come() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("quay");
    drop(walled(&path)?);
    let mut w = lake();
    w.open_store(&path, 1, 42, 1)?;
    let map = &mut w.bed.map;
    visit(map, A);
    map.driver = A;
    let t = &map.patches[map.ids[&A]];
    let row = |k: usize| -> Vec<Key> { (0..SIDE).map(|i| t.point(k * SIDE + i).cell).collect() };
    let [first, second] = [0, 1].map(row);
    let place = |&cell: &Key| Afloat {
        cell,
        depth: DEEP,
        level: 0.,
    };
    let mut wall: Vec<_> = first.iter().map(place).collect();
    wall.sort_unstable_by_key(|f| f.cell);
    let (_, [waits, over]) = on(w, |land| {
        land.float(wall);
        let waits = land.0.map.kept.at(second[0]);
        land.arrived();
        [waits, land.0.map.kept.at(second[0])]
    });
    assert_eq!(waits, DEEP, "the second piece has lost its place");
    assert_eq!(over, 0., "what the car holds back is still kept");
    Ok(())
}

/// Two bodies share cells of a saved lake, and both come in one tick. What is kept there is
/// given to the first that asks. Each found all of it, and no water made room for the second.
#[test]
fn two_bodies_do_not_find_the_same_place() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("quay");
    drop(walled(&path)?);
    let mut w = lake();
    w.open_store(&path, 1, 42, 1)?;
    visit(&mut w.bed.map, A);
    let cell = w.bed.map.patches[w.bed.map.ids[&A]].point(0).cell;
    let (w, found) = on(w, |land| {
        let found = [0.75 * DEEP, 0.75 * DEEP, DEEP].map(|depth| land.claim(cell, depth));
        let both = Afloat {
            cell,
            depth: 2. * DEEP,
            level: 0.,
        };
        land.float(vec![both]);
        found
    });
    assert_eq!(found, [0.75 * DEEP, 0.25 * DEEP, 0.]);
    // Both are there now, one of them where water was.
    let e = &w.bed.map.patches[w.bed.map.ids[&A]].data[0].env;
    assert_eq!(e.displacement, 2. * DEEP);
    Ok(())
}

/// A body floats beside one that is still to come, and grows into its place. The part that is
/// left keeps its level. That came out 10 cm too low, and the lake moved at the joint.
#[test]
fn what_is_left_of_a_place_keeps_its_level() {
    let mut w = lake();
    let map = &mut w.bed.map;
    visit(map, A);
    let slot = map.ids[&A];
    let cell = map.patches[slot].point(0).cell;
    let at = |depth, level| Afloat { cell, depth, level };
    let e = &mut map.patches[slot].data[0].env;
    // 10 cm of a body at 0.8 m, and 20 cm at 0.5 m of one to come.
    (e.displacement, e.displacement_level_m) = (0.3, Some(0.6));
    map.floats = Floats::new(vec![at(0.1, 0.8)], Floats::default()).0;
    map.patches[slot].contacted = true;
    map.kept.keep(at(0.2, 0.5));
    let (w, ()) = on(w, |land| land.float(vec![at(0.2, 0.8)]));
    let map = &w.bed.map;
    let e = &map.patches[slot].data[0].env;
    assert!((e.displacement - 0.3).abs() < 1e-12);
    let level = e.displacement_level_m.expect("something floats there");
    assert!((level - 0.7).abs() < 1e-12, "{level} m");
    assert!((map.kept.at(cell) - 0.1).abs() < 1e-12);
}

/// Water that made room for a wall comes back when the wall goes. If nobody is near, the ground
/// is not even in memory, and it was lost.
#[test]
fn water_waits_for_ground_that_is_not_there() {
    let mut w = lake();
    visit(&mut w.bed.map, A);
    let slot = w.bed.map.ids[&A];
    let cell = w.bed.map.patches[slot].point(0).cell;
    let far = [cell[0] + 5000, cell[1]];
    let went = |w: &Domain| w.bed.trace.edit_water_m3 / (CELL * CELL);
    let (w, ()) = on(w, |land| {
        land.build(&[(cell, 1.)]);
        // The same wall stands somewhere else as well.
        let built = land.0.map.built[&cell];
        land.0.map.built.insert(far, built);
    });
    assert!((went(&w) + DEEP).abs() < 1e-9, "{} m went", went(&w));
    let (mut w, ()) = on(w, |land| land.build(&[]));
    assert!(went(&w).abs() < 1e-9, "{} m are missing here", went(&w));
    // The water of the other one waits, and comes with its ground.
    visit(&mut w.bed.map, crate::atlas::tile(far));
    let (w, ()) = on(w, |land| land.build(&[]));
    assert!((went(&w) - DEEP).abs() < 1e-9, "{} m came there", went(&w));
    assert!(w.bed.map.owed.is_empty());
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

/// The bed of a quarter may have settled since it was made, and what stood in a film on it is
/// still displaced there. A preview left the first out of the level at the wall, and forgot the
/// second.
#[test]
fn a_preview_knows_what_stands_in_a_film_and_on_a_settled_bed() -> io::Result<()> {
    let site = lake().bed.map.site.clone();
    let film = 0.25 * crate::dynamics::STRIKES;
    for (deep, sinks) in [(film, 0.), (1.5, 0.25)] {
        let mut patch = Patch::new(A, &site, 0);
        for (i, c) in patch.data.iter_mut().enumerate() {
            c.layer.bed -= sinks;
            c.sync();
            let e = &mut c.env;
            // A wall stands in half of each quarter.
            let held = if i % 2 == 0 { deep } else { 0. };
            e.water.depth = deep - held;
            (e.displacement, e.displacement_level_m) =
                (held, (held > 0.).then_some(e.water.bed + deep));
        }
        let archive = Archive::exact(&mut patch);
        let tile = Tile {
            archive: Some(archive),
            page: Default::default(),
            reliefs: Default::default(),
            fine: None,
            prints: None,
        };
        let base = bands::Original::new(&site.tile(A));
        let mut bands = bands::encode(&base, &tile)?;
        bands.retain(|b, _| b.step >= 8);
        let far = far::Far::read(&site, A, bands)?;
        let seen = far.preview(&site, A);
        for c in seen.exact.as_ref().expect("all columns").data.iter() {
            let e = &c.env;
            let level = e.displacement_level_m.expect("something stands there");
            assert!(
                (e.displacement - 0.5 * deep).abs() < 1e-9,
                "{} m of {deep}",
                e.displacement
            );
            assert!(
                (e.head() - level).abs() < 1e-9,
                "{} m against {level} m",
                e.head()
            );
        }
    }
    Ok(())
}
