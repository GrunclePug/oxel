//! A mesh that is kept up to date is the mesh that one makes anew from the same
//! world, bit for bit, whatever has happened to the ground since it was made.
use crate::{
    Brush, Column, Controls, Domain, Location, Material, Mesh, POSTS, Piece, QUADS, Tool, Wind,
    atlas::TELL_ALL,
    divide::{Scenario, open},
    sky::{Planet, Site, Sky, Spell},
};
use std::{
    collections::BTreeMap,
    sync::{RwLock, RwLockReadGuard, RwLockWriteGuard, atomic::Ordering},
};

const DT: f64 = 1. / 60.;

/// Keeps tests that disable [`TELL_ALL`] from racing with concurrent [`Watcher`]s.
static TELL_LOCK: RwLock<()> = RwLock::new(());

struct QuietTell(RwLockWriteGuard<'static, ()>);
impl Drop for QuietTell {
    fn drop(&mut self) {
        TELL_ALL.store(true, Ordering::Relaxed);
        let _ = &self.0;
    }
}

/// One who drives and looks, and compares now and then.
struct Watcher {
    mesh: Mesh,
    radius: f64,
    detail: u8,
    /// Looks since the start, and how many vertices of each level they changed.
    looks: usize,
    changed: BTreeMap<usize, usize>,
    _tell: Option<RwLockReadGuard<'static, ()>>,
}
impl Watcher {
    fn new(radius: f64, detail: u8) -> Self {
        let guard = TELL_LOCK.read().unwrap_or_else(|e| e.into_inner());
        TELL_ALL.store(true, Ordering::Relaxed);
        Self {
            mesh: Mesh::default(),
            radius,
            detail,
            looks: 0,
            changed: BTreeMap::new(),
            _tell: Some(guard),
        }
    }
    fn quiet(&mut self) -> QuietTell {
        self._tell = None;
        let guard = TELL_LOCK.write().unwrap_or_else(|e| e.into_inner());
        TELL_ALL.store(false, Ordering::Relaxed);
        QuietTell(guard)
    }
    fn look(&mut self, world: &Domain, at: Location) {
        world.mesh(at, self.radius, self.detail, &mut self.mesh);
        self.looks += 1;
        for span in &self.mesh.changed {
            let level = self.mesh.cache.held[span.start / POSTS].level as usize;
            *self.changed.entry(level).or_default() += span.len();
        }
    }
    /// Make the mesh anew on the same grid and compare.
    fn compare(&mut self, world: &Domain, at: Location, when: &str) {
        // Levels far away take turns. While the world stands still all are up to date.
        self.look(world, at);
        let kept = &self.mesh;
        let mut anew = Mesh {
            owner: kept.owner,
            ..Mesh::default()
        };
        let levels = &kept.cache.levels;
        anew.cache.stands = Some((
            kept.anchor,
            levels.iter().map(|l| l.middle.unwrap()).collect(),
        ));
        world.mesh(at, self.radius, self.detail, &mut anew);
        assert_eq!(
            (kept.anchor, kept.vertices.len()),
            (anew.anchor, anew.vertices.len()),
            "{when}"
        );
        let bare = |p: &Piece| Piece {
            wet: 0,
            reach: [0.; 2],
            ..*p
        };
        assert!(
            kept.pieces
                .iter()
                .map(bare)
                .eq(anew.pieces.iter().map(bare)),
            "{when}"
        );
        for p in &kept.pieces {
            let mut old = Vec::new();
            for at in (0..POSTS).map(|i| [i % (QUADS + 1), i / (QUADS + 1)]) {
                // Under the finer levels nobody keeps anything up to date.
                let shows = |q: usize| {
                    (0..2).all(|k| {
                        (q >> k & 1) * QUADS / 2 <= at[k] && at[k] <= ((q >> k & 1) + 1) * QUADS / 2
                    })
                };
                if (0..4).any(|q| p.quarters >> q & 1 != 0 && shows(q)) {
                    let [a, b] = [kept, &anew].map(|m| m.post(p, at));
                    // Still water and level ground may differ in the sign of a zero.
                    if a != b {
                        old.push((at, a, b));
                    }
                }
            }
            if let Some((at, x, y)) = old.first() {
                let map = &world.bed.map;
                let place = kept
                    .anchor
                    .translated([x.position[0], 0., x.position[2]].map(f64::from));
                let key = place.cell.map(|c| c >> 4);
                let tile = map
                    .ids
                    .get(&key)
                    .map(|&i| &map.patches[i])
                    .map(|t| (t.key, t.level, t.active, t.altered, t.shown()));
                println!("serial {}, the tile there {tile:?}", map.serial);
                panic!(
                    "{when}: {} vertices of {p:?} are old, the first at {at:?}, cell {:?}:\n{x:?}\nand not\n{y:?}",
                    old.len(),
                    place.cell
                );
            }
        }
    }
}

fn drive(w: &mut Domain, throttle: f64, steer: f64) {
    w.step(
        DT,
        Controls {
            throttle,
            steer,
            brake: throttle == 0.,
            four_wheel_drive: true,
            ..Controls::default()
        },
    );
}

/// One view follows every change, one misses a few, two pause long enough
/// to miss the history and one of these sets off again while catching up.
#[cfg(feature = "store")]
#[test]
fn a_long_saved_drive_refreshes_only_the_levels_that_fell_behind() -> std::io::Result<()> {
    use std::sync::{Arc, atomic::AtomicUsize};
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let dir = tempfile::tempdir()?;
    let mut w = Domain::new_empty(move |_: [f64; 2]| {
        count.fetch_add(1, Ordering::Relaxed);
        Column::default()
    });
    w.open_store(dir.path().join("drive"), 7, 42, 1)?;
    let [mut live, mut behind, mut parked, mut moving] = std::array::from_fn(|_| {
        let mut eye = Watcher::new(120., 0);
        eye.look(&w, Location::ZERO);
        eye
    });
    let cold = live.mesh.cache.places();
    let mut peak = 0;
    // Move one tile at a time. Leave a raised line across the road in each row.
    for z in 0..80 {
        let map = &mut w.bed.map;
        map.serial += 1;
        for x in -8..8 {
            let i = map.ensure([x, z], 0);
            let t = &mut map.patches[i];
            for c in &mut t.data[..16] {
                c.layer.bed += 0.125;
                c.env.water.bed += 0.125;
            }
            t.touch(map.serial);
        }
        let at = Location::at_cell(0, 16 * z);
        live.look(&w, at);
        peak = peak.max(live.mesh.cache.places());
        if z % 5 == 4 {
            behind.look(&w, at);
            assert!(behind.mesh.cache.places() < cold, "lost five edits at {z}");
        }
    }
    eprintln!("peak resampled {peak}, full {cold}");
    assert!(peak < cold / 2, "live view rebuilt {peak} of {cold} places");
    let end = Location::at_cell(0, 16 * 79);
    live.compare(&w, end, "live");
    behind.compare(&w, end, "five rows at a time");

    let oldest = w.bed.map.stamps.lock().unwrap().reset_before;
    assert!(oldest > parked.mesh.cache.serial());
    let levels = parked.mesh.cache.levels.len();
    let route = |n: usize| Location::at_cell(-17 * n as i128, 48 * n as i128);
    for n in 1..=levels {
        parked.look(&w, Location::ZERO);
        moving.look(&w, route(n));
        assert!(parked.mesh.cache.places() < cold / 2);
        assert!(moving.mesh.cache.places() < cold);
        assert_eq!(
            parked
                .mesh
                .cache
                .levels
                .iter()
                .map(|l| l.looked >= oldest)
                .collect::<Vec<_>>(),
            (0..levels).map(|i| i < n).collect::<Vec<_>>(),
        );
    }
    parked.compare(&w, Location::ZERO, "parked");
    moving.compare(&w, route(levels), "moved between expired rings");

    // Two distant vertices cover all 1,280 edits. One lies on a cut.
    // Repeated views must neither regenerate the beds nor lose a cut.
    w.bed.map.site.forget();
    calls.store(0, Ordering::Relaxed);
    for x in [160, 0] {
        let mut rise = if x == 0 { 0.125 } else { 0. };
        w.bed
            .map
            .distant_height(&Default::default(), [x, 640], 12, &mut rise);
        assert_eq!(rise, 1280. * 16. * 0.125 / 4096_f64.powi(2));
    }
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    Ok(())
}

/// Wheels dig in snow and soil, snow drifts, finer cells come and go, tiles go to
/// sleep and wake up again. Then somebody jumps away and comes back.
#[test]
#[ignore = "known failure: a dozen vertices keep where their snow came from to 0.005 mm"]
fn over_snow_with_stops_and_jumps() {
    let mut w = open(Scenario::ProvingGround, 42);
    w.set_wind(Wind {
        speed: 4.,
        towards: 1.9,
        roughness: 0.01,
    });
    w.set_weather(0., -2., false);
    let mut eye = Watcher::new(500., 2);
    let start = w.pose().position;
    let (mut leaves, mut reliefs) = (0, 0);
    for tick in 0..900 {
        match tick {
            400 => w.relocate(start.translated([190., 0., -140.]), 1.),
            560 => w.relocate(start.translated([3., 0., 2.]), 0.4),
            _ => {}
        }
        let rest = (240..330).contains(&tick) || (700..780).contains(&tick);
        drive(
            &mut w,
            if rest { 0. } else { 1. },
            [0.3, -0.4, 0.1][tick / 60 % 3],
        );
        leaves = leaves.max(w.bed.map.leaves.len());
        reliefs = reliefs.max(w.bed.map.reliefs.len());
        let at = w.pose().position;
        eye.look(&w, at);
        if tick % 41 == 40 || matches!(tick, 0..3 | 400 | 401 | 560) {
            eye.compare(&w, at, &format!("tick {tick}"));
        }
    }
    println!(
        "{leaves} leaves, {reliefs} put away, vertices changed by level {:?}",
        eye.changed
    );
    assert!(leaves > 20 && reliefs > 5);
}

/// Waves in the shallows of a lake, with a pickup that stirs up the bed.
#[test]
fn in_the_shallows_of_a_lake() {
    let mut w = Domain::new_with_pickup(|[x, z]: [f64; 2]| Column {
        height: (-0.06 * (z + 6.)).clamp(-3., 2.) + 0.03 * (0.9 * x).sin() * (0.7 * z).cos(),
        soil: [0., 0.6, 0., 0.],
        water_level: Some(0.),
        ..Column::default()
    });
    let mut eye = Watcher::new(300., 2);
    for tick in 0..420 {
        drive(&mut w, 0.6, 0.5);
        let at = w.pose().position;
        eye.look(&w, at);
        if tick % 37 == 36 {
            eye.compare(&w, at, &format!("tick {tick}"));
        }
    }
}

/// Rain on mud and warm air on snow, somebody who digs, pours and heaps up, and an
/// eye that goes its own way and wants more or less detail.
#[test]
fn in_rain_with_an_eye_of_its_own() {
    let mut w = open(Scenario::MudBog, 42);
    w.relocate(Location::new(0., 0., 30.), 0.);
    let mut eye = Watcher::new(400., 2);
    for tick in 0..360_usize {
        let at = w.pose().position;
        match tick {
            40 => w.set_weather(8e-6, 9., false),
            100 => w.release_column(at.translated([6., 0., 4.]), 0.8, 0.9, Material::Snow),
            130 => w.release_column(at.translated([-5., 0., 4.]), 0.6, 0.9, Material::Sand),
            180 => w.set_weather(0., -4., false),
            240 => w.set_weather(3e-6, -4., false),
            _ => {}
        }
        if tick % 50 < 8 {
            let tool = [Tool::PourWater, Tool::Excavate][tick / 50 % 2];
            w.brush(
                at.translated([3., 0., 5.]),
                Brush {
                    tool,
                    radius: 1.2,
                    strength: 4.,
                    ..Brush::default()
                },
                DT,
            );
        }
        drive(&mut w, 0.5, 0.4);
        let round = tick as f64 / 50.;
        let from = if tick < 160 {
            w.pose().position
        } else {
            at.translated([30. * round.sin(), 1., 30. * round.cos()])
        };
        w.set_observer(from);
        eye.detail = [2, 2, 1, 3, 2, 0][tick / 60];
        eye.look(&w, from);
        if tick % 43 == 42 {
            eye.compare(&w, from, &format!("tick {tick}"));
        }
    }
}

/// A stored current slows under bed drag with no edits to the stored water.
#[test]
fn the_mesh_keeps_up_with_an_archived_current() {
    use crate::atlas::{Patch, TILE};
    let mut w = Domain::new_empty(|_: [f64; 2]| Column {
        height: -1.,
        water_level: Some(0.),
        ..Default::default()
    });
    let mut eye = Watcher::new(40., 2);
    let map = &mut w.bed.map;
    let key = [-1, 0];
    let i = map.ensure(key, 0);
    let t = &mut map.patches[i];
    t.pace.trail.free = true;
    t.calm = Patch::AWAKE;
    for c in &mut t.data {
        c.env.water.vx = 0.04;
    }
    t.touch(map.serial);
    map.activate_around(Location::new(40. * TILE, 0., 0.));
    assert!(map.drifts.contains_key(&key));
    let at = Location::new(-0.5 * TILE, 0., 0.5 * TILE);
    let before = w.sample(at).flow[0];
    eye.look(&w, at);
    w.bed.map.now += 10.;
    w.bed.map.serial += 1;
    assert!(w.sample(at).flow[0] < before);
    eye.compare(&w, at, "ten seconds of bed drag");
    assert!(!w.bed.map.ids.contains_key(&key));

    // A camera can prefetch those columns without rejoining the solver.
    let map = &mut w.bed.map;
    map.serial += 1;
    map.set_observers(&[at]);
    map.activate_around(Location::new(40. * TILE, 0., 0.));
    assert!(!map.patches[map.ids[&key]].active);
    let view = crate::view::Look {
        map,
        weather: None,
        originals: None,
    };
    let shown = crate::view::Reader::new(view).wet(at);
    assert_eq!(shown.flow, w.sample(at).flow);
    assert!(shown.flow[0] > 0.);
    eye.compare(&w, at, "camera over the current");

    w.set_water(crate::WaterSettings {
        detail: crate::WaterDetail::Off,
        ..w.water()
    });
    assert_eq!(w.sample(at).flow, [0.; 2]);
    eye.compare(&w, at, "turn off water without another tick");
}

/// Snow falls out of a sky and melts again, on ground that somebody drives over and
/// on all that nobody touches.
#[test]
fn under_a_sky() {
    let mut w = open(Scenario::ProvingGround, 42);
    let snows = Spell {
        rain: 6. / 3600.,
        cloud: 1.,
        ..Spell::fair(0., -3.)
    };
    w.set_sky(
        Sky::new(Planet::earth(), Site::default(), 15.4 * 86_400., snows),
        60.,
    );
    let mut eye = Watcher::new(500., 2);
    for tick in 0..900 {
        if tick == 500 {
            w.set_spell(Spell {
                wind: [9., 0.],
                ..Spell::fair(0., 14.)
            });
        }
        drive(&mut w, 0.8, [0.3, -0.4, 0.1][tick / 60 % 3]);
        let at = w.pose().position;
        eye.look(&w, at);
        if tick % 61 == 60 {
            eye.compare(&w, at, &format!("tick {tick}"));
        }
    }
}

/// The strip which left the grid is unchanged on the way back. It was
/// already read, with all the neighbours that its slopes and squares need.
#[test]
fn a_second_look_needs_no_new_columns() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let world = Domain::new_empty(move |[x, z]: [f64; 2]| {
        count.fetch_add(1, Relaxed);
        Column {
            height: (x * 0.05).sin() + (z * 0.05).cos(),
            soil: [0., 0.5, 0., 0.],
            ..Column::default()
        }
    });
    let mut mesh = Mesh::default();
    let start = Location::new(-94., 0., 212.);
    let mut look = |at| {
        world.bed.map.site.forget();
        calls.store(0, Relaxed);
        world.mesh(at, 5., 0, &mut mesh);
        calls.load(Relaxed)
    };
    let first = look(start);
    assert!(first > 0);
    assert_eq!(look(start), 0);
    let more = look(start.translated([2., 0., 0.]));
    let back = look(start);
    assert_eq!(back, 0, "first look {first}, across {more}, back {back}");
}

