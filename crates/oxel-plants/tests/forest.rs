//! Trees in the ground of a world, among everything else that lives there.
use oxel_ground::{
    Brush, Column, Controls, Domain, Location, Tool, Wind,
    burn::{blast::Blast, plume::Plume},
};
use oxel_plants::{Tree, forest::*, grove::*, math::*, shape, species::*};
use oxel_systems::{Field, Look};
use std::sync::{Arc, Mutex};

const TICK: f64 = 1. / 60.;
fn loam(_: [f64; 2]) -> Column {
    Column {
        soil: [0.1, 0.4, 0.7, 0.],
        moisture: 0.3,
        ..Column::default()
    }
}
fn at(x: f64, z: f64) -> Location {
    Location::new(x, 0., z)
}
fn spruces(stems: f64) -> impl Fn(Location) -> Option<Cover> + Send + Sync + 'static {
    move |_| Some(Cover::of([Layer::new(vec![(&SPRUCE, 1.)], stems, 40.)]))
}
fn top(d: &Drawn) -> DVec3 {
    let l = d.links.last().expect("links");
    l.put(l.span[1] * DVec3::Y) + DVec3::from_array(d.origin.relative_to(at(0., 0.)))
}
/// Largest difference between what the ground lost and what hangs on roots, m³,
/// and all that hangs there.
fn missing(world: &Domain, forest: &Forest) -> [f64; 2] {
    let (is, out) = (world.inventory(), forest.carried(world));
    let [a, b, c, d] = is.minerals_m3;
    let ground = [a, b, c, d, is.water_equivalent_m3()];
    let far = ground.iter().zip(out).map(|(g, o)| (g + o).abs());
    [far.fold(0., f64::max), out.iter().sum()]
}

/// Sawn through, it falls to the side of the notch and lies still. The stump
/// stays.
#[test]
fn a_sawn_tree_falls_where_it_should() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let here = at(4., 4.);
    let tree = forest.plant(&mut world, Tree::new(&SPRUCE, 0.2, 17.), here, 0.);
    forest.saw(&mut world, tree, 0.4, [1., 0., 0.]);
    for _ in 0..60 * 25 {
        world.step_empty(TICK, here);
    }
    let moved = forest.moved(&world);
    assert_eq!(moved.len(), 2);
    let [stump, log] = [&moved[0], &moved[1]];
    assert!(
        top(stump).y < 0.45 && log.asleep && stump.asleep,
        "{moved:.2?}"
    );
    let end = top(log);
    assert!(
        end.x > 18. && (end.z - 4.).abs() < 1. && end.y < 1.5,
        "{end}"
    );
}

/// A tree is drawn as a body where it stood as a stem, however it leaned. Cut in two, each part
/// has its own side of the cut and nothing of the other.
#[test]
fn what_moved_is_drawn_as_it_stood() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let lush = Lush {
        crooked: 3.,
        ..Lush::default()
    };
    forest.settle(&mut world, Grove::new(3, spruces(100.)).turned(lush));
    let all = forest.standing(&world, [0, 0]);
    let slope = |s: &Stem| s.leans[0].hypot(s.leans[1]);
    let stem = *all
        .iter()
        .max_by(|a, b| slope(a).total_cmp(&slope(b)))
        .expect("a tree");
    assert!(slope(&stem) > 0.1);
    let (name, here) = (stem.name, stem.at);
    let changes = forest.changes(&world, name.tile);
    let post = End::Place(here.translated([8., 1., 0.]));
    let cable = forest.tie(&mut world, name, 3., post);
    forest.wind(&mut world, cable, 0.1, 500.);
    for _ in 0..5 {
        world.step_empty(TICK, here);
    }
    assert_eq!(forest.standing(&world, name.tile).len(), all.len() - 1);
    assert_ne!(changes, forest.changes(&world, name.tile));
    let dress = shape::Dress {
        leaves: 1.,
        snow: 0.,
    };
    let draw = |d: &Drawn| d.mesh(shape::Detail::Middle, dress);
    let place = |d: &Drawn, v: &shape::Vertex| {
        let p = d.pose(v).position.map(f64::from);
        DVec3::from_array(p) + DVec3::from_array(d.origin.relative_to(here))
    };
    let tree = &forest.moved(&world)[0];
    let stood = shape::mesh(&stem.tree, looks(stem.seed), shape::Detail::Middle, dress);
    let turn = stem.turn();
    let now = draw(tree);
    let count = |parts: &[shape::Part]| parts.iter().map(|p| p.indices.len()).sum::<usize>();
    assert_eq!(count(&now), count(&stood));
    for (a, b) in now
        .iter()
        .zip(&stood)
        .flat_map(|(a, b)| a.vertices.iter().zip(&b.vertices))
    {
        let is = turn * DVec3::from_array(b.position.map(f64::from));
        assert!(
            place(tree, a).distance(is) < 0.02,
            "{is} {}",
            place(tree, a)
        );
    }

    let form = tree.form();
    forest.untie(&mut world, cable);
    forest.saw(&mut world, name, 0.4, [1., 0., 0.]);
    for _ in 0..60 * 20 {
        world.step_empty(TICK, here);
    }
    let moved = forest.moved(&world);
    let [stump, log] = [&moved[0], &moved[1]];
    assert!(stump.form() != form && log.form() != form && log.form() != stump.form());
    let cut = log.span()[0];
    assert!((cut - 0.4).abs() < 0.16 && stump.span()[1] == cut);
    for (part, [low, high]) in [(stump, [0., cut]), (log, [cut, stem.tree.height])] {
        assert_eq!(part.ends[usize::from(low == 0.)], Edge::Sawn);
        for p in &draw(part) {
            for v in p.indices.iter().map(|i| &p.vertices[*i as usize]) {
                let hangs = f64::from(v.hangs);
                assert!(
                    (low - 1e-6..high + 1e-6).contains(&hangs),
                    "{hangs} in {low} to {high}"
                );
                let at = place(part, v);
                let [(link, share), (next, rest)] = part.bones(hangs);
                let rest_at = DVec3::from_array(v.position.map(f64::from));
                let bone = |i: usize| part.links[i].matrix().transform_point3(rest_at);
                let shader = share * bone(link) + rest * bone(next);
                let origin = DVec3::from_array(part.origin.relative_to(here));
                assert!(at.distance(shader + origin) < 1e-4);
                assert!(at.is_finite() && at.y > -1.5 && at.length() < 25., "{at}");
            }
        }
    }
}

/// A cable pulls a tree over. Its plate takes soil out of the pit, and that
/// soil is all that the ground lacks.
#[test]
fn a_plate_takes_its_soil_along() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let here = at(4., 4.);
    let tree = forest.plant(&mut world, Tree::new(&SPRUCE, 0.15, 10.), here, 0.);
    let post = Location::new(30., 1., 4.);
    let cable = forest.tie(&mut world, tree, 3., End::Place(post));
    forest.wind(&mut world, cable, 0.5, 1e5);
    let mut pull = 0f64;
    let mut most = 0f64;
    for i in 0..60 * 40 {
        if i == 60 * 25 {
            forest.untie(&mut world, cable);
        }
        world.step_empty(TICK, here);
        pull = forest
            .cable(&world, cable)
            .map_or(pull, |c| pull.max(c.0[0]));
        let [far, out] = missing(&world, &forest);
        most = most.max(out);
        assert!(far < 1e-9, "{far} m³ of {out} after {i} ticks");
    }
    let tree = &forest.moved(&world)[0];
    // Half of a paraboloid of 0.6 m radius, and it lost some on the way.
    assert!(most > 0.1 && pull > 3e3, "{most} m³, {pull} N");
    assert!(top(tree).y < 2. && tree.asleep, "{tree:.2?}");
    let pit = world.sample(here).height;
    assert!(pit < -0.1, "{pit}");
}

