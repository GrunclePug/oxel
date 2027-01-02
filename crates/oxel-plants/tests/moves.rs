//! Laws that a moving tree must keep, whatever it hits.
use oxel_plants::{around::*, beam::Chain, math::*, moving::*, roots::*, soil::Ground, species::*};
use oxel_systems::pieces::{Gives, Piece};

/// The front of a car between two corners.
fn sheet(low: DVec3, high: DVec3) -> Shape {
    Shape::of(&Piece::block([low.to_array(), high.to_array()]).gives(Gives::SHEET))
}

const DT: f64 = 1. / 240.;
fn loam() -> Ground {
    Ground::new([0.1, 0.35, 0.55, 0.], 1.2, 0.3)
}
fn planted(tree: &Tree) -> Moving {
    let (home, now) = (loam(), loam().strata());
    Moving::whole(tree, DVec3::ZERO, Roots::grow(tree, &home, |_| now, &LAW))
}
fn still(tree: &Moving) -> Around {
    Around::of(tree, |_| Bed::flat(0.), |_| None, |_| DVec3::ZERO)
}
fn rope(on: f64, far: f64, winds: f64) -> Cable {
    Cable {
        on,
        to: dvec3(far, 0., 0.),
        guest: None,
        long: far.hypot(on),
        stiff: 2e5,
        winds,
        most: 1e6,
        pull: 0.,
    }
}

/// Nothing pushes it, so it stands where it stood.
#[test]
fn a_tree_stands_still() {
    let mut t = planted(&Tree::new(&SPRUCE, 0.3, 25.4));
    let around = still(&t);
    for _ in 0..480 {
        t.step(DT, &around, &mut [], &mut []);
    }
    assert!(t.at.length() < 2e-3, "{:?}", t.at);
    assert!(t.lean() < 1e-6 && t.still());
}

/// Let go, it sways as slowly as the same stem solved as an eigenvalue.
#[test]
fn it_sways_with_its_own_period() {
    let tree = Tree::new(&SPRUCE, 0.38, 24.6);
    let mut t = planted(&tree);
    let around = still(&t);
    let mut x = vec![];
    for i in 0..240 * 25 {
        let mut pulls = [Cable {
            stiff: 40.,
            ..rope(12., 30., 1.)
        }];
        let ropes = if i < 240 * 5 {
            &mut pulls[..]
        } else {
            &mut [][..]
        };
        ropes.iter_mut().for_each(|r| r.long = 0.);
        t.step(DT, &around, &mut [], ropes);
        x.push(t.point(24.)[0].x);
    }
    // Whole sways between the first and the last time it comes through the middle.
    let sways = &x[240 * 6..];
    let middle = sways.iter().sum::<f64>() / sways.len() as f64;
    let ups: Vec<_> = (1..sways.len())
        .filter(|&i| sways[i - 1] < middle && sways[i] >= middle)
        .collect();
    let period = (ups[ups.len() - 1] - ups[0]) as f64 / (ups.len() - 1) as f64 * DT;
    // Roots that hardly move are stiffer than a slow pull finds them.
    let [low, high] = [1e15, oxel_plants::strength::rocks(&tree, &loam())]
        .map(|ground| Chain::new(&tree, 40, ground).period(STANDARD_GRAVITY));
    assert!(
        (0.98 * low..1.02 * high).contains(&period),
        "{period} s, {low} to {high}"
    );
}

/// What a tree gets is what others gave, in all its motions.
#[test]
fn momentum_is_what_came_in() {
    let mut t = planted(&Tree::new(&PINE, 0.2, 14.));
    t.plate = None;
    t.at.y = 3.;
    for (i, l) in t.links.iter_mut().enumerate() {
        l.spin = dvec3(0.5, 0.3 * i as f64, -1. + 0.2 * i as f64);
    }
    let before = t.momentum(DVec3::ZERO)[0];
    t.begin();
    for _ in 0..240 {
        let around = still(&t);
        t.step(DT, &around, &mut [], &mut []);
    }
    let got = t.momentum(DVec3::ZERO)[0] - before;
    let moved = t.books.weight.length();
    assert!(
        (got - t.books.sum()).length() < 1e-9 * moved,
        "{got} {:?}",
        t.books
    );
    assert!(t.books.ground.y > 0.2 * moved);
}

