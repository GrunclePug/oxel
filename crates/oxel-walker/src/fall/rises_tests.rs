//! Everybody who falls gets up again, whatever they fell from and into, at any rate of steps.
use super::{plan::GetsUp, *};
use glam::{DQuat as Rot, DVec3 as V};
use oxel_ground::{Contact, Location};
use oxel_systems::ground::{Strength, Surface};

const RATES: [i32; 3] = [30, 60, 144];

/// Hard ground, below so much water.
struct Pool(f64);
impl Ground for Pool {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            height: -self.0,
            water_depth: self.0,
            ..Surface::default()
        }
    }
    fn apply(&mut self, _: Contact) {}
    fn stir(&mut self, _: Vec3, impulse: Vec3) -> Vec3 {
        impulse
    }
}
fn stands(floor: &mut Pool, hz: i32) -> Person {
    let mut p = Person::new(Location::new(0., -floor.0, 0.), 0.);
    for _ in 0..hz {
        p.meet(floor, Location::ZERO, 1. / f64::from(hz));
    }
    p
}
fn head(p: &Person) -> f64 {
    p.eye().relative_to(Location::ZERO)[1]
}

/// Pushed over in eight directions, thrown at 7 m/s, dropped onto the front, the back and the
/// sides, and let go of nearly upright.
fn falls(id: usize, hz: i32) -> Person {
    let mut p = stands(&mut Pool(0.), hz);
    if id < 8 {
        let (sin, cos) = (std::f64::consts::FRAC_PI_4 * id as f64).sin_cos();
        p.shove([330. * sin, 0., 330. * cos], 0.4);
    } else if id == 8 {
        let turn = Rot::from_rotation_x(0.46).to_array();
        let at = Location::new(0., 1.45, 0.);
        p.release(at, 0., [0.5, 1., 7.], turn, [1.6, -0.5, 0.3]);
    } else {
        let (tip, roll, high) = [
            (1.57, 0., 0.3),
            (-1.57, 0., 0.3),
            (-1.43, 1.1, 0.3),
            (1.57, 0.98, 0.3),
            (-1.57, 0.44, 0.3),
            (0.07, 0., 0.97),
            (-0.04, -0.02, 0.97),
        ][id - 9];
        let turn = (Rot::from_rotation_x(tip) * Rot::from_rotation_y(roll)).to_array();
        p.release(Location::new(0., high, 0.), 0., [0.; 3], turn, [0.; 3]);
    }
    p
}