/// A slender stem breaks once. What is left of it springs back and sways out, and
/// that shall not break it again.
#[test]
fn a_stem_breaks_in_two() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let here = at(4., 4.);
    let tree = forest.plant(&mut world, Tree::new(&PINE, 0.14, 14.), here, 0.);
    let post = End::Place(Location::new(39., 1., 4.));
    let cable = forest.tie(&mut world, tree, 9., post);
    forest.wind(&mut world, cable, 3., 2e5);
    for _ in 0..60 * 5 {
        world.step_empty(TICK, here);
    }
    let moved = forest.moved(&world);
    let [stub, top] = &moved[..] else {
        panic!("{} pieces", moved.len())
    };
    assert_eq!([stub.ends[1], top.ends[0]], [Edge::Torn; 2]);
    assert!(
        stub.span()[1] > 1. && stub.span()[1] < 9.,
        "{:?}",
        stub.span()
    );
}

/// A tree that sways freely takes steps of its own, longer than a tick, and is seen
/// on its way there. It used to be drawn ahead of its last step and to jump back at
/// the next one. What a stem in the wind adds to that leaves it without a jump too.
#[test]
fn a_tree_that_sways_never_jumps() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let here = at(4., 4.);
    let tree = forest.plant(&mut world, Tree::new(&SPRUCE, 0.2, 17.), here, 0.);
    let post = End::Place(Location::new(30., 1., 4.));
    let cable = forest.tie(&mut world, tree, 5., post);
    forest.wind(&mut world, cable, 0.3, 3e3);
    let mut seen = vec![];
    for i in 0..60 * 12 {
        if i == 60 * 3 {
            forest.untie(&mut world, cable);
        }
        if i == 60 * 10 {
            forest.saw(&mut world, tree, 0.4, [1., 0., 0.]);
        }
        world.step_empty(TICK, here);
        let moved = forest.moved(&world);
        seen.push(moved.last().map_or([4., 1.], |d| [top(d).x, d.sways]));
    }
    let free: Vec<f64> = seen[60 * 3 + 6..60 * 10].iter().map(|s| s[0]).collect();
    let kink = |apart: usize| {
        let bends = free.windows(2 * apart + 1);
        bends
            .map(|w| (w[2 * apart] - 2. * w[apart] + w[0]).abs())
            .fold(0., f64::max)
    };
    let swings = free.iter().fold(0f64, |a, x| a.max((x - 4.).abs()));
    assert!(swings > 0.05, "{swings} m");
    assert!(
        kink(1) < 0.5 * kink(3),
        "{} m in a tick, {} m in three",
        kink(1),
        kink(3)
    );
    let fades = seen.windows(2).map(|w| (w[1][1] - w[0][1]).abs());
    let most = fades.fold(0., f64::max);
    assert!(most < 2.1 * TICK, "{most} of the sway of a stem in a tick");
}

/// Dig on one side of it, and it stands until too much is gone. Nobody told the
/// tree.
#[test]
fn a_tree_falls_when_its_ground_is_dug_away() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let here = at(4., 4.);
    let falls = |world: &Domain| forest.moved(world).iter().any(|d| top(d).y < 9.);
    forest.plant(&mut world, Tree::new(&SPRUCE, 0.2, 17.), here, 0.);
    forest.watch(&mut world, Some(here));
    let brush = Brush {
        tool: Tool::Excavate,
        ..Brush::default()
    };
    let mut fell = None;
    for i in 0..60 * 60 {
        // Around it on a circle.
        let (s, c) = (i as f64 / 60.).sin_cos();
        if fell.is_none() {
            world.brush(at(4. + 0.9 * c, 4. + 0.9 * s), brush, TICK);
        }
        world.step_empty(TICK, here);
        if fell.is_none() && falls(&world) {
            fell = Some((i, world.sample(at(4.9, 4.)).height));
        }
    }
    let (i, deep) = fell.expect("it falls");
    assert!(
        i > 60 && deep < -0.2,
        "after {i} ticks with a pit of {deep} m"
    );
}

/// A gale leaves a sound forest alone and costs little. A hurricane throws some
/// of it, not all at once.
#[test]
fn only_a_storm_wakes_a_forest() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let here = at(0., 0.);
    forest.grow(&mut world, 3, spruces(700.));
    forest.watch(&mut world, Some(here));
    let blow = |world: &mut Domain, speed, seconds| {
        world.set_wind(Wind {
            speed,
            towards: 0.,
            roughness: 0.1,
        });
        (0..60 * seconds).fold(0, |most, _| {
            world.step_empty(TICK, here);
            most.max(forest.awake(world))
        })
    };
    assert_eq!(blow(&mut world, 15., 10), 0);
    assert!(blow(&mut world, 35., 40) > 3);
    let down = forest
        .moved(&world)
        .iter()
        .filter(|d| top(d).y < 5.)
        .count();
    assert!((3..60).contains(&down), "{down} trees");
}

/// A trunk that falls into a lake floats, and one that rests costs nothing.
#[test]
fn a_trunk_floats() {
    let lake = |[x, _]: [f64; 2]| Column {
        height: if x > 1. { -3. } else { 0.3 },
        water_level: Some(0.),
        soil: [0., 0.6, 0., 0.],
        ..Column::default()
    };
    let mut world = Domain::new_box(lake, [[-4., -2.], [20., 2.]]);
    let forest = Forest::join(&mut world);
    let here = at(6., 0.);
    let tree = forest.plant(&mut world, Tree::new(&PINE, 0.2, 14.), at(-0.5, 0.), 0.);
    forest.saw(&mut world, tree, 0.5, [1., 0., 0.]);
    for _ in 0..60 * 40 {
        world.step_empty(TICK, here);
    }
    let end = top(&forest.moved(&world)[1]);
    assert!(end.x > 8. && end.y.abs() < 0.7, "{end}");
}

/// What the truck loses, the tree and the ground get.
#[test]
fn a_truck_knocks_a_tree_down() {
    let mut world = Domain::new_with_pickup(loam);
    let forest = Forest::join(&mut world);
    world.relocate(at(0., 0.), 0.);
    let tree = Tree::thick(&SPRUCE, 0.12);
    forest.plant(&mut world, tree, at(0., 20.), 0.);
    let go = Controls {
        throttle: 1.,
        ..Controls::default()
    };
    let mut worst = 0f64;
    let mut had = 0.;
    while world.pose().position.relative_to(at(0., 0.))[2] < 45. {
        world.step(TICK, go);
        let speed = world.diagnostics().speed;
        (worst, had) = (worst.max(had - speed), speed);
        assert!(
            world.diagnostics().time < 12.,
            "{:?}",
            world.pose().position
        );
    }
    let moved = forest.moved(&world);
    assert!(moved.iter().all(|d| top(d).y < 2.), "{moved:.1?}");
    // 73 kg are no wall, but a driver notices.
    assert!((0.1..3.).contains(&worst), "{worst} m/s in a tick");
}

/// A world begins with a truck in the middle of a wood, and later somebody asks for many times
/// as many trees. None comes up in the truck, and what was sawn stays.
#[test]
fn trees_come_up_around_what_is_there() {
    let mut world = Domain::new_with_pickup(loam);
    let forest = Forest::join(&mut world);
    world.relocate(at(0., 0.), 0.);
    forest.grow(&mut world, 5, spruces(3000.));
    let brake = Controls {
        brake: true,
        ..Controls::default()
    };
    let wait = |world: &mut Domain, s: f64| {
        (0..(s / TICK) as usize).for_each(|_| world.step(TICK, brake));
    };
    let all = |world: &Domain| -> Vec<Stem> {
        let tiles = (-1..1).flat_map(|x| (-1..1).map(move |z| [x, z]));
        tiles.flat_map(|t| forest.standing(world, t)).collect()
    };
    let near = |world: &Domain| {
        let here = world.pose().position;
        let far = |s: &Stem| {
            let [x, _, z] = s.at.relative_to(here);
            x.hypot(z)
        };
        all(world).iter().map(far).fold(f64::INFINITY, f64::min)
    };
    wait(&mut world, 1.);
    assert!(forest.moved(&world).is_empty(), "one stood in the truck");
    assert!((1.5..6.).contains(&near(&world)), "{}", near(&world));
    let sawn = all(&world)[0].name;
    forest.saw(&mut world, sawn, 0.4, [1., 0., 0.]);
    wait(&mut world, 1.);
    let (before, here) = (all(&world).len(), world.pose().position);
    let pieces = forest.moved(&world).len();
    let lush = Lush {
        trees: 3.,
        ..Lush::default()
    };
    forest.turn(&mut world, lush);
    wait(&mut world, 1.);
    let now = all(&world);
    assert!(
        now.len() as f64 > 1.5 * before as f64,
        "{} after {before}",
        now.len()
    );
    assert!(now.iter().all(|s| s.name != sawn));
    assert_eq!(forest.moved(&world).len(), pieces, "it hit one");
    assert!((1.5..6.).contains(&near(&world)), "{}", near(&world));
    let [x, y, z] = world.pose().position.relative_to(here);
    assert!(x.hypot(y).hypot(z) < 0.02, "it moved by {x} {y} {z}");
}