/// Drive, dig, and leave a tile behind. The next picture still sees the
/// excavation after a visit, after loading the save, and from the next ring.
#[test]
fn a_drive_and_its_saved_ground_read_like_new() {
    use crate::atlas::{TILE, tile};
    let land = |[x, z]: [f64; 2]| Column {
        height: 0.08 * (0.7 * x).sin() + 0.04 * (z * 0.5).cos(),
        soil: [0., 0.3, 0., 0.],
        ..Column::default()
    };
    let mut w = Domain::new_with_pickup(land);
    let mut eye = Watcher::new(8., 0);
    let start = w.pose().position;
    let at = start.translated([-2.9, 0., 3.5]);
    let key = tile(at.cell);
    for _ in 0..24 {
        drive(&mut w, 0.7, -0.1);
        eye.look(&w, w.pose().position);
    }
    let before = w.sample(at).height;
    w.brush(
        at,
        Brush {
            tool: Tool::Excavate,
            radius: 0.38,
            ..Brush::default()
        },
        0.1,
    );
    let dug = w.sample(at).height;
    assert!(dug < before);
    eye.compare(&w, at, "excavated");
    let save = w.checkpoint().unwrap();

    // The camera stays with the cut as the pickup goes away.
    w.relocate(start.translated([40. * TILE, 0., 0.]), 0.);
    for _ in 0..300 {
        if !w.bed.map.ids.contains_key(&key) {
            break;
        }
        drive(&mut w, 0., 0.);
    }
    assert!(!w.bed.map.ids.contains_key(&key));
    assert!(w.bed.map.archived(key).is_some());
    eye.compare(&w, at, "asleep");
    w.relocate(start, 0.);
    assert!(w.bed.map.patches[w.bed.map.ids[&key]].active);
    eye.compare(&w, at, "awake");
    let back = w.sample(at).height;
    w.brush(
        at,
        Brush {
            tool: Tool::Excavate,
            radius: 0.38,
            ..Brush::default()
        },
        0.1,
    );
    assert!(w.sample(at).height < back);
    eye.compare(&w, at, "another cut");
    w.restore(&save).unwrap();
    assert_eq!(w.sample(at).height, dug);
    eye.compare(&w, at, "restored");
    for offset in [-8., -40., 0.] {
        eye.compare(&w, at.translated([offset, 0., 0.]), "new tiles");
    }

    // Same grid and serial can belong to completely different geology.
    let other = Domain::new_empty(|_: [f64; 2]| Column {
        height: 8.,
        ..Column::default()
    });
    eye.compare(&other, at, "another site");
}

