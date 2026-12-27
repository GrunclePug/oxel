//! Poles and posts in the ground, and what is left of them.
use oxel_bodies::{Bodies, Foot, Joint, Pose, Rod, Section, Shape, Solid, Stuff};
use oxel_ground::{
    Column, Controls, Domain, Location,
    systems::{Slot, TICK},
};
use oxel_systems::math::*;

fn road(soil: [f64; 4]) -> impl Fn([f64; 2]) -> Column + Send + Sync + 'static {
    move |_| Column {
        soil,
        hardness: 1.,
        joints: 0.,
        compaction: 0.6,
        ..Column::default()
    }
}
const PLACE: [[f64; 2]; 2] = [[-4.; 2], [4.; 2]];
/// A marker as beside the strips: 44 mm of round pine, 1.6 m of it above the ground.
fn pole(stuff: Stuff) -> Rod {
    Rod::new(stuff, Section::round(0.022), 2.1)
}
fn run(world: &mut Domain, seconds: f64, dt: f64) {
    (0..(seconds / dt).round() as usize).for_each(|_| {
        world.step_empty(dt, Location::ZERO);
    });
}
/// How far a rod leans, rad.
fn lean(world: &Domain, bodies: &Bodies, one: Slot) -> f64 {
    let turn = bodies.pose(world, one).expect("the rod is there").turn;
    rotate(turn, Y)[1].clamp(-1., 1.).acos()
}
/// The length of all parts, m.
fn whole(world: &Domain, bodies: &Bodies) -> f64 {
    bodies.rods(world).map(|(_, rod)| rod.length()).sum()
}

/// It stands for good, on rock and in sand, and costs nothing.
#[test]
fn a_pole_stands_and_sleeps() {
    for soil in [[0.; 4], [0., 1., 0., 0.], [0., 0., 0., 1.]] {
        for dt in [1. / 15., TICK, 1. / 240.] {
            let mut world = Domain::new_box(road(soil), PLACE);
            let bodies = Bodies::join(&mut world);
            let one = bodies.plant(&mut world, pole(Stuff::WOOD), Location::ZERO, 0.5, IDENTITY);
            // From the first moment, or a map full of them would begin with a stop.
            run(&mut world, dt, dt);
            assert_eq!(bodies.awake(&world), 0, "{soil:?} at {dt} s");
            run(&mut world, 2., dt);
            assert!(bodies.rests(&world, one) && bodies.stands(&world, one));
            assert!(lean(&world, &bodies, one) < 0.002, "{soil:?} at {dt} s");
            assert_eq!(bodies.rods(&world).count(), 1);
        }
    }
}

/// A block of 200 kg slides against it. In rock the wood breaks and both parts are bodies.
/// Loose sand lets go of it first, so it is pushed over whole.
#[test]
fn the_weaker_one_gives_way() {
    for dt in [1. / 15., TICK, 1. / 240.] {
        for (soil, breaks) in [([0.; 4], true), ([0., 1., 0., 0.], false)] {
            let mut world = Domain::new_box(road(soil), PLACE);
            let bodies = Bodies::join(&mut world);
            let top = world.sample(Location::ZERO).height;
            let one = bodies.plant(&mut world, pole(Stuff::WOOD), Location::ZERO, 0.4, IDENTITY);
            let block = Solid::new(Shape::cuboid([0.4, 0.1, 0.4]), 1.).weighing(200.);
            let ram = bodies.add(
                &mut world,
                block,
                Pose::at(Location::new(-1., top + 0.6, 0.)),
            );
            bodies.lead(&mut world, ram, Some([[1.5, 0., 0.], [0.; 3]]));
            run(&mut world, 1.6, dt);
            let parts = bodies.rods(&world).count();
            assert_eq!(parts > 1, breaks, "{parts} parts in {soil:?} at {dt} s");
            assert!((whole(&world, &bodies) - 2.1).abs() < 1e-9);
            assert_eq!(bodies.stands(&world, one), breaks, "{soil:?} at {dt} s");
            // All of it comes to rest on the ground.
            bodies.remove(&mut world, ram);
            run(&mut world, 8., dt);
            for (slot, _) in bodies.rods(&world).collect::<Vec<_>>() {
                let state = bodies.state(&world, slot).unwrap();
                let up = state.at.relative_to(Location::ZERO)[1] - top;
                assert!(bodies.rests(&world, slot), "{soil:?} at {dt} s: {state:?}");
                assert!(
                    (-0.4..0.3).contains(&up),
                    "{up} m over the ground at {dt} s"
                );
            }
        }
    }
}

