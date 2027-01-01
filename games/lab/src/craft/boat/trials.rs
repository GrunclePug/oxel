//! Drive the actual skiff controls on still water, with or without a bank.
use super::*;
use oxel_boat::state::{decode, encode, encode_vessel};
use oxel_ground::systems::ground::Surface;

struct Lake {
    bank: f64,
}
impl Ground for Lake {
    fn sample(&self, x: f64, _: f64) -> Surface {
        if x > self.bank {
            Surface {
                height: 0.2,
                ..Default::default()
            }
        } else {
            Surface {
                height: -8.,
                water_depth: 8.,
                ..Default::default()
            }
        }
    }
}
const DT: f64 = 1. / 60.;
fn launch() -> Launch {
    let mut craft = Launch::with(skiff());
    // As on a server without a nearby viewer, skip only the 3D wash.
    craft.observe(&[], false);
    craft
}
fn drive(craft: &mut Launch, ticks: usize, keys: &[Key]) {
    assert!(keys.iter().all(|k| SKIFF.keys.contains(k)));
    let helm = Helm {
        held: keys.iter().copied().collect(),
        ..Helm::default()
    };
    let mut water = Lake {
        bank: f64::INFINITY,
    };
    for _ in 0..ticks {
        craft.steer(Some(&helm), DT);
        craft.meet(&mut water, Location::ZERO, DT);
    }
}

#[test]
fn both_oars_drive_straight_and_one_alone_turns() {
    for (keys, sign) in [
        (&[Key::J, Key::K][..], 0.),
        (&[Key::J], -1.),
        (&[Key::K], 1.),
    ] {
        let mut craft = launch();
        let rest = craft.with.boat.skiff().unwrap().oar(1.);
        drive(&mut craft, 120, &[]);
        drive(&mut craft, 100, keys);
        let b = &craft.with.boat;
        assert_eq!(b.gauges().gear, 0.);
        let bow = b.vessel.ahead();
        if sign == 0. {
            assert!(b.gauges().speed > 0.4 && bow.x.abs() < 0.03);
        } else {
            assert!(bow.x * sign > 0.1, "{keys:?} {bow:?}");
        }
        drive(&mut craft, 36, &[]);
        assert_eq!(craft.with.boat.skiff().unwrap().oar(1.), rest);
    }
}

#[test]
fn the_port_blade_cannot_pull_on_a_dry_bank() {
    let mut craft = launch();
    let helm = Helm {
        held: [Key::J].into_iter().collect(),
        ..Helm::default()
    };
    for _ in 0..80 {
        craft.steer(Some(&helm), DT);
        craft.meet(&mut Lake { bank: 1.2 }, Location::ZERO, DT);
    }
    let b = &craft.with.boat;
    assert!(b.gauges().speed.abs() < 0.01 && b.vessel.ahead().x.abs() < 0.01);
}

#[test]
fn a_lean_on_the_stick_leaves_the_tiller_alone() {
    let mut craft = launch();
    let mut helm = Helm::default();
    helm.controls.steer = 0.6;
    helm.lean = 0.6;
    craft.steer(Some(&helm), DT);
    assert_eq!(craft.with.boat.controls.wheel, 0.);
    helm.lean = 0.;
    craft.steer(Some(&helm), DT);
    assert_eq!(craft.with.boat.controls.wheel, 0.6);
}

#[test]
fn a_tiller_turns_the_single_screw_under_power() {
    let mut craft = launch();
    assert_eq!(craft.with.boat.vessel.drives.len(), 1);
    let mut helm = Helm::default();
    helm.controls.throttle = 0.65;
    for tick in 0..210 {
        if tick == 120 {
            assert!(craft.with.boat.gauges().speed > 2.);
            helm.controls.steer = 0.6;
        }
        craft.steer(Some(&helm), DT);
        craft.meet(
            &mut Lake {
                bank: f64::INFINITY,
            },
            Location::ZERO,
            DT,
        );
    }
    assert!(craft.with.boat.vessel.ahead().x > 0.1);
}

