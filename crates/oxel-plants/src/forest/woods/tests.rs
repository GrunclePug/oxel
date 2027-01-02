use super::*;
use crate::{around::Bed, species::SPRUCE};
use oxel_systems::pieces::{Gives, Piece as Solid, Shape as Form};

/// A bare spruce tip coming at the tyre of a spinning body. The
/// tyre is off centre so the blow changes both speed and spin.
fn tip() -> (Moving, Around) {
    let tree = Tree::new(&SPRUCE, 0.024, 1.6);
    let mut stem = Moving::trunk(&tree, DVec3::ZERO, DQuat::IDENTITY);
    let mut top = stem.part(1.22).unwrap();
    top.links[0].limbs.count = 0.;
    top.speed = -18. * DVec3::X;
    let around = Around::of(&top, |_| Bed::flat(-10.), |_| None, |_| DVec3::ZERO);
    (top, around)
}

fn wheel(top: &Moving, above: f64, radius: f64, gap: f64, offset: f64) -> Guest {
    let height = 0.5 * top.span().iter().sum::<f64>() + above;
    let arm = offset * DVec3::Y;
    let tyre = Shape::of(
        &Solid::new(Form::ball(radius))
            .at(arm.to_array())
            .gives(Gives::TYRE),
    );
    let at =
        top.point(height)[0] - (radius + 0.5 * top.tree.diameter(height) + gap) * DVec3::X - arm;
    Guest {
        name: 0,
        at,
        turn: DQuat::IDENTITY,
        speed: DVec3::ZERO,
        spin: 3. * DVec3::Y,
        mobility: std::array::from_fn(|i| {
            let m = if i < 3 { 500. } else { 80. };
            std::array::from_fn(|j| f64::from(i == j) / m)
        }),
        shapes: vec![tyre],
        size: tyre.form.reach(),
        got: [DVec3::ZERO; 2],
    }
}

fn crossing(gap: f64) -> (Moving, Around, Guest) {
    let (top, around) = tip();
    let guest = wheel(&top, 0., 0.44, gap, 0.16);
    (top, around, guest)
}

fn island(gap: f64) -> HitIsland {
    let (top, around, guest) = crossing(gap);
    // The other body already received a blow and will miss this piece.
    let mut other = wheel(&top, 0., 0.44, gap, 0.16);
    other.at.y += 2.;
    other.take([DVec3::X, DVec3::Z]);
    pair(top, around, guest, other)
}

fn pair(top: Moving, around: Around, guest: Guest, mut other: Guest) -> HitIsland {
    let slot = Slot::fixed(0);
    let visitor = |slot, guest| Visitor {
        slot,
        guest,
        held: [DVec3::ZERO; 2],
        later: Vec::new(),
        origin: Location::ZERO,
        of: None,
    };
    // Lend the bodies in reverse order so that a guest's index in
    // the solve differs from its visitor index.
    other.name = 1;
    HitIsland {
        hits: vec![Hit {
            slot,
            around,
            near: vec![1, 0],
            ropes: vec![],
            hard: true,
            wheels: false,
            since: 0.,
        }],
        bodies: BTreeMap::from([(slot, (top, Location::ZERO))]),
        visitor_indices: vec![0, 1],
        visitors: vec![visitor(slot, guest), visitor(Slot::fixed(1), other)],
        parts: 1,
        touched_pairs: vec![],
        pushed: BTreeMap::new(),
        other_gives: BTreeMap::new(),
        stopped_part: None,
    }
}

/// At the first gap only the whole step needs splitting. At the
/// second the blow itself takes several shorter steps.
#[test]
fn late_wheel_blow() {
    let dt = 1. / 480.;
    for gap in [0.0225, 0.02625] {
        let mut reference = island(gap);
        reference.step(0.5 * dt);
        assert_eq!(reference.visitors[0].guest.got, [DVec3::ZERO; 2]);
        reference.step(0.5 * dt);
        let expected = &reference.visitors[0];
        assert!(expected.guest.got.iter().all(|j| j.length() > 0.));

        let mut whole = island(gap);
        whole.step(dt);
        same_motion(&whole, &reference, dt);
    }
}