/// A saw and a break leave both parts just as they moved.
#[test]
fn parting_changes_no_motion() {
    let mut t = planted(&Tree::new(&PINE, 0.2, 14.));
    for (i, l) in t.links.iter_mut().enumerate() {
        l.spin = dvec3(0.1, 0., -0.3 + 0.02 * i as f64);
    }
    let (mass, [p, l], e) = (t.mass(), t.momentum(DVec3::ZERO), t.energy()[0]);
    for z in [0.5, 3.2, 9.] {
        let mut a = t.clone();
        let b = a.part(z).expect("it reaches that high");
        let sum = |f: fn(&Moving) -> DVec3| f(&a) + f(&b);
        assert!(((a.mass() + b.mass()) / mass - 1.).abs() < 1e-9);
        let q = sum(|t| t.momentum(DVec3::ZERO)[0]);
        let m = sum(|t| t.momentum(DVec3::ZERO)[1]);
        assert!((q - p).length() < 1e-3 * p.length(), "{z}: {q} {p}");
        assert!((m - l).length() < 1e-3 * l.length(), "{z}: {m} {l}");
        assert!(((a.energy()[0] + b.energy()[0]) / e - 1.).abs() < 1e-3);
    }
}

/// Pulled over it falls, lies on its limbs and comes to rest. They give back no
/// more than a tenth of the fall.
#[test]
fn it_falls_and_lies_still() {
    let mut t = planted(&Tree::new(&SPRUCE, 0.2, 17.));
    let mut ropes = [rope(6., 40., 0.5)];
    let mut most = f64::INFINITY;
    let high = t.energy()[1];
    for i in 0..240 * 25 {
        let around = still(&t);
        let falls = t.lean() > 0.7;
        t.step(
            DT,
            &around,
            &mut [],
            if falls { &mut [] } else { &mut ropes },
        );
        let e: f64 = t.energy().iter().sum();
        if falls {
            assert!(e < most + 0.1 * high, "{e} after {most} at {i}");
            most = most.min(e);
        }
    }
    assert!(t.still(), "{:?}", t.energy());
    let up = t.joints();
    assert!(up.iter().all(|p| (-0.1..1.5).contains(&p.y)), "{up:.2?}");
}

/// A cable drags a tree out of its pit. The plate goes along on the ground, and
/// with the tree at rest again nothing holds it to the pit.
#[test]
fn a_plate_leaves_its_pit() {
    let mut t = planted(&Tree::new(&SPRUCE, 0.15, 10.));
    let mut ropes = [rope(1., 25., 1.)];
    for i in 0..60 * 40 {
        let around = still(&t);
        let pulls = if i < 60 * 15 { &mut ropes[..] } else { &mut [] };
        t.step(1. / 60., &around, &mut [], pulls);
    }
    let plate = t.plate.as_ref().expect("a plate");
    assert!(plate.roots.is_none() && t.at.x > 2., "{:?}", t.at);
    assert!(t.still() && t.at.y.abs() < plate.radius, "{:?}", t.at);
}

/// A block that flies along X, 500 kg.
fn block(at: DVec3, half: DVec3, speed: f64) -> Guest {
    Guest {
        name: 0,
        at,
        turn: DQuat::IDENTITY,
        speed: speed * DVec3::X,
        spin: DVec3::ZERO,
        mobility: std::array::from_fn(|i| {
            std::array::from_fn(|j| f64::from(i == j && i < 3) / 500.)
        }),
        shapes: vec![sheet(-half, half)],
        size: half.length(),
        got: [DVec3::ZERO; 2],
    }
}

/// A trunk sends back whatever flies against it, plates too that are through it before
/// their middle has touched, and throws none of them up.
#[test]
fn a_trunk_stops_what_is_thin() {
    for half in [0.03, 0.1, 0.3, 1.] {
        for speed in [5., 12., 30., 60.] {
            let mut tree = planted(&Tree::new(&SPRUCE, 0.45, 28.));
            let size = dvec3(half, 0.5, 0.5);
            let mut guest = [block(dvec3(-half - 0.4, 1.2, 0.), size, speed)];
            for _ in 0..240 {
                tree.once(DT / 2., &still(&tree), &mut guest, &mut []);
                guest[0].drift(DT / 2.);
            }
            let v = guest[0].speed;
            assert!(
                (-0.3 * speed..0.1 * speed).contains(&v.x),
                "{half} m, {speed} m/s: {v:.2}"
            );
            assert!(v.y.abs() < 0.2 * speed, "{half} m, {speed} m/s: {v:.2}");
        }
    }
}