/// They rolled over, pushed up onto straight arms, fell back and tried again for ever. Others
/// straightened their knees first and hung there head down before the back came up.
#[test]
fn who_falls_gets_up_in_one_go() {
    let mut faults = vec![];
    for (hz, id) in RATES
        .into_iter()
        .flat_map(|hz| (0..16).map(move |id| (hz, id)))
    {
        let h = 1. / f64::from(hz);
        let mut p = falls(id, hz);
        let mut tries = vec![];
        let (mut low, mut fast, mut hangs, mut bent) =
            (0_f64, 0_f64, 0., (0., crate::skeleton::Joint::Pelvis, 0.));
        let mut done = None;
        for k in 1..=hz * 7 {
            let was = p.shown().pose();
            p.meet(&mut Pool(0.), Location::ZERO, h);
            let Some(f) = &p.fall else {
                done = Some(f64::from(k) * h);
                break;
            };
            if tries.last() != Some(&f.control.effort) {
                tries.push(f.control.effort);
            }
            if k * 10 > hz {
                for (i, by) in motor::limit_excess(&f.body).into_iter().enumerate() {
                    if by > bent.0 {
                        bent = (by, JOINT[i], f64::from(k) * h);
                    }
                }
            }
            let up = f.body.rotation(2) * V::Y;
            if p.hip[1] > 0.8 && up.y < 0. {
                hangs += h;
            }
            let now = p.shown().pose();
            let shift = V::from(now.place.relative_to(was.place));
            for (a, b) in now.joints.iter().zip(was.joints) {
                low = low.min(now.place.relative_to(Location::ZERO)[1] + a.at[1]);
                if f.rises() {
                    fast = fast.max((shift + V::from(a.at) - V::from(b.at)).length() / h);
                }
            }
        }
        let again = (1..tries.len()).any(|i| tries[..i].contains(&tries[i]));
        eprintln!(
            "{hz} {id}: up {done:.2?} low {low:.3} fast {fast:.2} hangs {hangs:.2} bent {bent:.2?} {tries:?}"
        );
        if done.is_none() || again || low < -0.06 || fast > 9. || hangs > 0.2 || bent.0 > 10. {
            faults.push((hz, id, done, low, fast, hangs, bent, tries));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// In water up to the hips they lay under it for ever, for nothing pressed on their hands and
/// boots. In deeper water they drifted there half upright.
#[test]
fn who_falls_into_water_of_any_depth_comes_up_and_stays_up() {
    let mut faults = vec![];
    for (hz, depth) in RATES.into_iter().flat_map(|hz| {
        [0.3, 0.45, 0.6, 0.75, 0.9, 1., 1.1, 1.2, 1.5, 1.8, 2.5].map(|depth| (hz, depth))
    }) {
        for push in [[0., -400.], [0., 400.], [350., 0.]] {
            let mut pool = Pool(depth);
            let mut p = stands(&mut pool, hz);
            p.shove([push[0], 0., push[1]], 0.6);
            let mut under = 0.;
            for k in 1..=hz * 9 {
                p.meet(&mut pool, Location::ZERO, 1. / f64::from(hz));
                if head(&p) < 0. {
                    under = f64::from(k) / f64::from(hz);
                }
            }
            let ends = (p.lies(), p.swims(), head(&p), p.swim.tilt);
            eprintln!("{hz} Hz {depth} m {push:?}: under until {under:.1} s, {ends:.2?}");
            if under > 4. || p.lies() || p.swims() != (depth > 1.4) {
                faults.push((hz, depth, push, under, ends));
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// A deck that speeds up under them pulls at their boots all the way up.
#[test]
fn who_falls_on_a_deck_that_speeds_up_gets_up_and_goes_with_it() {
    for hz in RATES {
        let h = 1. / f64::from(hz);
        let mut p = Person::new(Location::new(0., 1.2, 0.), 0.);
        p.decks.push(crate::Deck {
            boxes: vec![[[-3., 1., -9.], [3., 1.2, 9.]]],
            ..crate::Deck::default()
        });
        let mut was = None;
        let speed = |t: f64| 3. * (t - 0.3).clamp(0., 2.);
        for k in 0..hz * 8 {
            let v = speed(f64::from(k) * h);
            p.decks[0].at = p.decks[0].at.translated([0., 0., v * h]);
            p.decks[0].velocity = [0., 0., v];
            if k == hz / 3 {
                p.shove([250., 0., 0.], 0.5);
            }
            p.meet(&mut Pool(0.), Location::ZERO, h);
            let now = p.fall.as_ref().map(|f| (f.control.effort, f.supported()));
            if now != was {
                eprintln!("ride {hz} {:.2} {now:?}", f64::from(k) * h);
                was = now;
            }
        }
        let place = p.hips().relative_to(p.decks[0].at);
        let slip = p.velocity()[2] - speed(8.);
        eprintln!(
            "{hz} Hz: lies {} at {place:.2?}, slips {slip:.3} m/s, {:?}",
            p.lies(),
            p.fall
                .as_ref()
                .map(|f| (f.control.effort, f.supported(), &f.support))
        );
        assert!(!p.lies() && place[1] > 2.05, "{hz} Hz: {place:?}");
        assert!(slip.abs() < 0.05, "{hz} Hz: {slip} m/s against the deck");
    }
}

/// Whoever is back on their boots and leans on a wall gets a small push from it in each
/// tick. That is no reason to fall again. A real blow still is.
#[test]
fn who_leans_on_a_wall_while_getting_up_stays_up() {
    for hz in RATES {
        let h = 1. / f64::from(hz);
        for (blow, falls) in [(30., false), (400., true)] {
            let mut p = stands(&mut Pool(0.), hz);
            p.shove([0., 0., 300.], 0.4);
            let supported = |p: &Person| p.fall.as_ref().is_some_and(|f| f.supported());
            let mut left = 9 * hz;
            while !supported(&p) {
                p.meet(&mut Pool(0.), Location::ZERO, h);
                left -= 1;
                assert!(left > 0, "{hz} Hz: they never got up");
            }
            // The wall gives back what the weight leans on it with, in N.
            for _ in 0..hz / 2 {
                p.hit(oxel_systems::Push {
                    axes: 0,
                    six: [blow * if falls { 1. } else { h }, 0., 0., 0., 0., 0.],
                });
                p.meet(&mut Pool(0.), Location::ZERO, h);
                if falls {
                    break;
                }
            }
            let fell = p.fall.is_some() && !supported(&p);
            assert_eq!(fell, falls, "{hz} Hz, {blow}");
        }
    }
}

/// The ends of the parameters that decide when somebody is up, or tries the other shoulder.
#[test]
fn who_stands_up_low_or_rolls_in_haste_gets_up_too() {
    let own = GetsUp::default();
    let ends = [
        GetsUp { high: 0.8, ..own },
        GetsUp { high: 1., ..own },
        GetsUp { low: 0.4, ..own },
        GetsUp { low: 0.8, ..own },
        GetsUp { rolls: 0.6, ..own },
        GetsUp { rolls: 5., ..own },
    ];
    for hz in RATES {
        for how in ends {
            for id in 0..16 {
                let mut p = falls(id, hz);
                p.gets_up = how;
                let mut left = 9 * hz;
                while p.lies() {
                    p.meet(&mut Pool(0.), Location::ZERO, 1. / f64::from(hz));
                    left -= 1;
                    assert!(left > 0, "{hz} Hz, fall {id}, {how:?}");
                }
            }
        }
    }
}

/// Something impossible about somebody who gets up is neither saved nor loaded.
#[test]
fn a_save_with_nonsense_about_getting_up_is_refused() -> std::io::Result<()> {
    use crate::state;
    let spoil: [fn(&mut Fall); 6] = [
        |f| f.control.grasp = 1.5,
        |f| f.control.since = -1.,
        |f| f.control.air = f64::NAN,
        |f| f.control.side = 0.,
        |f| f.control.shock = 2.,
        |f| f.support.as_mut().expect("on their boots").since = -1.,
    ];
    let mut p = falls(0, 60);
    while !p.fall.as_ref().is_some_and(|f| f.supported()) {
        p.meet(&mut Pool(0.), Location::ZERO, 1. / 60.);
    }
    assert!(state::decode(&state::encode(&p)?).is_ok());
    for (k, spoil) in spoil.into_iter().enumerate() {
        let mut q = p.clone();
        spoil(q.fall.as_mut().expect("still coming round"));
        assert!(!q.fall.as_ref().expect("still coming round").valid(), "{k}");
        assert!(state::encode(&q).is_err(), "{k}");
    }
    Ok(())
}

/// A river this deep and fast, on wet concrete, as far as this to either side. Then the bank.
struct River(f64, f64, f64);
impl Ground for River {
    fn sample(&self, x: f64, _: f64) -> Surface {
        let River(depth, flow, wide) = *self;
        if x.abs() > wide {
            return Surface::default();
        }
        Surface {
            height: -depth,
            water_depth: depth,
            water_velocity: [0., -flow],
            ..Surface::default()
        }
    }
    fn strength(&self, _: f64, _: f64, pressure: f64, _: f64) -> Option<Strength> {
        Some(Strength {
            shear_pa: 0.49 * pressure,
            ..Strength::default()
        })
    }
    fn apply(&mut self, _: Contact) {}
    fn stir(&mut self, _: Vec3, impulse: Vec3) -> Vec3 {
        impulse
    }
}

/// Water that takes somebody off their feet goes on doing so. They do not bob up and down in it
/// several times a second, they keep the head over it, and they get out at the side.
#[test]
fn whoever_a_current_sweeps_away_does_not_bob_up_and_down() {
    let own = GetsUp::default();
    let rivers = [(0.26, 3.1), (0.35, 2.6), (0.35, 3.5), (0.5, 2.5), (0.8, 2.)];
    let ends = [
        GetsUp { dares: 0.2, ..own },
        GetsUp { dares: 1., ..own },
        GetsUp {
            crouches: 0.7,
            ..own
        },
    ];
    let cases = rivers.map(|river| (river, own)).into_iter().chain(
        ends.into_iter()
            .flat_map(|how| [((0.31, 3.2), how), ((0.5, 2.5), how)]),
    );
    let mut faults = vec![];
    for ((depth, flow), how) in cases {
        for hz in RATES {
            // Some stand still, others try to get out at the side.
            for go in [0., 1.] {
                let mut river = River(depth, flow, f64::MAX);
                let mut p = Person::new(Location::new(0., -depth, 0.), 0.);
                p.gets_up = how;
                p.intent.go = [go, 0.];
                let (mut under, mut worst) = (0., 0.);
                let mut changes = vec![];
                let mut from = None;
                for k in 0..hz * 8 {
                    p.meet(&mut river, Location::ZERO, 1. / f64::from(hz));
                    under = if head(&p) < 0. {
                        under + 1. / f64::from(hz)
                    } else {
                        0.
                    };
                    worst = f64::max(worst, under);
                    if p.lies() && from.is_none() {
                        from = Some(p.hips().relative_to(Location::ZERO)[0]);
                    }
                    let now = p.fall.as_ref().map(|f| f.control.effort);
                    if changes.last().is_none_or(|&(_, was)| was != now) {
                        changes.push((f64::from(k) / f64::from(hz), now));
                    }
                }
                let falls = p.books().falls;
                let aside = p.hips().relative_to(Location::ZERO)[0] - from.unwrap_or(0.);
                let ends = how != own;
                if !(1..=4).contains(&falls)
                    || worst > 2.
                    || go > 0. && aside < if ends { 0.3 } else { 0.7 }
                {
                    let how = [how.dares, how.crouches];
                    let told = format!(
                        "{depth} m at {flow} m/s, {how:?}, {hz} Hz, go {go}: {falls} falls, under \
                         for {worst:.2} s, {aside:.2} m aside, {changes:.1?}"
                    );
                    faults.push(told);
                }
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// They get to the bank by themselves, and stand up there.
#[test]
fn whoever_steers_out_of_a_current_gets_up_on_the_bank() {
    for hz in RATES {
        // How long they wrestle with the edge of the bank depends on every wave of a limb.
        let mut times = vec![];
        for (depth, flow) in
            (0..8).map(|i| (0.26 + 0.09 * f64::from(i % 2), 3.1 + 0.08 * f64::from(i)))
        {
            let mut river = River(depth, flow, 0.8);
            let mut p = Person::new(Location::new(0., -depth, 0.), 0.);
            for _ in 0..hz * 4 {
                if !p.lies() {
                    p.meet(&mut river, Location::ZERO, 1. / f64::from(hz));
                }
            }
            assert!(p.lies(), "{hz} Hz, {depth} m at {flow} m/s: still stands");
            p.intent.go = [1., 0.];
            let mut took = 0;
            while p.lies() || p.hips().relative_to(Location::ZERO)[0] < 0.8 {
                p.meet(&mut river, Location::ZERO, 1. / f64::from(hz));
                took += 1;
                let at = p.hips().relative_to(Location::ZERO);
                assert!(
                    took < 60 * hz,
                    "{hz} Hz, {depth} m at {flow} m/s: at {at:.2?}"
                );
            }
            times.push(f64::from(took) / f64::from(hz));
        }
        let long = times.iter().filter(|&&t| t > 16.).count();
        assert!(long <= 2, "{hz} Hz: out after {times:.1?} s");
    }
}

/// A pier over a fast river is dry, and one that the river just covers holds with the grip of its
/// planks. Whoever falls on it gets up, and does not swim there. On a raft that goes along with
/// the river the water stands still.
#[test]
fn who_falls_on_a_pier_over_a_river_gets_up() {
    for hz in RATES {
        for (over, flow, goes) in [
            (0.1, 2.5, 0.),
            (1., 2.5, 0.),
            (-0.2, 1.5, 0.),
            (-0.2, 3., -3.),
        ] {
            let h = 1. / f64::from(hz);
            let mut p = Person::new(Location::new(0., over, 0.), 0.);
            p.decks.push(crate::Deck {
                boxes: vec![[[-3., over - 0.2, -9.], [3., over, 9.]]],
                velocity: [0., 0., goes],
                ..crate::Deck::default()
            });
            // The bed is of no use to them.
            let mut river = River(2., flow, f64::MAX);
            let mut lay = false;
            for k in 0..hz * 9 {
                if k == hz / 3 {
                    p.shove([250., 0., 0.], 0.5);
                }
                p.decks[0].at = p.decks[0].at.translated([0., 0., goes * h]);
                p.meet(&mut river, Location::ZERO, h);
                lay |= p.lies();
                assert!(
                    !p.swims(),
                    "{hz} Hz: swims on planks {over} m over the water"
                );
            }
            let hips = p.hips().relative_to(Location::ZERO)[1] - over;
            assert!(
                lay && !p.lies() && hips > 0.85,
                "{hz} Hz, planks {over} m over {flow} m/s that go {goes} m/s: hips at {hips} m"
            );
        }
    }
}

/// A deck without boxes is gone, and may have its place in another chart. Asking where that is
/// stops the game.
#[test]
fn a_deck_that_is_gone_bothers_nobody_who_lies_there() {
    let gone = crate::Deck {
        at: Location::ZERO.on(1),
        sides: false,
        ..crate::Deck::default()
    };
    assert_eq!(gone.top([0.; 3], Location::ZERO, 0.), None);
    let mut p = Person::new(Location::ZERO, 0.);
    let back = Rot::from_rotation_x(-1.5).to_array();
    p.release(Location::new(0., 0.2, 0.), 0., [0.; 3], back, [0.; 3]);
    p.decks.push(gone);
    p.decks.push(crate::Deck {
        at: Location::new(0.1, 0.55, 0.2),
        boxes: vec![[[-0.5, -0.1, -0.5], [0.5, 0.1, 0.6]]],
        ..crate::Deck::default()
    });
    for _ in 0..30 {
        p.meet(&mut Pool(0.), Location::ZERO, 1. / 60.);
    }
    assert!(p.lies());
}

/// A player in a shared world sees themselves get up as the host says, and walk on with the
/// stick held. Their own picture must not drop when the host lets go of the fall.
#[test]
fn whoever_follows_a_host_out_of_a_fall_does_not_drop() {
    let mut faults = vec![];
    for hz in RATES {
        for push in [[0., 338.], [234., 260.], [-234., 260.], [0., -420.]] {
            let mut ground = Pool(0.);
            let mut host = stands(&mut ground, hz);
            host.intent.go = [0., 1.];
            let mut own = host.clone();
            host.shove([push[0], 0., push[1]], 0.45);
            let (mut lay, mut up, mut low) = (false, 0, 9_f64);
            for _ in 0..7 * hz {
                host.meet(&mut ground, Location::ZERO, 1. / f64::from(hz));
                let part = 1. - (-20. / f64::from(hz)).exp();
                let part = if own.follow_fall(&host.falling_joints(), part) {
                    1.
                } else {
                    part
                };
                let off = host.at().relative_to(own.at()).map(|d| d * part);
                let v = V::from(own.velocity()).lerp(host.velocity().into(), part);
                own.correct_pose(off, host.yaw(), v.to_array());
                own.meet(&mut ground, Location::ZERO, 1. / f64::from(hz));
                let hips = own.hips().relative_to(Location::ZERO)[1];
                lay |= hips < 0.35;
                if up > 0 || lay && hips > 0.9 {
                    up += 1;
                    low = low.min(hips);
                }
            }
            if up < 2 * hz || low < 0.8 {
                faults.push(format!(
                    "{push:?} at {hz} Hz: up for {up} ticks, down to {low:.2} m"
                ));
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// From a stand and after a fall, whichever way they face. They lifted the outer foot first when
/// they had to turn round, could not get it past the leg that they stood on, and dropped by
/// 20 to 45 cm.
#[test]
fn a_walk_can_start_in_any_direction() {
    let way = |part: i32| {
        let (sin, cos) = (std::f64::consts::FRAC_PI_8 * f64::from(part)).sin_cos();
        [sin, cos]
    };
    let starts = (0..16).map(|go| (None, go));
    let falls = (0..64).map(|k| (Some(way(k / 4)), 4 * (k % 4)));
    let mut faults = vec![];
    for (hz, (push, go)) in RATES
        .into_iter()
        .flat_map(|hz| starts.clone().chain(falls.clone()).map(move |c| (hz, c)))
    {
        let mut floor = Pool(0.);
        let mut p = stands(&mut floor, hz);
        if let Some([x, z]) = push {
            p.shove([350. * x, 0., 350. * z], 0.45);
        }
        p.intent.go = way(go);
        let (mut up, mut low) = (0, 9_f64);
        for _ in 0..7 * hz {
            p.meet(&mut floor, Location::ZERO, 1. / f64::from(hz));
            // On their boots, though the arms may still settle.
            if p.fall.as_ref().is_none_or(|f| f.supported())
                && (push.is_none() || p.books.falls > 0)
            {
                up += 1;
                low = low.min(p.hip[1]);
            }
        }
        let least = if push.is_some() { 0.75 } else { 0.83 };
        if up < 2 * hz || low < least {
            faults.push(format!(
                "{hz} Hz, pushed {push:?}, to {go}/16: up for {up}, hips down to {low:.2} m"
            ));
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}
