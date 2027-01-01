use super::*;
use crate::{
    LAW, Roots,
    around::{Around, Bed},
    forest::{Edge, Forest},
    grove::Name,
    moving::Moving,
    soil::Ground,
    species::{BIRCH, OAK, PINE, SPRUCE, Species},
};
use oxel_ground::{Column, Domain, Location};

fn sample(kind: &'static Species, dbh: f64, yaw: f64, leans: [f64; 2], seed: u64) -> Stem {
    Stem {
        tree: Tree::alone(kind, dbh),
        name: Name {
            tile: [0; 2],
            place: 0,
        },
        at: Location::ZERO,
        leans,
        yaw,
        seed,
    }
}

fn planted(tree: &Tree) -> Moving {
    let home = Ground::new([0.1, 0.35, 0.55, 0.], 1.2, 0.3);
    let soil = home.strata();
    Moving::whole(tree, DVec3::ZERO, Roots::grow(tree, &home, |_| soil, &LAW))
}

fn horizontal(angle: f64) -> DVec3 {
    dvec3(angle.sin(), 0., angle.cos())
}

#[test]
fn the_saw_sets_the_height_even_next_to_an_existing_joint() {
    let stem = sample(&PINE, 0.32, 0., [0.; 2], 19);
    let tree = planted(&stem.tree);
    let joint = tree.links[1].from;
    for height in [0.05, STUMP, joint - 0.04, joint, joint + 0.01] {
        let mut fixture = tree.clone();
        let log = fixture.sever(height).unwrap();
        assert!((log.span()[0] - height).abs() < 1e-8);
        let work = Survey::new(&stem, height, DVec3::ZERO, STANDARD_GRAVITY).lay(&stem, DVec3::Z);
        let mut cutting = tree.clone();
        assert!(cutting.saw(work.section(&stem.tree, tree.tough)));
        // A second joint can be folding in the same frame. Drawing
        // torn end grain there is still necessary.
        let mut bent = cutting.clone();
        for l in &mut bent.links[1..] {
            l.tear = Some(crate::moving::Tear {
                open: 0.05,
                most: 0.05,
                parts: 0.15,
                way: DVec3::X,
                energy: 1.,
            });
        }
        let piece = crate::forest::piece::Piece::new(&stem, bent, Location::ZERO);
        let drawn = piece.drawn(oxel_systems::Slot::default());
        let mut sawn = 0;
        for link in &drawn.links[1..] {
            let here = link.hinge.unwrap().sawn;
            assert_eq!(here, (link.span[0] - height).abs() < 1e-8);
            sawn += usize::from(here);
        }
        assert_eq!(sawn, 1);
        let top = cutting.part(height).unwrap();
        assert!((top.span()[0] - height).abs() < 1e-8);
        assert!((cutting.span()[1] - height).abs() < 1e-8);
        assert!(cutting.sawn.is_none() && top.sawn.is_none());
    }
}