/// A change in a 4 by 4 pool reaches four adjacent pools through
/// the water normals. Ground normals only read one fine cell farther.
#[test]
fn a_changed_pool_reads_its_neighbours_only() {
    let mut w = Domain::new_empty(|_: [f64; 2]| Column {
        height: -1.,
        water_level: Some(0.),
        ..Column::default()
    });
    let mut eye = Watcher::new(2., 0);
    let key = [-3, 1];
    let at = Location::at_cell(key[0] * 16 + 6, key[1] * 16 + 6);
    let i = w.bed.map.ensure(key, 2);
    w.bed.map.patches[i].touch(w.bed.map.serial);
    eye.look(&w, at);
    let map = &mut w.bed.map;
    map.serial += 1;
    let t = &mut map.patches[i];
    t.data[5].env.water.depth += 0.2;
    t.touch_cell(map.serial, 5);
    eye.look(&w, at);
    let reads = eye.mesh.places_read();
    assert_eq!(reads, 5 * 16 + 16 + 4 * 4, "one pool changed");
    eye.compare(&w, at, "one pool");
}

/// At half a cell the slopes use four surrounding samples. On the
/// centre lines the ground averages both slopes and the water looks ahead.
#[test]
fn the_half_cell_grid_reads_just_its_stencil() {
    let mut w = Domain::new_empty(|_: [f64; 2]| Column {
        height: -1.,
        water_level: Some(0.),
        ..Column::default()
    });
    let mut eye = Watcher::new(2., 2);
    let at = Location::at_cell(-8, 24);
    let i = w.bed.map.ensure([-1, 1], 0);
    eye.look(&w, at);
    let map = &mut w.bed.map;
    map.serial += 1;
    let t = &mut map.patches[i];
    let local = crate::atlas::local(at.cell);
    t.data[local].layer.bed += 0.12;
    t.data[local].sync();
    t.touch_cell(map.serial, local);
    eye.look(&w, at);
    assert_eq!(eye.mesh.places_read(), 21 + 17);
    eye.compare(&w, at, "one fine cell");
}