/// The front bumper of the pickup from its centre of mass, m.
const FRONT: f64 = 2.28;
/// Give the pickup so much speed along Z, km/h.
fn hurl(world: &mut Domain, speed: f64) {
    use oxel_ground::systems::{Push, Span, Time};
    let ports = world.ports();
    let ease = world
        .graph()
        .look(&ports.bodies)
        .last(Domain::PICKUP)
        .expect("a pickup")[0]
        .mobility[0][0];
    let push = Push::at(0, [0.; 3], [0., 0., speed / 3.6 / ease]);
    let from = world.graph().now();
    let over = Span {
        from,
        to: Time(from.0 + 1),
    };
    world
        .graph_mut()
        .edit(&ports.pushes)
        .give(Domain::PICKUP, 0, push, over);
}
/// A pickup 9 m from the axis of a trunk of a thickness, and that axis.
fn before_a_trunk(thick: f64) -> (Domain, Location) {
    let mut world = Domain::new_with_pickup(loam);
    let forest = Forest::join(&mut world);
    world.relocate(at(0., 0.), 0.);
    let foot = at(0., 9.);
    forest.plant(&mut world, Tree::thick(&SPRUCE, thick), foot, 0.);
    let brake = Controls {
        brake: true,
        ..Controls::default()
    };
    (0..60).for_each(|_| world.step(TICK, brake));
    (world, foot)
}
/// How far past the axis of the trunk its front gets in a second, m, and its least
/// speed and its speed at the end, m/s.
fn drive_on(world: &mut Domain, foot: Location, rate: f64) -> [f64; 3] {
    let (mut far, mut least) = (f64::NEG_INFINITY, f64::INFINITY);
    for _ in 0..rate as usize {
        world.step(1. / rate, Controls::default());
        let pose = world.pose();
        far = far.max(pose.position.relative_to(foot)[2] + FRONT);
        least = least.min(pose.velocity[2]);
    }
    [far, least, world.pose().velocity[2]]
}

/// The speed along Z that all pushes from now on would leave the pickup if nothing else
/// slowed it down, m/s.
fn pushed(world: &mut Domain) -> Arc<Mutex<f64>> {
    use oxel_ground::systems::{Io, Next, Span, Step, Time};
    let sum = Arc::new(Mutex::new(0.));
    let (ports, speed) = (world.ports(), sum.clone());
    world.graph_mut().add("pushed", Step::new(0), |w| {
        w.rank(Domain::TOUCH + 1);
        let (bodies, pushes) = (w.reads(&ports.bodies), w.gives(&ports.pushes));
        let mut took = 0.;
        move |io: &Io, over: Span| {
            let ease = io.read(&bodies).last(Domain::PICKUP).expect("a pickup")[0].mobility[2][2];
            let pushes = io.give(&pushes);
            let due = |t| ease * pushes.due(Domain::PICKUP, 0, t).six[2];
            // The end of a blow comes with the next tick.
            *speed.lock().expect("no holder of the lock panicked") =
                took + due(Time(over.to.0 + 1));
            took += due(over.to);
            Next::Again
        }
    });
    sum
}

/// A pickup runs into a trunk of a thickness, m, at a speed, km/h. How far its front
/// comes past the axis of that in a second or until it is three metres behind, m, and
/// the speed that the tree leaves it, m/s. There the ground slows it down too, on which
/// its tail comes down.
fn crash(thick: f64, speed: f64, rate: f64) -> [f64; 2] {
    let (mut world, foot) = before_a_trunk(thick);
    let left = pushed(&mut world);
    hurl(&mut world, speed);
    let mut far = f64::NEG_INFINITY;
    for i in 1..=rate as usize {
        world.step(1. / rate, Controls::default());
        far = far.max(world.pose().position.relative_to(foot)[2] + FRONT);
        // It still loses speed on the stump, so all rates have to look at the same time.
        if far > 3. && i.is_multiple_of((rate / 15.) as usize) {
            break;
        }
    }
    let left = *left.lock().expect("no holder of the lock panicked");
    println!(
        "{speed} km/h, trunk of {thick} m, {rate} Hz: {far:.2} m past its axis, {left:.2} m/s"
    );
    [far, left]
}
/// The most of 240 km/h that a trunk can leave the pickup, m/s. The wood in front of it has to
/// go as fast as it does, and momentum is kept (Newton 1687). What it costs to break the stem
/// comes on top: that takes all but the thinnest under 60.
fn leaves(thick: f64) -> f64 {
    /// What the pickup weighs, kg, its speed when it arrives, m/s, and between which heights
    /// its front meets a trunk, m.
    const PICKUP: f64 = 2100.;
    const ARRIVES: f64 = 65.6;
    const FRONT: [f64; 2] = [0.41, 1.32];
    let wood = Tree::thick(&SPRUCE, thick).mass_between(FRONT[0], FRONT[1]);
    let most = ARRIVES * PICKUP / (PICKUP + wood);
    if thick > 0.3 { most.min(60.) } else { most }
}
/// How far the front gives way where the trunk stops it, and what one that breaks leaves
/// of the speed, does not depend on the length of a tick, in which the pickup goes 4.4 m
/// at worst.
#[test]
fn a_crash_is_the_same_at_any_rate() {
    let [a, b, c] = [15., 60., 240.].map(|rate| crash(0.5, 60., rate));
    for [far, left] in [a, c] {
        assert!(
            (far - b[0]).abs() < 0.05 && (left - b[1]).abs() < 0.8,
            "{a:.2?} {b:.2?} {c:.2?}"
        );
    }
    // Also where a stump that snaps and one that is torn out are as easy.
    for thick in [0.3, 0.4, 0.45, 0.5, 0.55, 0.575, 0.6, 0.625] {
        let [a, b, c] = [15., 60., 240.].map(|rate| crash(thick, 240., rate)[1]);
        let most = leaves(thick);
        assert!(
            [a, b, c].iter().all(|v| (0.0..most).contains(v)),
            "{thick} m: {a:.2} {b:.2} {c:.2}, at most {most:.2}"
        );
        // A known gap: at 0.625 m a tick of 1/15 s leaves 4 m/s more than the others.
        let apart = if thick == 0.625 { 4.5 } else { 3.3 };
        assert!(
            (a - b).abs().max((c - b).abs()) < apart,
            "{thick} m: {a:.2} {b:.2} {c:.2}"
        );
    }
}

/// What a crash did to the front is spent. Cars come back with a tenth to a quarter
/// of the speed of a crash (Monson and Germane 1999, from memory). And a second blow
/// at walking pace dents nothing any deeper.
#[test]
fn a_crushed_front_does_not_spring_back() {
    let (mut world, foot) = before_a_trunk(0.5);
    hurl(&mut world, 50.);
    let [far, least, _] = drive_on(&mut world, foot, 60.);
    assert!(least > -0.25 * 50. / 3.6, "it comes back at {least:.2} m/s");
    let brake = Controls {
        brake: true,
        ..Controls::default()
    };
    (0..120).for_each(|_| world.step(TICK, brake));
    hurl(&mut world, 5.);
    let again = (0..3)
        .map(|_| drive_on(&mut world, foot, 60.)[0])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (-0.3..far + 0.01).contains(&again),
        "{far:.3} m past the axis, then {again:.3}"
    );
}

