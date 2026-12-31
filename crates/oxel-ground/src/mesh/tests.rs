//! Pieces of land that is made of functions.
use super::*;
use crate::Vertex;
use std::collections::HashMap;

/// `stamp` tells when something last changed in a square of so many metres to each side.
struct Made<S, R, P> {
    finer: usize,
    now: Option<Moment>,
    sample: S,
    stamp: R,
    project: P,
}
impl<S, R, P> Land for Made<S, R, P>
where
    S: Fn(Location) -> TerrainSample,
    R: Fn(Location, f64) -> u64,
    P: Fn(Location, usize, Optics) -> Optics,
{
    type News = ();
    fn finer(&self) -> usize {
        self.finer
    }
    fn reader(&self) -> impl Reads {
        self
    }
    fn serial(&self) -> u64 {
        self.now
            .map_or_else(|| (self.stamp)(Location::ZERO, f64::INFINITY), |m| m.serial)
    }
    fn news(&self, _: [[i128; 2]; 2], _: [u64; 2]) {}
    fn ask(&self, (): &(), since: u64, asks: &mut Asks) {
        let grid = asks.grid;
        let all = grid.origin.map(|g| [g, g + grid.stride as i128 - 1]);
        let changed = |at: Location, half_m: f64| (self.stamp)(at, half_m) > since;
        asks::ask_by_squares(asks, all, 0., &changed, WATER | GROUND);
        let own = if grid.level > self.finer {
            support(self.finer, grid.level)
        } else {
            0.
        };
        asks::ask_by_squares(asks, all, own, &changed, AROUND);
    }
}
impl<S, R, P> Reads for &Made<S, R, P>
where
    S: Fn(Location) -> TerrainSample,
    P: Fn(Location, usize, Optics) -> Optics,
{
    fn sample(&mut self, at: Location) -> TerrainSample {
        (self.sample)(at)
    }
    fn water(&mut self, at: Location) -> Wet {
        Wet::of(&(self.sample)(at))
    }
    fn project(&mut self, at: Location, level: usize, _: [f64; 2], centre: Optics) -> Optics {
        (self.project)(at, level, centre)
    }
}

fn plain(_: Location, _: usize, centre: Optics) -> Optics {
    centre
}

#[test]
fn closing_during_the_first_look_leaves_the_next_rows_unread() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Last<'a, L>(&'a AtomicUsize, L);
    impl<L: Land> Land for Last<'_, L> {
        type News = ();
        fn cancelled(&self) -> bool {
            self.0.load(Ordering::Relaxed) > 0
        }
        fn reader(&self) -> impl Reads {
            self.1.reader()
        }
        fn serial(&self) -> u64 {
            1
        }
        fn news(&self, _: [[i128; 2]; 2], _: [u64; 2]) {}
        fn ask(&self, (): &(), _: u64, _: &mut Asks) {}
    }
    let read = AtomicUsize::default();
    let land = still(0, |_| {
        read.fetch_add(1, Ordering::Relaxed);
        TerrainSample::default()
    });
    let mut mesh = Mesh::default();
    look_at(Location::ZERO, 800., 2, &mut mesh, None, &Last(&read, land));
    let read = read.into_inner();
    // At most one row per part could have started before the first sample.
    assert!(read > 0 && read <= MAX_STRIDE * 128, "{read} samples");
}
fn bring<S, R, P>(origin: Location, radius_m: f64, detail: u8, out: &mut Mesh, land: &Made<S, R, P>)
where
    Made<S, R, P>: Land + Sync,
{
    look_at(origin, radius_m, detail, out, land.now, land);
    crate::workers::inside(|| draw(out, land));
}
/// Land that never changes.
#[expect(
    clippy::type_complexity,
    reason = "three closures that only a test names"
)]
fn still(
    finer: usize,
    sample: impl Fn(Location) -> TerrainSample + Sync,
) -> Made<
    impl Fn(Location) -> TerrainSample + Sync,
    impl Fn(Location, f64) -> u64 + Sync,
    impl Fn(Location, usize, Optics) -> Optics + Sync,
> {
    Made {
        finer,
        now: None,
        sample,
        stamp: |_: Location, _: f64| 1,
        project: plain,
    }
}

/// A cell centre that lies in both inner rings has the same ground,
/// water and material. Neither ring needs a separate sample.
#[test]
fn a_centre_on_two_levels_is_read_once() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let calls = AtomicUsize::default();
    let land = still(1, |at| {
        if at.cell == [24, -3] && at.local == [HALF_CELL, 0., HALF_CELL] {
            calls.fetch_add(1, Relaxed);
        }
        TerrainSample {
            height: at.cell[0] as f64,
            ..TerrainSample::default()
        }
    });
    let mut mesh = Mesh::default();
    bring(Location::ZERO, 5., 2, &mut mesh, &land);
    assert_eq!(mesh.cache.levels.len(), 2);
    for level in &mesh.cache.levels {
        let grid = level.grid();
        let [x, z] = [24, -3].map(|c| c << (grid.finer - grid.level));
        let tx = grid.column(0, (x - grid.origin[0]) as usize);
        let tz = grid.row(z).unwrap();
        assert!(level.rows[tz].known.has(tx));
        assert_eq!(level.samples[tz * grid.stride + tx].height, 24.);
    }
    assert_eq!(calls.load(Relaxed), 1, "the same sample on both grids");
}

/// Another number for each place.
fn noise(cell: [i128; 2], salt: i128) -> f64 {
    let mut x = (cell[0].wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ cell[1].wrapping_mul(0x2545_F491_4F6C_DD1D)
        ^ salt) as u64;
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    x as f64 / u64::MAX as f64
}
/// Hills with a rough skin, and puddles in it.
fn rough(at: Location) -> TerrainSample {
    let [x, _, z] = at.relative_to(Location::at_cell(
        at.cell[0] & !0xffff,
        at.cell[1] & !0xffff,
    ));
    let key = [
        at.cell[0] * 64 + (at.local[0] / CELL * 64.) as i128,
        at.cell[1] * 64 + (at.local[2] / CELL * 64.) as i128,
    ];
    let height = 3. * (0.02 * x).sin() * (0.03 * z).cos() + 0.3 * noise(key, 1);
    let water = (0.2 - height).max(0.);
    TerrainSample {
        height,
        water,
        liquid: water,
        normal: [0.3 * noise(key, 2) - 0.1, 1., 0.3 * noise(key, 3) - 0.1],
        water_normal: [0.05, 1., -0.03],
        asphalt: noise(key, 4),
        soil: [noise(key, 5), noise(key, 6), 0., 0.1],
        material: [0.25; 4],
        moisture: noise(key, 7),
        turf: [9, 10, 11, 12].map(|k| 0.25 * noise(key, k)),
        crowns: noise(key, 13),
        label_normal: [0.1, 1., noise(key, 8)],
        ..Default::default()
    }
}

