use super::*;
use crate::pressure::{Afloat, Floats};

const DEEP: f64 = 2.;

/// A lake with a wall in the first rows of tile A, saved, and gone from memory.
fn walled(path: &Path) -> io::Result<Domain> {
    let mut w = Domain::new_empty(|_: [f64; 2]| Column {
        height: -DEEP,
        water_level: Some(0.),
        ..soil([0.; 2])
    });
    assert!(w.set_resolution(single()));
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
/// on the other, until the whole tile was read. That ran over the yard.
#[test]
fn water_beside_a_wall_comes_back_level() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut w = walled(&dir.path().join("quay"))?;
    let map = &mut w.bed.map;
    visit(map, A);
    let [high, low] = surface(map);
    assert!(
        high.abs().max(low.abs()) < 1e-9,
        "the lake at the wall lies between {low} and {high} m"
    );
    assert_eq!(map.patches[map.ids[&A]].data[0].env.displacement, DEEP);
    Ok(())
}

/// Where no body claims the place, the stand-in has only the mean of the water.
#[test]
fn a_preview_makes_no_heap_of_what_was_displaced() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut w = walled(&dir.path().join("gone"))?;
    let map = &mut w.bed.map;
    map.floats = Floats::default();
    let rx = intercept(map);
    visit(map, A);
    let [high, low] = surface(map);
    let mean = -DEEP * 3. / 8.;
    assert!(
        high < 1e-9 && low > mean - 1e-9,
        "between {low} and {high} m"
    );
    accept(rx.recv_timeout(TIMEOUT).unwrap());
    *store(map).writer.deliver.lock().unwrap() = None;
    map.load_exact_at(at(A))?;
    assert_eq!(map.patches[map.ids[&A]].data[0].env.displacement, DEEP);
    Ok(())
}