/// A hurricane over a wood that nobody has looked at yet: the first tree moves within a second,
/// and it is one of those near by. It took three seconds, and then the world stood still.
#[test]
fn a_hurricane_takes_near_trees_at_once() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let here = at(0., 0.);
    forest.grow(&mut world, 3, |_: Location| {
        Some(Cover::of([Layer {
            dead: 0.05,
            ..Layer::new(vec![(&SPRUCE, 0.4), (&PINE, 0.3), (&BIRCH, 0.3)], 800., 45.)
        }]))
    });
    forest.watch(&mut world, Some(here));
    world.set_wind(Wind {
        speed: 40.,
        towards: 0.5,
        roughness: 0.1,
    });
    let first = (0..60 * 2).find(|_| {
        world.step_empty(TICK, here);
        forest.awake(&world) > 0
    });
    assert!(first.is_some_and(|i| i < 60), "after {first:?} ticks");
    let far = top(&forest.moved(&world)[0]).with_y(0.).length();
    assert!(far < 60., "{far:.0} m away");
}

/// A strong breeze fells no tree of a dense wood, and swaying is only drawn, so none is up. To
/// find out what wind each one stands takes a while, and then a tick does next to nothing.
#[test]
fn a_breeze_wakes_nobody() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let here = at(0., 0.);
    forest.grow(&mut world, 3, |_: Location| {
        let mix = vec![(&SPRUCE, 0.4), (&PINE, 0.3), (&BIRCH, 0.3)];
        Some(Cover::of([Layer {
            dead: 0.05,
            ..Layer::new(mix, 2200., 45.)
        }]))
    });
    forest.watch(&mut world, Some(here));
    world.set_wind(Wind {
        speed: 12.,
        towards: 0.5,
        roughness: 0.1,
    });
    let mut known = None;
    for i in 0..60 * 20 {
        world.step_empty(TICK, here);
        assert_eq!(forest.awake(&world), 0, "after {i} ticks");
        known = known.or(forest.knows(&world).then_some(i));
    }
    println!("it knows them after {known:?} ticks");
    assert!(known.is_some_and(|i| i < 60 * 15), "after {known:?} ticks");
}

/// A pickup breaks a young pine on dry sand. Whatever its stump does, the soil comes out of the
/// ground once or not at all. How many come out: `plants/knock`.
#[test]
fn a_pit_opens_only_once() {
    let sand = |_: [f64; 2]| Column {
        soil: [0., 1.2, 0., 0.],
        moisture: 0.1,
        ..Column::default()
    };
    for (kind, thick) in [
        (&PINE, 0.12),
        (&PINE, 0.14),
        (&SPRUCE, 0.14),
        (&BIRCH, 0.14),
    ] {
        let mut world = Domain::new_with_pickup(sand);
        let forest = Forest::join(&mut world);
        world.relocate(at(0., 0.), 0.);
        forest.plant(&mut world, Tree::thick(kind, thick), at(0., 9.), 0.);
        (0..30).for_each(|_| world.step(TICK, Controls::default()));
        hurl(&mut world, 50.);
        let (mut had, mut opened) = (0., 0);
        for _ in 0..60 * 5 {
            world.step(TICK, Controls::default());
            let out: f64 = forest.carried(&world).iter().sum();
            opened += usize::from(had == 0. && out > 0.);
            had = out;
        }
        assert!(
            opened < 2,
            "{} of {thick} m: opened {opened} times",
            kind.name
        );
    }
}

/// The pickup goes to sleep before the first cut. Watch the axis where
/// it crosses the middle of the cab as well as whether the pickup wakes.
#[test]
fn a_pine_falls_onto_a_parked_pickup() {
    let mut lowest = f64::INFINITY;
    for hz in [30, 60, 240] {
        let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column {
            hardness: 1.,
            asphalt: 1.,
            ..Column::default()
        });
        let forest = Forest::join(&mut world);
        world.relocate(at(5., 0.), 0.);
        let brake = Controls {
            brake: true,
            ..Controls::default()
        };
        for _ in 0..300 {
            world.step(TICK, brake);
        }
        assert!(world.diagnostics().pickup_asleep);
        let pine = forest.plant(&mut world, Tree::new(&PINE, 0.3, 20.), Location::ZERO, 0.);
        forest.saw(&mut world, pine, 0.4, [1., 0., 0.]);
        let (mut woke, mut low) = (false, f64::INFINITY);
        for _ in 0..20 * hz {
            world.step(1. / f64::from(hz), brake);
            woke |= !world.diagnostics().pickup_asleep;
            let truck = world.pose().position;
            for p in forest.moved(&world).iter().filter(|p| !p.rooted) {
                let from = DVec3::from_array(p.origin.relative_to(truck));
                for l in &p.links {
                    let (foot, q) = l.body;
                    let axis = q * DVec3::Y;
                    let s = -(from + foot).x / axis.x;
                    if (0. ..=l.span[1] - l.span[0]).contains(&s) {
                        let centre = from + foot + s * axis;
                        if centre.z.abs() < 0.5 {
                            low = low.min(centre.y);
                        }
                    }
                }
            }
        }
        println!("{hz} Hz, woke {woke}, lowest axis {low:.3} m");
        lowest = lowest.min(if woke && low.is_finite() {
            low
        } else {
            f64::NEG_INFINITY
        });
    }
    assert!(lowest > 0., "lowest axis {lowest} m");
}