#[test]
fn a_felling_face_meets_the_level_back_cut_on_a_leaning_tree() {
    let mut draw = Draw(0x75e1_1a97);
    for i in 0..100 {
        let lean = horizontal(draw.next() * 2. * PI) * (draw.next() * 8.).to_radians().tan();
        let stem = sample(
            [&SPRUCE, &PINE, &BIRCH, &OAK][i % 4],
            0.08 + 0.72 * draw.next(),
            draw.next() * 2. * PI,
            [lean.x, lean.z],
            draw.0,
        );
        let height =
            STUMP + 0.5 * stem.tree.diameter(STUMP) * (draw.next() * 20.).to_radians().tan();
        let survey = Survey::new(
            &stem,
            height,
            horizontal(draw.next() * 2. * PI) * 2.,
            STANDARD_GRAVITY,
        );
        let wanted = horizontal(draw.next() * 2. * PI);
        let way = survey.direction(wanted, |_| true).expect("a clear bearing");
        let work = survey.lay(&stem, way);
        let [lo, hi, back] = work.planes;
        let bow = Bow::new(&stem.tree, looks(stem.seed));
        let end = |cut: Cut| {
            let [x, z] = cut.way;
            let to = dvec3(x, 0., z);
            let v =
                bow.at(false, cut.height) + (cut.depth - 0.5 * stem.tree.diameter(cut.height)) * to;
            let up = cut.height + cut.climbs * cut.depth;
            stem.turn() * v.with_y(up)
        };
        let normal = |cut: Cut| {
            let [x, z] = cut.way;
            (stem.turn()
                * dvec3(
                    -x * cut.climbs + z * cut.bank,
                    1.,
                    -z * cut.climbs - x * cut.bank,
                ))
            .normalize()
        };
        let gap = |a: Cut, b: Cut| {
            let d = end(a) - end(b);
            d.dot(way).hypot(d.y)
        };
        assert!(gap(lo, hi) < 0.001, "offset notch {work:?}");
        assert!((end(back).y - end(lo).y).abs() < 0.001);
        assert!((normal(lo).angle_between(normal(hi)).to_degrees() - 75.).abs() < 0.01);
        assert!(normal(back).angle_between(DVec3::Y) < 1e-6);
        assert!((gap(lo, back) - (0.1 * stem.tree.dbh).min(0.03)).abs() < 0.001);
        let chord = 2.
            * (0.25 * work.diameter.powi(2)
                - (0.5 * work.diameter - work.reach(Face::Lower)).powi(2))
            .sqrt();
        assert!(chord >= 0.799 * stem.tree.dbh);
        assert!((0.19..0.21).contains(&(work.reach(Face::Lower) / work.diameter)));
    }
}

#[test]
fn saw_power_pays_for_the_swept_wood_at_all_three_rates() {
    for (species, rate) in [(&SPRUCE, 29.3), (&PINE, 24.2), (&OAK, 26.45)] {
        let stem = sample(species, 0.205, 1.2, [0.; 2], 1);
        let survey = Survey::new(&stem, STUMP, DVec3::ZERO, STANDARD_GRAVITY);
        for hz in [30, 60, 144] {
            let mut work = survey.lay(&stem, DVec3::Z);
            let mut seconds = 0.;
            let mut actual = 0.;
            let dt = 1. / f64::from(hz);
            let mut centre = 0.;
            let mut edge = 0.;
            while let Some(pass) = work.pass() {
                let used = work.feed(pass, POWER, dt);
                assert!(used > 0., "{pass:?}");
                if pass.face == Face::Back {
                    seconds += dt;
                    actual += used;
                    let [strap, depth] = work.cuts.back.unwrap().limits(pass.side);
                    let reached = if pass.backwards() { strap } else { depth };
                    let speed = (reached - pass.at).abs() / dt;
                    if reached.min(pass.at) < 0.02 * work.diameter {
                        edge = f64::max(edge, speed);
                    }
                    if (0.48..0.52).contains(&(pass.at / work.diameter)) {
                        centre = speed;
                    }
                }
                assert!(seconds < 100.);
            }
            let area = segment(
                stem.tree.diameter(work.plane(Face::Back).height),
                work.plane(Face::Back).depth,
            );
            assert!((actual / (area * specific_work(&stem.tree)) - 1.).abs() < 1e-6);
            let measured = area * 1e4 / seconds;
            assert!(
                (measured / rate - 1.).abs() < 0.05,
                "{hz} Hz, {measured:.3} cm²/s"
            );
            assert!(
                edge > 2. * centre && centre > 0.,
                "{} at {hz} Hz, edge {edge} centre {centre}",
                species.shape
            );
        }
    }
}