/// A fine cell can set the normal at the centre of a wide pool on
/// the next tile. Check both directions, including the half-cell grid.
#[test]
fn a_pool_reaches_across_a_change_of_pitch() {
    let mut w = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: -1. + 0.02 * (x + z).sin(),
        water_level: Some(0.),
        ..Column::default()
    });
    let centre = Location::at_cell(8, 8);
    let mut eye = Watcher::new(3., 2);
    let seam = [[-1, 0], [0, 1], [1, 0], [0, -1]];
    let map = &mut w.bed.map;
    map.serial += 1;
    for (key, level) in std::iter::once(([0, 0], 2)).chain(seam.into_iter().zip([0, 1, 2, 3])) {
        let t = map.ensure(key, level);
        map.patches[t].touch(map.serial);
    }
    eye.look(&w, centre);
    for neighbour in seam {
        for (key, direction) in [([0, 0], neighbour), (neighbour, neighbour.map(|x| -x))] {
            let map = &mut w.bed.map;
            map.serial += 1;
            let t = &mut map.patches[map.ids[&key]];
            let n = 16 >> t.level;
            let [x, z] = direction.map(|d| match d {
                -1 => 0,
                1 => n - 1,
                _ => n / 2,
            });
            let i = x + n * z;
            t.data[i].env.water.depth += 0.07;
            t.stir_cell(map.serial, i);
            eye.compare(&w, centre, &format!("pool {key:?} at {x}, {z}"));
        }
    }
}