/// How the pieces lie that show: each border of one is that of its neighbour, whatever
/// the level of that is, with the same light on it.
#[test]
fn levels_meet_without_a_gap() {
    for (detail, finer) in [(0, 0), (1, 0), (2, 0), (2, 1), (3, 2)] {
        // Every level sees other colours and other water.
        let land = Made {
            finer,
            now: None,
            sample: rough,
            stamp: |_: Location, _: f64| 1,
            project: |at: Location, level: usize, centre: Optics| Optics {
                wet: noise(at.cell, level as i128 + 50) as f32,
                banks: [0., 0.1 * level as f32],
                ..centre
            },
        };
        let mut mesh = Mesh::default();
        let mut wet = 0;
        for step in 0..23 {
            let at = Location::at_cell((1 << 50) + 7 * step, -5 * step).translated([
                0.037 * step as f64,
                0.,
                0.05 * step as f64,
            ]);
            bring(at, 300., detail, &mut mesh, &land);
            let mut edges: HashMap<[[u32; 3]; 2], i32> = HashMap::new();
            let mut posts: HashMap<[u32; 3], Vertex> = HashMap::new();
            let [mx, mz, half] = mesh.covers();
            for t in mesh.triangles() {
                let [a, b, c] = t.map(|v| v.position);
                assert!(
                    (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]) > 0.,
                    "a triangle faces down"
                );
                for v in &t {
                    wet += usize::from(v.water > 0.);
                    let first = posts.entry(v.position.map(f32::to_bits)).or_insert(*v);
                    assert_eq!(first, v, "two pieces show one place in two ways");
                }
                for (a, b) in [(a, b), (b, c), (c, a)] {
                    let rim = |k: usize, m: f32| (a[k] - m).abs() == half && a[k] == b[k];
                    if rim(0, mx) || rim(2, mz) {
                        continue;
                    }
                    let [a, b] = [a, b].map(|p| p.map(f32::to_bits));
                    *edges
                        .entry(if a < b { [a, b] } else { [b, a] })
                        .or_default() += if a < b { 1 } else { -1 };
                }
            }
            let open = edges.values().filter(|&&n| n != 0).count();
            assert_eq!(
                open, 0,
                "open edges at detail {detail} with {finer} finer levels"
            );
        }
        assert!(wet > 1000);
    }
}