#[test]
fn another_sawyer_can_continue_the_same_tree_after_a_pause() {
    let mut world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0.1, 0.4, 0.7, 0.],
        moisture: 0.3,
        ..Column::default()
    });
    let forest = Forest::join(&mut world);
    let at = Location::new(4., 0., 4.);
    let which = forest
        .plant(&mut world, Tree::alone(&PINE, 0.14), at, 1.4)
        .into();
    let stem = forest.standing(&world, [0; 2])[0];
    let survey = Survey::new(&stem, STUMP, DVec3::ZERO, STANDARD_GRAVITY);
    let mut work = survey.lay(&stem, DVec3::X);
    let dt = 1. / 60.;
    // A sender cannot replay pre-paid work or another tree's plan.
    let mut ahead = work;
    ahead.feed(ahead.pass().unwrap(), POWER, 1.);
    let mut wrong = work;
    wrong.source.1 = wrong.source.1.wrapping_add(1);
    let fake = Stem {
        leans: [0.1, 0.],
        ..stem
    };
    let loaded = Survey::new(&fake, STUMP, DVec3::ZERO, STANDARD_GRAVITY).lay(&stem, DVec3::X);
    for forged in [ahead, wrong, loaded] {
        forest.work(&mut world, which, 4, &forged, forged.pass(), POWER);
        world.step_empty(dt, at);
        assert!(forest.sawing(&world, which).is_none());
        assert!(forest.cutting(&world).is_empty());
    }
    for i in 0..30 {
        forest.work(&mut world, which, 4, &work, work.pass(), POWER);
        if i == 0 {
            forest.work(&mut world, which, 5, &work, work.pass(), POWER);
        }
        world.step_empty(dt, at);
        work = forest.sawing(&world, which).unwrap().work;
        assert_eq!(work.operator, Some(4));
    }
    let old = work.cuts.notch[1].unwrap();
    assert!(old.depth > 0. && !work.cuts.open);
    for _ in 0..480 {
        world.step_empty(dt, at);
    }
    assert_eq!(forest.sawing(&world, which).unwrap().work, work);
    assert_eq!(forest.lay(&world, which, -DVec3::X).unwrap().work, work);
    let mut angle = 0f64;
    for _ in 0..60 * 45 {
        let Some(progress) = forest.sawing(&world, which) else {
            break;
        };
        work = progress.work;
        angle = angle.max(progress.angle);
        if progress.yielding {
            world.step_empty(dt, at);
            continue;
        }
        let lift = progress.pinched || work.needs_lift();
        let pass = if lift { None } else { work.pass() };
        forest.work(
            &mut world,
            which,
            17,
            &work,
            pass,
            if lift { 45. } else { POWER },
        );
        world.step_empty(dt, at);
    }
    let parts = forest.moved(&world);
    assert_eq!(parts.len(), 2, "angle {angle} work {work:?}");
    assert_eq!(work.operator, Some(17));
    assert!(angle > 0.04, "the hinge never rotated");
    let stump = &parts[0];
    assert!((stump.span()[1] - STUMP).abs() < 1e-6);
    assert_eq!(stump.ends[1], Edge::Sawn);
    assert_eq!(stump.end_cuts[1], parts[1].end_cuts[0]);
    assert_eq!(stump.end_cuts[1], work.cuts);
    assert!(stump.end_cuts[1].open);
    assert!(stump.end_cuts[1].notch[1].unwrap().depth > old.depth);
}

#[test]
fn the_last_holding_wood_steers_a_loaded_tree() {
    for seed in [0x9c2f_e08f, 0xd149_0a17] {
        check_lay(Draw(seed));
    }
}

