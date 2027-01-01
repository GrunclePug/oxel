use super::*;
use oxel_ground::{Column, Controls};
use oxel_plants::{Tree, forest::saw::Face, species::PINE};

#[test]
fn a_sawyer_changes_sides_bends_at_the_knees_and_leaves_the_lay() {
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut world = Domain::new_box(
            |_: [f64; 2]| Column {
                hardness: 1.,
                joints: 0.,
                soil: [0.1, 0.4, 0.7, 0.],
                moisture: 0.3,
                ..Column::default()
            },
            [[-9., -9.], [9., 9.]],
        );
        let forest = Forest::join(&mut world);
        let root = Location::ZERO;
        let which = forest
            .plant(&mut world, Tree::alone(&PINE, 0.14), root, 1.4)
            .into();
        let mut who = Person::new(Location::new(-1.9, 0., 0.), 0.);
        let mut saw = Wield::default();
        let start = |world: &Domain| SawJob::begin(&forest, world, which, 0.).expect("a clear lay");
        let mut job = start(&world);
        let mut sides = [None; 3];
        let mut knees = 1.;
        let mut grip = 0f64;
        let mut held = [0f64; 8];
        let mut degree = 0f64;
        let mut slip = 0f64;
        let mut nearest = f64::INFINITY;
        let mut contact = None;
        let mut resumed = false;
        let mut severed = false;
        for tick in 0..hz * 70 {
            who.intent = job.steer(&who, &saw.tuning);
            let pose = job.step(&mut world, &mut who, &mut saw, dt);
            let previous_gap =
                pose.map(|pose| ToolSpec::chainsaw_with(saw.saw_rig).grip_gap(&who, pose));
            let before = who.soles();
            world.step_among(dt, Controls::default(), Some(root), &mut [&mut who]);
            assert!(!who.lies(), "lost footing");
            if pose.is_some() {
                let gap = who.shown().grip_gap();
                let at = &mut held[job.action as usize];
                *at = at.max(gap);
            }
            // Check every joint against the moving wood, through the side
            // changes and retreat as well as while the chain has power.
            let body = who.shown().pose();
            for piece in forest.moved(&world) {
                let offset = DVec3::from_array(body.place.relative_to(piece.origin));
                for link in &piece.links {
                    let [low, high] = link.span;
                    let axis = link.turn * DVec3::Y;
                    let start = link.put(job.bow.at(false, low) + low * DVec3::Y);
                    for (i, joint) in body.joints.iter().enumerate() {
                        let p = offset + DVec3::from_array(joint.at) - start;
                        let d = p.dot(axis).clamp(0., high - low);
                        let bark = 0.5 * piece.tree.diameter(low + d);
                        let radius = if i == Joint::Head as usize {
                            0.10
                        } else {
                            0.025
                        };
                        let gap = (p - d * axis).length() - bark - radius;
                        if gap < nearest && gap < 0. {
                            eprintln!(
                                "body contact {hz} Hz tick {tick} {:?} joint {i} bark {gap:.4}",
                                job.action
                            );
                        }
                        nearest = nearest.min(gap);
                    }
                }
            }
            if let Some(cut) = forest.cutting(&world).first() {
                let pass = job.pass().unwrap();
                sides[pass.face as usize] = Some(level(job.offset_from_tree(&who)));
                let shown = who.shown();
                let placed = pose.expect("saw visible");
                let normal = job.lay.stem.turn() * cut.chain.turn * DVec3::X;
                let actual = DQuat::from_array(placed.turn) * DVec3::X;
                degree = degree.max(actual.angle_between(normal).to_degrees());
                let handles = ToolSpec::chainsaw_with(saw.saw_rig).grip_gap(&who, placed);
                grip = grip.max(handles).max(previous_gap.unwrap());
                knees = f64::min(knees, shown.place.local[1]);
                for (was, now) in before.into_iter().zip(who.soles()) {
                    assert!(was.down && now.down);
                    slip = slip.max(
                        DVec3::from_array(now.at.relative_to(was.at))
                            .with_y(0.)
                            .length(),
                    );
                }
                contact.get_or_insert(tick);
                if !resumed && tick - contact.unwrap() > hz / 4 {
                    let cut = forest.sawing(&world, which).unwrap().work;
                    // Leave it while moving, then take up the same cuts.
                    let away = level(job.offset_from_tree(&who));
                    who.intent = Intent {
                        go: [away.x, away.z],
                        ..Intent::default()
                    };
                    for _ in 0..hz / 3 {
                        saw.step(&mut who, None, false, dt);
                        world.step_among(dt, Controls::default(), Some(root), &mut [&mut who]);
                    }
                    assert_eq!(forest.sawing(&world, which).unwrap().work, cut);
                    job = SawJob::begin(
                        &forest,
                        &world,
                        Which::Piece(forest.moved(&world)[0].slot),
                        2.9,
                    )
                    .expect("can go back to the same kerf");
                    assert_eq!(job.lay.work, cut);
                    resumed = true;
                }
            }
            if !severed && forest.moved(&world).len() == 2 {
                severed = true;
                let away = level(job.offset_from_tree(&who));
                assert!(away.dot(job.lay.work.way()) < 0.25);
            }
            if job.done(&who) && severed {
                break;
            }
        }
        let end = job.offset_from_tree(&who);
        eprintln!("{hz} Hz palms between passes {held:.4?}");
        eprintln!(
            "{hz} Hz, max {grip:.5} m hand gap, nearest bark {nearest:.4} m, {degree:.3}° bar, {slip:.5} m foot slide, min hip {knees:.3}, end {end:.2}, last {:?}",
            job.lay.work.pass()
        );
        assert!(
            resumed && severed && job.done(&who),
            "did not finish {:?}",
            job.action
        );
        assert!(end.dot(job.lay.escape) >= 3.85);
        assert!(
            held.into_iter().all(|gap| gap < 0.01),
            "lost handle {held:?}"
        );
        assert!(nearest > 0.);
        let [a, b, c] =
            [Face::Upper, Face::Lower, Face::Back].map(|face| sides[face as usize].unwrap());
        assert!(a.dot(b) > 0.8 && b.dot(c) < 0.);
        assert!(grip < 0.01 && degree < 2. && slip < 0.001 && knees < 0.65);
    }
}

