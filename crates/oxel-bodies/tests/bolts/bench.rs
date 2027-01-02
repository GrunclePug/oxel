//! The benches in a world, with an engine for the loose bodies: they rest for
//! nothing, what comes off lies about, and it goes on again.
use glam::DVec3 as V;
use oxel_bodies::Bodies;
use oxel_bodies::bolts::{Exhibit, Hands, Piece, Works, scene::Thing};
use oxel_ground::{Column, Domain, Location, systems::TICK};
use oxel_systems::Field;
use oxel_systems::params::{Board, Order, Value};

/// A game steps its world on a thread of its own.
const _: () = {
    const fn moves<T: Send>() {}
    moves::<Works>();
};

struct Shop {
    world: Domain,
    works: Works,
    nuts: usize,
    gravity: f64,
    last: Vec<Piece>,
}
impl Shop {
    fn new(kind: Exhibit) -> Self {
        Self::on(kind, 9.81)
    }
    fn on(kind: Exhibit, gravity: f64) -> Self {
        let mut world = Domain::new_box(|_: [f64; 2]| Column::default(), [[-3.; 2], [3.; 2]]);
        pulls(&mut world, gravity);
        let bodies = Bodies::join(&mut world);
        let works = Works::new(&mut world, &bodies, kind, Location::ZERO, 0.3);
        let nuts = kind.bolts();
        Self {
            world,
            works,
            nuts,
            gravity,
            last: vec![],
        }
    }
    /// What counts for one tick is done at once, the rest for this long.
    fn go(&mut self, hands: Hands, seconds: f64) {
        self.works.hands(&mut self.world, hands);
        if hands.put {
            // It may come from far away.
            self.last.clear();
        }
        let on = Hands {
            next: 0,
            tool: 0,
            put: false,
            ..hands
        };
        for _ in 0..(seconds / TICK) as usize {
            self.world.step_empty(TICK, Location::ZERO);
            // A nut is always drawn once, on its bolt or wherever it fell.
            let now = self.works.pieces(&self.world);
            let nuts = now.iter().filter(|p| is_nut(p.shape));
            assert_eq!(nuts.count(), self.nuts);
            // What has the same shape at the same place of the list is the same
            // thing. From one bolt to the next are 73 mm, and nothing goes that
            // far to the side in a tick. What falls from the top lands with
            // 4 m/s on Earth, and scales with the square root of gravity.
            let scale = (self.gravity.max(9.81) / 9.81).sqrt();
            for (a, b) in self.last.iter().zip(&now) {
                let went = V::from_array(b.at.relative_to(a.at));
                let went = went.with_y(0.8 * went.y).length();
                let same = a.shape == b.shape && (is_nut(a.shape) || a.shape % EACH < 5);
                assert!(
                    !same || went < 0.065 * scale,
                    "shape {} went {went} m",
                    a.shape
                );
            }
            self.last = now;
            self.works.hands(&mut self.world, on);
        }
    }
    fn steps(&self) -> usize {
        self.works.bench(&self.world).on.all.all.work.steps
    }
}
fn pulls(world: &mut Domain, gravity: f64) {
    let port = world.ports().gravity;
    *world.graph_mut().edit(&port) = Field::new(move |_, _, _| [0., -gravity, 0.]);
}
/// Shapes of one bench.
const EACH: usize = 15;
fn is_nut(shape: usize) -> bool {
    (5..9).contains(&(shape % EACH))
}
const IDLE: Hands = Hands {
    there: true,
    turn: 0.,
    hard: false,
    lean: [0.; 2],
    pull: false,
    next: 0,
    tool: 0,
    put: false,
};

#[test]
fn two_benches_end_alike() {
    let run = || {
        let mut shop = Shop::new(Exhibit::Wheel);
        shop.go(
            Hands {
                turn: 1.,
                hard: true,
                ..IDLE
            },
            3.,
        );
        shop.go(
            Hands {
                tool: 1,
                next: 2,
                turn: 1.,
                ..IDLE
            },
            1.,
        );
        let bench = shop.works.bench(&shop.world);
        bench
            .on
            .all
            .tensions()
            .into_iter()
            .map(f64::to_bits)
            .collect::<Vec<_>>()
    };
    assert_eq!(run(), run());
}

