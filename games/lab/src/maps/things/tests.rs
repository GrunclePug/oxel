use super::{
    kinds::{GRANITE, Hold},
    sample::{POST, STONE},
    strewn::LEAST,
    *,
};
use crate::craft::{
    Card, Craft, Helm,
    bumps::{Bumps, Moves},
};
use oxel_bodies::Shape;
use oxel_ground::{
    Column, Controls, Guest,
    systems::params::{Order, Value},
};

const DT: f64 = 1. / 60.;

fn hard(_: [f64; 2]) -> Column {
    Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    }
}
/// A slope of one in five with bumps, of firm soil.
fn hill([x, z]: [f64; 2]) -> Column {
    Column {
        height: 0.2 * x + 0.03 * (2.1 * x).sin() * (1.7 * z).cos(),
        soil: [0.2, 0.5, 0.2, 0.],
        compaction: 0.8,
        ..Column::default()
    }
}
/// How far one is from where it was put, m.
fn gone(things: &Things, which: usize) -> f64 {
    away(things.place(which), things.seen().stood[which].at)
}
/// Something in the middle that may move, so that all around it have bodies.
fn somebody(world: &mut Domain, bodies: &Bodies, at: Location) {
    let solid = Solid::new(Shape::cuboid([0.1; 3]), 500.);
    bodies.add(world, solid, Pose::at(at));
}

#[test]
fn a_file_keeps_the_format() {
    for kind in [&*STONE, &*POST].into_iter().chain(kinds::all()) {
        check(kind);
    }
}
fn check(kind: &Kind) {
    let name = kind.name;
    let mesh = model::mesh(kind.glb).unwrap_or_else(|e| panic!("{name}: {e:#}"));
    let finish = model::finish(kind.glb).unwrap_or_else(|e| panic!("{name}: {e:#}"));
    let wide = finish.base[0].width();
    assert!((64..=1024).contains(&wide), "{name}: images of {wide}");
    let count: Vec<_> = mesh.levels.iter().map(|l| l.indices.len() / 3).collect();
    assert!(
        count.is_sorted_by(|a, b| a > b),
        "{name}: {count:?} triangles"
    );
    for corner in &mesh.corners {
        let long = glam::Vec3::from(corner.normal).length();
        assert!((long - 1.).abs() < 0.02, "{name}: a normal of {long}");
    }
    let body = kind.body();
    for hull in &body.hulls {
        assert!(
            hull.len() <= 32,
            "{name}: a hull with {} corners",
            hull.len()
        );
        let low = hull.iter().map(|p| p.y).fold(0., f64::min);
        assert!(
            low > -0.01 || kind.matter.hold != Hold::Loose,
            "{name}: a hull goes {low} m below the ground"
        );
    }
    // The hulls reach as far as what one sees, both ways.
    let seen = mesh.corners.iter().map(|c| f64::from(c.position[1]));
    let high = seen.fold(0., f64::max);
    assert!(
        (high - body.high).abs() < 0.06,
        "{name}: {high} m and {} m",
        body.high
    );
    if kind.matter.hold == Hold::Loose {
        assert!(
            body.high < 2.2 * body.wide,
            "{name} stands on its short side"
        );
    }
}
fn rule([x, z]: [f64; 2]) -> Option<Strewn> {
    // A road through the middle.
    (x.abs() > 5.).then_some(Strewn {
        stones: 4.,
        largest: if z > 0. { 3. } else { 0.8 },
    })
}
const FIELD: [[f64; 2]; 2] = [[-60., -60.], [60., 60.]];