/// Check the actual skeleton at the bar. Use firm planar ground so that the
/// ground at each joint is known independently of the boot and arm solvers.
#[test]
fn a_sawyer_can_reach_the_three_faces_on_a_bank() {
    for draw in [0x8844_23cd, 0xaeb1_e96f] {
        three_faces(draw);
    }
}

fn three_faces(seed: u64) {
    use oxel_ground::{Ground, systems::ground::Surface};
    use oxel_plants::{
        forest::saw::{STUMP, Survey},
        grove::{Name, Stem},
        math::{Draw, PI, STANDARD_GRAVITY},
        species::{BIRCH, OAK, SPRUCE},
    };
    struct Bank(DVec3);
    impl Ground for Bank {
        fn sample(&self, x: f64, z: f64) -> Surface {
            Surface {
                height: self.0.x * x + self.0.z * z,
                normal: (DVec3::Y - self.0).normalize().to_array(),
                ..Default::default()
            }
        }
    }

    let skin = oxel_walker::draw::coat_segments().expect("person mesh");
    let mut clearance = [(f64::INFINITY, 0, Joint::Head); 3];
    let mut tip_gap = f64::INFINITY;
    let mut draw = Draw(seed);
    let mut misses = 0;
    let mut trials = 0;
    let mut low = f64::INFINITY;
    let mut nearest = f64::INFINITY;
    let mut gap = 0f64;
    let mut foot = 0f64;
    let mut bar = 0f64;
    let bearing = |a: f64| DQuat::from_rotation_y(2. * PI * a) * DVec3::Z;
    for i in 0..100 {
        let kind = [&SPRUCE, &PINE, &BIRCH, &OAK][i % 4];
        let dbh = 0.08 + 0.72 * draw.next();
        let tree = Tree::alone(kind, dbh);
        let lean = bearing(draw.next()) * (8. * draw.next()).to_radians().tan();
        let mut bank = Bank(bearing(draw.next()) * (20. * draw.next()).to_radians().tan());
        let stem = Stem {
            name: Name {
                tile: [0; 2],
                place: i as u32,
            },
            tree,
            seed: draw.0,
            yaw: 2. * PI * draw.next(),
            leans: [lean.x, lean.z],
            at: Location::ZERO,
        };
        let bow = Bow::new(&tree, looks(stem.seed));
        let cut = Survey::stump(&stem, |p| bank.0.dot(p));
        let high = 0.5 * tree.diameter(STUMP) * bank.0.length();
        let above = cut * (stem.turn() * DVec3::Y).y - high;
        assert!((STUMP - 0.001..STUMP + 0.06).contains(&above));
        let wind = bearing(draw.next()) * (2. * draw.next());
        let survey = Survey::new(&stem, cut, wind, STANDARD_GRAVITY);
        let aim = survey
            .direction(bearing(draw.next()), |_| true)
            .expect("clear ground");
        let mut lay = Lay {
            stem,
            work: survey.lay(&stem, aim),
            escape: DVec3::ZERO,
        };
        for face in [Face::Upper, Face::Lower, Face::Back] {
            let mut pass = lay.work.pass().unwrap();
            assert_eq!(pass.face, face);
            if pass.half && draw.next() > 0.5 {
                pass.side = -pass.side;
            }
            pass.at += draw.next() * (pass.to - pass.at);
            let chain = pass.chain(&tree, &bow);
            let target = SawJob::target(&lay, &bow, Some(pass), SawRig::default());
            let rig = SawRig::default();
            let offset =
                (target.rotation.conjugate() * (stem.turn() * chain.centre - target.housing)).z;
            let tip = rig.nose() - offset;
            if pass.half {
                assert!((tip - oxel_plants::forest::saw::NOSE).abs() < 1e-8);
            }
            assert!((2. * rig.edge() - oxel_plants::forest::saw::GUIDE).abs() < 1e-8);
            assert!(tip - target.withdraw < -chain.near - 0.03);
            // Test the whole width of the guide at the nose, where the
            // bark can be wider than at the advancing rail.
            for j in 0..=20 {
                let p = chain.centre
                    + chain.turn
                        * DVec3::new(
                            0.,
                            -chain.rail * rig.edge() * f64::from(j) / 10.,
                            tip - target.withdraw,
                        );
                let clearance =
                    (p - bow.at(false, p.y)).with_y(0.).length() - tree.diameter(p.y) / 2.;
                if clearance < tip_gap && clearance < 0. {
                    eprintln!("withdrawal into bark on {i}, {pass:?}: {clearance}");
                }
                tip_gap = tip_gap.min(clearance);
            }
            if face == Face::Back {
                lay.work.cuts.back = Some(pass.cut);
                let seat = SawJob::seat(&lay, &bow);
                assert!(seat.distance(stem.turn() * pass.cut.entry(&tree, &bow)) < 1e-8);
            }
            let stance = Stance::on(target, Some(pass), |at| bank.0.dot(at));
            for hz in [30, 60, 144] {
                let dt = 1. / f64::from(hz);
                let spec = ToolSpec::chainsaw();
                let mut saw = Wield::default();
                saw.equip(Some(spec));
                let floor = bank.0.dot(stance.at);
                let mut who = Person::new(
                    Location::ZERO.translated(stance.at.with_y(floor).to_array()),
                    yaw(stance.face),
                );
                who.intent = Intent {
                    face: Some(yaw(stance.face)),
                    gaze: -0.95,
                    ..Intent::default()
                };
                let mut contact = 0;
                for _ in 0..3 * hz {
                    who.stance = Some(stance.feet(stem.at));
                    let place = target.pose(stem.at, who.shown().place);
                    let bent = SawJob::bend(&mut who, floor, spec, place, &saw.tuning);
                    let bite = saw.guide(&mut who, place, dt).unwrap();
                    let boots = who.soles();
                    who.meet(&mut bank, Location::ZERO, dt);
                    if !bent
                        || !target.near(bite.pose, place)
                        || !who.planted(stance.feet(stem.at), yaw(stance.face))
                        || !boots.iter().all(|s| s.down)
                    {
                        continue;
                    }
                    let shown = who.shown();
                    let g = spec.grip_gap(&who, bite.pose);
                    if !g.is_finite() {
                        continue;
                    }
                    let pose = shown.pose();
                    if contact == 0 {
                        // Skin the close mesh once at each settled stance,
                        // including the helper bones at cuffs and elbows.
                        use oxel_walker::draw::{coat_joints, coat_point};
                        let joints = coat_joints(&pose);
                        let base = DVec3::from_array(pose.place.relative_to(stem.at));
                        let yaw = stem.turn().conjugate();
                        for part in &skin {
                            let mut above = f64::INFINITY;
                            let mut outside = f64::INFINITY;
                            for &pin in &part.anchors {
                                let p = base + coat_point(pin, &joints).as_dvec3();
                                above = above.min(p.y - bank.0.dot(p));
                                let p = yaw * p;
                                let y = p.y.max(0.);
                                let gap = (p - bow.at(false, y)).with_y(0.).length()
                                    - 0.5 * tree.diameter(y);
                                outside = outside.min(gap);
                            }
                            for (k, depth) in [(0, outside), (1 + usize::from(part.boot), above)] {
                                if depth < clearance[k].0 {
                                    clearance[k] = (depth, i, part.joint);
                                    if depth < -1e-5 {
                                        eprintln!(
                                            "mesh {i} {face:?} {hz} Hz {:?} minimum {k} {depth:.4} m, dbh {dbh:.3}, slope {:.2}, tool {:.3}, stance {:.2}, bend {:?}, pass {:.3}/{:.3}",
                                            part.joint,
                                            bank.0,
                                            target.housing,
                                            stance.at,
                                            who.heaving(),
                                            pass.at,
                                            pass.to
                                        );
                                    }
                                }
                            }
                        }
                    }
                    for (bone, joint) in pose.joints.into_iter().enumerate() {
                        let p =
                            DVec3::from_array(pose.place.translated(joint.at).relative_to(stem.at));
                        if p.y - bank.0.dot(p) < low && p.y - bank.0.dot(p) < 0. {
                            eprintln!(
                                "low point tree {i} {face:?} bone {bone} gap {:.4} height {:.3}, bank {:.3}",
                                p.y - bank.0.dot(p),
                                target.housing.y - floor,
                                bank.0
                            );
                        }
                        low = low.min(p.y - bank.0.dot(p));
                        let p = stem.turn().conjugate() * p;
                        let centre = bow.at(false, p.y.max(0.));
                        let clearance =
                            (p - centre).with_y(0.).length() - 0.5 * tree.diameter(p.y.max(0.));
                        if clearance < nearest && clearance < 0.01 {
                            eprintln!(
                                "nearest bark tree {i} {face:?} bone {bone} {clearance:.4} m DBH {dbh:.2} hand height {:.3}",
                                target.housing.y - floor
                            );
                        }
                        nearest = nearest.min(clearance);
                    }
                    gap = gap.max(g);
                    let actual = DQuat::from_array(bite.pose.turn) * DVec3::X;
                    bar = bar.max(
                        actual
                            .angle_between(stem.turn() * chain.turn * DVec3::X)
                            .to_degrees(),
                    );
                    for (was, now) in boots.into_iter().zip(who.soles()) {
                        foot = foot.max(
                            DVec3::from_array(now.at.relative_to(was.at))
                                .with_y(0.)
                                .length(),
                        );
                    }
                    contact += 1;
                    if contact >= 3 {
                        break;
                    }
                }
                trials += 1;
                if contact < 3 {
                    misses += 1;
                    if misses <= 12 {
                        eprintln!(
                            "tree {i} {face:?} {hz}Hz, height {:.3} grip {:.4} hip {:.3} squat {:?} feet {:?}, dbh {dbh:.3}, slope {:.2}, tool {:.3}, stance {:.2}, half {}, pass {:.3}/{:.3}",
                            target.housing.y - floor,
                            who.shown().grip_gap(),
                            who.shown().place.local[1] - floor,
                            who.heaving(),
                            who.soles().map(|s| s.down),
                            bank.0,
                            target.housing,
                            stance.at,
                            pass.half,
                            pass.at,
                            pass.to
                        );
                    }
                }
            }
            if face != Face::Back {
                lay.work.cuts.notch[face as usize] = Some(pass.cut);
            }
        }
    }
    eprintln!(
        "{misses} misses of {trials} stances, grip {gap:.5} m, bar {bar:.4}°, boots {foot:.5} m, ground {low:.4} m, bark {nearest:.4} m"
    );
    eprintln!("skin, bark / ground / sole {clearance:.5?}, tip gap {tip_gap:.5}");
    assert!(tip_gap > 0.);
    assert!(
        // Soil gives way under a boot by more than this.
        clearance.iter().all(|(m, _, _)| *m >= -0.002),
        "surface {clearance:.6?}"
    );
    assert_eq!(misses, 0);
    assert!(gap < 0.01 && bar < 2. && foot < 0.001 && low >= 0. && nearest >= 0.);
}