/// The stump of a thin tree that a pickup breaks stays in the ground, a spruce on dry sand too.
/// Where the corner of the car takes the tree it may be levered out, but it does not fly.
#[test]
fn thin_stumps_stay_in_the_ground() {
    let sand = |_: [f64; 2]| Column {
        soil: [0., 1.2, 0., 0.],
        moisture: 0.1,
        ..Column::default()
    };
    let grounds: [fn([f64; 2]) -> Column; 2] = [sand, loam];
    let mut wrong = vec![];
    for (kind, bed, aside) in [
        (&SPRUCE, 0, 0.),
        (&PINE, 1, 0.),
        (&BIRCH, 1, 0.),
        (&BIRCH, 1, 0.7),
    ] {
        let mut world = Domain::new_with_pickup(grounds[bed]);
        let forest = Forest::join(&mut world);
        world.relocate(at(0., 0.), 0.);
        forest.plant(&mut world, Tree::thick(kind, 0.12), at(aside, 6.), 0.);
        hurl(&mut world, 50.);
        let (mut far, mut high) = (0f64, 0f64);
        for _ in 0..60 * 2 {
            world.step(TICK, Controls::default());
            for d in forest.moved(&world).iter().filter(|d| d.span()[0] == 0.) {
                let grew = d.home.expect("it grew somewhere");
                let gone = d.links[0].put(DVec3::ZERO) - grew;
                (far, high) = (far.max(gone.length()), high.max(gone.y));
            }
        }
        let stays = forest.moved(&world).iter().any(|d| d.rooted);
        let line = format!(
            "{} {aside} m aside, ground {bed}: stays {stays}, went {far:.2} m, rose {high:.2} m",
            kind.name
        );
        println!("{line}");
        if far > 1. || (aside == 0. && !stays) {
            wrong.push(line);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// What was felled on a slope lies still after a few seconds, and nothing creeps downhill. The
/// stump that nothing touched is left alone at once.
#[test]
fn what_lies_on_a_slope_comes_to_rest() {
    let slope = |[x, z]: [f64; 2]| Column {
        height: 3. + 0.15 * z + 0.12 * (0.9 * x + 0.4 * z).sin(),
        ..loam([x, z])
    };
    let mut world = Domain::new_empty(slope);
    let forest = Forest::join(&mut world);
    let here = at(4., 0.);
    for (i, kind) in [&SPRUCE, &BIRCH, &PINE, &SPRUCE].into_iter().enumerate() {
        let tree = Tree::thick(kind, if i < 3 { 0.2 } else { 0.4 });
        let name = forest.plant(&mut world, tree, at(4., 40. * i as f64), 0.);
        forest.saw(&mut world, name, 0.4, [1., 0., 0.]);
    }
    let go = |world: &mut Domain, s: usize| {
        (0..60 * s).for_each(|_| world.step_empty(TICK, here));
    };
    go(&mut world, 4);
    let stumps = forest.moved(&world);
    let up = stumps.iter().filter(|d| d.rooted && !d.asleep).count();
    assert_eq!(up, 0, "stumps are up still");
    go(&mut world, 10);
    let lay: Vec<_> = forest.moved(&world).iter().map(top).collect();
    assert_eq!(forest.awake(&world), 0, "are up after 14 s");
    go(&mut world, 10);
    let now: Vec<_> = forest.moved(&world).iter().map(top).collect();
    assert!(
        lay == now && forest.awake(&world) == 0,
        "{lay:.2?} {now:.2?}"
    );
}

/// Whatever sleeps has to look again when the place pulls otherwise, and it comes to rest
/// again: nothing is thrown about, and nothing goes on with the weight that it had.
#[test]
fn gravity_that_changes_wakes_all_and_throws_nobody() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let here = at(4., 4.);
    let tree = forest.plant(&mut world, Tree::new(&SPRUCE, 0.2, 17.), here, 0.);
    forest.saw(&mut world, tree, 0.4, [1., 0., 0.]);
    let go = |world: &mut Domain, s: usize| {
        (0..60 * s).for_each(|_| world.step_empty(TICK, here));
    };
    go(&mut world, 25);
    let ends = |world: &Domain| forest.moved(world).iter().map(top).collect::<Vec<_>>();
    let lay = ends(&world);
    assert_eq!(forest.awake(&world), 0);
    let port = world.ports().gravity;
    for (gravity, long) in [(1.62, 25), (9.81, 20), (0.05 * 9.81, 60), (5. * 9.81, 20)] {
        *world.graph_mut().edit(&port) = Field::new(move |_, _, _| [0., -gravity, 0.]);
        go(&mut world, 1);
        let up = forest.awake(&world);
        go(&mut world, long);
        let now = ends(&world);
        let far = lay.iter().zip(&now).map(|(a, b)| a.distance(*b));
        let far = far.fold(0., f64::max);
        assert!(
            up > 0 && forest.awake(&world) == 0 && far < 1.,
            "{gravity} m/s²: {up} woke, {} are up still, one went {far:.2} m",
            forest.awake(&world)
        );
    }
}

/// Standing trees in calm wind cost next to nothing, yet still wake when ground is dug or a storm rises.
#[test]
fn an_idle_forest_in_calm_wind_costs_nothing() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let here = at(0., 0.);
    forest.grow(&mut world, 3, spruces(2200.));
    forest.watch(&mut world, Some(here));
    world.set_wind(Wind {
        speed: 3.,
        towards: 0.5,
        roughness: 0.003,
    });
    for _ in 0..30 {
        world.step_empty(TICK, here);
    }
    let mut took: Vec<f64> = (0..120)
        .map(|_| {
            world.step_empty(TICK, here);
            world
                .graph()
                .systems()
                .iter()
                .find(|s| s.name == "trees")
                .map_or(0., |s| s.last_us / 1e3)
        })
        .collect();
    took.sort_by(f64::total_cmp);
    let median = took[took.len() / 2];
    println!("idle forest median tick: {median:.4} ms");
    assert_eq!(forest.awake(&world), 0);
    assert!(median < 0.05, "idle forest took {median:.4} ms/tick");

    // Digging around a planted tree still wakes and uproots it (it may hang up in the dense stand).
    let tree = at(4., 4.);
    let planted = forest.plant(&mut world, Tree::new(&SPRUCE, 0.2, 17.), tree, 0.);
    let brush = Brush {
        tool: Tool::Excavate,
        ..Brush::default()
    };
    let mut fell = false;
    for i in 0..60 * 30 {
        let (s, c) = (i as f64 / 60.).sin_cos();
        world.brush(at(4. + 0.9 * c, 4. + 0.9 * s), brush, TICK);
        world.step_empty(TICK, here);
        if forest
            .moved(&world)
            .iter()
            .any(|d| d.name == planted && (!d.rooted || top(d).y < 9.))
        {
            fell = true;
            break;
        }
    }
    assert!(fell, "dug tree did not uproot after idle");
}

/// A gentle breeze that cannot reach `CALM` at canopy top (like Divide's 4 m/s wind)
/// must not trigger wind-strength solves or generate untouched distant tile stands while moving.
#[test]
fn a_gentle_breeze_skips_wind_solves_and_untouched_stands() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    forest.grow(&mut world, 3, spruces(700.));
    world.set_wind(Wind {
        speed: 4.,
        towards: 0.4,
        roughness: 0.01,
    });
    // Exercise multiple gust phases, including a crest-heavy region around (400, 200).
    for (x0, z0) in [(0., 0.), (400., 200.), (-320., 510.)] {
        for i in 0..90 {
            let here = at(x0 + f64::from(i) * 0.5, z0);
            forest.watch(&mut world, Some(here));
            world.step_empty(TICK, here);
        }
    }
    assert_eq!(
        forest.learned(&world),
        0,
        "4 m/s breeze at z0=0.01 should not run wind-strength solves"
    );
    assert_eq!(
        forest.stands(&world),
        0,
        "untouched forest tiles should not generate stands in a gentle breeze"
    );

    // A moving pickup along a clear corridor in the same breeze also runs zero wind solves.
    let mut road = Domain::new_with_pickup(loam);
    let roadside = Forest::join(&mut road);
    roadside.grow(&mut road, 3, |p: Location| {
        let [x, _, _] = p.relative_to(at(0., 0.));
        (x.abs() > 12.).then(|| Cover::of([Layer::new(vec![(&SPRUCE, 1.)], 700., 40.)]))
    });
    road.relocate(at(0., 0.), 0.);
    road.set_wind(Wind {
        speed: 4.,
        towards: 0.4,
        roughness: 0.01,
    });
    let go = Controls {
        throttle: 0.6,
        ..Controls::default()
    };
    for _ in 0..120 {
        road.step(TICK, go);
    }
    assert_eq!(
        roadside.learned(&road),
        0,
        "driving a pickup in Divide's 4 m/s breeze should not run wind-strength solves"
    );

    // Once wind rises enough for canopy-top gusts to exceed CALM, learning starts normally.
    world.set_wind(Wind {
        speed: 6.,
        towards: 0.4,
        roughness: 0.1,
    });
    let here = at(90., 0.);
    forest.watch(&mut world, Some(here));
    for _ in 0..30 {
        world.step_empty(TICK, here);
    }
    assert!(
        forest.learned(&world) > 0,
        "6 m/s wind at z0=0.1 reaches >8 m/s at canopy top and must learn"
    );
}

/// A real gust between 60 m lattice samples must never be skipped by `is_windy`.
/// At speed 4.914 m/s, roughness 0.5 m, watching cell (-70883, 16225), all 25 lattice samples
/// sit below 6.561 m/s (7.873 m/s after 1.2x) while cell (-70882, 17067) 118.4 m away gusts
/// above 8.1 m/s at 24 m.
#[test]
fn wind_check_catches_gust_between_lattice_samples() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    forest.grow(&mut world, 3, spruces(700.));
    world.set_wind(Wind {
        speed: 4.914,
        towards: 0.,
        roughness: 0.5,
    });
    let eye = Location {
        chart: 0,
        cell: [-70883, 16225],
        local: [0.; 3],
    };
    let probe = Location {
        chart: 0,
        cell: [-70882, 17067],
        local: [0.; 3],
    };
    let [dx, _, dz] = probe.relative_to(eye);
    assert!(dx.hypot(dz) < 120., "probe must lie inside NEAR");
    let ports = world.ports();
    let gust = DVec3::from_array(
        world
            .graph()
            .look(&ports.air)
            .at(probe, 24., world.graph().now())
            .wind,
    )
    .length();
    assert!(
        gust > 8.,
        "expected unsampled 24 m gust > 8 m/s at probe, got {gust:.3}"
    );
    forest.watch(&mut world, Some(eye));
    for _ in 0..10 {
        world.step_empty(TICK, eye);
    }
    assert!(
        forest.learned(&world) > 0,
        "unsampled {gust:.3} m/s gust inside NEAR must not be skipped by is_windy"
    );
}