/// What it has beyond flying as a whole, J.
fn inner(t: &Moving) -> f64 {
    let [moves, _, bends] = t.energy();
    moves + bends - 0.5 * t.momentum(t.at)[0].length_squared() / t.mass()
}
fn nowhere(t: &Moving) -> Around {
    Around::of(t, |_| Bed::flat(-1e4), |_| None, |_| DVec3::ZERO)
}

/// Both ends of a sawn log are held. No winch turns when the cables take up the slack.
#[test]
fn a_taut_cable_cannot_launch_a_log() {
    let tree = Tree::new(&PINE, 0.15, 24.);
    let mut log = Moving::trunk(&tree, DVec3::ZERO, DQuat::from_rotation_z(-0.5 * PI));
    log.part(8.).expect("the cut");
    log.speed = DVec3::Z;
    let mut cables = vec![];
    for on in log.span() {
        for way in [DVec3::Z, -DVec3::Z] {
            cables.push(Cable {
                to: log.point(on)[0] + way,
                long: 1.,
                stiff: 1.1e7,
                most: 1.5e5,
                ..rope(on, 1., 0.)
            });
        }
    }
    let total = |log: &Moving| log.energy().iter().sum::<f64>();
    let first = total(&log);
    for _ in 0..12 {
        log.step(1. / 60., &nowhere(&log), &mut [], &mut cables);
        assert!(total(&log) <= first, "{first} J became {} J", total(&log));
    }
}

/// A wheel brushes a severed spruce tip on the Divide. Even this light a
/// piece must get its motion from the wheel, including when it spins.
#[test]
fn a_wheel_cannot_give_more_than_it_loses() {
    let tree = Tree::new(&SPRUCE, 0.024, 1.6);
    let radius = 0.44;
    let tyre = Shape::of(&Piece::new(oxel_systems::pieces::Shape::ball(radius)).gives(Gives::TYRE));
    for (speed, depth) in [(0., 0.), (10., 0.002), (0., 0.005)] {
        let mut stem = Moving::trunk(&tree, DVec3::ZERO, DQuat::IDENTITY);
        let mut top = stem.part(1.22).unwrap();
        top.speed = speed * DVec3::X;
        let mid = 0.5 * top.span().iter().sum::<f64>();
        let gap = radius + 0.5 * tree.diameter(mid) - depth;
        let at = top.point(mid)[0] - gap * DVec3::X;
        let mut wheel = [Guest {
            shapes: vec![tyre],
            ..block(at, DVec3::splat(radius), 18.)
        }];
        let energy = |top: &Moving, g: &Guest| {
            top.energy().iter().sum::<f64>() + 0.5 * g.mass() * g.speed.length_squared()
        };
        // Give back even the full energy of the initial compression.
        let first = energy(&top, &wheel[0]) + 0.5 * tyre.stiff * depth * depth;
        let mut left = 0.012_f64;
        while left > 0. {
            let dt = left.min(DT / 2.);
            let at = wheel[0].at;
            top.once(dt, &nowhere(&top), &mut wheel, &mut []);
            assert_eq!(wheel[0].at, at);
            let gain = energy(&top, &wheel[0]) - first;
            assert!(
                gain < 1e-6,
                "at {speed} m/s and {depth} m the pair gained {gain} J"
            );
            wheel[0].drift(dt);
            left -= dt;
        }
        assert!(wheel[0].got[0].length() > 0.);
        assert!(top.links[0].spin.length() > 0.);
        assert!((top.books.guests + wheel[0].got[0]).length() < 1e-10);
    }
}

/// A blow on the Divide left a short stump twisted about its axis. While
/// it flies the joint can spend the work stored in it, never add to it.
#[test]
fn a_broken_stump_can_unwind() {
    let tree = Tree::new(&SPRUCE, 0.038, 2.82);
    let (home, now) = (loam(), loam().strata());
    for (twist, torn) in [(0.06, false), (0.02, true)] {
        // The ordinary step of a blow and the shortest one for spinning wood.
        for dt in [1. / 480., 1. / 1920.] {
            let roots = Roots::grow(&tree, &home, |_| now, &LAW);
            let mut stump = Moving::struck(&tree, DVec3::ZERO, roots, 0.5);
            stump.part(0.271).expect("two links below the break");
            stump.plate.as_mut().expect("root plate").roots = None;
            stump.weigh(15.76);
            stump.links[1].turn = DQuat::from_rotation_y(twist);
            let stored = inner(&stump);
            if torn {
                stump.links[1].tear = Some(Tear {
                    open: 0.,
                    most: 0.,
                    parts: tree.folds(),
                    way: DVec3::Y,
                    energy: stored,
                });
            }
            let mut time = 0.;
            while time < DT {
                stump.step(dt, &nowhere(&stump), &mut [], &mut []);
                time += dt;
                let left = inner(&stump);
                assert!(
                    left <= stored,
                    "{left} J from {stored} J at {time} s, torn {torn}, dt {dt}"
                );
            }
        }
    }
}

