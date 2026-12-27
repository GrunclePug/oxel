use super::{
    kinds::{GRANITE, Hold},
    sample::{POST, STONE},
    strewn::LEAST,
    *,
};
use oxel_bodies::Shape;
use oxel_ground::{
    Column, Controls,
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
    assert!(
        mesh.ball.1 > 0. && !mesh.indices.is_empty(),
        "{name}: empty mesh"
    );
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

#[test]
fn settings_off_allocates_and_runs_nothing() {
    let mut world = Domain::new_with_pickup(hard);
    let bodies = Bodies::join(&mut world);
    let all = [
        Thing::new(&kinds::ACCESSIBLE_SIGN, [0., 5.], 0.),
        Thing::new(&kinds::FENCE, [0., 8.], 0.),
        Thing::new(&STONE, [2., 5.], 0.),
    ];
    let mut things = Things::lay_with(&world, &bodies, &all, Settings::OFF);
    assert!(things.seen().stood.is_empty());
    assert_eq!(things.count(), 0);
    for _ in 0..30 {
        things.gather(&mut world);
        world.step_among(DT, Controls::default(), None, &mut []);
        things.follow(&mut world);
    }
    assert_eq!(things.count(), 0);
    assert!(things.seen().moved.is_empty() && things.seen().apart.is_empty());
}

#[test]
fn non_breakable_settings_spawn_zero_rods() {
    let mut world = Domain::new_with_pickup(verge);
    let bodies = Bodies::join(&mut world);
    let all = [
        Thing::new(&kinds::ACCESSIBLE_SIGN, [0., 5.], 0.),
        Thing::new(&kinds::FENCE, [0., 8.], 0.),
    ];
    let settings = Settings {
        enabled: true,
        breakable: false,
    };
    let mut things = Things::lay_with(&world, &bodies, &all, settings);
    for _ in 0..30 {
        things.gather(&mut world);
        world.step_among(DT, Controls::default(), None, &mut []);
        things.follow(&mut world);
    }
    assert_eq!(things.count(), 2);
    assert_eq!(bodies.rods(&world).count(), 0);
    assert!(things.seen().apart.is_empty());
}

/// Firm soil with a little sand on it, as beside a road.
fn verge(_: [f64; 2]) -> Column {
    Column {
        soil: [0.2, 0.5, 0.2, 0.],
        compaction: 0.8,
        ..Column::default()
    }
}
/// The pickup on its way along Z, and what it meets there.
struct Ride {
    world: Domain,
    things: Things,
    /// Seconds in a tick.
    dt: f64,
}
impl Ride {
    fn new(all: &[Thing]) -> Self {
        let mut world = Domain::new_with_pickup(verge);
        let bodies = Bodies::join(&mut world);
        let things = Things::lay(&world, &bodies, all);
        Self {
            world,
            things,
            dt: DT,
        }
    }
    fn tick(&mut self, controls: Controls) {
        self.things.gather(&mut self.world);
        self.world.step_among(self.dt, controls, None, &mut []);
        self.things.follow(&mut self.world);
    }
    /// Keep a speed in m/s for one tick, holding the line along X = 0.
    fn at(&mut self, speed: f64) {
        let pose = self.world.pose();
        let x = pose.position.relative_to(Location::ZERO)[0];
        let [vx, _, vz] = pose.velocity;
        let steer = (-x * 0.15 - vx * 0.1).clamp(-0.25, 0.25);
        self.tick(Controls {
            throttle: ((speed - vz) * 0.8).clamp(0., 1.),
            steer,
            ..Controls::default()
        });
    }
    fn z(&self) -> f64 {
        self.world.pose().position.relative_to(Location::ZERO)[2]
    }
    /// How far the lowest part of a rod of a thing leans, rad.
    fn leans(&self, which: u32, member: u8) -> f64 {
        let seen = self.things.seen();
        (seen.apart.iter())
            .filter(|p| (p.which, p.member) == (which, member))
            .map(|p| (p.turn * DVec3::Y).y.clamp(-1., 1.).acos())
            .fold(0., f64::max)
    }
}
/// It folds or falls, its plate stays with it or lies there, and the pickup drives on.
#[test]
fn a_pickup_at_10_m_s_folds_a_sign() {
    const FAR: f64 = 45.;
    let mut ride = Ride::new(&[Thing::new(&kinds::ACCESSIBLE_SIGN, [0.3, FAR], 0.)]);
    let mut met = 0.;
    for _ in 0..(12. / DT) as usize {
        ride.at(10.);
        if ride.things.seen().apart.is_empty() {
            met = ride.world.pose().velocity[2];
        }
        if ride.z() > FAR + 8. {
            break;
        }
    }
    let (z, speed) = (ride.z(), ride.world.pose().velocity[2]);
    let seen = ride.things.seen();
    let post = seen.apart.iter().filter(|p| p.member == 0).count();
    let leans = ride.leans(0, 0);
    println!(
        "met it at {met:.1} m/s, went on at {speed:.1}, {post} parts of the post, {leans:.2} rad"
    );
    assert!((9. ..11.).contains(&met), "it came at {met} m/s");
    assert!(z > FAR + 8. && speed > 7., "at {z} m with {speed} m/s");
    assert!(post >= 2, "{post} parts of the post");
    assert!(leans > 0.8, "it leans by {leans} rad");
    let plates = seen.apart.iter().filter(|p| p.member == 1).count();
    assert_eq!(plates, 1);
}
/// Who rolls against it at the pace of a snail and brakes there does it no harm.
#[test]
fn a_slow_touch_leaves_a_sign_standing() {
    const FAR: f64 = 6.;
    let mut ride = Ride::new(&[Thing::new(&kinds::ACCESSIBLE_SIGN, [0.3, FAR], 0.)]);
    let mut met = None;
    for tick in 0..(30. / DT) as usize {
        let touched = !ride.things.seen().apart.is_empty();
        if touched && met.is_none() {
            met = Some((tick, ride.world.pose().velocity[2]));
        }
        if touched {
            ride.tick(Controls {
                brake: true,
                ..Controls::default()
            });
        } else {
            ride.at(0.3);
        }
        if met.is_some_and(|(first, _)| tick > first + 180) {
            break;
        }
    }
    let (_, speed) = met.expect("it got there");
    let leans = ride.leans(0, 0);
    println!("touched it at {speed:.2} m/s, it leans by {leans:.3} rad");
    assert!((0.2..0.4).contains(&speed), "it came at {speed} m/s");
    let seen = ride.things.seen();
    assert_eq!(seen.apart.len(), 2, "the post is whole");
    assert!(leans < 0.05, "it leans by {leans} rad");
}
/// Both at 20 km/h and 80 km/h the sign folds or breaks and the pickup drives over it.
#[test]
fn a_pickup_at_20_and_80_km_h_hits_a_sign() {
    for (target, far) in [(20. / 3.6, 20.), (80. / 3.6, 120.)] {
        let mut ride = Ride::new(&[Thing::new(&kinds::ACCESSIBLE_SIGN, [0.3, far], 0.)]);
        let mut met = 0.;
        let mut high_plate = 0_f64;
        for _ in 0..(20. / DT) as usize {
            ride.at(target);
            let seen = ride.things.seen();
            if seen.apart.is_empty() {
                met = ride.world.pose().velocity[2];
            }
            for p in seen.apart.iter().filter(|p| p.member == 1) {
                high_plate = high_plate.max(p.at.relative_to(Location::ZERO)[1]);
            }
            if ride.z() > far + 10. {
                break;
            }
        }
        let (z, speed) = (ride.z(), ride.world.pose().velocity[2]);
        let post = ride
            .things
            .seen()
            .apart
            .iter()
            .filter(|p| p.member == 0)
            .count();
        let leans = ride.leans(0, 0);
        assert!(
            (met - target).abs() < 2.5,
            "target {target:.1} m/s, met at {met:.1}"
        );
        assert!(
            z > far + 10. && speed > 0.5 * target,
            "{z} m at {speed} m/s"
        );
        assert!(
            post >= 2 && leans > 0.8,
            "target={target:.1} met={met:.1} z={z:.1} x={:.2} speed={speed:.1}: {post} parts, lean {leans:.2} rad, apart={}",
            ride.world.pose().position.relative_to(Location::ZERO)[0],
            ride.things.seen().apart.len()
        );
        if target < 10. {
            assert!(
                high_plate < 3.0,
                "at 20 km/h the plate catapulted to {high_plate:.2} m"
            );
        }
    }
}
/// A thick pine mooring pile resists a gentle nudge and breaks or tilts under a hard hit.
#[test]
fn a_mooring_post_yields_under_a_hard_hit() {
    const FAR: f64 = 45.;
    let mut ride = Ride::new(&[Thing::new(&kinds::MOORING_POST, [0.3, FAR], 0.)]);
    for _ in 0..(12. / DT) as usize {
        ride.at(12.);
        if ride.z() > FAR + 6. {
            break;
        }
    }
    let seen = ride.things.seen();
    let leans = ride.leans(0, 0);
    assert!(
        !seen.apart.is_empty() && (seen.apart.len() >= 2 || leans > 0.4),
        "{} parts, lean {leans:.2} rad",
        seen.apart.len()
    );
}
/// The bay that it goes through breaks, and none beyond the next ones feels it, at 60 Hz and 144 Hz.
#[test]
fn a_pickup_breaks_one_bay_of_a_fence() {
    const FAR: f64 = 45.;
    for dt in [DT, 1. / 144.] {
        let bays: Vec<Thing> = (0..5)
            .map(|k| Thing::new(&kinds::FENCE, [2.4 * (f64::from(k) - 2.), FAR], 0.))
            .collect();
        let mut ride = Ride::new(&bays);
        ride.dt = dt;
        let mut slowest = f64::INFINITY;
        for _ in 0..(14. / dt) as usize {
            ride.at(10.);
            if ride.z() > FAR {
                slowest = slowest.min(ride.world.pose().velocity[2]);
            }
            if ride.z() > FAR + 10. {
                break;
            }
        }
        let seen = ride.things.seen();
        let broke = |which: u32| {
            let own = seen.apart.iter().filter(|p| p.which == which);
            own.filter(|p| p.rod.torn != [false; 2]).count()
        };
        assert!(
            ride.z() > FAR + 10. && slowest > 5.,
            "dt={dt}: {slowest} m/s"
        );
        assert!(broke(2) >= 4, "dt={dt}: {} parts broke", broke(2));
        for which in [0, 4] {
            let max_m = seen
                .apart
                .iter()
                .filter(|p| p.which == which)
                .map(|p| {
                    let stood = &seen.stood[which as usize];
                    away(p.at, stood.at) + stood.reach() * p.turn.angle_between(stood.turn)
                })
                .fold(0.0_f64, f64::max);
            assert!(
                seen.apart.iter().all(|p| p.which != which),
                "dt={dt}: bay {which} moved (max_move={max_m:.3} m, torn={:?})",
                [0, 1, 2, 3, 4].map(broke)
            );
        }
    }
}
/// Bodies or not, what nobody touches stays where it is. And they go when nobody is near.
#[test]
fn signs_and_fences_stand_still() {
    let all = [
        Thing::new(&kinds::ACCESSIBLE_SIGN, [2.5, 0.], 0.4),
        Thing::new(&kinds::SLIP_SIGN, [-2.5, 0.], 2.),
        Thing::new(&kinds::FENCE, [-1.2, 5.], 0.),
        Thing::new(&kinds::FENCE, [1.2, 5.], 0.),
    ];
    let mut ride = Ride::new(&all);
    for _ in 0..600 {
        ride.tick(Controls {
            brake: true,
            ..Controls::default()
        });
    }
    // Two rods in a sign and ten in a bay.
    assert_eq!(ride.things.count(), 24);
    assert!(ride.things.seen().apart.is_empty(), "something moved");
    ride.world.relocate(Location::new(0., 0., 200.), 0.);
    for _ in 0..60 {
        ride.tick(Controls::default());
    }
    assert_eq!(ride.things.count(), 0);
}
