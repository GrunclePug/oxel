//! Lakes with something in them: what it displaced must neither be lost nor come twice.
use super::{far::*, *};
use crate::pressure::{Afloat, Floats};

const DEEP: f64 = 2.;

fn lake() -> Domain {
    let mut w = Domain::new_empty(|at: [f64; 2]| Column {
        height: -DEEP,
        water_level: Some(0.),
        ..soil(at)
    });
    assert!(w.set_resolution(single()));
    w
}

fn afloat(cell: Key, depth: f64, level: f64) -> Afloat {
    Afloat { cell, depth, level }
}

/// Part of a wall, up to the surface of the lake.
fn wall(cells: &[Key], depth: f64) -> Vec<Afloat> {
    let mut all: Vec<_> = cells.iter().map(|&c| afloat(c, depth, 0.)).collect();
    all.sort_unstable_by_key(|f| f.cell);
    all
}

/// The first cells of tile A.
fn cells_of(map: &Atlas, rows: usize) -> Vec<Key> {
    let t = &map.patches[map.ids[&A]];
    (0..rows * SIDE).map(|i| t.point(i).cell).collect()
}

fn stand(c: &mut GroundCell, depth: f64, level: f64) {
    (c.env.displacement, c.env.displacement_level_m) = (depth, Some(level));
}

/// A lake with a wall in the first rows of tile A, saved and then opened again.
fn walled(path: &Path) -> Domain {
    let mut w = lake();
    w.open_store(path, 1, 42, 1).unwrap();
    let map = &mut w.bed.map;
    map.visit(A);
    for i in 0..3 * SIDE {
        map.alter(A, i, |c| {
            stand(c, DEEP, 0.);
            c.env.water.depth = 0.;
        });
    }
    map.floats = Floats::new(wall(&cells_of(map, 3), DEEP), Floats::default()).0;
    map.leave();
    assert!(!map.ids.contains_key(&A));
    drop(w);
    let mut w = lake();
    w.open_store(path, 1, 42, 1).unwrap();
    assert!(!w.bed.map.ids.contains_key(&A));
    w
}

/// What a system of bodies does with the ground.
fn on<R>(mut w: Domain, act: impl FnOnce(&mut crate::Land) -> R) -> (Domain, R) {
    let mut land = crate::Land(w.bed);
    let answer = act(&mut land);
    w.bed = land.0;
    (w, answer)
}

/// The lake in tile A is flat to within `tolerance`, m.
fn level(map: &Atlas, tolerance: f64) {
    let cells = map.patches[map.ids[&A]].data.iter();
    let head = cells.map(|c| c.env.head());
    let most = head.fold(0., |most: f64, h| most.max(h.abs()));
    assert!(most < tolerance, "the lake is {most} m off its level");
}

fn displaced(map: &Atlas, rows: &[usize]) -> Vec<f64> {
    let at = |row: &usize| map.cell(A, row * SIDE).env.displacement;
    rows.iter().map(at).collect()
}

/// The quay of a saved lake came back with a heap of 1.85 m on one side and a trough as deep
/// on the other, until the whole tile was read. That ran over the yard. The preview of a tile
/// knows how much of its water a body displaced, if not where.
#[test]
fn water_beside_a_wall_comes_back_level() {
    let (_dir, path) = place();
    let mut w = walled(&path);
    let map = &mut w.bed.map;
    let full = |map: &Atlas| {
        let cells = map.patches[map.ids[&A]].data.iter();
        let water: f64 = cells.map(|c| c.env.water.depth).sum();
        let lake = DEEP * (SIDE * (SIDE - 3)) as f64;
        assert!((water - lake).abs() < 1e-9, "{water} m, not {lake}");
        level(map, 1e-9);
    };
    let reader = map.saved().intercept();
    // Some time after the world has opened.
    map.now += 1.;
    map.visit(A);
    assert!(map.previews(A));
    full(map);
    accept(reader.recv_timeout(TIMEOUT).unwrap());
    map.saved().deliver();
    map.load_exact_at(at(A)).unwrap();
    assert!(!map.previews(A));
    full(map);
    assert_eq!(displaced(map, &[0, SIDE - 1]), [DEEP, 0.]);
}