#[test]
fn a_driver_from_the_rack_has_the_selected_hammer() {
    let mut shop = Shop::new(Exhibit::Flange);
    let mut board = Board::default();
    board.read(&mut shop.works);
    let hammer = board
        .rows
        .iter()
        .find(|row| row.path.ends_with("hammer inertia"))
        .unwrap();
    let order = Order::Set(hammer.path.clone(), Value::Number(240e-6));
    assert!(order.obey(&mut shop.works).is_empty());
    shop.go(
        Hands {
            tool: 2,
            turn: 1.,
            ..IDLE
        },
        1.5,
    );
    let bench = shop.works.bench(&shop.world);
    let held = bench.on.all.tool().expect("in hand");
    let oxel_bodies::bolts::Tool::Driver(driver) = held.tool else {
        panic!("selected the impact driver");
    };
    assert!((driver.hammer - 240e-6).abs() < 1e-12, "{}", driver.hammer);
    let oxel_bodies::bolts::part::Mass::Own(_, inertia) =
        bench.on.all.all.parts[held.hammer.unwrap()].mass
    else {
        panic!("a moving hammer");
    };
    assert_eq!(driver.hammer, inertia.y);
    drop(bench);
    // Once engaged, the same controls must still reach the moving parts.
    for (name, value) in [
        ("hammer inertia", 180e-6),
        ("anvil inertia", 37e-6),
        ("anvil stiffness", 8800.),
        ("cam jump torque", 4.5),
    ] {
        let row = board.rows.iter().find(|r| r.path.ends_with(name)).unwrap();
        assert!(
            Order::Set(row.path.clone(), Value::Number(value))
                .obey(&mut shop.works)
                .is_empty()
        );
    }
    shop.works
        .hands(&mut shop.world, Hands { turn: 1., ..IDLE });
    let bench = shop.works.bench(&shop.world);
    let held = bench.on.all.tool().expect("still in hand");
    let set = &bench.on.all.all;
    for (part, target) in [(held.hammer.unwrap(), 180e-6), (held.part, 37e-6)] {
        let oxel_bodies::bolts::part::Mass::Own(_, inertia) = set.parts[part].mass else {
            unreachable!()
        };
        assert!(
            (inertia.y - target).abs() < 1e-12,
            "inertia {} vs {target}",
            inertia.y
        );
    }
    let dog = set
        .links
        .iter()
        .find_map(|l| match &l.law {
            oxel_bodies::bolts::law::Law::Dogs(dogs) => Some(dogs),
            _ => None,
        })
        .unwrap();
    assert_eq!((dog.stiff, dog.jumps), (8800., 4.5));
}

/// An untouched bolt can have preload. No driver torque is applied
/// until the socket actually meets it.
#[test]
fn selecting_an_impact_driver_applies_no_torque() {
    for kind in [Exhibit::Wheel, Exhibit::Flange] {
        let mut shop = Shop::new(kind);
        shop.go(
            Hands {
                tool: 2,
                turn: 1.,
                ..IDLE
            },
            3.,
        );
        shop.go(Hands { tool: -1, ..IDLE }, 0.5);
        shop.go(Hands { tool: 1, ..IDLE }, 0.15);
        let bench = shop.works.bench(&shop.world);
        let all = &bench.on.all;
        assert!(all.tension(0) > 1e3);
        assert_eq!(all.torque(), 0.);
        let gauges = bench.gauges();
        assert_eq!(gauges[1].1, "0 N m");
        if let Some(bed) = all.gasket() {
            assert_eq!(
                gauges[2],
                ("Min stress", format!("{:.1} MPa", bed.weakest() * 1e-6))
            );
        }
    }
}

/// Clearing the last thread may change which contacts are possible, but
/// cannot add a sideways velocity or discard spin.
#[test]
fn a_nut_leaves_the_tool_with_its_own_velocity() {
    use oxel_bodies::bolts::part::{first, last, speed_at};
    for kind in [Exhibit::Flange, Exhibit::Wheel] {
        let mut world = Domain::new_box(|_: [f64; 2]| Column::default(), [[-3.; 2], [3.; 2]]);
        let bodies = Bodies::join(&mut world);
        let mut works = Works::new(&mut world, &bodies, kind, Location::ZERO, 0.3);
        let off = Hands { turn: -1., ..IDLE };
        works.hands(&mut world, Hands { tool: 2, ..off });
        let mut released = false;
        for _ in 0..600 {
            world.step_empty(TICK, Location::ZERO);
            let carry = works.body(&world).unwrap();
            let leaves = {
                let bench = works.bench(&world);
                let on = &bench.on;
                on.all.loose.iter().find(|l| l.nut.is_some()).map(|loose| {
                    let n = loose.part;
                    let (place, axes) = (on.place(&carry, n.at, n.turn), on.base(&carry).1);
                    let arm = V::from_array(place.0.relative_to(carry.at));
                    let v = speed_at(&carry.twist, arm) + axes * n.speed();
                    let spin = last(&carry.twist) + axes * n.spin();
                    (place.0, v, spin)
                })
            };
            works.hands(&mut world, off);
            if let Some((at, speed, spin)) = leaves {
                let nut = bodies
                    .slots(&world)
                    .into_iter()
                    .filter_map(|k| bodies.state(&world, k))
                    .find(|b| V::from_array(b.at.relative_to(at)).length() < 1e-6)
                    .expect("same centre of mass");
                assert!(
                    (first(&nut.twist) - speed).length() < 1e-6,
                    "{:?} -> {:?}",
                    speed,
                    first(&nut.twist)
                );
                assert!(
                    (last(&nut.twist) - spin).length() < 1e-6,
                    "{:?} -> {:?}",
                    spin,
                    last(&nut.twist)
                );
                released = true;
                break;
            }
        }
        assert!(released);
    }
}