#[test]
fn a_sawyer_leaves_a_wedge_in_a_cut_clear_of_the_returning_guide() {
    let mut world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0.1, 0.4, 0.7, 0.],
        moisture: 0.3,
        ..Column::default()
    });
    let forest = Forest::join(&mut world);
    let at = Location::new(4., 0., 4.);
    let which = forest
        .plant(&mut world, Tree::alone(&PINE, 0.3), at, 1.4)
        .into();
    let mut work = forest.lay(&world, which, DVec3::X).unwrap().work;
    let mut resumed = false;
    let dt = 1. / 60.;
    for _ in 0..60 * 55 {
        let pass = if work.needs_lift() { None } else { work.pass() };
        if let Some(p) = pass
            && work.lift > 0.
        {
            let width = 2. * SawRig::default().edge();
            assert!(
                p.at - width > work.insertion(),
                "guide touches wedge at {p:?}"
            );
            if !resumed {
                for _ in 0..120 {
                    world.step_empty(dt, at);
                }
                let piece = &forest.moved(&world)[0];
                let wedge = SawJob::wedge(&forest, &world, piece)
                    .expect("wedge stays when operator leaves");
                assert_eq!(wedge.shape, 4);
                let held = forest
                    .lay(&world, Which::Piece(piece.slot), -DVec3::X)
                    .unwrap();
                assert_eq!(held.work, work);
                resumed = true;
            }
        }
        if resumed && work.pass().is_none() {
            break;
        }
        forest.work(
            &mut world,
            which,
            if resumed { 2 } else { 1 },
            &work,
            pass,
            if pass.is_some() { POWER } else { 60. },
        );
        world.step_empty(dt, at);
        let Some(seen) = forest.sawing(&world, which) else {
            break;
        };
        work = seen.work;
    }
    assert!(resumed && work.operator == Some(2));
}

