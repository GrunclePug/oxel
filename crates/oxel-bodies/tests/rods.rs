//! Poles and posts in the ground, and what is left of them.
use oxel_bodies::{Bodies, Foot, Joint, Pose, Rod, Section, Shape, Solid, Stuff};
use oxel_ground::{
    Column, Domain, Location,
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