#[test]
fn stand_at_the_rail_ship_water_capsize_and_right() -> std::io::Result<()> {
    let mut craft = launch();
    drive(&mut craft, 45, &[]);
    drive(&mut craft, 75, &[Key::I]);
    assert!(craft.with.boat.gauges().heel.abs() < 1.);
    let mut most: f64 = 0.;
    // Keep leaning until the replay starts righting at tick 355.
    let mut roll = 0_f64;
    for _ in 120..355 {
        drive(&mut craft, 1, &[Key::I, Key::U]);
        let b = &craft.with.boat;
        if most <= 0.01 && b.gauges().aboard > 0.01 {
            let mut resumed = decode(&encode(b)?)?;
            let mut live = b.clone();
            for _ in 0..12 {
                for boat in [&mut live, &mut resumed] {
                    boat.meet(
                        &mut Lake {
                            bank: f64::INFINITY,
                        },
                        Location::ZERO,
                        DT,
                    );
                }
            }
            assert!(encode_vessel(&resumed.vessel)? == encode_vessel(&live.vessel)?);
        }
        most = most.max(b.gauges().aboard);
        roll = roll.max(b.gauges().heel.abs());
    }
    assert!(most > 0.01, "{most} m³");
    assert!(roll > 70.);
    let crew = craft.crew.as_ref().unwrap();
    let swimmer = crew.swimmer().expect("over the rail");
    assert!(swimmer.swims());
    assert_eq!(craft.with.boat.body().mass, 118.);
    assert_ne!(
        crew.poses(&craft.with.boat)[0],
        poses::row(&craft.with.boat)
    );
    // Time the bucket once the swimmer has reached the rail and climbed in.
    for _ in 0..900 {
        drive(&mut craft, 1, &[Key::B]);
        if craft.crew.as_ref().unwrap().bailing.is_some() {
            break;
        }
    }
    assert!(craft.crew.as_ref().unwrap().bailing.is_some());
    drive(&mut craft, 60, &[Key::B]);
    let retained = craft.with.boat.gauges().aboard;
    assert!(retained > 0.01, "{retained}");
    let crew = craft.crew.as_ref().unwrap();
    assert!(crew.bailing.is_some());
    drive(&mut craft, 60, &[Key::B]);
    assert!(craft.with.boat.gauges().aboard <= retained - 0.0049);
    assert!(craft.crew.as_ref().unwrap().swimmer().is_none());
    assert_eq!(craft.with.boat.body().mass, 198.);
    assert!(craft.with.boat.gauges().heel.abs() < 6.);
    drive(&mut craft, 60, &[]);
    assert!(craft.with.boat.gauges().heel.abs() < 8.);
    Ok(())
}

#[test]
fn both_spare_thwarts_take_weight_and_change_the_waterline() {
    let mut craft = launch();
    drive(&mut craft, 180, &[]);
    let mut displaced = craft.with.boat.vessel.wet.volume;
    for (i, key) in [Key::N, Key::Y].into_iter().enumerate() {
        let helm = Helm {
            tapped: [key].into_iter().collect(),
            ..Helm::default()
        };
        craft.steer(Some(&helm), DT);
        drive(&mut craft, 180, &[]);
        let b = &craft.with.boat;
        assert_eq!(b.body().mass, 198. + 80. * (i + 1) as f64);
        assert_eq!(craft.crew.as_ref().unwrap().poses(b).len(), 2 + i);
        assert!(b.gauges().heel < -0.5, "{}", b.gauges().heel);
        // The stern passenger lowers the transom and lifts the bow.
        // Displacement sees the whole hull even while it pitches.
        assert!(b.vessel.wet.volume > displaced + 0.05);
        displaced = b.vessel.wet.volume;
    }
    craft.steer(None, DT);
    assert_eq!(craft.with.boat.body().mass, 278.);
}

#[test]
fn the_walker_brings_their_weight_in_and_takes_it_back_out() {
    let mut craft = launch();
    let mut person = oxel_walker::Person::new(Location::ZERO, 0.);
    person.build.mass = 95.;
    craft.exchange(&mut person, true);
    drive(&mut craft, 2, &[]);
    assert_eq!(craft.with.boat.body().mass, 213.);
    craft.with.boat.vessel.wells[0].volume = 0.08;
    drive(&mut craft, 60, &[Key::B]);
    assert!(craft.with.boat.gauges().aboard <= 0.0751);
    craft.exchange(&mut person, false);
    assert_eq!(person.build.mass, 95.);
    craft.steer(None, DT);
    assert_eq!(craft.with.boat.body().mass, 118.);
}

