//! Pieces of land that is made of functions.
use super::*;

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

mod banks {}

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