/// Nothing makes a piece of a stem that flies whirl about faster and faster, however
/// light it is.
#[test]
fn a_piece_that_whirls_gets_no_work() {
    for long in [0.3, 3.8, 9.] {
        for spin in [2., 10., 30., 80., 400.] {
            let tree = Tree::new(&SPRUCE, 0.12, 12.);
            let mut piece = Moving::trunk(&tree, DVec3::ZERO, DQuat::from_rotation_z(0.4 * PI));
            piece.part(long).expect("two parts");
            let whirl = spin * dvec3(0.1, 1., 0.2).normalize();
            piece.links.iter_mut().for_each(|l| l.spin = whirl);
            let first = inner(&piece);
            for _ in 0..60 {
                piece.step(1. / 60., &nowhere(&piece), &mut [], &mut []);
                assert!(inner(&piece) < 1.03 * first, "{long} m, {spin} rad/s");
            }
        }
    }
}

/// Whatever edge or corner of a box meets a log, and wherever, both together never have
/// more than before.
#[test]
fn a_blow_makes_no_work() {
    let half = dvec3(1., 0.45, 2.2);
    let mut met = 0;
    for seed in 0..120 {
        let mut dice = Draw(seed);
        let mut any = || [0; 3].map(|_| 2. * dice.next() - 1.);
        let [turn, tilt] = [(); 2].map(|_| DQuat::from_scaled_axis(3. * DVec3::from(any())));
        let (way, aim) = (DVec3::from(any()).normalize(), DVec3::from(any()));
        let tree = Tree::new(&SPRUCE, [0.12, 0.45][seed as usize % 2], 12.);
        let mut log = Moving::trunk(&tree, DVec3::ZERO, turn);
        let hit = log.point(6. + 5.5 * aim.x)[0] + 0.6 * half * aim;
        let mut truck = block(hit - 3. * way, half, 0.);
        (truck.turn, truck.speed) = (tilt, 20. * way);
        let has = |log: &Moving, truck: &Guest| {
            let falls = truck.speed.length_squared();
            log.energy().iter().sum::<f64>() + 250. * falls
        };
        let first = has(&log, &truck);
        let mut truck = [truck];
        for _ in 0..240 {
            log.once(DT / 2., &nowhere(&log), &mut truck, &mut []);
            truck[0].drift(DT / 2.);
            met += usize::from(log.is_touched());
            let now = has(&log, &truck[0]);
            assert!(
                now < first + 0.05 * 1e5,
                "seed {seed}: {now:.0} of {first:.0} J"
            );
        }
    }
    assert!(met > 1000, "{met}");
}

/// A log that is hit on its end stops a block on a stretch as short as one across its way.
#[test]
fn a_log_is_as_hard_on_its_end() {
    let lying = |turn: DQuat, at: DVec3| Moving::trunk(&Tree::new(&SPRUCE, 0.4, 25.), at, turn);
    let along = lying(DQuat::from_rotation_z(-0.5 * PI), dvec3(0., 0.5, 0.));
    let across = lying(DQuat::from_rotation_x(0.5 * PI), dvec3(0.2, 0.5, -3.));
    let deep = [(along, 0.), (across, 3.)].map(|(mut log, hit)| {
        let mut guest = [block(dvec3(-2.1, 0.5, 0.), dvec3(2., 0.5, 1.), 8.)];
        let mut deep = 0f64;
        for _ in 0..120 {
            log.once(DT / 2., &still(&log), &mut guest, &mut []);
            guest[0].drift(DT / 2.);
            // Its bark is half a thickness from its axis, also at the end.
            deep = deep.max(guest[0].at.x + 2. - log.point(hit)[0].x + 0.2);
        }
        deep
    });
    assert!(
        deep.iter().all(|d| (0.12..0.25).contains(d)),
        "{deep:.2?} m"
    );
}