#[test]
fn both_views_agree_on_the_passenger_and_the_rowers_hands() {
    let mut host = skiff();
    host.load_crew(Some(oxel_boat::skiff::Loads {
        rower: 77.,
        passengers: [92., 0.],
        swimmer: 0.,
    }))
    .unwrap();
    host.crew(Orders {
        row: [true; 2],
        ..Default::default()
    });
    host.passengers([
        Orders {
            stand: true,
            side: 0.4,
            ..Default::default()
        },
        Orders::default(),
    ]);
    let mut views = [launch(), launch()];
    // Deliberately give the driver's predictor a different local stroke.
    drive(&mut views[0], 15, &[Key::J]);
    let mut water = Lake {
        bank: f64::INFINITY,
    };
    for _ in 0..38 {
        host.meet(&mut water, Location::ZERO, DT);
    }
    let hull = host.pose();
    let crew = oxel_server::Crew {
        stroke: host.stroke().unwrap(),
        bail: None,
        recovery: None,
    };
    let sample = oxel_server::Pose {
        at: hull.at,
        turn: hull.turn.to_array(),
        velocity: hull.velocity.to_array(),
        hubs: vec![],
        stand: 0,
        squat: [0; 2],
        asleep: false,
    };
    for view in &mut views {
        view.follow(&sample, 0., 1.);
        view.aboard(crew, [true, true, false], None);
    }
    let [driver, other] = views.map(|v| v.shared.unwrap().poses());
    assert_eq!(driver.len(), 2);
    let reference = [
        poses::row(&host),
        poses::passenger(&host, host.skiff().unwrap().passenger(0).unwrap()),
    ];
    for ((a, b), expected) in driver.iter().zip(&other).zip(reference) {
        for p in [a, b] {
            assert!(DVec3::from(p.place.relative_to(expected.place)).length() < 1e-8);
            for (joint, target) in p.joints.iter().zip(expected.joints) {
                assert!(DVec3::from(joint.at).distance(DVec3::from(target.at)) < 1e-8);
                assert!(
                    DQuat::from_array(joint.turn)
                        .angle_between(DQuat::from_array(target.turn))
                        .abs()
                        < 1e-6
                );
            }
        }
    }
}