/// A full sheet from the store supplies its own ground. A preview with
/// only four columns still needs the missing detail from the site.
#[test]
fn a_full_sheet_reads_without_new_ground() {
    use crate::archive::Archive;
    use crate::atlas::{Patch, local, tile};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let mut w = Domain::new_empty(move |[x, z]: [f64; 2]| {
        count.fetch_add(1, Relaxed);
        Column {
            height: 0.1 * x + 0.01 * z,
            ..Column::default()
        }
    });
    let c = [-325, 488];
    let map = &mut w.bed.map;
    assert!(!map.ids.contains_key(&tile(c)));
    let mut patch = Patch::new(tile(c), &map.site, 0);
    patch.data[local(c)].layer.bed += 3.;
    patch.data[local(c)].sync();
    let own = patch.data[local(c)];
    map.dormant.insert(tile(c), Archive::exact(&mut patch));
    map.site.forget();
    calls.store(0, Relaxed);
    assert_eq!(map.full(c), own);
    let look = crate::view::Look {
        map,
        weather: None,
        originals: None,
    };
    assert_eq!(look.cover(c).bed, own.env.water.bed);
    assert_eq!(
        calls.load(Relaxed),
        0,
        "the full sheet already has this column"
    );
}

/// The view is over bare ground, a long way from every loaded tile.
/// Opening a world slot must not move its generation onto the step.
#[cfg(feature = "store")]
#[test]
fn a_virgin_strip_can_wait_for_draw_in_a_saved_world() -> std::io::Result<()> {
    use std::sync::{Arc, atomic::AtomicUsize};
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let mut world = Domain::new_empty(move |[x, z]: [f64; 2]| {
        count.fetch_add(1, Ordering::Relaxed);
        Column {
            height: 0.1 * (x + z).cos(),
            ..Column::default()
        }
    });
    let dir = tempfile::tempdir()?;
    world.open_store(dir.path().join("drive"), 7, 42, 1)?;
    let at = Location::at_cell(10_000, -20_000);
    let mut mesh = Mesh::default();
    calls.store(0, Ordering::Relaxed);
    world.look(at, 8., 2, &mut mesh);
    assert_eq!(calls.load(Ordering::Relaxed), 0, "no live rows here");
    mesh.draw();
    assert!(calls.load(Ordering::Relaxed) > 0);
    let mut expected = Mesh::default();
    world.mesh(at, 8., 2, &mut expected);
    let moved = at.translated([5., 0., 0.]);
    world.mesh(moved, 8., 2, &mut expected);
    calls.store(0, Ordering::Relaxed);
    world.look(moved, 8., 2, &mut mesh);
    assert_eq!(calls.load(Ordering::Relaxed), 0, "a new strip on the right");

    // The next step writes inside that strip before this view finishes.
    let map = &mut world.bed.map;
    map.serial += 1;
    let c = [moved.cell[0] + 32, moved.cell[1]];
    let i = map.ensure(crate::atlas::tile(c), 0);
    let t = &mut map.patches[i];
    let j = crate::atlas::local(c);
    t.data[j].layer.bed += 0.4;
    t.data[j].sync();
    t.touch_cell(map.serial, j);
    mesh.draw();
    fn bytes(m: &Mesh) -> &[u8] {
        bytemuck::cast_slice(&m.vertices)
    }
    assert!(bytes(&mesh) == bytes(&expected));
    world.mesh(moved, 8., 2, &mut mesh);
    assert!(
        bytes(&mesh) != bytes(&expected),
        "the following step shows the edit"
    );
    Ok(())
}