/// A tree in frozen ground that a truck hits breaks once, and both parts lie still.
#[test]
fn a_blow_breaks_it() {
    let tree = Tree::new(&BIRCH, 0.12, 12.);
    let frozen = loam().frozen(0.4, -5.);
    let now = frozen.strata();
    let roots = Roots::grow(&tree, &loam(), |_| now, &LAW);
    let mut pieces = vec![Moving::whole(&tree, DVec3::ZERO, roots)];
    let mut truck = [Guest {
        name: 0,
        at: dvec3(-3.5, 0.7, 0.),
        turn: DQuat::IDENTITY,
        speed: dvec3(15., 0., 0.),
        spin: DVec3::ZERO,
        mobility: std::array::from_fn(|i| {
            std::array::from_fn(|j| if i == j && i == 0 { 1. / 2000. } else { 0. })
        }),
        shapes: vec![sheet(dvec3(-2., -0.4, -0.9), dvec3(2., 0.4, 0.9))],
        size: 2.3,
        got: [DVec3::ZERO; 2],
    }];
    // A short bolt flies and rolls far.
    for _ in 0..240 * 30 {
        for mut piece in std::mem::take(&mut pieces) {
            let around = still(&piece);
            piece.once(DT, &around, &mut truck, &mut []);
            let top = piece.snap(0.5);
            pieces.extend([piece].into_iter().chain(top));
        }
        truck[0].drift(DT);
    }
    assert!((2..4).contains(&pieces.len()), "{} pieces", pieces.len());
    assert!(
        truck[0].speed.x > 5. && truck[0].speed.x < 14.5,
        "{:?}",
        truck[0].speed
    );
    assert!(pieces.iter().all(Moving::still));
}

/// A block that drives through the crown of a spruce that grew in the open bends the limbs on
/// its way aside, and they push back. None of them is left in there.
#[test]
fn limbs_give_way_to_a_body() {
    let tree = Tree::new(&SPRUCE, 0.12, 7.).in_the_open();
    let mut t = planted(&tree);
    let half = dvec3(1., 0.6, 0.8);
    let start = dvec3(-3.5, 1.6, 1.3);
    let mut guest = [block(start, half, 3.)];
    let (mut most, mut inside) = (0f64, 0f64);
    for _ in 0..480 {
        t.step(DT, &still(&t), &mut guest, &mut []);
        let mut foot = t.at;
        for l in &t.links {
            let mid = foot + 0.5 * l.long * l.axis();
            for (k, way) in oxel_plants::limbs::Limbs::ways().enumerate() {
                most = most.max(l.press[k].length());
                let tip = mid + l.limbs.reach[k] * (l.turn * way) + l.press[k] - guest[0].at;
                let deep = (half - tip.abs()).min_element();
                inside = inside.max(if l.limbs.reach[k] > 0.1 { deep } else { 0. });
            }
            foot += l.long * l.axis();
        }
    }
    let v = guest[0].speed;
    assert!(most > 0.2, "bent by {most:.2} m at most");
    assert!(inside < 0.3, "a tip is {inside:.2} m deep in the block");
    assert!((1.0..2.98).contains(&v.x), "{v:.2}");
}

/// Winched over in frozen ground, a green stem breaks and folds before its parts let go of
/// each other. Dry wood parts at once.
#[test]
fn green_wood_folds_and_dry_wood_snaps() {
    let folds = |tree: Tree| {
        let frozen = loam().frozen(0.5, -5.).strata();
        let roots = Roots::grow(&tree, &loam(), |_| frozen, &LAW);
        let mut t = Moving::whole(&tree, DVec3::ZERO, roots);
        let mut ropes = [rope(0.5 * tree.height, 30., 1.)];
        let mut open = 0f64;
        for i in 0..240 * 30 {
            t.step(DT, &still(&t), &mut [], &mut ropes);
            for l in &t.links {
                open = open.max(l.tear.map_or(0., |t| t.most));
            }
            if t.snap(0.5).is_some() {
                return (open.to_degrees(), i);
            }
        }
        panic!("it never parts, {open:.2} rad open");
    };
    let (green, _) = folds(Tree::new(&PINE, 0.14, 14.));
    let (dry, _) = folds(Tree::new(&PINE, 0.14, 14.).died(4.));
    assert!((30. ..60.).contains(&green), "{green:.0} degrees");
    assert!(dry < 12., "{dry:.0} degrees");
}