#[test]
fn stones_lie_as_the_rule_says_and_none_in_another() {
    let all = strewn(&[&STONE], 5, FIELD, rule);
    // 4 on 100 m², a little less where they are in each other's way.
    let ares = 120. * 110. / 100.;
    let dense = all.len() as f64 / ares;
    assert!((2.6..5.6).contains(&dense), "{dense} on 100 m²");
    let size = |t: &Thing| t.kind.body().wide * t.scale;
    for (i, a) in all.iter().enumerate() {
        assert!(a.at[0].abs() > 5., "one on the road at {:?}", a.at);
        let share = a.sunk / (a.kind.body().high * a.scale);
        assert!((0.15..=0.6).contains(&share), "{share} below the ground");
        let largest = if a.at[1] > 1.6 {
            3.
        } else if a.at[1] < -1.6 {
            0.8
        } else {
            3.
        };
        let across = 2. * size(a);
        assert!(
            (LEAST * 0.99..largest * 1.01).contains(&across),
            "{across} m"
        );
        for b in &all[i + 1..] {
            let far = (a.at[0] - b.at[0]).hypot(a.at[1] - b.at[1]);
            assert!(far > size(a) + size(b), "{:?} and {:?}", a.at, b.at);
        }
    }
    // Many cobbles and few boulders.
    let over = |d: f64| all.iter().filter(|t| 2. * size(t) > d).count();
    assert!(over(0.6) * 2 < all.len() && over(1.) * 10 < all.len() && over(1.) > 3);
    // In heaps: the squares differ by more than chance would have it, which is 1.
    let mut squares = BTreeMap::<[i64; 2], f64>::new();
    for x in (-6..6).filter(|x| ![-1, 0].contains(x)) {
        squares.extend((-6..6).map(|z| ([x, z], 0.)));
    }
    for thing in &all {
        let square = thing.at.map(|v| (v / 10.).floor() as i64);
        squares.entry(square).and_modify(|n| *n += 1.);
    }
    let mean = squares.values().sum::<f64>() / squares.len() as f64;
    let spread = squares.values().map(|n| (n - mean).powi(2)).sum::<f64>() / squares.len() as f64;
    assert!(spread / mean > 1.4, "{spread} around {mean}");
}
#[test]
fn a_seed_gives_the_same_stones() {
    let show = |seed, field| format!("{:?}", strewn(&[&STONE], seed, field, rule));
    assert_eq!(show(5, FIELD), show(5, FIELD));
    assert_ne!(show(5, FIELD), show(6, FIELD));
}

/// It lies where it was put, asleep, on a slope with bumps. And when something wakes it, it
/// neither jumps out of the ground nor sinks.
#[test]
fn a_stone_stays_in_its_bed() {
    let mut world = Domain::new_box(hill, [[-12., -12.], [12., 12.]]);
    let bodies = Bodies::join(&mut world);
    let all: Vec<Thing> = [0.15, 0.35, 0.6]
        .into_iter()
        .zip([0.3, 1., 3.])
        .flat_map(|(share, size)| {
            [-6., 0., 6.].map(move |z| {
                Thing::new(&STONE, [4. * size - 6., z], z)
                    .scaled(size)
                    .sunk(share * 0.7 * size)
            })
        })
        .collect();
    let mut things = Things::lay(&world, &bodies, &all);
    // One small thing is near enough to all of them.
    let far = Order::Set("solid nearer than".into(), Value::Number(30.));
    assert!(far.obey(&mut things.rules).is_empty());
    somebody(&mut world, &bodies, Location::new(0., 0.4, -11.));
    let step = |things: &mut Things, world: &mut Domain, ticks: usize| {
        for _ in 0..ticks {
            things.gather(world);
            world.step_empty(DT, Location::ZERO);
            things.follow(world);
        }
    };
    step(&mut things, &mut world, 240);
    assert_eq!((things.count(), bodies.awake(&world)), (all.len(), 0));
    assert!(things.seen().moved.is_empty());
    for i in 0..all.len() {
        let slot = things.slot(i).unwrap();
        let body = bodies.state(&world, slot).unwrap();
        // A nudge of a centimetre a second.
        let push = [0., 0.01 / body.mobility[1][1], 0.];
        bodies.push(&mut world, slot, body.at, push);
    }
    step(&mut things, &mut world, 180);
    for (i, stone) in all.iter().enumerate() {
        let far = gone(&things, i);
        let way = things.place(i).relative_to(things.seen().stood[i].at);
        assert!(
            far < 0.03 * stone.scale.max(0.5),
            "stone {i} went {way:?} m"
        );
    }
    assert_eq!(bodies.awake(&world), 0);
}