/// Steel does not come apart. It stays bent, and nobody who leans on it for a moment bends
/// it: a push of 60 N at the height of a hand.
#[test]
fn steel_bends_and_hands_do_nothing() {
    let post = || Rod::new(Stuff::STEEL, Section::tube(0.03, 0.002), 2.5);
    let mut world = Domain::new_box(road([0.; 4]), PLACE);
    let bodies = Bodies::join(&mut world);
    let one = bodies.plant(&mut world, post(), Location::ZERO, 0.5, IDENTITY);
    for _ in 0..60 {
        let hand = Location::new(0., 1.3, 0.);
        bodies.push(&mut world, one, hand, [60. * TICK, 0., 0.]);
        run(&mut world, TICK, TICK);
    }
    run(&mut world, 3., TICK);
    assert!(lean(&world, &bodies, one) < 0.01 && bodies.rods(&world).count() == 1);
    let block = Solid::new(Shape::cuboid([0.4, 0.1, 0.4]), 1.).weighing(900.);
    let ram = bodies.add(&mut world, block, Pose::at(Location::new(-1., 0.7, 0.)));
    bodies.lead(&mut world, ram, Some([[2., 0., 0.], [0.; 3]]));
    run(&mut world, 0.75, TICK);
    bodies.remove(&mut world, ram);
    run(&mut world, 4., TICK);
    let parts: Vec<_> = bodies.rods(&world).collect();
    assert_eq!(parts.len(), 2);
    let leans = parts.iter().map(|p| lean(&world, &bodies, p.0));
    let most = leans.fold(0., f64::max);
    assert!((0.3..1.6).contains(&most), "it leans by {most} rad");
    // They still hang together.
    let [a, b] = [0, 1].map(|i| {
        let (slot, rod) = &parts[i];
        let pose = bodies.pose(&world, *slot).unwrap();
        let end = rod.span[1 - i];
        pose.at.translated(rotate(pose.turn, [0., end, 0.]))
    });
    assert!(norm(a.relative_to(b)) < 0.02, "{:?}", a.relative_to(b));
}

/// The pickup drives through a row of them. Each breaks or falls, it hardly slows, and
/// nothing flies off faster than three times what hit it, as the end of a lever may.
#[test]
fn the_pickup_breaks_a_row_of_poles() {
    let mut ends = vec![];
    for dt in [1. / 15., 1. / 30., TICK, 1. / 240.] {
        let mut world = Domain::new_with_pickup(road([0.02, 0., 0., 0.]));
        let bodies = Bodies::join(&mut world);
        let start = world.pose().position;
        let ahead = rotate(world.pose().orientation, Z);
        let poles = [6., 9., 12.].map(|far| {
            let at = start.translated(scale(ahead, far));
            let rod = pole(Stuff::WOOD).seeded(far as u32);
            bodies.plant(&mut world, rod, at, 0.5, IDENTITY)
        });
        let along = |world: &Domain| dot(world.pose().position.relative_to(start), ahead);
        let (mut time, mut fastest, mut speed) = (0., 0_f64, 0.);
        while along(&world) < 16. {
            let drive = Controls {
                throttle: 0.9,
                ..Controls::default()
            };
            let was = along(&world);
            world.step(dt, drive);
            speed = (along(&world) - was) / dt;
            time += dt;
            assert!(time < 12., "it never got there at {dt} s");
            for (slot, _) in bodies.rods(&world).collect::<Vec<_>>() {
                let [x, y, z, ..] = bodies.state(&world, slot).unwrap().twist;
                fastest = fastest.max(norm([x, y, z]) / speed.max(3.));
            }
        }
        let count = bodies.rods(&world).count();
        println!("{dt:.4} s: {count} parts, {speed:.1} m/s after {time:.1} s, {fastest:.2}");
        ends.push((dt, count, speed, fastest));
        assert!(poles.iter().all(|p| lean(&world, &bodies, *p) < 0.6));
        assert!((whole(&world, &bodies) - 6.3).abs() < 1e-9);
    }
    for (dt, count, speed, fastest) in &ends {
        assert!(
            *count >= 6 && *speed > 4. && *fastest < 3.,
            "{dt} s: {ends:?}"
        );
    }
}