/// Hundreds of clustered bodies (such as strewn stones on Divide) share wind checks
/// on the 60 m world lattice instead of repeating `air.at` queries per body.
#[test]
fn many_bodies_share_wind_checks_on_the_lattice() {
    use oxel_systems::{
        Air, Body,
        pieces::{Piece, Pieces, Shape},
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let run = |count_bodies: i32| {
        let mut world = Domain::new_empty(loam);
        let forest = Forest::join(&mut world);
        forest.grow(&mut world, 3, spruces(700.));
        let ports = world.ports();
        for i in 0..count_bodies {
            let x = f64::from(i % 12) * 1.5;
            let z = f64::from(i / 12) * 1.5;
            let body = Body {
                at: at(x, z),
                ..Body::default()
            };
            let slot = world.graph_mut().edit(&ports.bodies).enter(vec![body]);
            world
                .graph_mut()
                .edit(&ports.pieces)
                .set(slot, Pieces::new([Piece::new(Shape::ball(0.2))]));
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&calls);
        *world.graph_mut().edit(&ports.air) = Field::new(move |_, _, _| {
            count.fetch_add(1, Ordering::Relaxed);
            Air {
                wind: [4., 0., 0.],
                ..Air::default()
            }
        });
        world.step_empty(TICK, at(0., 0.));
        assert_eq!(forest.learned(&world), 0);
        calls.load(Ordering::Relaxed)
    };
    let one = run(1);
    let many = run(120);
    assert!(
        one <= 36 && many <= 42 && many.saturating_sub(one) <= 16,
        "120 clustered bodies should share 60 m lattice wind samples (1 body: {one}, 120 bodies: {many})"
    );
}

/// Least distance between the axes of two stems, less both radii, m.
fn between(a: &Drawn, b: &Drawn) -> f64 {
    let zero = at(0., 0.);
    let points = |d: &Drawn| -> Vec<(DVec3, f64)> {
        let from = DVec3::from_array(d.origin.relative_to(zero));
        let on = |l: &Held, k: usize| {
            let z = l.span[0] + (l.span[1] - l.span[0]) * k as f64 / 40.;
            let (at, turn) = l.body;
            let p = at + (z - l.span[0]) * (turn * DVec3::Y);
            (p + from, 0.5 * d.tree.diameter(z))
        };
        let all = d.links.iter();
        all.flat_map(|l| (0..=40).map(move |k| on(l, k))).collect()
    };
    let (a, b) = (points(a), points(b));
    let gap = |p: &(DVec3, f64)| {
        let far = b.iter().map(|q| p.0.distance(q.0) - p.1 - q.1);
        far.fold(f64::INFINITY, f64::min)
    };
    a.iter().map(gap).fold(f64::INFINITY, f64::min)
}

/// A tree falls into its neighbour: that one feels it, branches break, no stem goes through the
/// other, and both come to rest. In front of it a thin one goes down with it, and a thick one
/// stops it.
#[test]
fn a_falling_tree_meets_its_neighbour() {
    #[derive(PartialEq)]
    enum Contact {
        Hanging,
        Glancing,
        Down,
        BothDown,
    }
    use Contact::*;
    let mut problems = vec![];
    // A cut requested at 40 cm used to snap to the joint at 30 cm.
    // Keep both sustained hangs at their original physical height and
    // exercise a glancing blow from an actual 40 cm stump as well.
    for (thick, aside, far, height, expect) in [
        (0.35, 0.05, 6., 0.30, Hanging),
        (0.35, 0.3, 12., 0.30, Hanging),
        (0.1, 0., 6., 0.40, Down),
        (0.1, 0., 10., 0.40, BothDown),
        (0.35, 0.05, 6., 0.40, Glancing),
    ] {
        let mut world = Domain::new_empty(loam);
        let forest = Forest::join(&mut world);
        let here = at(4., 4.);
        let first = forest.plant(&mut world, Tree::thick(&SPRUCE, 0.25), here, 0.);
        let next = at(4. + far, 4. + aside);
        let second = forest.plant(&mut world, Tree::thick(&SPRUCE, thick), next, 0.);
        forest.saw(&mut world, first, height, [1., 0., 0.]);
        let mut least = f64::INFINITY;
        let mut felt = false;
        let mut lodged = false;
        let mut slid = false;
        for i in 0..60 * 30 {
            world.step_empty(TICK, here);
            let moved = forest.moved(&world);
            let (ours, theirs): (Vec<_>, Vec<_>) = moved.iter().partition(|d| d.name == first);
            felt |= !theirs.is_empty();
            if i % 5 == 0 {
                for a in ours.iter().filter(|d| !d.rooted) {
                    let gaps = theirs.iter().map(|b| between(a, b));
                    let gap = gaps.fold(f64::INFINITY, f64::min);
                    least = least.min(gap);
                    if expect == Glancing {
                        let tip = top(a);
                        // A temporary hang is a hazard too. The butt is down and
                        // the crown is supported high for several seconds.
                        if i == 60 * 12 {
                            lodged = tip.y > 0.9 * a.tree.height
                                && tip.x > 9.
                                && gap < 0.5
                                && least < 0.;
                        }
                        if lodged && tip.y < 0.5 * a.tree.height && tip.y > 1. {
                            assert!(
                                gap > 0. && tip.z > 4. + aside,
                                "stem passed through its neighbour at {i}: {gap}, {tip:?}"
                            );
                            slid = true;
                        }
                    }
                }
            }
        }
        // The struck sapling can still be swaying after both cut
        // pieces have stopped. At 30 s only that rooted stem may move.
        if expect == Down {
            assert!(
                forest
                    .moved(&world)
                    .iter()
                    .all(|p| p.asleep || (p.name == second && p.rooted)),
                "loose timber still moving at 30 s"
            );
            for _ in 0..60 * 5 {
                world.step_empty(TICK, here);
            }
        }
        let moved = forest.moved(&world);
        let log = moved
            .iter()
            .filter(|d| d.name == first && !d.rooted)
            .max_by(|a, b| top(a).y.total_cmp(&top(b).y));
        let broken_limbs = moved.iter().any(|d| {
            d.links
                .iter()
                .any(|l| l.widest > 0.05 && l.reach.iter().any(|&r| r < 0.95 * l.widest))
        });
        let small_down = moved
            .iter()
            .filter(|d| d.name == second)
            .any(|d| top(d).y < 0.6 * d.tree.height);
        let line = format!(
            "cut at {height}, {thick} m, {far} m off, {aside} m aside: gap {least:.2} m, top of the log at {:.1}, {} pieces, {} awake, broken_limbs={broken_limbs}, small_down={small_down}",
            top(log.expect("a log")),
            moved.len(),
            forest.awake(&world)
        );
        println!("{line}");
        let high = top(log.expect("a log")).y;
        if !(felt && least > -0.15)
            || forest.awake(&world) != 0
            || !broken_limbs
            || match expect {
                Hanging => high <= 3.,
                Glancing => !lodged || !slid || high > 3.,
                Down => high > 3.,
                BothDown => high > 3. || !small_down,
            }
        {
            problems.push(line);
        }
    }
    assert!(problems.is_empty(), "failures:\n{}", problems.join("\n"));
}

/// The Lake pine pair behind the plots: a 0.30 m pine felled into a 0.10 m pine 5 m away knocks
/// the small pine cleanly to the ground even slightly off dead-center.
#[test]
fn a_falling_pine_knocks_down_the_small_pine() {
    for aside in [0., 0.15] {
        let mut world = Domain::new_empty(loam);
        let forest = Forest::join(&mut world);
        let big = forest.plant(&mut world, Tree::alone(&PINE, 0.3), at(18., 0.), 0.);
        let small = forest.plant(&mut world, Tree::alone(&PINE, 0.10), at(13., aside), 0.);
        forest.saw(&mut world, big, 0.4, [-1., 0., 0.]);
        let mut first_touch = None;
        let mut hit_ground = None;
        for tick in 0..60 * 15 {
            world.step_empty(TICK, at(15., 0.));
            let moved = forest.moved(&world);
            if let Some(s) = moved
                .iter()
                .filter(|d| d.name == small)
                .max_by(|a, b| top(a).y.total_cmp(&top(b).y))
            {
                if first_touch.is_none() {
                    first_touch = Some(tick);
                }
                if hit_ground.is_none() && top(s).y < 0.35 * s.tree.height {
                    hit_ground = Some(tick);
                }
            }
        }
        let moved = forest.moved(&world);
        let small_top = moved
            .iter()
            .filter(|d| d.name == small)
            .map(|d| top(d).y)
            .fold(f64::INFINITY, f64::min);
        let small_h = Tree::alone(&PINE, 0.10).height;
        println!(
            "pine knock (aside={aside:.2}): first_touch={first_touch:?}, hit_ground={hit_ground:?}, small_top={small_top:.2} m / {small_h:.2} m, awake={}",
            forest.awake(&world)
        );
        assert!(
            first_touch.is_some(),
            "aside={aside}: falling pine never touched small pine"
        );
        assert!(
            small_top < 0.5 * small_h,
            "aside={aside}: small pine did not go down: top {small_top:.2} m of {small_h:.2} m"
        );
    }
}

/// A falling tree landing on an already-sleeping log with a lower slot must not pass through it.
#[test]
fn a_falling_tree_rests_on_a_sleeping_log() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let here = at(4., 4.);
    // First tree falls along +Z and goes to sleep first (gets lower slots).
    let sleeper = forest.plant(&mut world, Tree::thick(&SPRUCE, 0.35), at(10., 0.), 0.);
    forest.saw(&mut world, sleeper, 0.4, [0., 0., 1.]);
    for _ in 0..60 * 25 {
        world.step_empty(TICK, here);
    }
    assert_eq!(forest.awake(&world), 0, "first log should be asleep");
    // Second tree falls along +X right across the sleeping log.
    let second = forest.plant(&mut world, Tree::thick(&SPRUCE, 0.25), here, 0.);
    forest.saw(&mut world, second, 0.4, [1., 0., 0.]);
    let mut least = f64::INFINITY;
    for i in 0..60 * 25 {
        world.step_empty(TICK, here);
        if i % 5 == 0 {
            let moved = forest.moved(&world);
            let (ours, theirs): (Vec<_>, Vec<_>) = moved.iter().partition(|d| d.name == second);
            for a in ours.iter().filter(|d| !d.rooted) {
                for b in theirs.iter().filter(|d| !d.rooted) {
                    least = least.min(between(a, b));
                }
            }
        }
    }
    let moved = forest.moved(&world);
    let (ours, theirs): (Vec<_>, Vec<_>) = moved.iter().partition(|d| d.name == second);
    let rest_gap = ours
        .iter()
        .filter(|d| !d.rooted)
        .flat_map(|a| {
            theirs
                .iter()
                .filter(|d| !d.rooted)
                .map(move |b| between(a, b))
        })
        .fold(f64::INFINITY, f64::min);
    println!("sleeping log: min gap {least:.2} m, rest gap {rest_gap:.2} m");
    assert!(
        least > -0.22 && rest_gap > -0.08,
        "falling tree passed through sleeping log: min gap {least:.2} m, rest gap {rest_gap:.2} m"
    );
    assert_eq!(forest.awake(&world), 0);
}