/// The pickup, on its way along Z at 5 m/s, and what stands there.
fn drive(size: f64, sunk: f64, seconds: f64) -> ([f64; 2], f64, f64) {
    let mut world = Domain::new_with_pickup(hard);
    let bodies = Bodies::join(&mut world);
    let rock = Thing::new(&STONE, [0., 12.], 0.3).scaled(size).sunk(sunk);
    let mut things = Things::lay(&world, &bodies, &[rock]);
    let mut fastest: f64 = 0.;
    for _ in 0..(seconds / DT) as usize {
        let speed = world.pose().velocity[2];
        fastest = fastest.max(speed);
        let controls = Controls {
            throttle: ((5. - speed) * 0.6).clamp(0., 1.),
            ..Controls::default()
        };
        things.gather(&mut world);
        world.step_among(DT, controls, None, &mut []);
        things.follow(&mut world);
    }
    let [x, _, z] = world.pose().position.relative_to(Location::ZERO);
    ([x, z], fastest, gone(&things, 0))
}
#[test]
fn a_boulder_stops_the_pickup() {
    let ([_, z], fastest, far) = drive(3., 0.6, 8.);
    assert!(fastest > 4., "it only did {fastest} m/s");
    // Its bumper is 2.1 m ahead of its middle, and the rock 1.5 m before its own.
    assert!((7. ..9.6).contains(&z), "the pickup is at {z}");
    assert!(far < 0.5, "a rock of 15 t went {far} m");
}
#[test]
fn a_cobble_is_pushed_away() {
    // In the way of the left wheels.
    let mut world = Domain::new_with_pickup(hard);
    let bodies = Bodies::join(&mut world);
    let cobble = Thing::new(&STONE, [0.84, 9.], 0.3).scaled(0.35).sunk(0.06);
    let mut things = Things::lay(&world, &bodies, &[cobble]);
    let ahead = Controls {
        throttle: 0.6,
        ..Controls::default()
    };
    for _ in 0..360 {
        things.gather(&mut world);
        world.step_among(DT, ahead, None, &mut []);
        things.follow(&mut world);
    }
    let z = world.pose().position.relative_to(Location::ZERO)[2];
    let far = gone(&things, 0);
    assert!(
        z > 12. && far > 0.05,
        "the pickup is at {z}, the cobble went {far} m"
    );
    assert_eq!(things.seen().moved.len(), 1);
}