/// The tool is a body all the way. It comes from outside, goes round the pipe,
/// and never lies in anything that stands there.
#[test]
fn a_tool_comes_from_outside() {
    let kind = Exhibit::Flange;
    let pipe = Exhibit::lap().pipe;
    for tool in 0..3 {
        let mut shop = Shop::new(kind);
        shop.go(IDLE, 1.);
        shop.go(Hands { tool, ..IDLE }, 0.);
        let thing = Thing::Tool(tool as u8 + 1).shape(kind);
        for next in [1, 3, 4] {
            shop.go(Hands { next, ..IDLE }, 0.);
            for _ in 0..150 {
                shop.go(Hands { turn: 1., ..IDLE }, TICK);
                let pieces = shop.works.pieces(&shop.world);
                let own = pieces.iter().find(|p| p.shape == thing).unwrap();
                let at = own.at.relative_to(Location::ZERO);
                let far = at[0].hypot(at[2]);
                assert!(
                    at[1] < 0.8 || far > pipe,
                    "tool {tool} is {far} m from the axis"
                );
            }
            let bench = shop.works.bench(&shop.world);
            assert!(
                bench.on.all.nuts[bench.nut].turned < -0.05,
                "tool {tool} turns it"
            );
        }
        // Steps that end without a balance stall the game.
        let work = shop.works.bench(&shop.world).on.all.all.work;
        assert!(work.open < 5, "tool {tool}: {work:?}");
    }
}

/// A player may turn everything to both of its ends in the middle of work.
fn turn_every_parameter(kind: Exhibit, tool: i32) {
    let mut shop = Shop::new(kind);
    let mut board = Board::default();
    board.read(&mut shop.works);
    assert!(board.rows.len() > 10 && board.astray().next().is_none());
    shop.go(Hands { tool, ..IDLE }, 0.5);
    for row in &board.rows {
        let ends = row.spec.range.map(Value::Number);
        let orders = ends.map(|end| Order::Set(row.path.clone(), end));
        let back = Order::Reset(row.path.clone());
        for order in orders.into_iter().chain([back]) {
            assert!(order.obey(&mut shop.works).is_empty(), "{order:?}");
            for turn in [1., -1.] {
                shop.go(Hands { turn, ..IDLE }, 0.2);
            }
            let bench = shop.works.bench(&shop.world);
            let all = &bench.on.all;
            let whole =
                |p: &oxel_bodies::bolts::part::Part| p.at.is_finite() && p.at.length() < 1.5;
            assert!(all.all.parts.iter().all(whole), "after {order:?}");
        }
    }
}
#[test]
fn no_parameter_breaks_the_flange() {
    turn_every_parameter(Exhibit::Flange, 0);
}
#[test]
fn no_parameter_breaks_the_wheel() {
    turn_every_parameter(Exhibit::Wheel, 2);
}

/// On the moon the lower flange takes the time of the moon to come down, and a
/// bench that sleeps hears of another gravity.
#[test]
fn the_flange_falls_as_the_place_pulls() {
    let kind = Exhibit::Flange;
    let falls = |gravity: f64| {
        let mut shop = Shop::on(kind, gravity);
        shop.go(IDLE, 1.);
        let rests = shop.steps();
        shop.go(IDLE, 0.5);
        assert_eq!(shop.steps(), rests);
        pulls(&mut shop.world, 1.1 * gravity);
        shop.go(IDLE, 0.1);
        assert!(shop.steps() > rests, "it wakes up");
        pulls(&mut shop.world, gravity);

        // Each nut until it is off. The last one lets the flange go, which takes
        // some time from 5 to 30 cm below its lip.
        let off = Hands { turn: -1., ..IDLE };
        let mut time = 0.;
        for nut in 0..8 {
            let [tool, next] = if nut == 0 { [2, 0] } else { [0, 1] };
            shop.go(Hands { tool, next, ..off }, 0.);
            let mut ticks = 0;
            loop {
                shop.go(off, TICK);
                ticks += 1;
                let all = &shop.works.bench(&shop.world).on.all;
                time += if (0.05..0.3).contains(&all.sunk()) {
                    TICK
                } else {
                    0.
                };
                if all.nuts[nut].gone && (nut < 7 || all.sunk() > 0.3) {
                    break;
                }
                assert!(ticks < 900, "nut {nut} at {gravity} m/s^2 after 15 s");
            }
            println!(
                "nut {nut} at {gravity} m/s^2: {:.1} s",
                f64::from(ticks) * TICK
            );
        }
        time
    };
    let way = 0.3f64.sqrt() - 0.05f64.sqrt();
    for gravity in [9.81, 1.62] {
        let (time, law) = (falls(gravity), (2. / gravity).sqrt() * way);
        // It rubs along the pipe, and a tick is 17 ms.
        assert!(
            time > 0.8 * law && time < 1.4 * law + 0.02,
            "{time} s, {law} s"
        );
    }
}