fn check_lay(mut draw: Draw) {
    let mut hits = [0; 3];
    for i in 0..100 {
        let kind = [&SPRUCE, &PINE, &BIRCH, &OAK][i % 4];
        let diameter = 0.08 + 0.72 * draw.next();
        let lean = horizontal(draw.next() * 2. * PI) * (draw.next() * 8.).to_radians().tan();
        let stem = sample(
            kind,
            diameter,
            draw.next() * 2. * PI,
            [lean.x, lean.z],
            draw.0,
        );
        let want = horizontal(draw.next() * 2. * PI);
        let wind = draw.next() * 2. * horizontal(draw.next() * 2. * PI);
        let slope = (draw.next() * 20.).to_radians().tan() * horizontal(draw.next() * 2. * PI);
        let height = Survey::stump(&stem, |p| p.dot(slope));
        let survey = Survey::new(&stem, height, wind, STANDARD_GRAVITY);
        let aim = survey
            .direction(want, |_| true)
            .expect("some way downhill or along the lean");
        let mut ready = survey.lay(&stem, aim);
        // Saw to the release. Feed time is measured independently above.
        while let Some(pass) = ready.pass() {
            assert!(ready.feed(pass, POWER, 400.) > 0.);
            if ready.support && ready.cuts.back.is_some() && ready.lift < KERF {
                // At the start of the release the wedge has already
                // taken up the kerf on a tree that can sit back.
                let seated = ready.section(&stem.tree, 1.);
                ready.raise(&seated, 0., KERF * 1_200.);
            }
        }
        assert!(ready.cuts.open);
        let mut start = planted(&stem.tree);
        assert!(start.saw(ready.section(&stem.tree, start.tough)));
        for (j, hz) in [30, 60, 144].into_iter().enumerate() {
            let mut tree = start.clone();
            let mut work = ready;
            let dt = 1. / f64::from(hz);
            let mut error = 180.;
            let mut severed = false;
            let mut away = false;
            // Allow enough work to reach the rated lift even at peak load.
            let (lift, torque) = work.leverage();
            let budget = (lift * torque / (work.reach(Face::Back) * 60.)).ceil() as i32;
            for _ in 0..hz * (budget + 15) {
                if !severed && !away {
                    let cut = tree.remaining_cut().unwrap();
                    away = tree.tipping(&cut);
                    if !away {
                        work.raise(&cut, tree.opening(), 60. * dt);
                    }
                    tree.saw(work.section(&stem.tree, tree.tough));
                }
                let around = Around::of(
                    &tree,
                    |p| Bed {
                        normal: (DVec3::Y - slope).normalize(),
                        ..Bed::flat(p.dot(slope))
                    },
                    |_| None,
                    |_| wind,
                );
                tree.step(dt, &around, &mut [], &mut []);
                if let Some(top) = tree.snap(0.5) {
                    assert!(!severed && (top.span()[0] - height).abs() < 1e-4);
                    tree = top;
                    severed = true;
                }
                let to = tree.point(stem.tree.height)[0] - tree.at;
                if error == 180. && to.with_y(0.).length() > 0.75 * stem.tree.height {
                    error = to.with_y(0.).angle_between(aim).to_degrees();
                }
                if severed && error < 180. {
                    break;
                }
            }
            // The two escape paths run 135° either side of the lay.
            // A falling crown must never enter the rear half-plane.
            assert!(
                error < 90. || !severed,
                "fell backwards at {i} {hz} Hz: {error:.2}°"
            );
            if error <= 10. && severed {
                hits[j] += 1;
            } else {
                eprintln!(
                    "case {i} {hz} Hz {diameter:.3} m {}: angle {:.2}, lift {:.4}, severed {severed}, missed by {error:.2}",
                    kind.shape,
                    tree.opening(),
                    work.lift
                );
            }
        }
    }
    eprintln!("within 10 degrees: {hits:?} of 100 at 30, 60 and 144 Hz");
    assert!(hits.into_iter().all(|n| n >= 95));
}

