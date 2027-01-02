//! Drift in a box and in an open world.
use oxel_ground::drift::{Block, Drifts};
use oxel_ground::{CELL, Column, Domain, Geology, Location, Wind};
use std::f64::consts::FRAC_PI_2;

/// Snow so deep, by metres to the east, at the temperature of the air.
struct Winter(fn(f64) -> f64);
impl Geology for Winter {
    fn column(&self, cell: [i128; 2]) -> Column {
        Column {
            snow_depth: self.0((cell[0] as f64 + 0.5) * CELL),
            snow_density: 200.,
            soil: [0., 0., 0.5, 0.],
            ..Column::default()
        }
    }
    fn temperature(&self) -> f64 {
        -8.
    }
}
/// Snow of 40 cm with a rut 42 cm wide and 15 cm deep, 3 m from the middle.
fn rut(x: f64) -> f64 {
    if (3. ..3.42).contains(&x) { 0.25 } else { 0.4 }
}
fn wind(world: &mut Domain, speed: f64) {
    world.set_wind(Wind {
        speed,
        towards: FRAC_PI_2,
        roughness: 1e-3,
    });
}
fn wait(world: &mut Domain, seconds: usize, at: Location) {
    (0..seconds).for_each(|_| world.step_empty(1., at));
}
fn height(world: &Domain, x: f64) -> f64 {
    world.sample(Location::new(x, 0., 1.)).height
}

/// 20 to 40 g/m/s (Kobayashi 1972 for 9 to 11 m/s at 1 m) fill it in minutes.
#[test]
fn a_rut_fills_and_the_ledger_closes() {
    let mut world = Domain::new_box(Winter(rut), [[0., 0.], [6.75, 2.25]]);
    wind(&mut world, 12.);
    let drifts = Drifts::join(&mut world);
    let start = world.inventory().snow_swe_m3;
    let deep = height(&world, 3.2);
    let mut fill = |minutes: usize| {
        wait(&mut world, 60 * minutes, Location::ZERO);
        let got = 1000. * (world.inventory().snow_swe_m3 - start);
        let [laid, _] = drifts.laid(&world);
        assert!(
            (got - laid).abs() < 1e-6,
            "{got} kg came and {laid} were booked"
        );
        height(&world, 3.2) - deep
    };
    let [early, late] = [fill(3), fill(7)];
    assert!((0.01..0.10).contains(&early), "{early} m after 3 minutes");
    assert!((0.13..0.155).contains(&late), "{late} m after 10 minutes");
}

/// Snow heaps up before a solid wall first, then behind it (Tabler 2003, p. 51).
/// Once the wall has gone the wind smooths out what is left.
#[test]
fn drifts_grow_at_a_wall() {
    const DEEP: f64 = 0.2;
    let mut world = Domain::new_box(Winter(|_| DEEP), [[-4.5, -4.5], [6.75, 4.5]]);
    wind(&mut world, 15.);
    let drifts = Drifts::join(&mut world);
    let wall = [Block::new([0.1, 0.5, 1.])];
    let foot = Location::new(0., DEEP + 0.5, 0.);
    let wall = drifts.stand(&mut world, wall, foot, [0., 0., 0., 1.]);
    let grown =
        |world: &Domain, [x, z]: [f64; 2]| world.sample(Location::new(x, 0., z)).height - DEEP;
    wait(&mut world, 600, Location::ZERO);
    let [before, beside] = [[-0.4, 0.], [-0.4, 3.5]].map(|at| grown(&world, at));
    assert!(
        before > 0.1 && beside.abs() < 0.02,
        "{before} m before and {beside} m beside it"
    );
    let hollow = grown(&world, [0.07, 0.]);
    assert!(hollow.abs() < 0.02, "{hollow} m where the wall is");
    assert!(drifts.remove(&mut world, wall));
    wait(&mut world, 300, Location::ZERO);
    let hollow = grown(&world, [0.07, 0.]);
    assert!(hollow > 0.05, "{hollow} m where the wall was");
}