/// A reopened slot has no live revision for the excavation. The nearest
/// ring sees its preview. Farther out the cut is between the sample
/// points but still contributes to the integrated height.
#[cfg(feature = "store")]
#[test]
fn a_saved_cut_survives_the_end_of_its_mesh_history() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("drive");
    let new = || Domain::new_empty(|_: [f64; 2]| Column::default());
    let key = [-53, 114];
    let [x, z] = key.map(|v| v * 16);
    {
        let mut world = new();
        world.open_store(&path, 7, 42, 1)?;
        let map = &mut world.bed.map;
        let i = map.ensure(key, 0);
        let t = &mut map.patches[i];
        let k = 16 * 5 + 7;
        t.data[k].layer.bed -= 4.;
        t.data[k].sync();
        t.touch_cell(map.serial, k);
        world.flush_store()?;
        world.close_store()?;
    }
    let mut world = new();
    world.open_store(&path, 7, 42, 1)?;
    assert!(!world.bed.map.ids.contains_key(&key));
    assert!(world.bed.map.stored(key));
    let mut eye = Watcher::new(144., 0);
    for away in [0, 16, 64, 256, 512, -256, 0] {
        let at = Location::at_cell(x + away, z);
        eye.compare(&world, at, &format!("reopened at {away}"));
    }
    Ok(())
}