/// A rail on two supports feels an eighth of its load times its length in the middle, as
/// every table of beams says. So it breaks above that load and not below.
#[test]
fn a_rail_breaks_between_its_supports_as_a_beam() {
    let stuff = Stuff {
        varies: 0.,
        ..Stuff::WOOD
    };
    let rail = Rod::new(stuff, Section::round(0.02), 2.);
    let most = 8. * stuff.strength * rail.section.modulus()[0] / 2.;
    for dt in [TICK, 1. / 240.] {
        for (share, breaks) in [(0.9, false), (1.1, true)] {
            let mut world = Domain::new_box(road([0.; 4]), PLACE);
            let bodies = Bodies::join(&mut world);
            let top = world.sample(Location::ZERO).height + 1.;
            // Along X.
            let lies = turn(Z, -std::f64::consts::FRAC_PI_2);
            let at = Location::new(-1., top, 0.);
            let one = bodies.lay_rod(&mut world, rail.clone(), Pose { at, turn: lies });
            for x in [-1., 1.] {
                let block = Solid::new(Shape::cuboid([0.05; 3]), 2000.);
                let place = Location::new(x, top, 0.);
                let block = bodies.lay(&mut world, block, Pose::at(place), true);
                bodies.tie(
                    &mut world,
                    block,
                    one,
                    Joint::ball([0.; 3], [0., x + 1., 0.]),
                );
            }
            run(&mut world, 0.5, dt);
            assert!(bodies.rests(&world, one), "it hangs there for long");
            // All along it, and slowly more.
            let (count, middle) = ((2. / dt) as usize, Location::new(0., top, 0.));
            for i in 0..count {
                let force = share * most * (2. * i as f64 / count as f64).min(1.);
                if bodies.rods(&world).count() == 1 {
                    bodies.push(&mut world, one, middle, [0., 0., force * dt]);
                }
                run(&mut world, dt, dt);
            }
            let parts = bodies.rods(&world).count();
            assert_eq!(parts > 1, breaks, "{parts} parts at {share} and {dt} s");
        }
    }
}
/// What holds a rail lets go of it above its strength.
#[test]
fn a_weak_tie_lets_go() {
    for (strength, holds) in [(300., true), (30., false)] {
        let mut world = Domain::new_box(road([0.; 4]), PLACE);
        let bodies = Bodies::join(&mut world);
        let top = world.sample(Location::ZERO).height + 1.;
        // It weighs 10 kg and hangs by one end.
        let rod = Rod::new(Stuff::WOOD, Section::round(0.0576), 2.);
        let kg = rod.line() * 2.;
        assert!((kg - 10.).abs() < 0.1, "{kg} kg");
        let at = Location::new(0., top + 1., 0.);
        let one = bodies.add_rod(&mut world, rod, Pose::at(at));
        let hook = Solid::new(Shape::cuboid([0.05; 3]), 2000.);
        let place = at.translated([0., 2., 0.]);
        let hook = bodies.lay(&mut world, hook, Pose::at(place), true);
        let joint = Joint::ball([0.; 3], [0., 2., 0.]).breaking(strength, f64::INFINITY);
        let link = bodies.tie(&mut world, hook, one, joint);
        run(&mut world, 1., TICK);
        assert_eq!(bodies.holds(&world, link), holds, "{strength} N");
    }
}
/// Sand holds a pile as wide as it is (Broms 1964). A steady push of 700 N at 0.6 m turns a
/// moment of 770 N m about the foot. A tube of 6 cm that is 0.5 m deep bears a third of that
/// there, and one in 40 cm of concrete twice as much.
#[test]
fn a_foot_of_concrete_holds_a_post_in_sand() {
    let post = Rod::new(Stuff::STEEL, Section::tube(0.03, 0.002), 3.);
    let foot = Foot {
        radius: 0.2,
        deep: 0.5,
    };
    for (rod, holds) in [(post.clone(), false), (post.cast(foot), true)] {
        let mut world = Domain::new_box(road([0., 1., 0., 0.]), PLACE);
        let bodies = Bodies::join(&mut world);
        let top = world.sample(Location::ZERO).height;
        let one = bodies.plant(&mut world, rod, Location::ZERO, 0.5, IDENTITY);
        for _ in 0..60 {
            let hand = Location::new(0., top + 0.6, 0.);
            bodies.push(&mut world, one, hand, [700. * TICK, 0., 0.]);
            run(&mut world, TICK, TICK);
            // Whoever goes on would throw it.
            if lean(&world, &bodies, one) > 0.3 {
                break;
            }
        }
        let leans = lean(&world, &bodies, one);
        assert_eq!(leans < 0.05, holds, "it leans by {leans} rad");
        assert!(holds || leans > 0.3, "it leans by {leans} rad");
        assert_eq!(bodies.rods(&world).count(), 1, "nothing folds");
    }
}