/// Nobody claims what a wall displaced while a world opens, for its body comes later. Tiles in
/// which something stands in the water are read in full at once, also those further out that
/// begin with wider cells, and those that wake before time goes on.
#[test]
fn a_world_opens_with_the_water_level_at_its_walls() {
    let (_dir, path) = place();
    drop(walled(&path));
    for wide in 0..3 {
        let mut w = lake();
        w.bed.map.ensure(A, wide);
        assert_eq!(w.bed.map.patch(A).level, wide);
        assert!(w.bed.map.floats.cells().is_empty());
        w.open_store(&path, 1, 42, 1).unwrap();
        let map = &mut w.bed.map;
        assert!(!map.previews(A), "level {wide}");
        level(map, 1e-9);
        map.patch(A).adapt(0);
        assert_eq!(displaced(map, &[0, SIDE - 1]), [DEEP, 0.]);
    }
    for (later, previews) in [(0., false), (1., true)] {
        let mut w = lake();
        w.open_store(&path, 1, 42, 1).unwrap();
        let map = &mut w.bed.map;
        map.now += later;
        map.visit(A);
        assert_eq!(map.previews(A), previews, "{later} s after it opened");
        level(map, 1e-9);
    }
}

/// A quay is laid piece by piece while somebody comes nearer. The first piece in a tile took all
/// that was displaced there for its own, so the lake fell into the places of the others, and
/// they threw it out again.
#[test]
fn a_saved_wall_keeps_its_place_until_all_of_it_has_come() {
    const ROWS: [usize; 4] = [0, 1, 2, 3];
    let (_dir, path) = place();
    let mut w = walled(&path);
    w.bed.map.visit(A);
    let cells = cells_of(&w.bed.map, 4);
    let lay = |w, depths: &[f64]| {
        let rows = cells.chunks(SIDE).zip(depths);
        let mut pieces: Vec<_> = rows.flat_map(|(row, &d)| wall(row, d)).collect();
        pieces.sort_unstable_by_key(|f| f.cell);
        on(w, |land| {
            land.float(pieces);
            ROWS.map(|row| land.0.map.kept.at(cells[row * SIDE]))
        })
    };
    // One piece comes, and half of the next one.
    let (mut w, left) = lay(w, &[DEEP, 0.5 * DEEP]);
    assert_eq!(left, [0., 0.5 * DEEP, DEEP, 0.]);
    for _ in 0..30 {
        assert_eq!(displaced(&w.bed.map, &ROWS), [DEEP, DEEP, DEEP, 0.]);
        w.step_empty(DT, at(A));
    }
    level(&w.bed.map, 1e-6);
    // The rest comes, and nothing is left for anybody else.
    let (w, left) = lay(w, &[DEEP; 3]);
    assert_eq!(displaced(&w.bed.map, &ROWS), [DEEP, DEEP, DEEP, 0.]);
    assert_eq!(left, [0.; 4]);
    let (w, again) = on(w, |land| {
        let claims = cells[..3 * SIDE].iter().map(|c| land.claim(*c, DEEP));
        claims.sum::<f64>()
    });
    assert_eq!(again, 0.);
    // They go, and nothing holds the water back any more.
    let (w, _) = lay(w, &[]);
    assert_eq!(displaced(&w.bed.map, &ROWS), [0.; 4]);
}

