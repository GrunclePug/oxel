//! A mesh that is kept up to date is the mesh that one makes anew from the same
//! world, bit for bit, whatever has happened to the ground since it was made.
use crate::{
    Brush, Column, Controls, Domain, Location, Material, Mesh, POSTS, Piece, QUADS, Tool, Wind,
    atlas::TELL_ALL,
    divide::{Scenario, open},
    sky::{Planet, Site, Sky, Spell},
};
use std::{collections::BTreeMap, sync::atomic::Ordering};

const DT: f64 = 1. / 60.;

/// One who drives and looks, and compares now and then.
struct Watcher {
    mesh: Mesh,
    radius: f64,
    detail: u8,
    /// Looks since the start, and how many vertices of each level they changed.
    looks: usize,
    changed: BTreeMap<usize, usize>,
}
impl Watcher {
    fn new(radius: f64, detail: u8) -> Self {
        TELL_ALL.store(true, Ordering::Relaxed);
        Self {
            mesh: Mesh::default(),
            radius,
            detail,
            looks: 0,
            changed: BTreeMap::new(),
        }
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