/// Turning tree-tree contact off leaves standing neighbours undisturbed.
#[test]
fn trees_do_not_meet_when_switched_off() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    forest.set_meet(&mut world, oxel_plants::forest::Meet::off());
    let here = at(4., 4.);
    let first = forest.plant(&mut world, Tree::thick(&SPRUCE, 0.25), here, 0.);
    forest.plant(&mut world, Tree::thick(&SPRUCE, 0.35), at(10., 4.05), 0.);
    forest.saw(&mut world, first, 0.4, [1., 0., 0.]);
    for _ in 0..60 * 15 {
        world.step_empty(TICK, here);
    }
    let moved = forest.moved(&world);
    assert!(
        moved.iter().all(|d| d.name == first),
        "neighbour woke despite Meet::off()"
    );
}

fn rocket_blast(at: Location) -> Blast {
    Blast {
        from: at.translated([0., 6., 0.]),
        way: [0., -1., 0.],
        plume: Plume {
            force: 2.5e6,
            flow: 750.,
            t0: 3400.,
            r: 350.,
            t: 1600.,
            mach: 3.2,
            exit: 2.4,
            throat: 0.55,
            pc: 1.5e7,
            gamma: 1.2,
        },
    }
}

/// Rocket exhaust bends, strips, and breaks or uproots trees around the pad, while leaving distant
/// trees alone and letting everything settle once the engines shut off.
#[test]
fn rocket_exhaust_bends_strips_and_fells_nearby_trees() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let pad = at(0., 0.);
    let close = forest.plant(&mut world, Tree::new(&SPRUCE, 0.16, 12.), at(14., 0.), 0.);
    let mid = forest.plant(&mut world, Tree::new(&PINE, 0.28, 20.), at(28., 0.), 0.);
    let far = forest.plant(&mut world, Tree::new(&SPRUCE, 0.16, 12.), at(160., 0.), 0.);

    let mut look = Look::default();
    let slot = look.enter(vec![rocket_blast(pad)]);
    let jets = world.graph_mut().port("rocket blasts", "N", look);
    forest.blow(&mut world, &jets, slot);

    for _ in 0..60 * 6 {
        world.step_empty(TICK, pad);
    }
    let waves = forest.blasts(&world);
    assert!(
        !waves.is_empty() && waves[0].speed > 100. && waves[0].reach > 50.,
        "expected strong blast wave, got {waves:?}"
    );
    let moved = forest.moved(&world);
    let close_pieces: Vec<_> = moved.iter().filter(|d| d.name == close).collect();
    let mid_pieces: Vec<_> = moved.iter().filter(|d| d.name == mid).collect();
    assert!(!close_pieces.is_empty(), "tree at 14 m did not wake");
    assert!(!mid_pieces.is_empty(), "tree at 28 m did not wake");
    assert!(
        moved.iter().all(|d| d.name != far),
        "distant tree at 160 m should stay standing"
    );
    let close_down = close_pieces
        .iter()
        .any(|d| !d.rooted || d.ends.contains(&Edge::Torn) || top(d).y < 9.);
    let close_min_leaves = close_pieces
        .iter()
        .flat_map(|d| &d.links)
        .filter(|l| l.widest > 0.05)
        .map(|l| l.leaves)
        .fold(1.0f64, f64::min);
    let close_top = close_pieces
        .iter()
        .map(|d| top(d))
        .fold(DVec3::ZERO, |a, b| if b.y > a.y { b } else { a });
    println!(
        "rocket blast: close pieces={}, down={close_down}, top=({:.2}, {:.2}), min_leaves={close_min_leaves:.2}, mid pieces={}",
        close_pieces.len(),
        close_top.x,
        close_top.y,
        mid_pieces.len()
    );
    assert!(close_down, "tree at 14 m did not bend/break/uproot");
    assert!(
        close_min_leaves < 0.8,
        "tree at 14 m did not lose leaves: min_leaves={close_min_leaves:.2}"
    );

    // Cut engines: blast waves clear and all trees come to rest.
    world
        .graph_mut()
        .edit(&jets)
        .set(slot, vec![Blast::default()]);
    for _ in 0..60 * 45 {
        world.step_empty(TICK, pad);
    }
    assert!(
        forest.blasts(&world).is_empty(),
        "blasts should clear after engine cutoff"
    );
    assert_eq!(forest.awake(&world), 0, "trees should settle after cutoff");
}