#[test]
fn only_an_actual_bore_leaves_a_tie_at_the_rear() {
    let stem = sample(&SPRUCE, 0.55, 0., [0., 0.08], 13);
    let mut work = Survey::new(&stem, STUMP, DVec3::ZERO, STANDARD_GRAVITY).lay(&stem, DVec3::Z);
    work.strap = 0.065;
    while !work.cuts.open {
        assert!(work.feed(work.pass().unwrap(), POWER, 400.) > 0.);
    }
    let tree = &stem.tree;
    let bearing = |w: Sawing| w.section(tree, 1.);
    let before = bearing(work);
    let direct = bearing(Sawing { strap: 0., ..work });
    assert_eq!(before.split, direct.split);
    assert_eq!(before.parts, direct.parts);
    assert_eq!(before.area(0.), direct.area(0.));
    let bend = before.axis * 0.20;
    assert!(before.yields(bend) && before.yields(-bend));
    assert!(!before.pinched(-0.20));
    for _ in 0..2 {
        let bore = work.pass().unwrap();
        assert!(bore.backwards() && bore.to > 0.);
        assert!(work.feed(bore, POWER, 400.) > 0.);
    }
    let tied = bearing(work);
    assert!(tied.area(0.) < before.area(0.));
    assert!(tied.area(0.5) < tied.area(0.));
    assert!(!tied.pinched(-0.20));
    let release = work.pass().unwrap();
    assert!(release.side < 0. && release.to == 0.);
    assert!(work.feed(release, POWER, 400.) > 0.);
    let half = bearing(work);
    assert!(half.pinched(-0.02));
    assert!(half.area(0.) < tied.area(0.));
    assert!(half.area(0.) > tied.area(0.5));
    assert!(work.feed(work.pass().unwrap(), POWER, 400.) > 0.);
    let hinge = bearing(work);
    assert!(!hinge.split);
    let torn = half.remaining(0.5);
    for i in -20..20 {
        let angle = f64::from(i) * 0.001;
        assert_eq!(torn.pinched(angle), hinge.pinched(angle));
        assert_eq!(torn.off_wedge(angle), hinge.off_wedge(angle));
        assert_eq!(torn.travel(angle, 1.), hinge.travel(angle, 1.));
    }
    assert!((tied.area(0.5) - hinge.area(0.)).abs() < 1e-8);
    assert!(hinge.yields(-0.25 * hinge.axis));
    assert!(hinge.pinched(-0.25));
    let supported = hinge.answer(-0.25 * hinge.axis, DVec3::ZERO, 0., 0., STANDARD_GRAVITY);
    assert!(supported.0.dot(hinge.axis) > 0.);
}

#[test]
fn back_lean_closes_the_slot_until_a_wedge_bears_on_it() {
    let stem = sample(&PINE, 0.275, 0., [0., -0.125], 41);
    let mut work = Survey::new(&stem, STUMP, DVec3::ZERO, STANDARD_GRAVITY).lay(&stem, DVec3::Z);
    work.strap = 0.;
    while let Some(pass) = work.pass() {
        assert!(work.feed(pass, POWER, 400.) > 0.);
    }
    let mut tree = planted(&stem.tree);
    let section = work.section(&stem.tree, tree.tough);
    assert!(tree.saw(section));
    let around = Around::of(&tree, |_| Bed::flat(0.), |_| None, |_| DVec3::ZERO);
    for _ in 0..60 {
        tree.step(1. / 60., &around, &mut [], &mut []);
        if section.pinched(tree.opening()) {
            break;
        }
    }
    assert!(section.pinched(tree.opening()), "angle {}", tree.opening());
    assert!(tree.snap(0.5).is_none());
    for _ in 0..60 * 10 {
        let cut = tree.sawn.as_ref().unwrap();
        if !cut.pinched(tree.opening()) {
            break;
        }
        work.raise(cut, tree.opening(), 1.);
        tree.saw(work.section(&stem.tree, tree.tough));
        tree.step(1. / 60., &around, &mut [], &mut []);
    }
    assert!(work.lift > 0.);
    assert!(!section.pinched(tree.opening()));
}