/// Turning every player parameter to both ends of its range and back keeps snow and
/// sand drifting and showing finite particles without panicking.
#[test]
fn no_parameter_breaks_it() {
    use oxel_systems::params::{Board, Kind, Order, Params, Value, Walk};

    struct Rig {
        world: Domain,
        drifts: Drifts,
    }
    impl Params for Rig {
        fn params(&mut self, to: &mut Walk<'_>) {
            to.group("drift", |to| self.drifts.params(&mut self.world, to));
        }
    }
    let make = |sand: bool| {
        let mut world = if sand {
            Domain::new_empty(|_: [f64; 2]| Column {
                soil: [0., 0., 1., 0.],
                ..Column::default()
            })
        } else {
            Domain::new_empty(Winter(|_| 0.4))
        };
        world.set_weather(0., if sand { 20. } else { -8. }, false);
        world.set_wind(Wind {
            speed: 22.,
            towards: std::f64::consts::FRAC_PI_2,
            ..Wind::default()
        });
        let drifts = Drifts::join(&mut world);
        drifts.stand(
            &mut world,
            [Block::new([0.1, 0.6, 2.])],
            Location::new(3., 0.6, 0.),
            [0., 0., 0., 1.],
        );
        Rig { world, drifts }
    };

    let mut board = Board::default();
    board.read(&mut make(false));
    assert!(
        board.rows.len() >= 13 && board.astray().next().is_none(),
        "rows={} astray={:?}",
        board.rows.len(),
        board.astray().collect::<Vec<_>>()
    );
    for row in &board.rows {
        let values: Vec<Value<String>> = match (row.now, row.kind) {
            (_, Kind::Choice(names)) => {
                names.iter().map(|n| Value::Choice(n.to_string())).collect()
            }
            (Value::Switch(on), _) => vec![Value::Switch(!on)],
            _ => row.spec.range.map(Value::Number).into(),
        };
        for end in values {
            for sand in [false, true] {
                let mut rig = make(sand);
                let set = Order::Set(row.path.clone(), end.clone());
                for order in [set, Order::Reset(row.path.clone())] {
                    assert!(
                        order.obey(&mut rig).is_empty(),
                        "{order:?} failed on sand={sand}"
                    );
                    for _ in 0..8 {
                        rig.world.step_empty(1. / 60., Location::ZERO);
                        rig.drifts.show(&mut rig.world, Location::ZERO);
                    }
                    let laid = rig.drifts.laid(&rig.world);
                    assert!(
                        laid.iter().all(|v| v.is_finite()),
                        "{order:?} non-finite laid {laid:?}"
                    );
                    assert!(
                        rig.world
                            .particles()
                            .iter()
                            .all(|p| p.radius.is_finite() && p.scatter.is_finite()),
                        "{order:?} non-finite particle"
                    );
                }
            }
        }
    }
}

/// Sleeping tiles wake immediately when gravity drops from Earth to the Moon, even in a
/// light wind below Earth's calm floor, and stay stable when gravity returns or hits slider ends.
#[test]
fn sleeping_tiles_wake_when_gravity_drops() {
    use oxel_systems::{Field, GRAVITY, STANDARD_GRAVITY};

    // Case 1: u* ≈ 0.123 m/s (below Earth CALM = 0.15 m/s and Earth snow onset,
    // above Moon snow onset ~0.118 m/s).
    // Case 2: u* ≈ 0.16 m/s (above Earth CALM so tiles are touched and go to sleep on Earth,
    // then must wake via wake_all when gravity drops).
    for speed in [3.55, 4.6] {
        let mut world = Domain::new_box(Winter(rut), [[0., 0.], [6.75, 2.25]]);
        wind(&mut world, speed);
        let drifts = Drifts::join(&mut world);
        wait(&mut world, 20, Location::ZERO);
        assert_eq!(drifts.laid(&world), [0.; 2], "moved on Earth at {speed}");
        assert!(drifts.loads(&world).is_empty(), "load on Earth at {speed}");

        let port = world.ports().gravity;
        *world.graph_mut().edit(&port) = Field::new(|_, _, _| [0., -1.62, 0.]);
        let deep = height(&world, 3.07);
        // Tiles wake on the very next drift step (~1.07 s) rather than staying asleep.
        wait(&mut world, 3, Location::ZERO);
        assert!(
            !drifts.loads(&world).is_empty(),
            "tiles stayed asleep on the Moon at {speed} m/s"
        );
        wait(&mut world, 30, Location::ZERO);
        assert!(
            drifts.laid(&world)[0] > 0.,
            "no snow laid on the Moon at {speed} m/s"
        );
        let gain = height(&world, 3.07) - deep;
        assert!(
            gain > 0.,
            "rut did not fill on the Moon at {speed} m/s (gain {gain} m)"
        );

        // Return to Earth gravity: any in-flight Moon hand (up to 60 s) settles cleanly
        // without exploding, and drift stops.
        *world.graph_mut().edit(&port) = Field::new(|_, _, _| [0., -GRAVITY, 0.]);
        wait(&mut world, 75, Location::ZERO);
        let residual = drifts.loads(&world);
        assert!(
            residual.is_empty(),
            "drift kept running back on Earth at {speed} m/s: {residual:?}"
        );
        assert!(drifts.laid(&world).iter().all(|v| v.is_finite()));
    }

    // Slider extremes (0.05g and 5g) in a full world with `show`.
    for scale in [0.05, 5.] {
        let mut world = Domain::new_box(Winter(rut), [[0., 0.], [6.75, 2.25]]);
        wind(&mut world, 14.);
        let drifts = Drifts::join(&mut world);
        let port = world.ports().gravity;
        let g = scale * STANDARD_GRAVITY;
        *world.graph_mut().edit(&port) = Field::new(move |_, _, _| [0., -g, 0.]);
        wait(&mut world, 5, Location::ZERO);
        drifts.show(&mut world, Location::ZERO);
        assert!(drifts.laid(&world).iter().all(|v| v.is_finite()));
        assert!(
            world
                .particles()
                .iter()
                .all(|p| p.radius.is_finite() && p.scatter.is_finite()),
            "non-finite particles at {scale}g"
        );
    }
}