#[test]
fn a_rower_over_the_rail_breaks_the_surface() {
    #[derive(Default)]
    struct Entry {
        spray: f64,
        air: f64,
        foam: bool,
    }
    impl Ground for Entry {
        fn sample(&self, x: f64, z: f64) -> Surface {
            Lake {
                bank: f64::INFINITY,
            }
            .sample(x, z)
        }
        fn peel(&mut self, jet: &oxel_ground::Jet) -> [f64; 3] {
            self.spray += jet.volume;
            [0.; 3]
        }
        fn breathe(&mut self, _: [f64; 3], _: [f64; 3], air: f64, _: f64) {
            self.air += air;
        }
        fn froth(&mut self, _: [f64; 3], _: [f64; 3], _: f64, _: oxel_ground::systems::Froth) {
            self.foam = true;
        }
    }
    let mut baseline = None;
    for rate in [60, 30, 144] {
        let dt = 1. / f64::from(rate);
        let mut craft = launch();
        let mut helm = Helm::default();
        let mut entry = Entry::default();
        // Observe just the person's water entry, separate from the hull's wash.
        let mut released = false;
        let mut prior: Option<oxel_walker::skeleton::Pose> = None;
        let mut max_speed = 0_f64;
        let mut rise = [0_f64; 4];
        let mut touched = false;
        for tick in 0..7 * rate {
            if tick == (3 * rate + 2) / 4 {
                helm.held = [Key::I].into_iter().collect();
            }
            if tick == 2 * rate {
                helm.held = [Key::I, Key::U].into_iter().collect();
            }
            craft.steer(Some(&helm), dt);
            craft.with.meet(
                &mut Lake {
                    bank: f64::INFINITY,
                },
                Location::ZERO,
                dt,
            );
            let crew = craft.crew.as_mut().unwrap();
            crew.meet(&mut craft.with.boat, &mut entry, Location::ZERO, dt);
            released |= crew.swimmer().is_some();
            if (200 * rate..=275 * rate).contains(&(tick * 60)) {
                use oxel_walker::skeleton::Joint::*;
                let pose = crew.poses(&craft.with.boat)[0];
                if !touched {
                    let height = |j: oxel_walker::skeleton::Joint| {
                        pose.place
                            .translated(pose.joints[j as usize].at)
                            .relative_to(Location::ZERO)[1]
                    };
                    touched = height(HandL).min(height(HandR)) < 0.055 || height(Head) < 0.105;
                    assert_eq!(
                        entry.spray > 0.,
                        touched,
                        "first wet point, tick {tick} at {rate} Hz"
                    );
                }
                if let Some(was) = prior {
                    let shift = DVec3::from(pose.place.relative_to(was.place));
                    let delta = |i: usize| {
                        shift + DVec3::from(pose.joints[i].at) - DVec3::from(was.joints[i].at)
                    };
                    for i in 0..pose.joints.len() {
                        max_speed = max_speed.max(delta(i).length() / dt);
                    }
                    for (r, j) in rise.iter_mut().zip([Pelvis, Head, HandL, HandR]) {
                        *r = r.max(delta(j as usize).y);
                    }
                }
                prior = Some(pose);
            }
        }
        eprintln!("{rate} Hz max_speed {max_speed} rise {rise:?}");
        eprintln!(
            "{rate} Hz spray {} L, air {} L, foam {}",
            entry.spray * 1000.,
            entry.air * 1000.,
            entry.foam
        );
        // The trunk comes down at 6 m/s, and arms that reach for the water add to it.
        assert!(max_speed < 9., "joint moved at {max_speed} m/s");
        // Only an arm may lag behind, by less than the breadth of a finger.
        assert_eq!(rise[..2], [0.; 2]);
        assert!(rise[2].max(rise[3]) < 0.015, "a hand rose: {rise:?}");
        assert!(touched && released && entry.spray > 0. && entry.air > 0. && entry.foam);
        let volumes = [entry.spray, entry.air];
        for (got, reference) in volumes.into_iter().zip(*baseline.get_or_insert(volumes)) {
            assert!(
                (got - reference).abs() < 0.05 * reference,
                "{rate} Hz: {got} vs {reference}"
            );
        }
    }
}

#[test]
fn the_recovered_skiff_stays_afloat_through_the_end_of_the_replay() {
    for rate in [30, 60, 144] {
        let mut craft = launch();
        let dt = 1. / f64::from(rate);
        let mut helm = Helm::default();
        let mut water = Lake {
            bank: f64::INFINITY,
        };
        let mut over = false;
        for t in 0..21 * rate {
            let tick = t * 60 / rate;
            let keys: &[Key] = match tick {
                0..45 => &[],
                45..120 => &[Key::I],
                120..355 => &[Key::I, Key::U],
                355..1210 => &[Key::B],
                _ => &[],
            };
            helm.held = keys.iter().copied().collect();
            craft.steer(Some(&helm), dt);
            craft.meet(&mut water, Location::ZERO, dt);
            let swimming = craft.crew.as_ref().unwrap().swimmer().is_some();
            over |= swimming;
            if tick >= 600 {
                let v = &craft.with.boat.vessel;
                assert!(
                    !swimming && v.trim().abs() < 6. && v.heel().abs() < 10.,
                    "{rate} Hz tick {tick} trim {} heel {} swimming {swimming}",
                    v.trim(),
                    v.heel()
                );
            }
        }
        assert!(over);
    }
}

#[test]
fn a_fully_inverted_skiff_can_still_be_righted() {
    let mut craft = launch();
    drive(&mut craft, 45, &[]);
    drive(&mut craft, 75, &[Key::I]);
    drive(&mut craft, 145, &[Key::I, Key::U]);
    assert!(craft.crew.as_ref().unwrap().swimmer().is_some());
    let body = &mut craft.with.boat.vessel.body;
    body.turn = DQuat::from_rotation_z(-155_f64.to_radians());
    assert!(craft.with.boat.vessel.heel().abs() > 140.);
    drive(&mut craft, 900, &[Key::B]);
    assert!(craft.crew.as_ref().unwrap().swimmer().is_none());
    assert!(craft.with.boat.vessel.heel().abs() < 10.);
}