#[test]
fn a_side_load_can_split_the_hinge_even_as_it_opens() {
    let stem = sample(&SPRUCE, 0.31, 0., [0.; 2], 42);
    let mut work = Survey::new(&stem, STUMP, DVec3::ZERO, STANDARD_GRAVITY).lay(&stem, DVec3::Z);
    while let Some(pass) = work.pass() {
        assert!(work.feed(pass, POWER, 100.) > 0.);
    }
    for damage in [0., 0.1, 0.95] {
        let mut tree = planted(&stem.tree);
        let cut = work.section(&stem.tree, tree.tough);
        assert!(tree.saw(cut));
        if damage > 0. {
            tree.links[1].tear = Some(crate::moving::Tear {
                open: damage * cut.parts,
                most: damage * cut.parts,
                parts: cut.parts,
                way: cut.axis,
                energy: 0.,
            });
        }
        let force = cut.area(0.) * tree.tough * SPRUCE.rupture * stem.tree.sound() * 0.06;
        // Weight along the fibres can be several times the force that
        // would split this cross-section sideways.
        if damage > 0.9 {
            tree.load_cut(1, DVec3::Y, 0.1 * force * DVec3::X);
            assert!(!tree.sawn.unwrap().split);
            assert!(tree.snap(0.5).is_some());
            continue;
        }
        tree.load_cut(1, DVec3::Y, 5. * force * DVec3::Y);
        assert!(tree.torn().is_none());
        tree.load_cut(1, DVec3::Y, force * DVec3::X);
        assert!(tree.sawn.unwrap().split);
        let log = tree.snap(0.5).expect("the last fibres part");
        assert!(log.splits[0] > 0. && tree.splits[1] > 0.);
    }
}

#[test]
fn bar_reach_and_chip_exit_follow_the_rail_on_a_banked_cut() {
    let stem = sample(&PINE, 0.43, 0., [0.14, 0.], 7);
    let work = Survey::new(&stem, STUMP, DVec3::ZERO, STANDARD_GRAVITY).lay(&stem, DVec3::Z);
    assert!(work.reach_with_bar(2));
    assert!(work.wide());
    // A nominal half diameter below BAR does not guarantee that the
    // banked rail can reach the axis from either side.
    let mut edge = stem;
    let ratio = 0.999 * 2. * BAR / stem.tree.diameter(STUMP);
    edge.tree.dbh *= ratio;
    assert!(edge.tree.diameter(STUMP) < 2. * BAR);
    let tilted = Survey::new(&edge, STUMP, DVec3::ZERO, STANDARD_GRAVITY).lay(&edge, DVec3::Z);
    assert!(!tilted.reach_with_bar(2));
    assert!(!tilted.fits(&edge));
    let bow = Bow::new(&stem.tree, looks(stem.seed));
    let mut pass = work.pass().unwrap();
    pass.cut = work.plane(Face::Back);
    pass.at = 0.5 * stem.tree.diameter(pass.cut.height);
    for side in [1., -1.] {
        pass.side = side;
        let rail = pass.chain(&stem.tree, &bow);
        let end = rail.end;
        let bark = 0.5 * stem.tree.diameter(end.y);
        assert!(((end - bow.at(false, end.y)).with_y(0.).length() - bark).abs() < 0.002);
        // Either working edge of a buried nose returns to the near side.
        assert!(rail.out.dot(rail.turn * DVec3::Z) < -0.999);
        assert!(rail.end.distance(rail.centre) > 0.15);
    }
}

#[test]
fn an_inclined_face_pays_for_the_taper_all_the_way_to_the_hinge() {
    let stem = sample(&SPRUCE, 0.34, 0., [0.; 2], 9);
    let mut work = Survey::new(&stem, STUMP, DVec3::ZERO, STANDARD_GRAVITY).lay(&stem, DVec3::Z);
    let pass = work.pass().unwrap();
    let cut = pass.cut;
    let r = 0.5 * stem.tree.diameter(cut.height);
    let bow = Bow::new(&stem.tree, looks(stem.seed));
    let [x, z] = cut.way;
    let way = dvec3(x, 0., z);
    let ds = cut.depth / 4096.;
    // Independent midpoint slices of the true curved stem at each height.
    let mut area = 0.;
    for i in 0..4096 {
        let s = (f64::from(i) + 0.5) * ds;
        let h = cut.height + s * cut.climbs;
        let rad = 0.5 * stem.tree.diameter(h);
        let offset = (bow.at(false, h) - bow.at(false, cut.height)).dot(way);
        area += 2. * ds * (rad * rad - (r - s + offset).powi(2)).max(0.).sqrt();
    }
    let used = work.feed(pass, POWER, 300.);
    let projected = used / (work.area_cost * cut.climbs.hypot(1.));
    assert!(
        (projected / area - 1.).abs() < 0.002,
        "{projected} vs {area}"
    );
    assert!((segment(2. * r, cut.depth) / area - 1.).abs() > 0.002);
}