/// The world puts a body away while the lake is there in wider cells, and each is half yard.
/// Their mean does not tell how much belongs in the place of the body, so less came back than
/// went when somebody was near again.
#[test]
fn a_body_that_goes_from_wide_cells_leaves_its_place_free() {
    let bank = |x: f64| (x / CELL).floor() as i64 & 1 == 1;
    let mut w = Domain::new_empty(move |at: [f64; 2]| Column {
        height: if bank(at[0]) { 1. } else { -DEEP },
        water_level: Some(0.),
        ..soil(at)
    });
    assert!(w.set_resolution(single()));
    w.bed.map.visit(A);
    let cells = cells_of(&w.bed.map, 2);
    let i = (0..SIDE).find(|&i| cells[i][0] & 1 == 0).unwrap();
    let (cell, beside) = (cells[i], cells[i + SIDE]);
    let t = w.bed.map.patch(A);
    assert_eq!(t.data[i].env.water.depth, DEEP);
    stand(&mut t.data[i], DEEP, 0.);
    t.data[i].env.water.depth = 0.;
    t.adapt(1);
    w.bed.map.floats = Floats::new(wall(&[cell], DEEP), Floats::default()).0;
    w.put_away(&[(cell, DEEP)]);
    assert_eq!(w.bed.trace.edit_water_m3, 0., "m³ came into wide cells");
    assert_eq!(w.bed.map.kept.at(cell), DEEP);
    w.bed.map.patch(A).adapt(0);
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
fn a_car_beside_a_saved_wall_takes_no_place_of_what_is_to_come() {
    let (_dir, path) = place();
    let mut w = walled(&path);
    w.bed.map.visit(A);
    w.bed.map.driver = A;
    let cells = cells_of(&w.bed.map, 2);
    on(w, |land| {
        land.float(wall(&cells[..SIDE], DEEP));
        let second = |land: &crate::Land| land.0.map.kept.at(cells[SIDE]);
        assert_eq!(second(land), DEEP, "the next piece has lost its place");
        land.arrived();
        assert_eq!(second(land), 0., "what the car holds back is still kept");
    });
}

/// Two bodies share cells of a saved lake, and both come in one tick. What is kept there is
/// given to the first that asks. Each found all of it, and no water made room for the second.
#[test]
fn two_bodies_do_not_find_the_same_place() {
    let (_dir, path) = place();
    let mut w = walled(&path);
    w.bed.map.visit(A);
    let cell = cells_of(&w.bed.map, 1)[0];
    let (w, found) = on(w, |land| {
        let found = [0.75 * DEEP, 0.75 * DEEP, DEEP].map(|depth| land.claim(cell, depth));
        land.float(wall(&[cell], 2. * DEEP));
        found
    });
    assert_eq!(found, [0.75 * DEEP, 0.25 * DEEP, 0.]);
    // Both are there now, one of them where water was.
    assert_eq!(displaced(&w.bed.map, &[0]), [2. * DEEP]);
}

/// A body floats beside one that is still to come, and grows into its place. The part that is
/// left keeps its level. That came out 10 cm too low, and the lake moved at the joint.
#[test]
fn what_is_left_of_a_place_keeps_its_level() {
    let mut w = lake();
    let map = &mut w.bed.map;
    map.visit(A);
    let cell = cells_of(map, 1)[0];
    // 10 cm of a body at 0.8 m, and 20 cm at 0.5 m of one to come.
    stand(&mut map.patch(A).data[0], 0.3, 0.6);
    map.patch(A).contacted = true;
    map.floats = Floats::new(vec![afloat(cell, 0.1, 0.8)], Floats::default()).0;
    map.kept.keep(afloat(cell, 0.2, 0.5));
    let (w, ()) = on(w, |land| land.float(vec![afloat(cell, 0.2, 0.8)]));
    let e = w.bed.map.cell(A, 0).env;
    let level = e.displacement_level_m.unwrap();
    let found = [e.displacement, level, w.bed.map.kept.at(cell)];
    let near = |(a, b): (f64, f64)| (a - b).abs() < 1e-12;
    assert!(
        found.into_iter().zip([0.3, 0.7, 0.1]).all(near),
        "{found:?}"
    );
}

/// Water that made room for a wall comes back when the wall goes. If nobody is near, the ground
/// is not even in memory, and it was lost.
#[test]
fn water_waits_for_ground_that_is_not_there() {
    let mut w = lake();
    w.bed.map.visit(A);
    let cell = cells_of(&w.bed.map, 1)[0];
    let far = add(cell, 5000, 0);
    let went = |w: &Domain, wanted: f64| {
        let depth = w.bed.trace.edit_water_m3 / (CELL * CELL);
        assert!((depth - wanted).abs() < 1e-9, "{depth} m, not {wanted}");
    };
    let (w, ()) = on(w, |land| {
        land.build(&[(cell, 1.)]);
        // The same wall stands somewhere else as well.
        let built = land.0.map.built[&cell];
        land.0.map.built.insert(far, built);
    });
    went(&w, -DEEP);
    let (mut w, ()) = on(w, |land| land.build(&[]));
    went(&w, 0.);
    // The water of the other one waits, and comes with its ground.
    w.bed.map.visit(tile(far));
    let (w, ()) = on(w, |land| land.build(&[]));
    went(&w, DEEP);
    assert!(w.bed.map.owed.is_empty());
}

/// The bands of a sheet of this lake, as they are saved.
fn lake_bands(site: &Site, change: impl FnOnce(&mut [GroundCell])) -> (Tile, bands::Bands) {
    let mut t = Patch::new(A, site, 0);
    change(&mut t.data);
    let (_, tile) = stored((A, Archive::exact(&mut t)));
    let saved = bands::encode(&bands::Original::new(&site.tile(A)), &tile).unwrap();
    (tile, saved)
}

fn overview(site: &Site, mut saved: bands::Bands) -> Far {
    saved.retain(|b, _| b.step >= 8);
    Far::read(site, A, saved).unwrap()
}

/// Older records do not say how much was displaced, so each with standing water counts as one
/// in which there may be a wall. One without says so.
#[test]
fn an_older_record_with_water_may_have_a_wall_in_it() {
    let site = lake().bed.map.site.clone();
    let stands = |change: fn(&mut [GroundCell])| {
        let (tile, new) = lake_bands(&site, change);
        let mut old = new.clone();
        assert!(old.remove(&HELD).is_some());
        // It opens as it did.
        let (opened, _) = bands::decode(&site, A, old.clone()).unwrap();
        assert!(cells(&opened) == cells(&tile));
        let mut wrong = new.clone();
        wrong.insert(HELD, [1_f64; 4].map(f64::to_le_bytes).concat());
        assert!(bands::decode(&site, A, wrong).is_err());
        [old, new].map(|saved| overview(&site, saved).stands)
    };
    let wall = |data: &mut [GroundCell]| {
        stand(&mut data[0], DEEP, 0.);
        data[0].env.water.depth = 0.;
    };
    assert_eq!(stands(wall), [true, true]);
    assert_eq!(stands(|data| data[3].layer.rut = 0.25), [true, false]);
}

/// The bed of a quarter may have settled since it was made, and what stood in a film on it is
/// still displaced there. A preview left the first out of the level at the wall, and forgot the
/// second.
#[test]
fn a_preview_knows_what_stands_in_a_film_and_on_a_settled_bed() {
    let site = lake().bed.map.site.clone();
    for (deep, sinks) in [(0.25 * crate::dynamics::STRIKES, 0.), (1.5, 0.25)] {
        let (_, saved) = lake_bands(&site, |data| {
            for (i, c) in data.iter_mut().enumerate() {
                c.layer.bed -= sinks;
                c.sync();
                // A wall stands in half of each quarter.
                let held = if i % 2 == 0 { deep } else { 0. };
                c.env.water.depth = deep - held;
                c.env.displacement = held;
                c.env.displacement_level_m = (held > 0.).then_some(c.env.water.bed + deep);
            }
        });
        let (seen, _) = overview(&site, saved).preview(&site, A);
        for c in &seen.sheet().data {
            let e = &c.env;
            let off = e.head() - e.displacement_level_m.unwrap();
            assert!((e.displacement - 0.5 * deep).abs() < 1e-9 && off.abs() < 1e-9);
        }
    }
}