/// The strength against the wind is that of a slow pull, whatever the tree and the soil. It may
/// be less in frozen ground, which only wakes a tree too early.
#[test]
fn the_tightest_moment_is_the_top_of_a_slow_pull() {
    let wet = Ground::new([0., 0.1, 0.5, 0.4], 1.2, 0.7).wet_below(0.3);
    let shallow = Ground::new([0., 1., 0., 0.], 0.3, 0.1);
    let frozen = loam().frozen(0.4, -5.);
    for kind in [&SPRUCE, &PINE, &BIRCH, &OAK, &PALM] {
        for (dbh, ground, less) in [
            (0.08, loam(), 0.06),
            (0.2, wet, 0.06),
            (0.3, shallow, 0.06),
            (0.6, loam(), 0.06),
            (0.2, frozen, 0.5),
        ] {
            let tree = Tree::thick(kind, dbh);
            let now = ground.strata();
            let grown = || Roots::grow(&tree, &ground, |_| now, &LAW);
            let (arm, tight) = (0.5 * tree.height, |m: &Moment| m.holds - m.leans);
            let slow = pull_over(&tree, &mut grown(), arm, 0.7);
            let slow = slow.iter().map(tight).fold(0., f64::max);
            let fast = tight(&tightest(&tree, grown(), arm));
            assert!(
                (1. - less..1.02).contains(&(fast / slow)),
                "{} of {dbh} m: {fast:.0} N m, slowly {slow:.0}",
                kind.name
            );
        }
    }
}

/// On the moon, m/s².
const MOON: f64 = 1.62;
/// A trunk without limbs falls from 4 m in √(2h/g), and its books say what pulled at it.
#[test]
fn it_falls_as_the_place_pulls() {
    for gravity in [STANDARD_GRAVITY, MOON] {
        let tree = Tree::new(&SPRUCE, 0.3, 25.4);
        let mut t = Moving::trunk(&tree, 4. * DVec3::Y, DQuat::IDENTITY);
        for link in &mut t.links {
            link.limbs.reach = Default::default();
        }
        let mut time = 0.;
        while t.at.y > 0. {
            let around = nowhere(&t).under(gravity);
            t.step(1. / 960., &around, &mut [], &mut []);
            time += 1. / 960.;
        }
        let want = (8. / gravity).sqrt();
        assert!((time / want - 1.).abs() < 0.01, "{time} s, not {want}");
        let pulled = t.books.weight.y / (-t.mass() * gravity * time);
        assert!((pulled - 1.).abs() < 1e-9, "{pulled}");
    }
}
/// A stem that weighs less sways a little faster, and less soil and plate hold a tree down.
#[test]
fn weight_slows_a_sway_and_holds_a_plate() {
    let oak = Tree::new(&OAK, 0.3, 18.);
    let period = |g| oxel_plants::sway::Sway::of(&oak, g).period;
    assert!(period(MOON) < 0.999 * period(STANDARD_GRAVITY));
    let lifts = |g| {
        let ground = loam().under(g);
        let roots = Roots::grow(&oak, &ground, |_| ground.strata(), &LAW);
        [roots.lifts(), roots.mass * g]
    };
    let ([earth, heavy], [moon, light]) = (lifts(STANDARD_GRAVITY), lifts(MOON));
    let less = earth - moon;
    // Friction in the soil goes with its weight as well, but wood and suction hold as before.
    assert!(
        less > 0.99 * (heavy - light) && moon > 0.3 * earth,
        "{moon:.0} N instead of {earth:.0}, of which {heavy:.0} is weight"
    );
}

/// The cab goes through the fronds of a young palm. Its lower edge
/// clears the growing point and its flank misses the stem by 1.9 m.
#[test]
fn fronds_above_the_bud_push_a_passing_cab() {
    for offset in [2.8, 8.] {
        let mut results = Vec::new();
        for hz in [30, 60, 144] {
            let mut tree = planted(&Tree::new(&PALM, 0.30, 1.25));
            let mut cab = [block(dvec3(-7., 1.9, offset), dvec3(1.2, 0.5, 0.9), 6.)];
            for _ in 0..3 * hz {
                tree.step(1. / f64::from(hz), &still(&tree), &mut cab, &mut []);
            }
            let push = cab[0].got[0];
            assert!((push + tree.books.guests).length() < 1e-7);
            let drag = -push.x;
            if offset > 7. {
                assert_eq!(drag, 0.);
            } else {
                assert!(
                    (1.0..500.).contains(&drag),
                    "{hz} Hz, impulse {push:.3} N s"
                );
            }
            results.push(drag);
        }
        for drag in &results {
            assert!(
                (drag - results[0]).abs() < 0.03 * results[0] + 0.1,
                "{results:?}"
            );
        }
    }
}