#[test]
fn a_sawyer_draws_the_whole_bar_out_after_a_deep_stroke() {
    // A near-full guide and a second stem requiring two approaches. Starting
    // a quarter turn away also checks alignment before returning to a kerf.
    // A faster walk round the trunk left both feet behind at 60 Hz and below.
    for (dbh, hz) in [(0.36, 30), (0.54, 30), (0.54, 45), (0.36, 60), (0.54, 60)] {
        let dt = 1. / f64::from(hz);
        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            hardness: 1.,
            soil: [0.1, 0.4, 0.7, 0.],
            moisture: 0.3,
            ..Column::default()
        });
        let forest = Forest::join(&mut world);
        let at = Location::new(4., 0., 4.);
        let which = forest
            .plant(&mut world, Tree::alone(&PINE, dbh), at, 1.4)
            .into();
        let mut job = SawJob::begin(&forest, &world, which, 0.).unwrap();
        let mut who = Person::new(at.translated([-2., 0., 0.]), 1.2);
        let mut saw = Wield::default();
        let mut pull = 0f64;
        let mut grip = 0f64;
        let mut faces = [false; 3];
        let mut clear = 0;
        let mut last = None;
        let mut started = 0;
        for tick in 0..hz * 260 {
            who.intent = job.steer(&who, &saw.tuning);
            let action = job.action;
            let draw = job.tool.withdraw;
            let tool = job.step(&mut world, &mut who, &mut saw, dt);
            if last != Some(job.action) {
                started = tick;
                last = Some(job.action);
            }
            let before = who.soles();
            world.step_among(dt, Controls::default(), Some(at), &mut [&mut who]);
            if tool.is_some() {
                let gap = who.shown().grip_gap();
                if gap > grip && gap >= 0.009 {
                    eprintln!("{dbh} tick {tick}, {:?} gap {gap:.5}", job.action);
                }
                grip = grip.max(gap);
            }
            if action == Move::Withdraw && job.action != Move::Withdraw {
                pull = pull.max(draw);
                clear += 1;
            }
            if !forest.cutting(&world).is_empty() {
                let pass = job.pass().unwrap();
                faces[pass.face as usize] = true;
                for (a, b) in before.into_iter().zip(who.soles()) {
                    let [x, _, z] = a.at.relative_to(b.at);
                    assert!(a.down && b.down && x.hypot(z) < 0.001);
                }
            }
            assert!(
                job.action == Move::Work || tick - started < hz * 12,
                "stalled {dbh} m at tick {tick}, {:?}, from {:.2}, wants {:.2}, grip {:.4}, hands {:?}, feet {:?}, squat {:?}, housing {:.3}, pass {:?}",
                job.action,
                job.offset_from_tree(&who),
                job.stance().at,
                who.shown().grip_gap(),
                tool,
                who.soles().map(|s| s.down),
                who.heaving(),
                job.tool.housing,
                job.pass().map(|p| (p.face, p.at))
            );
            if job.done(&who) {
                break;
            }
        }
        eprintln!("deep guide {dbh} m: longest pull {pull:.3} grip {grip:.5} clear {clear}");
        assert!(
            job.done(&who) && !who.lies() && faces.into_iter().all(|x| x),
            "unfinished {dbh} m {:?} at {:?}, faces {faces:?}, grip {grip:.5}, from {:.2}, goal {:.2}, squat {:?}",
            job.action,
            job.pass().map(|p| (p.face, p.at)),
            job.offset_from_tree(&who),
            job.stance().at,
            who.heaving()
        );
        assert!(pull > 0.25 && (3..=9).contains(&clear) && grip < 0.01);
        assert!(forest.moved(&world).len() >= 2);
    }
}