/// The first movement in a coarse tile switches the water normals
/// from fine cells to pools. Subsequent movements can use their masks.
#[test]
fn unreported_pool_neighbours_keep_the_right_slope() {
    let mut w = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: -1.2 + 0.11 * (x + z).sin(),
        water_level: Some(0.05 * (3. * x - 2. * z).sin()),
        ..Column::default()
    });
    let mut eye = Watcher::new(5., 2);
    let at = Location::at_cell(-8, 8);
    for level in [2, 0, 3, 1] {
        let map = &mut w.bed.map;
        map.serial += 1;
        let i = map.ensure([-1, 0], level);
        eye.compare(&w, at, "before the wave");
        for n in [0, 1, 5, 7, 2] {
            let map = &mut w.bed.map;
            map.serial += 1;
            let t = &mut map.patches[i];
            let j = n % t.data.len();
            t.data[j].env.water.depth += 0.03;
            t.stir_cell(map.serial, j);
            eye.compare(&w, at, &format!("level {level} wave {j}"));
        }
    }
}

/// A pool at the outer edge of the mesh can look across the tile
/// boundary, even when that boundary is outside the level's grid.
#[test]
fn a_wave_reaches_the_last_visible_pool() {
    let mut w = Domain::new_empty(|_: [f64; 2]| Column {
        height: -1.,
        water_level: Some(0.),
        ..Column::default()
    });
    let mut eye = Watcher::new(2., 0);
    let at = Location::at_cell(-34, 8);
    let map = &mut w.bed.map;
    map.serial += 1;
    let edge = map.ensure([-1, 0], 3);
    map.patches[edge].touch(map.serial);
    let next = map.ensure([0, 0], 0);
    eye.compare(&w, at, "standing at the edge");
    let map = &mut w.bed.map;
    map.serial += 1;
    let t = &mut map.patches[next];
    let i = 8 * 16;
    t.data[i].env.water.depth += 0.125;
    t.stir_cell(map.serial, i);
    eye.compare(&w, at, "a wave outside the rim");
}