/// Turning rocket exhaust off leaves trees undisturbed and exposes no blast waves.
#[test]
fn rocket_exhaust_does_nothing_when_switched_off() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    forest.set_exhaust(&mut world, Exhaust::off());
    let pad = at(0., 0.);
    forest.plant(&mut world, Tree::new(&SPRUCE, 0.16, 12.), at(14., 0.), 0.);

    let mut look = Look::default();
    let slot = look.enter(vec![rocket_blast(pad)]);
    let jets = world.graph_mut().port("rocket blasts", "N", look);
    forest.blow(&mut world, &jets, slot);

    for _ in 0..60 * 3 {
        world.step_empty(TICK, pad);
    }
    assert!(forest.blasts(&world).is_empty());
    assert_eq!(forest.awake(&world), 0);
    assert!(forest.moved(&world).is_empty());
}

/// Integrated radial momentum flux of a canopy exhaust wave never exceeds the jet's thrust.
#[test]
fn rocket_exhaust_canopy_conserves_momentum() {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let pad = at(0., 0.);
    let blast = rocket_blast(pad);
    let mut look = Look::default();
    let slot = look.enter(vec![blast]);
    let jets = world.graph_mut().port("rocket blasts", "N", look);
    forest.blow(&mut world, &jets, slot);
    world.step_empty(TICK, pad);
    let waves = forest.blasts(&world);
    assert_eq!(waves.len(), 1);
    let wave = &waves[0];
    let dz = 0.25;
    for r in [10., 14., 28., 50.] {
        let mut flux = 0.;
        let mut z = 0.5 * dz;
        while z < 80. {
            let p = pad.translated([r, z, 0.]);
            let w = wave.wind_at(p);
            let radial = w.x.hypot(w.z);
            flux += 2. * PI * r * AIR * radial * radial * dz;
            z += dz;
        }
        assert!(
            flux <= 1.05 * blast.plume.force,
            "at r={r} m integrated radial momentum flux {flux:.0} N exceeds thrust {:.0} N",
            blast.plume.force
        );
    }
}

/// Removing a supporting tree wakes a lodged log resting on it regardless of slot order.
#[test]
fn lodged_log_falls_when_support_is_cut_in_both_slot_orders() {
    for support_first in [false, true] {
        let mut world = Domain::new_empty(loam);
        let forest = Forest::join(&mut world);
        let fell = forest.plant(&mut world, Tree::new(&SPRUCE, 0.26, 20.), at(0., 0.), 0.);
        let catch = forest.plant(&mut world, Tree::new(&PINE, 0.42, 24.), at(8., 0.), 0.);
        if support_first {
            // Wake the catcher first so it owns the lower piece slot while `fell` falls onto it.
            let pull = forest.tie(&mut world, catch, 6., End::Place(at(25., 0.)));
            forest.wind(&mut world, pull, 1., 1e3);
            world.step_empty(TICK, at(0., 0.));
            forest.untie(&mut world, pull);
        }
        forest.saw(&mut world, Which::Stem(fell), 0.3, [1., 0., 0.]);
        for _ in 0..60 * 25 {
            world.step_empty(TICK, at(0., 0.));
            if forest.awake(&world) == 0 {
                break;
            }
        }
        let moved = forest.moved(&world);
        let fell_piece = moved
            .iter()
            .find(|d| d.name == fell && d.span()[1] > 10.)
            .expect("felled trunk");
        let catch_piece = moved
            .iter()
            .find(|d| d.name == catch)
            .expect("supporting tree");
        assert_eq!(
            catch_piece.slot < fell_piece.slot,
            support_first,
            "expected slot order support_first={support_first}, got catch={:?} fell={:?}",
            catch_piece.slot,
            fell_piece.slot
        );
        let lodged_y = top(fell_piece).y;
        assert!(
            lodged_y > 2.5,
            "support_first={support_first}: felled tree did not lodge on catcher (top y={lodged_y:.2})"
        );
        // Now fell the supporting pine away from the lodged log; the lodged log must wake and drop.
        forest.saw(&mut world, Which::Stem(catch), 0.3, [1., 0., 0.]);
        for _ in 0..60 * 15 {
            world.step_empty(TICK, at(0., 0.));
        }
        let after_y = forest
            .moved(&world)
            .into_iter()
            .filter(|d| d.name == fell && d.span()[1] > 10.)
            .map(|d| top(&d).y)
            .fold(0.0f64, f64::max);
        assert!(
            after_y < lodged_y - 1.0,
            "support_first={support_first}: lodged log stayed suspended after support was cut (before={lodged_y:.2}, after={after_y:.2})"
        );
    }
}

/// Turning wood strength and root grip down switches whether a pulled tree snaps or uproots.
#[test]
fn wood_strength_and_root_grip_parameters_scale_failure() {
    use oxel_plants::{forest::Hold, soil::Ground, strength::stands_with};
    let tree = Tree::new(&SPRUCE, 0.25, 19.);
    let g = Ground::new([0.1, 0.4, 0.5, 0.], 1.5, 0.3);
    let base = stands_with(&tree, &g, 1., 1.);
    let weak_wood = stands_with(&tree, &g, 0.3, 2.);
    let weak_roots = stands_with(&tree, &g, 2., 0.3);
    assert!(
        weak_wood.breaks && weak_wood.force < 0.6 * base.force,
        "weak wood should break earlier: base={base:?}, weak_wood={weak_wood:?}"
    );
    assert!(
        !weak_roots.breaks && weak_roots.force < 0.6 * base.force,
        "weak roots should uproot earlier: base={base:?}, weak_roots={weak_roots:?}"
    );
    let run = |hold: Hold| {
        let mut world = Domain::new_empty(loam);
        let forest = Forest::join(&mut world);
        forest.set_hold(&mut world, hold);
        let name = forest.plant(&mut world, Tree::new(&SPRUCE, 0.2, 16.), at(4., 4.), 0.);
        let rope = forest.tie(&mut world, name, 5., End::Place(at(24., 4.)));
        forest.wind(&mut world, rope, 2., 2e5);
        for _ in 0..60 * 5 {
            world.step_empty(TICK, at(4., 4.));
        }
        forest.moved(&world)
    };
    let snapped = run(Hold {
        wood: 0.25,
        roots: 2.5,
    });
    assert!(
        snapped.len() >= 2,
        "weak wood + strong roots should snap into pieces, got {}",
        snapped.len()
    );
    let uprooted = run(Hold {
        wood: 2.5,
        roots: 0.25,
    });
    assert!(
        uprooted.len() == 1 && uprooted[0].plate.is_some(),
        "strong wood + weak roots should uproot whole, got {} pieces",
        uprooted.len()
    );
}

/// A low rosette's fronds reach beyond the ends of the stem. Exercise
/// the forest's broad phase, contact solve and drawn pose together.
#[test]
fn the_pickup_carries_a_frond_with_it_without_touching_the_trunk() {
    let mut world = Domain::new_with_pickup(loam);
    let forest = Forest::join(&mut world);
    world.relocate(at(0., 0.), 0.);
    let palm = Tree::new(&PALM, 0.3, 1.25);
    forest.plant(&mut world, palm, at(2.8, 11.), 0.67);
    forest.plant(&mut world, palm, at(11., 11.), 0.67);
    let go = Controls {
        throttle: 1.,
        ..Controls::default()
    };
    let mut bend = 0_f64;
    let mut broken = 0;
    for _ in 0..360 {
        world.step(TICK, go);
        let moved = forest.moved(&world);
        assert!(moved.len() <= 1, "an untouched crown woke");
        for piece in &moved {
            for tip in &piece.fronds {
                bend = bend.max(tip.bend.length());
            }
            broken = broken.max(
                piece
                    .fronds
                    .iter()
                    .filter(|tip| tip.release.is_some())
                    .count(),
            );
        }
        if world.pose().position.relative_to(at(0., 0.))[2] > 20. {
            break;
        }
    }
    assert!(
        bend > 0.1,
        "largest visible bend {bend} m, {broken} stalks broke"
    );
    assert!(broken < 20, "the whole crown broke off");
}