fn same_motion(whole: &HitIsland, reference: &HitIsland, dt: f64) {
    for (result, expected) in whole.visitors.iter().zip(&reference.visitors) {
        let [mean, all] = result.handoff(dt).unwrap();
        let [j, l] = expected.guest.got;
        assert_eq!(all.six, six(j, l));
        let received = halves(&mean.six);
        let [push, moment] = [0, 1].map(|i| received[i].distance(expected.held[i] / dt));
        let distance = result.guest.at.distance(expected.guest.at);
        let angle = (result.guest.turn * expected.guest.turn.conjugate())
            .to_scaled_axis()
            .length();
        assert!(
            [push, moment, distance, angle]
                .into_iter()
                .all(|e| e < 1e-12),
            "guest {} errors {push} N s, {moment} N m s, {distance} m, {angle} rad",
            result.guest.name
        );
    }
}

/// The tip hits two smaller tyres at different heights. One receives
/// a second blow after the other has already parted from the wood.
#[test]
fn two_wheels_keep_their_own_impulse_times() {
    let dt = 1. / 480.;
    let start = || {
        let (top, around) = tip();
        let first = wheel(&top, -0.09, 0.06, 0., 0.16);
        let mut other = wheel(&top, 0.09, 0.06, 0.00375, -0.10);
        other.spin = -1.5 * DVec3::Y;
        pair(top, around, first, other)
    };
    let mut reference = start();
    reference.step(0.5 * dt);
    reference.step(0.5 * dt);
    let mut whole = start();
    whole.step(dt);
    same_motion(&whole, &reference, dt);
}

#[test]
fn late_wheel_blow_on_one_piece() {
    let dt = 1. / 480.;
    let (mut piece, around, mut guest) = crossing(0.0225);
    let mut reference = island(0.0225);
    reference.step(0.5 * dt);
    reference.step(0.5 * dt);
    let expected = &reference.visitors[0].guest;
    piece.step(dt, &around, std::slice::from_mut(&mut guest), &mut []);
    assert_eq!(guest.got, expected.got);
    assert!(guest.at.distance(expected.at) < 1e-12);
    assert!(
        (guest.turn * expected.turn.conjugate())
            .to_scaled_axis()
            .length()
            < 1e-12
    );

    let (mut piece, around, mut guest) = crossing(0.0225);
    let start = (guest.at, guest.turn);
    piece.once(dt, &around, std::slice::from_mut(&mut guest), &mut []);
    assert_eq!((guest.at, guest.turn), start);
    assert_eq!(guest.got, expected.got);
    assert_eq!((guest.speed, guest.spin), (expected.speed, expected.spin));
}

/// Several pieces can strike one body out of order. Here the last
/// impulse cancels the first two after they have already moved it.
#[test]
fn guest_timing_survives_cancelling_blows() {
    let dt = 1. / 480.;
    let h = 0.25 * dt;
    let mut v = island(0.0225).visitors.remove(0);
    let mut expected = crossing(0.0225).2;
    let a = [100. * DVec3::X, 20. * DVec3::Z];
    let b = [60. * DVec3::Z, 10. * DVec3::X];
    let c = [-a[0] - b[0], -a[1] - b[1]];
    expected.drift(h);
    for j in [a, b, c] {
        expected.take(j);
        expected.drift(h);
    }
    for (t, j) in [(2. * h, b), (h, a), (3. * h, c)] {
        v.guest.take(j);
        v.later.push((t, j));
    }
    v.drift(dt);
    assert!(v.guest.at.distance(expected.at) < 1e-12);
    assert!(
        (v.guest.turn * expected.turn.conjugate())
            .to_scaled_axis()
            .length()
            < 1e-12
    );
    let [mean, all] = v.handoff(dt).unwrap();
    assert_eq!(all.six, [0.; 6]);
    let got = halves(&mean.six);
    for i in 0..2 {
        assert!(got[i].distance(0.5 * a[i] + 0.25 * b[i]) < 1e-12);
    }
}

