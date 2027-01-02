//! Drift in a box and in an open world.
use oxel_ground::drift::{Block, Drifts};
use oxel_ground::systems::{
    Body,
    pieces::{Piece, Pieces},
};
use oxel_ground::{Brush, CELL, Column, Domain, Geology, Location, Tool, Wind};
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

#[test]
fn a_light_wind_moves_nothing() {
    let mut world = Domain::new_box(Winter(rut), [[0., 0.], [4.5, 2.25]]);
    wind(&mut world, 4.);
    let drifts = Drifts::join(&mut world);
    wait(&mut world, 30, Location::ZERO);
    assert_eq!(drifts.laid(&world), [0.; 2]);
    assert!(drifts.loads(&world).is_empty());
}

/// Half a metre of dry sand with the same rut.
struct Beach;
impl Geology for Beach {
    fn column(&self, cell: [i128; 2]) -> Column {
        let height = rut((cell[0] as f64 + 0.5) * CELL);
        Column {
            height,
            soil: [0., 0.1 + height, 0., 0.],
            moisture: 0.,
            ..Column::default()
        }
    }
}
/// Rain sticks the top of dry sand together so it stops drifting, and it goes on
/// once that is dry.
#[test]
fn sand_lies_still_in_the_rain() {
    let mut world = Domain::new_box(Beach, [[0., 0.], [6.75, 2.25]]);
    wind(&mut world, 15.);
    let drifts = Drifts::join(&mut world);
    // What it fills the rut with, and how much of it one sees fly.
    let mut fills = |rain: f64, seconds: usize| {
        world.set_weather(rain / 3_600_000., 12., false);
        let before = height(&world, 3.2);
        wait(&mut world, seconds, Location::ZERO);
        drifts.show(&mut world, Location::ZERO);
        (height(&world, 3.2) - before, world.particles().len())
    };
    let (dry, flies) = fills(0., 60);
    assert!(
        dry > 5e-3 && flies > 100,
        "{dry} m in a dry minute, {flies} balls"
    );
    fills(20., 30);
    let (wet, flies) = fills(20., 60);
    assert_eq!(flies, 0, "balls of sand in the rain");
    assert!(
        wet.abs() < 0.01 * dry,
        "{wet} m in a wet minute and {dry} in a dry one"
    );
    fills(0., 1200);
    let (again, _) = fills(0., 60);
    assert!(
        again > 0.1 * dry,
        "{again} m once it was dry again, {dry} before"
    );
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

/// A boat that somebody left there. Nobody tells the wind of it: it stands in the ports of
/// the world, as whatever moves does. As at a wall the snow heaps up before it first.
#[test]
fn a_boat_on_land_gets_a_drift() {
    const DEEP: f64 = 0.2;
    let mut world = Domain::new_box(Winter(|_| DEEP), [[-4.5, -4.5], [6.75, 4.5]]);
    wind(&mut world, 15.);
    Drifts::join(&mut world);
    // Bow and stern to the north and south, and heeled by a twentieth.
    let sides = [-1., 1.].map(|x| [[0.7 * x - 0.05, -0.4, -2.], [0.7 * x + 0.05, 0.6, 2.]]);
    let hull = [[-0.75, -0.5, -2.], [0.75, -0.4, 2.]];
    let boat = Pieces::new(sides.into_iter().chain([hull]).map(Piece::block));
    let at = Location::new(0., DEEP + 0.5, 0.);
    let turn = [0., 0., 0.025, (1_f64 - 0.025 * 0.025).sqrt()];
    let (ports, graph) = (world.ports(), world.graph_mut());
    let slot = graph.edit(&ports.bodies).enter(vec![Body {
        at,
        turn,
        ..Body::default()
    }]);
    graph.edit(&ports.pieces).set(slot, boat);
    let grown =
        |world: &Domain, [x, z]: [f64; 2]| world.sample(Location::new(x, 0., z)).height - DEEP;
    wait(&mut world, 600, Location::ZERO);
    let before = grown(&world, [-1.1, 0.]);
    assert!(before > 0.05, "{before} m before it");
    // What flies has come down there. So nothing comes to the snow in its lee, and nothing
    // goes from it.
    for x in 8..40 {
        let lee = grown(&world, [0.1 * f64::from(x), 0.]);
        assert!(lee.abs() < 0.02, "{lee} m {x} tenths behind it");
    }
    let beside = grown(&world, [-1.1, 4.]);
    assert!(beside.abs() < 0.02, "{beside} m beside it");
}

/// Dig a hole, and look at it or go away.
#[test]
fn a_hole_fills_alike_whoever_looks() {
    let run = |at: Location| {
        let mut world = Domain::new_empty(Winter(|_| 0.4));
        wind(&mut world, 25.);
        Drifts::join(&mut world);
        let brush = Brush {
            tool: Tool::Excavate,
            radius: 0.5,
            ..Brush::default()
        };
        for _ in 0..30 {
            world.brush(Location::new(3., 0., 1.), brush, 1. / 60.);
            world.step_empty(1. / 60., Location::ZERO);
        }
        let deep = [2.7, 3., 3.3].map(|x| height(&world, x));
        wait(&mut world, 40, at);
        let filled = [2.7, 3., 3.3].map(|x| height(&world, x));
        (0..3).map(|k| filled[k] - deep[k]).sum::<f64>() / 3.
    };
    let [near, far] = [run(Location::ZERO), run(Location::new(400., 0., 0.))];
    assert!(
        near > 0.02 && (near - far).abs() < 0.05 * near,
        "{near} m and {far} m"
    );
}

/// Trees far away sway in the wind and stir the snow under them. The wind looks after
/// what lies around a parked body first, and after the rest when something comes there.
#[test]
fn what_stirs_far_away_waits() {
    let mut world = Domain::new_empty(Winter(|_| 0.4));
    wind(&mut world, 20.);
    let drifts = Drifts::join(&mut world);
    let (ports, graph) = (world.ports(), world.graph_mut());
    let parked = |x: f64| {
        vec![Body {
            at: Location::new(x, 1., 4.),
            ..Body::default()
        }]
    };
    let slot = graph.edit(&ports.bodies).enter(parked(0.));
    let solid = Pieces::new([Piece::block([[-0.5; 3], [0.5; 3]])]);
    graph.edit(&ports.pieces).set(slot, solid);
    let brush = Brush {
        tool: Tool::Excavate,
        radius: 0.5,
        ..Brush::default()
    };
    for x in [2., 100., 110., 120.] {
        let at = Location::new(x, 0., 1.);
        for _ in 0..20 {
            world.brush(at, brush, 1. / 60.);
            world.step_empty(1. / 60., at);
        }
    }
    let ways = |world: &Domain| -> Vec<f64> {
        let loads = drifts.loads(world).into_iter();
        loads.map(|(tile, _)| tile[0] as f64 * 16. * CELL).collect()
    };
    wait(&mut world, 10, Location::ZERO);
    let near = ways(&world);
    assert!(!near.is_empty(), "nothing drifts at the body");
    assert!(near.iter().all(|&x| x < 80.), "drift at {near:?} m");
    world
        .graph_mut()
        .edit(&ports.bodies)
        .set(slot, parked(105.));
    wait(&mut world, 10, Location::ZERO);
    assert!(
        ways(&world).iter().any(|&x| x > 90.),
        "nothing drifts there"
    );
}

/// Distant fallen trees are bodies too. Once the camera shows where the player looks,
/// bodies far away wait until the player comes near.
#[test]
fn distant_bodies_wait_for_the_eye() {
    let mut world = Domain::new_empty(Winter(|_| 0.4));
    wind(&mut world, 20.);
    let drifts = Drifts::join(&mut world);
    let (ports, graph) = (world.ports(), world.graph_mut());
    let solid = Pieces::new([Piece::block([[-0.5; 3], [0.5; 3]])]);
    for x in [0., 120., 140.] {
        let slot = graph.edit(&ports.bodies).enter(vec![Body {
            at: Location::new(x, 1., 4.),
            ..Body::default()
        }]);
        graph.edit(&ports.pieces).set(slot, solid.clone());
    }
    drifts.show(&mut world, Location::ZERO);
    wait(&mut world, 10, Location::ZERO);
    let ways = |world: &Domain| -> Vec<f64> {
        drifts
            .loads(world)
            .into_iter()
            .map(|(tile, _)| tile[0] as f64 * 16. * CELL)
            .collect()
    };
    let near = ways(&world);
    assert!(!near.is_empty(), "nothing drifts at the eye");
    assert!(near.iter().all(|&x| x < 80.), "far body woke {near:?} m");
    drifts.show(&mut world, Location::new(125., 0., 4.));
    wait(&mut world, 10, Location::new(125., 0., 4.));
    assert!(
        ways(&world).iter().any(|&x| x > 100.),
        "far body never woke after eye arrived"
    );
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