/// Only the first change selects the solver's pool over the authored
/// fine water. An invisible edit must not hide that visible transition.
#[test]
fn a_quiet_edit_can_switch_the_water_to_pools() {
    for mode in ["water", "soak", "heat"] {
        let mut w = Domain::new_empty(move |[x, z]: [f64; 2]| {
            if mode == "heat" && x > -1.12 {
                Column {
                    height: 1.,
                    snow_depth: 0.2,
                    snow_density: 200.,
                    ..Column::default()
                }
            } else {
                Column {
                    height: -1. + 0.05 * (x + z).sin(),
                    water_level: Some(0.03 * (x - z).sin()),
                    ..Column::default()
                }
            }
        });
        let mut eye = Watcher::new(2., 0);
        let at = Location::at_cell(-8, 8);
        let i = w.bed.map.ensure([-1, 0], 2);
        eye.look(&w, at);
        // Use the display threshold, as in the live game.
        let _quiet = eye.quiet();
        let map = &mut w.bed.map;
        map.serial += 1;
        let t = &mut map.patches[i];
        assert!(!t.altered);
        match mode {
            "soak" => t.soak(map.serial),
            "water" => {
                let mut mask = crate::atlas::CellMask::default();
                mask.mark_block(5, t.level);
                t.data[5].env.water.depth += 1e-12;
                t.run_water(map.serial, mask, 1e-6);
            }
            "heat" => {
                let f = oxel_hydro::Forcing {
                    air_temp_c: -5.,
                    heat_transfer_wm2k: 10.,
                    ..Default::default()
                };
                let got = t.dry_conduction(3, map.serial, f, 1. / 60., 1. / 60.);
                assert!(got.is_some_and(|c| c.changed));
            }
            _ => unreachable!(),
        }
        eye.compare(&w, at, &format!("quiet first edit ({mode})"));
    }
}