/// The last of a row stands for all of it, and a long way to it gets short.
#[test]
fn a_row_of_trees_that_touch_is_one_group() {
    let (_, around) = tip();
    let hit = |slot, near| Hit {
        hard: false,
        wheels: false,
        slot: Slot::fixed(slot),
        around: around.clone(),
        near,
        ropes: vec![],
        since: 0.,
    };
    let hits = vec![
        hit(0, vec![]),
        hit(1, vec![0]),
        hit(2, vec![]),
        hit(3, vec![1]),
    ];
    let visitors = [0, 1].map(|slot| Visitor {
        of: Some((Slot::fixed(slot), 0.)),
        ..Visitor::default()
    });
    let groups = split_hit_islands(hits, &visitors).into_iter();
    let slots = groups.map(|group| group.iter().map(|h| h.slot.index()).collect());
    let slots: Vec<Vec<u32>> = slots.collect();
    assert_eq!(slots, [vec![2], vec![0, 1, 3]]);

    const LAST: usize = 1_000_000;
    let mut parent: Vec<usize> = (1..=LAST).chain([LAST]).collect();
    for _ in 0..20 {
        assert_eq!(root(&mut parent, 0), LAST);
    }
    assert_eq!(parent[0], LAST);
}

/// Run through a slender birch. Count motion of the pieces, including
/// spin, and the energy in their bends as well as motion of the pickup.
#[test]
fn snapping_a_birch_does_not_launch_the_pieces() {
    use crate::{forest::Forest, species::BIRCH};
    use oxel_ground::{Column, Controls, Domain};
    let speed = 70. / 3.6;
    for hz in [30, 60, 240] {
        let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column {
            hardness: 1.,
            asphalt: 1.,
            ..Column::default()
        });
        let forest = Forest::join(&mut world);
        world.relocate(Location::ZERO, 0.);
        let tree = Tree::thick(&BIRCH, 0.1);
        forest.plant(&mut world, tree, Location::new(0., 0., 6.), 0.);
        let brake = Controls {
            brake: true,
            ..Controls::default()
        };
        for _ in 0..60 {
            world.step(TURN, brake);
        }
        let ports = world.ports();
        let ease = world
            .graph()
            .look(&ports.bodies)
            .last(Domain::PICKUP)
            .expect("a pickup")[0]
            .mobility[0][0];
        let from = world.graph().now();
        let over = Span {
            from,
            to: Time(from.0 + 1),
        };
        let push = Push::at(0, [0.; 3], [0., 0., speed / ease]);
        world
            .graph_mut()
            .edit(&ports.pushes)
            .give(Domain::PICKUP, 0, push, over);

        let (mut last, mut gain, mut peak) = (f64::INFINITY, 0f64, 0f64);
        let mut broke = false;
        let dt = 1. / f64::from(hz);
        for i in 0..3 * hz + 2 {
            world.step(dt, Controls::default());
            if i < 2 {
                continue;
            }
            let woods = world.graph().look(&forest.woods);
            let mut energy = 0.5 / ease * world.pickup().expect("a pickup").speed().powi(2);
            for (_, p) in woods.pieces.iter() {
                let [kinetic, _, bent] = p.body.energy();
                energy += kinetic + bent;
                peak = peak.max((2. * kinetic / p.body.mass()).sqrt());
                broke |= p.body.span()[0] > 0.;
            }
            gain = gain.max(energy - last);
            last = energy;
        }
        println!("{hz} Hz, most gained in one tick {gain:.1} J, fastest piece {peak:.1} m/s");
        // A perfectly elastic bounce off a much heavier pickup could
        // double its speed. Allow gravity the work of dropping the
        // entire tree that fast over the whole tick.
        let fall = tree.mass() * world.pickup().expect("a pickup").gravity * 2. * speed * dt;
        assert!(
            broke && gain <= fall && peak <= 2. * speed,
            "{hz} Hz, broke {broke}, {gain} J, {peak} m/s"
        );
    }
}