#[test]
fn only_worked_stems_return_with_their_kerfs_and_severed_ends() -> std::io::Result<()> {
    let at = Location::new(4., 0., 4.);
    let fresh = || {
        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            soil: [0.1, 0.4, 0.7, 0.],
            moisture: 0.3,
            ..Column::default()
        });
        let forest = Forest::join(&mut world);
        let which = forest
            .plant(&mut world, Tree::alone(&PINE, 0.14), at, 1.4)
            .into();
        for z in 1..=50 {
            forest.plant(
                &mut world,
                Tree::alone(&BIRCH, 0.3),
                at.translated([0., 0., -10. * f64::from(z)]),
                0.,
            );
        }
        (forest, world, which)
    };
    let (forest, mut world, which) = fresh();
    let dt = 1. / 60.;
    assert!(forest.cut_record(&mut world)?.is_none());
    let stem = forest.standing(&world, [0; 2])[0];
    let mut work = Survey::new(&stem, STUMP, DVec3::ZERO, STANDARD_GRAVITY).lay(&stem, DVec3::X);
    for _ in 0..25 {
        forest.work(&mut world, which, 8, &work, work.pass(), POWER);
        world.step_empty(dt, at);
        work = forest.sawing(&world, which).unwrap().work;
    }
    let record = forest.cut_record(&mut world)?.expect("the first cut");
    assert!(
        record.len() < 32_000,
        "{} bytes for one sawn tree",
        record.len()
    );
    assert!(forest.cut_record(&mut world)?.is_none());
    let (forest, mut world, which) = fresh();
    for wrong in [&record[..record.len() - 1], &[0, 1, 2]] {
        assert!(
            forest
                .read_cuts(&world, Forest::CUT_VERSION, wrong)
                .is_err()
        );
        assert!(forest.moved(&world).is_empty());
    }
    assert!(forest.read_cuts(&world, 0, &record).is_err());
    let restored = forest.read_cuts(&world, Forest::CUT_VERSION, &record)?;
    forest.restore_cuts(&mut world, restored);
    world.step_empty(dt, at);
    assert_eq!(forest.sawing(&world, which).unwrap().work, work);
    assert_eq!(forest.lay(&world, which, -DVec3::Z).unwrap().work, work);
    assert_eq!(forest.moved(&world).len(), 1);
    for _ in 0..60 * 45 {
        let Some(progress) = forest.sawing(&world, which) else {
            break;
        };
        work = progress.work;
        let lift = progress.pinched || work.needs_lift();
        forest.work(
            &mut world,
            which,
            19,
            &work,
            if lift { None } else { work.pass() },
            if lift { 60. } else { POWER },
        );
        world.step_empty(dt, at);
    }
    let logs = forest.moved(&world);
    assert_eq!(logs.len(), 2);
    let before = logs[1].links[0].at;
    let record = forest.cut_record(&mut world)?.expect("a split stem");
    let (forest, mut world, which) = fresh();
    let restored = forest.read_cuts(&world, Forest::CUT_VERSION, &record)?;
    forest.restore_cuts(&mut world, restored);
    world.step_empty(dt, at);
    let after = forest.moved(&world);
    assert_eq!(after.len(), 2);
    assert!(forest.sawing(&world, which).is_none());
    assert_eq!(after[0].end_cuts, logs[0].end_cuts);
    assert_eq!(after[1].end_cuts, logs[1].end_cuts);
    assert!((after[1].links[0].at - before).length() < 0.12);
    assert!((after[0].span()[1] - STUMP).abs() < 1e-6);
    Ok(())
}