#[test]
fn every_level_has_room_for_what_it_shows() {
    // Only the two higher ones look at finer cells.
    for (detail, finer) in [
        (0, 0),
        (1, 0),
        (2, 0),
        (2, 1),
        (2, 2),
        (2, 3),
        (3, 0),
        (3, 1),
        (3, 2),
        (3, 3),
    ] {
        for levels in finer + 1..12 {
            let all: Vec<_> = shapes(detail, finer, levels).collect();
            assert!(
                all[0].start >= MIN_UNMORPHED_CELLS && all.iter().all(|s| s.stride() <= MAX_STRIDE),
                "{all:?}"
            );
            for pair in all.windows(2) {
                // Where the inner one ends the outer one has not begun to turn.
                let covered = 0.5 * (pair[0].end + QUADS as f64);
                assert!(
                    covered <= pair[1].start
                        && covered < pair[1].rim.map_or(f64::INFINITY, |r| r as f64 - SLACK),
                    "{pair:?}"
                );
            }
        }
        // Wherever somebody stands, and from wherever they came.
        let land = still(finer, |at| TerrainSample {
            height: noise(at.cell, 0),
            ..Default::default()
        });
        let mut mesh = Mesh::default();
        let mut dice = 9_u64;
        for _ in 0..60 {
            dice = dice
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let [x, z] = [dice >> 40, dice >> 20].map(|v| (v % 4096) as f64 / 4096. - 0.5);
            let far = [0.1, 1., 5., 400.][(dice >> 60) as usize & 3];
            bring(
                Location::ZERO.translated([far * x, 0., far * z]),
                100.,
                detail,
                &mut mesh,
                &land,
            );
            for (l, level) in mesh.cache.levels.iter().enumerate() {
                let grid = level.grid();
                let known = |g: [i128; 2]| {
                    grid.row(g[1]).is_some_and(|tz| {
                        let x = g[0] - grid.origin[0];
                        (0..grid.stride as i128).contains(&x)
                            && level.rows[tz].known.has(grid.column(0, x as usize))
                    })
                };
                for p in mesh.pieces.iter().filter(|p| p.level as usize == l) {
                    let key = mesh.cache.held[p.slot as usize]
                        .key
                        .expect("a piece that shows is there");
                    for (x, z) in (0..=QUADS).flat_map(|z| (0..=QUADS).map(move |x| (x, z))) {
                        let quarter = (0..4).any(|q| {
                            let of = |k: usize, v: usize| {
                                (q >> k & 1) * QUADS / 2 <= v && v <= ((q >> k & 1) + 1) * QUADS / 2
                            };
                            p.quarters >> q & 1 != 0 && of(0, x) && of(1, z)
                        });
                        let within = [x, z]
                            .iter()
                            .zip(p.rim)
                            .all(|(&v, [a, b])| (a..=b).contains(&(v as u32)));
                        let g = [0, 1].map(|k| key[k] * QUADS as i128 + [x, z][k] as i128);
                        if quarter && within {
                            // With all that its water leans on.
                            for d in [[0, 0], [1, 0], [1, 1], [0, 1], [-1, 0], [-1, -1], [0, -1]] {
                                assert!(
                                    known([g[0] + d[0], g[1] + d[1]]),
                                    "level {l} does not know {g:?} by {d:?}"
                                );
                            }
                        }
                        if let (Some((slot, of)), true) = (p.parent, p.post([x, z]).1 > 0.) {
                            let next = &mesh.cache.levels[l + 1];
                            let held = mesh.cache.held[slot as usize]
                                .key
                                .expect("a piece that others turn into is there");
                            assert_eq!(
                                held.map(|k| 2 * k),
                                [0, 1].map(|k| key[k] - i128::from(of[k] > 0))
                            );
                            let grid = next.grid();
                            for up in [0, 1] {
                                let g = g.map(|g| (g + up) >> 1);
                                let row = &next.rows[grid.row(g[1]).unwrap()];
                                assert!(
                                    row.known
                                        .has(grid.column(0, (g[0] - grid.origin[0]) as usize)),
                                    "level {l} turns into nothing at {g:?}"
                                );
                            }
                        } else {
                            assert!(p.post([x, z]).1 == 0., "nothing to turn into");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_first_metres_show_the_ground_as_it_is() {
    for (detail, finer) in [(0, 0), (1, 0), (2, 0), (2, 1), (3, 2)] {
        let land = still(finer, rough);
        let mut mesh = Mesh::default();
        let at = Location::at_cell(-(1 << 60), 1 << 61).translated([0.03, 7., 0.11]);
        bring(at, 200., detail, &mut mesh, &land);
        let mut near = 0;
        for v in mesh.triangles().iter().flatten() {
            let there = mesh
                .anchor
                .translated([v.position[0], 0., v.position[2]].map(f64::from));
            let [x, _, z] = there.relative_to(at);
            if x.abs().max(z.abs()) <= if finer == 0 { 3. } else { 1.5 } {
                near += 1;
                let truth = rough(there);
                assert_eq!(v.position[1], truth.height as f32);
                assert_eq!(v.asphalt, truth.asphalt as f32);
                // Where it runs on over dry ground it shows less, and so does a film at the
                // top of a wall, see `Level::shows`.
                let film = truth.water < crate::surface::FILM[1];
                let step = CELL / f64::from(1_u32 << finer);
                let runs = bank::RING.iter().any(|d| {
                    let [x, z] = d.map(|v| f64::from(v) * step);
                    let beside = rough(there.translated([x, 0., z]));
                    beside.water == 0. && beside.height < truth.height + truth.water
                });
                assert!(film || runs || v.water == truth.water as f32);
                let [a, b, c, d] = truth.turf;
                for (shown, share) in
                    unpack_plants(v.plants)
                        .into_iter()
                        .zip([a, b, c, d, truth.crowns])
                {
                    assert!(
                        (shown - share as f32).abs() < 0.51 / 63.,
                        "{shown} and {share}"
                    );
                }
            }
        }
        assert!(near > 2000, "{near}");
    }
}

/// Somebody goes a tenth of a millimetre at a time across the places where pieces come
/// and go, and nothing they see jumps.
#[test]
fn nothing_jumps_when_pieces_come_and_go() {
    let land = still(1, |at| {
        let mut s = rough(at);
        let [x, _, z] = at.relative_to(Location::ZERO);
        s.height = (0.3 * x).sin() + (0.4 * z).cos();
        s.water = (0.4 - s.height).max(0.);
        s.water_normal = [0., 1., 0.];
        s
    });
    let mut mesh = Mesh::default();
    let mut before: Option<(Vec<Option<f64>>, usize)> = None;
    let mut crossed = 0;
    let step = CELL * QUADS as f64 / 2.;
    for k in -40..40 {
        // The edge of a piece of the first two levels comes near at once.
        let at = Location::at_cell(0, 0).translated([
            0.5 * CELL + 58.5 * CELL / 2. + 3. * step + 1e-4 * k as f64,
            0.,
            0.3,
        ]);
        bring(at, 100., 2, &mut mesh, &land);
        let seen = (0..400).map(|i| {
            let place = at.translated(
                [
                    noise([i, 0], 5) * 30. - 15.,
                    0.,
                    noise([i, 1], 5) * 30. - 15.,
                ]
                .map(|v| (v * 64.).round() / 64.),
            );
            mesh.height_at(place)
        });
        let count = mesh.pieces.iter().filter(|p| p.level == 0).count();
        // The places go along with the observer, so what they see may go by their steps.
        let now: Vec<_> = seen.collect();
        if let Some((old, pieces)) = before.replace((now.clone(), count)) {
            crossed += usize::from(pieces != count);
            for (a, b) in old.iter().zip(&now) {
                assert!(
                    (a.unwrap() - b.unwrap()).abs() < 3e-4,
                    "{a:?} and then {b:?}"
                );
            }
        }
    }
    assert!(crossed > 0);
}

/// A piece keeps its number and its vertices while the observer goes by, and a change of
/// one place shows in the pieces that hold it and in no others.
#[test]
fn only_what_changes_is_written() {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    let serial = AtomicU64::new(1);
    let dug = place(0, 16, 5);
    let land = Made {
        finer: 0,
        now: None,
        sample: |at: Location| {
            let mut s = rough(at);
            (s.water, s.liquid) = (0., 0.);
            if at == dug {
                s.height -= 1e-3 * serial.load(Relaxed) as f64;
            }
            s
        },
        stamp: |at: Location, half: f64| {
            let [x, _, z] = dug.relative_to(at);
            if x.abs().max(z.abs()) <= half + 1e-9 {
                serial.load(Relaxed)
            } else {
                1
            }
        },
        project: plain,
    };
    let mut mesh = Mesh::default();
    let mut numbers: HashMap<(u32, [i128; 2]), (u32, Vec<Vertex>)> = HashMap::new();
    let mut quiet = 0;
    for step in 0..300 {
        let at = Location::ZERO.translated([0.03 * step as f64, 0., 0.021 * step as f64]);
        bring(at, 200., 1, &mut mesh, &land);
        let held = |mesh: &Mesh| -> HashMap<_, _> {
            let all = (0..).zip(&mesh.cache.held).filter_map(|(slot, h)| {
                Some(((h.level, h.key?), (slot, mesh.posts(slot).to_vec())))
            });
            all.collect()
        };
        let now = held(&mesh);
        let renewed: Vec<_> = mesh.renewed().collect();
        for (key, (slot, _)) in &now {
            if let Some((old, _)) = numbers.get(key) {
                assert_eq!(old, slot);
                assert!(!renewed.contains(slot) || numbers[key].1 != now[key].1);
            } else if step > 0 {
                assert!(renewed.contains(slot));
            }
        }
        quiet += usize::from(renewed.is_empty());
        numbers = now;
        // Looking again changes nothing at all.
        let revision = mesh.revision;
        bring(at, 200., 1, &mut mesh, &land);
        assert_eq!((mesh.revision, mesh.changed.len()), (revision, 0));
        assert!(mesh.places_read() == 0);
        if step == 40 {
            serial.fetch_add(1, Relaxed);
            bring(at, 200., 1, &mut mesh, &land);
            // Column 16 is in two pieces side by side, and in no other level because of 5.
            let written: Vec<_> = mesh
                .renewed()
                .map(|s| &mesh.cache.held[s as usize])
                .map(|h| (h.level, h.key.unwrap()))
                .collect();
            assert_eq!(written, [(0, [0, 0]), (0, [1, 0])]);
            assert_eq!(
                mesh.changed
                    .iter()
                    .map(ExactSizeIterator::len)
                    .collect::<Vec<_>>(),
                [1, 1]
            );
            numbers = held(&mesh);
        }
    }
    assert!(quiet > 150, "{quiet} of 300 steps wrote nothing");
}

#[test]
fn far_changes_show_in_turn_and_at_once_when_the_world_stands_still() {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    // Every tile of the world changes with each serial, as in rain.
    let world = AtomicU64::new(1);
    let sample = |at: Location| TerrainSample {
        height: 1e-3 * world.load(Relaxed) as f64 + noise(at.cell, 3),
        ..Default::default()
    };
    let draw = |mesh: &mut Mesh, serial: u64, stamp: u64| {
        let now = Some(Moment {
            serial,
            time: serial as f64 / 60.,
        });
        bring(
            Location::ZERO,
            1500.,
            2,
            mesh,
            &Made {
                finer: 0,
                now,
                sample,
                stamp: |_: Location, _: f64| stamp,
                project: plain,
            },
        );
    };
    let fresh = || {
        let mut mesh = Mesh::default();
        let serial = world.load(Relaxed);
        draw(&mut mesh, serial, serial);
        mesh
    };
    let heights = |mesh: &Mesh, reach: f32| -> Vec<f32> {
        let near = |t: &[Vertex; 3]| t[0].position[0].abs().max(t[0].position[2].abs()) < reach;
        mesh.triangles()
            .iter()
            .filter(|t| near(t))
            .flat_map(|t| t.map(|v| v.position[1]))
            .collect()
    };
    let mut mesh = fresh();
    let mut lagged = 0;
    for wait in [1, 5, 16, 17, 40] {
        world.fetch_add(1, Relaxed);
        for _ in 0..wait {
            let (wanted, serial) = (fresh(), world.load(Relaxed));
            draw(&mut mesh, serial, serial);
            assert!(
                heights(&mesh, 6.) == heights(&wanted, 6.),
                "the ground at the truck lags"
            );
            lagged += usize::from(heights(&mesh, 2000.) != heights(&wanted, 2000.));
            world.fetch_add(1, Relaxed);
        }
        // A pause leaves nothing behind, however long it was driven.
        let serial = world.fetch_sub(1, Relaxed) - 1;
        draw(&mut mesh, serial, serial);
        assert!(heights(&mesh, 2000.) == heights(&fresh(), 2000.));
    }
    assert!(lagged > 20);
    // Neither does a viewer who rarely looks.
    for ticks in [16, 60, 1000] {
        let serial = world.fetch_add(ticks, Relaxed) + ticks;
        draw(&mut mesh, serial, serial);
        assert!(heights(&mesh, 2000.) == heights(&fresh(), 2000.));
    }
    // One change: every level has seen it within 16 ticks.
    let edit = world.fetch_add(1, Relaxed) + 1;
    (0..16).for_each(|i| draw(&mut mesh, edit + i, edit));
    assert!(heights(&mesh, 2000.) == heights(&fresh(), 2000.));
}

#[test]
fn far_from_the_origin_and_beyond_all_numbers() {
    let land = still(1, |at| TerrainSample {
        height: noise(at.cell, 0),
        ..Default::default()
    });
    let mut mesh = Mesh::default();
    let odd = [
        Location {
            chart: 0,
            cell: [0, 0],
            local: [f64::NAN, f64::NAN, f64::INFINITY],
        },
        Location {
            chart: 0,
            cell: [0, 0],
            local: [f64::NEG_INFINITY, 0.0, 1e40],
        },
        Location::at_cell(i128::MAX - 2, i128::MIN + 2),
        Location::at_cell(1 << 100, -(1 << 100) - 3),
        Location::at_cell(MAX_COORD_CELL, -MAX_COORD_CELL),
        Location::at_cell(-700, 700).translated([0.1, f64::NAN, 0.1]),
    ];
    for at in odd {
        for radius in [f64::NAN, -1., 90.] {
            bring(at, radius, 2, &mut mesh, &land);
            assert!(
                mesh.anchor.cell.iter().all(|c| c.abs() <= MAX_COORD_CELL)
                    && mesh.anchor.local == [0.; 3]
            );
            let [x, z, half] = mesh.covers();
            assert!(x.hypot(z) < 0.1 * half && half > 1.);
            for v in mesh.triangles().iter().flatten() {
                let cell = [v.position[0], v.position[2]]
                    .map(|v| f64::from(v) / CELL)
                    .map(|c| c.floor() as i128);
                let truth = noise([0, 1].map(|k| mesh.anchor.cell[k] + cell[k]), 0);
                assert!(v.position.iter().all(|v| v.is_finite()));
                assert!(
                    f64::from(v.position[0]).hypot(f64::from(v.position[2])) > 2.
                        || v.position[1] == truth as f32
                );
            }
        }
    }
    assert_eq!(sanitize_axis(5, -0.1), (4, CELL - 0.1));
    assert_eq!(
        sanitize_axis(i128::MIN, 3.),
        (-MAX_COORD_CELL + 21, 3. - 21. * CELL)
    );
}

/// The anchor follows the observer in jumps, and no vertex is written for that.
#[test]
fn a_new_anchor_moves_no_ground() {
    let land = still(0, |at| TerrainSample {
        height: noise(at.cell, 0),
        ..Default::default()
    });
    let mut mesh = Mesh::default();
    bring(Location::ZERO, 200., 1, &mut mesh, &land);
    let mut anchors = vec![mesh.anchor];
    for step in 0..400 {
        let at = Location::ZERO.translated([0.4 * f64::from(step), 0., 0.1]);
        let probe = at.translated([1., 0., 1.]);
        bring(at, 200., 1, &mut mesh, &land);
        let (height, anchor) = (mesh.height_at(probe), mesh.anchor);
        anchors.push(anchor);
        anchors.dedup();
        let mut other = Mesh::default();
        other.cache.stands = Some((
            at,
            mesh.cache
                .levels
                .iter()
                .map(|l| l.middle.unwrap())
                .collect(),
        ));
        if step % 40 == 0 {
            bring(at, 200., 1, &mut other, &land);
            assert!((other.height_at(probe).unwrap() - height.unwrap()).abs() < 1e-5);
            let whole = |p: &&Piece| p.quarters == 15 && p.rim == [[0, 16]; 2];
            assert!(
                mesh.pieces
                    .iter()
                    .filter(whole)
                    .all(|p| other.posts(p.slot) == mesh.posts(p.slot))
            );
            assert!(step == 0 || other.anchor.cell != anchor.cell);
        }
    }
    assert_eq!(anchors.len(), 3);
}

fn wet(depth: f64, c: [f64; 4]) -> TerrainSample {
    TerrainSample {
        liquid: depth,
        water: depth + 0.06,
        sediment: c,
        ..Default::default()
    }
}
/// A vertex between two of the next level, on its way there.
fn between(f: &TerrainSample, [a, b]: [&TerrainSample; 2], w: f32) -> Vertex {
    let mut mesh = Mesh::default();
    let v = [f, a, b].map(|s| {
        bring(Location::ZERO, 1., 0, &mut mesh, &still(0, |_| *s));
        mesh.invalidate();
        Vertex {
            position: [0., s.height as f32, 0.],
            ..mesh.vertices[0]
        }
    });
    pieces::blend(&v[0], [&v[1], &v[2]], w, [CELL as f32, 0.])
}
#[test]
fn water_carries_its_load_from_level_to_level() {
    let [a, b, f] = [
        wet(0.001, [0.0, 0.12, 0.03, 0.02]),
        wet(0.039, [0.015, 0.0, 0.02, 0.06]),
        wet(0.012, [0.04, 0.01, 0.05, 0.01]),
    ];
    for w in [1.0, 0.125, 0.5, 0.75, 0.0] {
        let v = between(&f, [&a, &b], w as f32);
        let h = 0.012 * (1. - w) + 0.5 * w * (0.001 + 0.039);
        assert!((v.liquid as f64 - h).abs() < 1e-8);
        for i in 0..4 {
            let q = 0.012 * (1. - w) * f.sediment[i]
                + 0.5 * w * (0.001 * a.sediment[i] + 0.039 * b.sediment[i]);
            assert!(
                (v.sediment[i] as f64 * h - q).abs() < 1e-8,
                "lane {i} at {w}"
            );
        }
    }
    // Where something stands in the water it carries nothing.
    let empty = TerrainSample {
        water: 0.2,
        liquid: 0.,
        sediment: [0.8; 4],
        ..Default::default()
    };
    let film = TerrainSample {
        water: 0.2,
        liquid: 1e-9,
        sediment: [0.1, 0.2, 0.3, 0.4],
        ..Default::default()
    };
    let v = between(&empty, [&film, &empty], 0.25);
    assert!((v.liquid - 1.25e-10).abs() < 1e-16 && (v.water - 0.2).abs() < 1e-6);
    assert!(
        v.sediment
            .iter()
            .zip(film.sediment)
            .all(|(a, b)| (f64::from(*a) - b).abs() < 1e-6)
    );
    let v = between(&film, [&empty, &empty], 1.);
    assert_eq!((v.liquid, v.sediment), (0., [0.; 4]));
}

/// Half way between two levels the water stands half way between where both have it, over
/// ground half way between both.
#[test]
fn water_and_ground_go_to_the_next_level_together() {
    let at = |height: f64, water: f64| TerrainSample {
        height,
        water,
        liquid: water,
        ..Default::default()
    };
    // All of it stands at 1 m, so the drawn water has to do so as well.
    for heights in [
        [0.2, 0.5, 0.4],
        [1.3, 0.5, 0.4],
        [0.2, 0.5, 1.4],
        [1.1, 1.2, 0.4],
    ] {
        let [f, a, b] = heights.map(|h| at(h, (1. - h).max(0.)));
        for w in [0.2, 0.5, 0.9] {
            let v = between(&f, [&a, &b], w);
            let level = v.position[1] + v.water;
            let bed = (1. - w) * heights[0] as f32 + 0.5 * w * (heights[1] + heights[2]) as f32;
            assert!(
                (v.position[1] - bed).abs() < 1e-6 && (level - 1.).abs() < 1e-6,
                "{heights:?} at {w}: {level}"
            );
        }
    }
    let dry = between(&at(1., 0.), [&at(2., 0.), &at(1.5, 0.)], 0.5);
    assert_eq!(dry.water.to_bits(), 0);
}

/// The square under a car reads no lower than any triangle over it.
#[test]
fn no_drawn_ground_is_above_the_bound() {
    let land = still(1, rough);
    let mut mesh = Mesh::default();
    let mut found = 0;
    for step in 0..12 {
        let at = Location::at_cell(900 * step, -40 * step).translated([0.05 * step as f64, 0., 0.]);
        bring(at, 100., 2, &mut mesh, &land);
        let [ox, _, oz] = at.relative_to(mesh.anchor).map(|v| v as f32);
        for i in 0..40 {
            let [x, z, r] = [
                noise([i, step], 1) * 9. - 4.5,
                noise([i, step], 2) * 9. - 4.5,
                noise([i, step], 3),
            ]
            .map(|v| v as f32);
            let centre = [ox + x, oz + z];
            let Some(peak) = mesh.max_height_xz(centre, r) else {
                continue;
            };
            found += 1;
            for k in 0..60 {
                let [u, v] = [noise([k, i], 8), noise([k, i], 9)].map(|v| (v as f32 * 2. - 1.) * r);
                let there = mesh
                    .anchor
                    .translated([centre[0] + u, 0., centre[1] + v].map(f64::from));
                assert!(mesh.height_at(there).unwrap() <= f64::from(peak) + 1e-5);
            }
        }
        assert_eq!(mesh.max_height_xz([ox + 60., oz], 1.), None);
        assert_eq!(mesh.max_height_xz([ox, oz], f32::NAN), None);
    }
    assert!(found > 200);
}

#[test]
fn a_piece_knows_its_tiles() {
    let land = still(1, rough);
    let mut mesh = Mesh::default();
    bring(Location::at_cell(-3000, 5000), 100., 2, &mut mesh, &land);
    let near = |p: &Piece, key: [i128; 2]| {
        let first = [0, 1]
            .map(|k| (f64::from(p.corner[k]) / CELL - 0.5).round() as i128 + mesh.anchor.cell[k]);
        let long = (f64::from(p.step) * 16. / CELL).round() as i128;
        // Its vertices stand in the middles of cells.
        (0..2).all(|k| first[k] <= key[k] * 16 + 15 && first[k] + long >= key[k] * 16)
    };
    let tiles = [[-188, 312], [-190, 315], [-180, 312]];
    for p in &mesh.pieces {
        assert_eq!(
            mesh.lies_on(p, &tiles),
            tiles.iter().any(|&t| near(p, t)),
            "{p:?}"
        );
        assert!(!mesh.lies_on(p, &[]));
    }
    assert!(
        mesh.pieces
            .iter()
            .filter(|p| mesh.lies_on(p, &tiles))
            .count()
            > 8
    );
}

mod banks {
    use super::*;
    use std::sync::Mutex;

    fn up(v: [f64; 3]) -> [f64; 3] {
        let long = v.iter().map(|v| v * v).sum::<f64>().sqrt();
        v.map(|v| v / long)
    }
    /// The vertices of the first level by their place, as they are in their pieces.
    fn first_level(mesh: &Mesh) -> HashMap<[i128; 2], Vertex> {
        let mut all = HashMap::new();
        for p in mesh.pieces.iter().filter(|p| p.level == 0) {
            let key = mesh.cache.held[p.slot as usize].key.unwrap();
            let within = |i: usize| {
                [i % 17, i / 17]
                    .iter()
                    .zip(p.rim)
                    .all(|(&v, [a, b])| (a..=b).contains(&(v as u32)))
            };
            for (i, v) in mesh
                .posts(p.slot)
                .iter()
                .enumerate()
                .filter(|(i, _)| within(*i))
            {
                let at = [key[0] * 16 + i as i128 % 17, key[1] * 16 + i as i128 / 17];
                assert_eq!(all.entry(at).or_insert(*v).water, v.water);
            }
        }
        all
    }
    const BESIDE: [[i128; 2]; 6] = [[1, 0], [1, 1], [0, 1], [-1, 0], [-1, -1], [0, -1]];

    /// A lake that slopes over a bed that slopes more: each dry vertex beside it knows how
    /// far it lies above that, so the edge of the water is where it is.
    #[test]
    fn the_edge_of_a_lake_is_where_it_meets_the_ground() {
        let (lake, bed) = ([0.08, -0.05], [0.35, 0.12]);
        let level = Mutex::new((0.25, 1_u64));
        let land = Made {
            finer: 0,
            now: None,
            sample: |at: Location| {
                let [x, _, z] = at.relative_to(Location::ZERO);
                let height = bed[0] * x + bed[1] * z;
                let water = (level.lock().unwrap().0 + lake[0] * x + lake[1] * z - height).max(0.);
                let normal = |s: [f64; 2]| up([-s[0], 1., -s[1]]);
                TerrainSample {
                    height,
                    water,
                    normal: normal(bed),
                    water_normal: normal(if water > 0. { lake } else { bed }),
                    ..Default::default()
                }
            },
            stamp: |_: Location, _: f64| level.lock().unwrap().1,
            project: plain,
        };
        let mut mesh = Mesh::default();
        // It rises, falls and is gone. The bank before it is a bank no more.
        for (serial, stand) in [0.25, 0.4, 0.9, 0.6, 0.1, -0.7, -50.]
            .into_iter()
            .enumerate()
        {
            *level.lock().unwrap() = (stand, serial as u64 + 2);
            bring(Location::ZERO, 3.5, 0, &mut mesh, &land);
            let all = first_level(&mesh);
            let (mut banks, mut far) = (0, 0);
            for (at, v) in &all {
                let place = place(0, at[0], at[1]);
                let [x, _, z] = place.relative_to(Location::ZERO);
                let margin = stand + (lake[0] - bed[0]) * x + (lake[1] - bed[1]) * z;
                let inside = BESIDE
                    .iter()
                    .all(|d| all.contains_key(&[at[0] + d[0], at[1] + d[1]]));
                let beside = BESIDE.iter().any(|d| {
                    all.get(&[at[0] + d[0], at[1] + d[1]])
                        .is_some_and(|v| v.water > 0.)
                });
                let slope = |s: [f64; 2]| {
                    let wanted = up([-s[0], 1., -s[1]]);
                    v.water_normal
                        .iter()
                        .zip(wanted)
                        .all(|(a, b)| (f64::from(*a) - b).abs() < 1e-5)
                };
                if v.water > 0. || beside {
                    assert!(
                        (f64::from(v.water) - margin).abs() < 1e-5 && slope(lake),
                        "{at:?}: {v:?}"
                    );
                    banks += usize::from(v.water < 0.);
                } else if inside {
                    assert!(v.water.to_bits() == 0 && slope(bed), "{at:?}: {v:?}");
                    far += 1;
                }
            }
            assert!(
                if stand > -2. {
                    banks > 20
                } else {
                    banks == 0 && far > 2500
                },
                "{banks} {far}"
            );
        }
    }

    /// Water by columns of cells: how high the ground is there, how deep the water and how
    /// it slopes.
    fn row(columns: impl Fn(i128) -> (f64, f64, f64) + Sync) -> HashMap<[i128; 2], Vertex> {
        let mut mesh = Mesh::default();
        bring(
            Location::ZERO,
            3.5,
            0,
            &mut mesh,
            &still(0, |at| {
                let (height, water, slope) = columns(at.cell[0]);
                TerrainSample {
                    height,
                    water,
                    water_normal: up([-slope, 1., 0.]),
                    ..Default::default()
                }
            }),
        );
        first_level(&mesh)
    }

    /// Pools at 0.2 m and at 1.4 m with a ridge between them.
    #[test]
    fn no_pool_pulls_up_the_edge_of_another() {
        let wide = row(|x| match x {
            ..=1 => (0., 0.2, 0.),
            2 | 3 => (2., 0., 0.),
            _ => (1., 0.4 + 0.1 * (x - 4) as f64 * CELL, 0.1),
        });
        assert!((wide[&[2, 0]].water + 1.8).abs() < 1e-5);
        assert!((f64::from(wide[&[3, 0]].water) - (1.4 - 0.1 * CELL - 2.)).abs() < 1e-5);
        assert!((f64::from(wide[&[3, 0]].water_normal[0]) - up([-0.1, 1., 0.])[0]).abs() < 1e-5);
        // Only a vertex wide, and the lower pool counts.
        let thin = row(|x| match x {
            ..=1 => (0., 0.2, 0.),
            2 => (2., 0., 0.),
            _ => (1., 0.4, 0.1),
        });
        assert!(
            (thin[&[2, 0]].water + 1.8).abs() < 1e-5 && thin[&[2, 0]].water_normal == [0., 1., 0.]
        );
    }

    /// Water that runs over dry ground ends between the last wet vertex and the first dry
    /// one, not at that one, where its edge would follow the cells.
    #[test]
    fn a_front_ends_half_way_to_the_dry_ground_before_it() {
        for (bed, margin) in [
            (0., -0.1),
            (0.04, -0.06),
            (0.1, 0.),
            (0.3, -0.2),
            (-0.5, -0.1),
        ] {
            let all = row(|x| match x {
                ..=1 => (0., 0.1, 0.),
                _ => (bed, 0., 0.),
            });
            let shows = f64::from(all[&[2, 0]].water);
            assert!(
                (shows - margin).abs() < 1e-6,
                "beside 0.1 m of water a dry bed at {bed} m shows {shows} m, not {margin}"
            );
            assert_eq!(all[&[1, 0]].water, 0.1);
        }
    }

    /// A front that comes from the left, with a depth and a height of the ground for each
    /// column from -1 on, and with the slopes that the ground gives such water.
    fn front(beds: [f64; 6], depths: [f64; 6]) -> f64 {
        use crate::surface::{Corner, falls};
        let corner = |k: usize| Corner {
            bed: beds[k],
            level: beds[k] + depths[k],
            depth: depths[k],
        };
        let all = row(|x| {
            let k = (x + 1).clamp(0, 5) as usize;
            let sides = [k.saturating_sub(1), (k + 1).min(5)].map(|k| (corner(k), CELL));
            (beds[k], depths[k], -falls(&corner(k), sides))
        });
        // Where a line from vertex to vertex comes to nothing.
        let shows = |x: i128| f64::from(all[&[x, 0]].water);
        let last = (0..4).rfind(|&x| shows(x) > 0.).expect("the water is gone");
        let [here, next] = [shows(last), shows(last + 1)];
        last as f64 + here / (here - next)
    }

    /// The edge of a front goes on by as much as its last cell has filled, also while a
    /// few drops run ahead of it, from the first drop in that cell to a full one.
    #[test]
    fn a_front_moves_on_evenly_while_its_last_cell_fills() {
        let fills = |ahead: &dyn Fn(f64) -> f64, slope: f64| {
            let beds = std::array::from_fn(|k| slope * CELL * (k as f64 - 2.));
            // Level behind it where the ground rises, and as deep where it falls.
            let deep = 0.1;
            let behind = |k: usize| deep - beds[k].min(0.) * f64::from(slope > 0.);
            let edge = |film: f64| {
                front(
                    beds,
                    [behind(0), behind(1), film, ahead(film).min(film), 0., 0.],
                )
            };
            let films = [1e-9, 9e-6, 1.1e-5, 1e-4, 1e-3];
            let films = films
                .into_iter()
                .chain((1..=40).map(|i| 0.0025 * f64::from(i)));
            let mut before = edge(0.);
            assert!((before - 0.5).abs() < 0.05, "a dry cell ends at {before}");
            for film in films {
                let now = edge(film);
                assert!(
                    (-0.03..0.2).contains(&(now - before)),
                    "on a slope of {slope} the edge leaps from {before} to {now} at {film} m"
                );
                before = now;
            }
            assert!((before - 1.5).abs() < 0.1, "a full cell ends at {before}");
        };
        for slope in [-0.3, -0.1, 0., 0.05, 0.1] {
            fills(&|_| 0., slope);
            fills(&|_| 1e-6, slope);
        }
        // As much as a wave has before it.
        fills(&|film| 0.04 * film, 0.);
    }

    /// A lake that rises over a slope never draws its edge back, also where it stands a
    /// hair over a vertex that no water has reached yet.
    #[test]
    fn a_rising_lake_does_not_draw_its_edge_back() {
        let bed = |x: i128| 0.08 * (x - 3) as f64 + 0.001;
        let edge = |level: f64| {
            let all = row(|x| {
                (
                    bed(x),
                    if x < 3 { (level - bed(x)).max(0.) } else { 0. },
                    0.,
                )
            });
            let [a, b, c] = [1, 2, 3].map(|x| f64::from(all[&[x, 0]].water));
            if b > 0. {
                2. + b / (b - c)
            } else {
                1. + a / (a - b)
            }
        };
        let mut before = edge(-0.02);
        for i in -19..=20 {
            let now = edge(1e-3 * f64::from(i));
            assert!(
                now > before - 0.25,
                "at {i} mm the edge goes back from {before} to {now}"
            );
            before = now.max(before);
        }
    }

    #[test]
    fn the_first_drops_do_not_move_the_sheet_behind_them() {
        let edge = |drops| {
            let all = row(|x| {
                let depth = match x {
                    ..=0 => 0.004,
                    1 => drops,
                    _ => 0.,
                };
                (-0.12 * CELL * x as f64, depth, 0.12)
            });
            let [a, b] = [0, 1].map(|x| all[&[x, 0]].water);
            (a, a / (a - b))
        };
        let (before, from) = edge(9e-6);
        let (after, to) = edge(1.1e-5);
        assert!((after - before).abs() < 1e-5, "{before} to {after}");
        assert!((to - from).abs() < 0.01, "{from} to {to}");
    }

    #[test]
    fn a_continuous_film_keeps_its_depth_on_a_slope() {
        // The shallow side of a stream is still under water.
        let all = row(|x| (0.03 * x as f64, if x > 0 { 0.014 } else { 0.002 }, 0.));
        assert_eq!(all[&[0, 0]].water, 0.002);
    }

    #[test]
    fn a_dry_terrace_separates_two_thin_streams() {
        // The ground and the water both rise from one stream to the next.
        let all = row(|x| match x {
            ..=-1 => (-0.04, 0.003, 0.),
            0 => (0., 0., 0.),
            _ => (0.04, 0.003, 0.),
        });
        assert!((all[&[0, 0]].water + 0.037).abs() < 1e-6);
    }

    /// What shows of a sheet on a slope that lies on one side of a line and covers the cells
    /// under that line in part.
    fn sheet(deep: f64, line: [f64; 2], rise: [f64; 2]) -> HashMap<[i128; 2], Vertex> {
        // The part of a cell on that side, by lots of places in it.
        let covered = |[x, z]: [f64; 2]| {
            let at = |i: i32| (f64::from(i) + 0.5) / 8. - 0.5;
            let side = |k: i32| (x + at(k % 8)) * line[0] + (z + at(k / 8)) * line[1];
            (0..64).filter(|&k| side(k) < 0.3).count() as f64 / 64.
        };
        let mut mesh = Mesh::default();
        let land = still(0, |at| {
            let at = [0, 1].map(|k| at.cell[k] as f64);
            let slope = up([-rise[0], 1., -rise[1]]);
            TerrainSample {
                height: (rise[0] * at[0] + rise[1] * at[1]) * CELL,
                water: deep * covered(at),
                normal: slope,
                water_normal: slope,
                ..Default::default()
            }
        });
        bring(Location::ZERO, 3.5, 0, &mut mesh, &land);
        first_level(&mesh)
    }

    /// A sheet of water that runs down a slope ends in a line and not in the stairs of its
    /// cells, at any angle to them, also where it thins out along the way.
    #[test]
    fn the_edge_of_a_sheet_on_a_slope_does_not_show_the_cells() {
        let mut worst_case = 0_f64;
        let mut bias = 0_f64;
        for angle in (0..12).map(|k| (15. * f64::from(k) + 7.5_f64).to_radians()) {
            for turn in [0., 0.5 * std::f64::consts::PI] {
                let line = [angle.cos(), angle.sin()];
                let rise = [0.12 * (angle + turn).cos(), 0.12 * (angle + turn).sin()];
                let all = sheet(0.003, line, rise);
                // Where the edges of the triangles cross from water to land.
                let mut off = vec![];
                for (at, v) in &all {
                    if at.iter().any(|k| k.abs() > 12) {
                        continue;
                    }
                    for d in [[1, 0], [0, 1], [1, 1]] {
                        let next = &all[&[at[0] + d[0], at[1] + d[1]]];
                        let [a, b] = [v.water, next.water].map(f64::from);
                        if (a > 0.) != (b > 0.) {
                            let way = a / (a - b);
                            let k = [0, 1].map(|k| at[k] as f64 + way * d[k] as f64);
                            off.push(k[0] * line[0] + k[1] * line[1]);
                        }
                    }
                }
                assert!(off.len() > 20, "{} places", off.len());
                let mean = off.iter().sum::<f64>() / off.len() as f64;
                let worst = off.iter().fold(0_f64, |a, v| a.max((v - mean).abs()));
                eprintln!(
                    "edge {:.1} {turn:.2} {worst:.6} {mean:.6}",
                    angle.to_degrees()
                );
                worst_case = worst_case.max(worst);
                bias = bias.max((mean - 0.3).abs());
            }
        }
        assert!(
            worst_case < 0.3 && bias < 0.05,
            "{worst_case} cells around a line off by {bias}"
        );
    }

    /// A sheet that gets deeper until the slope lies under a lake never leaps: what shows
    /// goes by a few times as much as the water at most.
    #[test]
    fn a_sheet_that_swells_shows_without_a_leap() {
        let mut worst = (0., String::new());
        for angle in [22.5_f64, 97.5, 187.5].map(f64::to_radians) {
            let line = [angle.cos(), angle.sin()];
            let (mut deep, mut last) = (1e-3, None);
            while deep < 0.3 {
                let all = sheet(deep, line, [0.12, 0.03]);
                if let Some(last) = last.replace(all.clone()) {
                    let near = all.iter().filter(|(at, _)| at.iter().all(|k| k.abs() < 12));
                    for (at, v) in near {
                        let leap = f64::from((v.water - last[at].water).abs());
                        let times = leap / (deep - deep / 1.02);
                        if times > worst.0 {
                            worst = (times, format!("{at:?} at {deep:.4} m, {angle:.2}"));
                        }
                    }
                }
                deep *= 1.02;
            }
        }
        eprintln!("at most {:.2} times as much, {}", worst.0, worst.1);
        assert!(worst.0 < 6., "{} times as much, {}", worst.0, worst.1);
    }

    /// Rain on top of a wall does not pull the lake at its foot up the wall. As the film
    /// grows to a sheet that runs over, it comes to show without a leap, and on a slope it
    /// shows all the time.
    #[test]
    fn a_lake_does_not_climb_to_the_rain_on_a_wall() {
        let on_top = |film: f64| {
            let all = row(|x| match x {
                ..=1 => (0., 0.5, 0.),
                _ => (1., film, 0.),
            });
            assert_eq!(all[&[1, 0]].water, 0.5);
            assert_eq!(
                all[&[4, 0]].water,
                if film > 1e-5 { film as f32 } else { 0. }
            );
            f64::from(all[&[2, 0]].water)
        };
        // Down to less than an atom, which cells that get finer can leave there.
        for film in [1e-11, 1e-6, 2e-4] {
            assert!((on_top(film) + 0.5).abs() < 1e-6, "{} m", on_top(film));
        }
        assert!((on_top(0.02) - 0.02).abs() < 1e-6, "{} m", on_top(0.02));
        let grows: Vec<_> = (1..=35).map(|i| on_top(2e-4 * f64::from(i))).collect();
        let leaps = grows.windows(2).any(|w| (w[1] - w[0]).abs() > 0.05);
        assert!(!leaps, "{grows:.3?}");
        // Half way up the wall may be a vertex that the next level leaves out, so that this
        // one and the foot are the ends of one edge.
        for film in [1e-11, 2e-4] {
            let all = row(|x| match x {
                ..=1 => (0., 0.5, 0.),
                2 => (0.75, 0., 0.),
                _ => (1.5, film, 0.),
            });
            let shows = f64::from(all[&[3, 0]].water);
            let none = film < 1e-5 && shows == 0.;
            assert!(
                none || (shows + 1.).abs() < 1e-6,
                "{film} m shows {shows} m"
            );
        }
        let shore = row(|x| match x {
            ..=1 => (0., 0.02, 0.),
            _ => (0.05 * (x - 1) as f64, 2e-4, 0.),
        });
        assert_eq!(shore[&[2, 0]].water, 2e-4);
    }

    /// While a film beside deep water dries up, what the bank shows does not jump.
    #[test]
    fn a_film_that_dries_up_moves_no_bank() {
        let bank = |film: f64| {
            let sample = |at: Location| match at.cell {
                [0, 0] => TerrainSample {
                    water: 0.2,
                    water_normal: [0., 1., 0.],
                    ..Default::default()
                },
                [0, 1] => TerrainSample {
                    height: 0.15,
                    water: film,
                    water_normal: up([-0.25, 1., 0.]),
                    ..Default::default()
                },
                _ => TerrainSample {
                    height: 0.5,
                    water_normal: [0., 1., 0.],
                    ..Default::default()
                },
            };
            let mut mesh = Mesh::default();
            bring(Location::ZERO, 3.5, 0, &mut mesh, &still(0, sample));
            let v = first_level(&mesh)[&[1, 1]];
            (v.water, v.water_normal[0])
        };
        let mut before = bank(5e-5);
        for film in [1.5e-5, 1.05e-5, 1e-5, 5e-6, 0.] {
            let now = bank(film);
            assert!(
                (now.0 - before.0).abs() < 2e-3 && (now.1 - before.1).abs() < 4e-3,
                "{before:?} and then {now:?}"
            );
            before = now;
        }
        assert!((before.0 + 0.3).abs() < 1e-5 && before.1.abs() < 1e-5);
    }
}

/// The grid wraps beyond the pieces that can be drawn. A standing
/// camera needs only their two neighbours for the thin-film front.
/// In motion extra rows must fit the distance the camera advanced.
#[test]
fn a_new_strip_waits_until_the_view_approaches() {
    let land = still(0, rough);
    let mut mesh = Mesh::default();
    let mut at = Location::at_cell(-4, 7);
    for delta in [0, 2, 2, 4, 6, 2, 2, -4, -4, -8, 19, -82, 0] {
        let previous: Vec<_> = mesh
            .cache
            .levels
            .iter()
            .map(|l| l.middle.unwrap())
            .collect();
        at = at.translated([CELL * delta as f64, 0., 0.]);
        bring(at, 18., 1, &mut mesh, &land);
        for (i, l) in mesh.cache.levels.iter().enumerate() {
            let g = l.grid();
            let [[x0, x1], [z0, z1]] = l
                .pieces
                .map(|[a, b]| [a * QUADS as i128 - 2, (b + 1) * QUADS as i128 + 2]);
            let seen = g.span(x0, x1);
            let mut extra = 0;
            for (k, r) in l.rows.iter().enumerate() {
                let z = g.origin[1] + g.along(1, k) as i128;
                let now = if (z0..=z1).contains(&z) {
                    seen
                } else {
                    Bits::default()
                };
                extra += r.fresh.without(now).count();
            }
            let advance = previous.get(i).map_or(0, |k| {
                k[0].abs_diff(l.middle.unwrap()[0]).min(QUADS as u128) as usize
            });
            assert!(
                extra <= advance * g.stride,
                "level {i}, advance {advance} after {delta}, {extra} outside"
            );
        }
        let mut cold = Mesh::default();
        cold.cache.stands = Some((
            mesh.anchor,
            mesh.cache
                .levels
                .iter()
                .map(|l| l.middle.unwrap())
                .collect(),
        ));
        bring(at, 18., 1, &mut cold, &land);
        assert!(mesh.shown() == cold.shown(), "the view after {delta}");
    }
}

/// Moving the horizon changes the last grid. Near the observer the
/// pitch is unchanged, so the land is read there only on an edit.
#[test]
fn a_larger_radius_keeps_its_inner_grids() {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
    let serial = AtomicU64::new(1);
    let calls = AtomicUsize::default();
    let here = place(0, 3, -5);
    let land = Made {
        finer: 0,
        now: None,
        sample: |p| {
            let mut s = rough(p);
            if p == here {
                calls.fetch_add(1, Relaxed);
                s.height += serial.load(Relaxed) as f64;
            }
            s
        },
        stamp: |p: Location, r: f64| {
            let [x, _, z] = here.relative_to(p);
            if x.abs().max(z.abs()) <= r + 1e-9 {
                serial.load(Relaxed)
            } else {
                1
            }
        },
        project: plain,
    };
    let mut mesh = Mesh::default();
    for radius in [20., 130., 50.] {
        bring(Location::ZERO, radius, 1, &mut mesh, &land);
        assert_eq!(calls.load(Relaxed), 1, "inner grid at {radius} m");
    }
    serial.store(2, Relaxed);
    bring(Location::ZERO, 180., 1, &mut mesh, &land);
    assert_eq!(calls.load(Relaxed), 2);
    let mut fresh = Mesh::default();
    bring(Location::ZERO, 180., 1, &mut fresh, &land);
    assert!(mesh.pieces == fresh.pieces);
    let same = |a: &Mesh, b: &Mesh| {
        bytemuck::cast_slice::<_, u8>(&a.shown()) == bytemuck::cast_slice::<_, u8>(&b.shown())
    };
    assert!(
        same(&mesh, &fresh),
        "the changed row must follow the level switch"
    );
}

/// Measure a narrow edit missed between the parent lattice samples.
#[test]
fn high_keeps_a_narrow_edit_at_ten_metres() {
    let ends = [2., 5., 10., 20., 40.].map(|m: f64| {
        let z = (m / CELL).round() as i128 | 1;
        Location::at_cell(1, z).translated([HALF_CELL, 0., HALF_CELL])
    });
    let land = still(0, |at| {
        let height = ends
            .iter()
            .map(|&p| {
                let [x, _, z] = at.relative_to(p);
                let width = x.abs().max(z.abs());
                0.13 * (1. - width / CELL).max(0.)
            })
            .sum();
        TerrainSample {
            height,
            ..Default::default()
        }
    });
    let mut mesh = Mesh::default();
    bring(Location::ZERO, 128., 2, &mut mesh, &land);
    let errors = ends.map(|at| {
        let drawn = mesh.height_at(at).expect("the ridge is in the mesh");
        let [x, _, z] = at.relative_to(Location::ZERO);
        let distance = x.hypot(z);
        let error = (0.13 - drawn).abs();
        let pixels = [1117., 1440.]
            .map(|height| height * error / (2. * 24_f64.to_radians().tan() * distance));
        eprintln!("{distance:.2} m: {error:.6} m, {pixels:.3?} px at 1117p and 1440p");
        pixels[1]
    });
    assert!(errors[2] <= 1., "ten metre ridge error is {} px", errors[2]);
}