/// They walk up a low one, and onto it.
#[test]
fn a_person_stands_on_a_boulder() {
    let mut world = Domain::new_box(hard, [[-6., -8.], [6., 8.]]);
    let bodies = Bodies::join(&mut world);
    let rock = Thing::new(&STONE, [0., 0.], 0.).scaled(3.).sunk(1.62);
    let mut things = Things::lay(&world, &bodies, &[rock]);
    let card = Card::find("person").unwrap();
    let mut crafts: Vec<(&'static Card, Box<dyn Craft>)> = vec![(card, (card.build)())];
    crafts[0]
        .1
        .place(&mut world, Location::new(0., 0., -4.), 0.);
    let mut bumps = Bumps::default();
    let at = |crafts: &mut Vec<(&'static Card, Box<dyn Craft>)>| {
        let Moves::Itself(who) = crafts[0].1.moves() else {
            unreachable!()
        };
        who.at().relative_to(Location::ZERO)
    };
    for _ in 0..480 {
        let controls = Controls {
            throttle: f64::from(u8::from(at(&mut crafts)[2] < -0.2)),
            ..Controls::default()
        };
        let helm = Helm {
            controls,
            ..Helm::default()
        };
        crafts[0].1.steer(Some(&helm), DT);
        bumps.meet(&mut world, &mut crafts);
        let mut met = bumps.guests(&mut crafts);
        let focus = met[0].at();
        let mut guests: Vec<&mut (dyn Guest + Send)> = met.iter_mut().map(|m| m as _).collect();
        things.gather(&mut world);
        world.step_among(DT, Controls::default(), Some(focus), &mut guests);
        things.follow(&mut world);
    }
    let [x, y, z] = at(&mut crafts);
    // Its top is 2.1 m high, and 1.62 m of that are below the ground.
    assert!(x.abs() < 0.5 && z.abs() < 0.8, "they stand at {x} {z}");
    assert!((0.36..0.56).contains(&y), "their soles are at {y}");
}

/// What a tick takes with so many stones around the pickup, ms: all systems that look at
/// bodies, and the look for those that need one. The others do not know of stones, and
/// whatever else the machine does would hide them.
fn tick(count: usize) -> f64 {
    const LOOK: [&str; 5] = ["bodies", "thrown", "trees", "drift", "guests"];
    let mut world = Domain::new_with_pickup(hill);
    let bodies = Bodies::join(&mut world);
    let mut all = strewn(&[&STONE], 3, [[-190., -190.], [190., 190.]], |[x, z]| {
        (x.hypot(z) > 6.).then_some(Strewn {
            stones: 4.,
            largest: 2.5,
        })
    });
    assert!(all.len() >= 4000, "{} stones", all.len());
    all.truncate(count);
    let mut things = Things::lay(&world, &bodies, &all);
    let mut took = vec![vec![]; LOOK.len() + 2];
    for tick in 0..240 {
        let begin = std::time::Instant::now();
        things.gather(&mut world);
        let before = begin.elapsed().as_secs_f64() * 1e6;
        world.step_among(DT, Controls::default(), None, &mut []);
        let begin = std::time::Instant::now();
        things.follow(&mut world);
        let after = begin.elapsed().as_secs_f64() * 1e6;
        if tick < 120 {
            continue;
        }
        let systems = world.graph().systems();
        let of = |name: &str| {
            systems
                .iter()
                .find(|s| s.name == name)
                .map_or(0., |s| s.last_us)
        };
        let now = LOOK.iter().map(|name| of(name)).chain([before, after]);
        took.iter_mut().zip(now).for_each(|(all, us)| all.push(us));
    }
    let middle = |mut all: Vec<f64>| {
        all.sort_by(f64::total_cmp);
        all[all.len() / 2]
    };
    let took: Vec<f64> = took.into_iter().map(middle).collect();
    println!(
        "{count} stones, {} bodies: {LOOK:?}, before and after {took:.1?} us",
        things.count()
    );
    1e-3 * took.iter().sum::<f64>()
}
#[test]
fn thousands_of_stones_cost_next_to_nothing() {
    // Turn by turn, so that whatever else the machine does meets both.
    let rounds: Vec<_> = (0..3).map(|_| [0, 500, 4000].map(tick)).collect();
    println!("0, 500 and 4000 stones: {rounds:.4?} ms");
    for k in [1, 2] {
        let mut more: Vec<f64> = rounds.iter().map(|all| all[k] - all[0]).collect();
        more.sort_by(f64::total_cmp);
        assert!(more[1] < 0.05, "they take {:.4} ms", more[1]);
    }
}
#[test]
fn granite_weighs_what_it_should() {
    let cut = Cut {
        up: DVec3::Y,
        deep: 0.2,
    };
    let solid = STONE.solid(1., Hold::Loose, cut);
    // An ellipsoid with half axes of 0.5, 0.35 and 0.5 m, and its hull with 7 sides.
    let whole = GRANITE.density * TAU * 2. / 3. * 0.5 * 0.35 * 0.5;
    let share = solid.mass() / whole;
    assert!((0.6..1.02).contains(&share), "{share} of {whole} kg");
}

/// Bodies come before whatever drives gets there and go when it has left, and a quay does
/// not give way.
#[test]
fn only_what_is_near_has_a_body() {
    let mut world = Domain::new_with_pickup(hard);
    let bodies = Bodies::join(&mut world);
    let all: Vec<Thing> = (0..60)
        .map(|k| {
            Thing::new(&STONE, [3., 5. * f64::from(k)], 0.)
                .scaled(0.5)
                .sunk(0.1)
        })
        .collect();
    let mut things = Things::lay(&world, &bodies, &all);
    for place in [0., 100., 250.] {
        world.relocate(Location::new(0., 0., place), 0.);
        for _ in 0..30 {
            things.gather(&mut world);
            world.step_among(DT, Controls::default(), None, &mut []);
            things.follow(&mut world);
        }
        for i in 0..all.len() {
            let far = (5. * i as f64 - place).hypot(3.);
            let there = things.slot(i).is_some();
            assert!(there || far > 6.3, "none {far} m from {place}");
            assert!(!there || far < 12., "one {far} m from {place}");
        }
    }
    assert!(things.seen().moved.is_empty());
}
