//! How somebody looks while they go, on firm level ground at any step of time.
use oxel_ground::{Column, Domain, Location};
use oxel_systems::{
    math::{add, cross, dot, norm, scale, sub},
    params::{Board, Order, Value},
};
use oxel_walker::{
    Intent, Person,
    skeleton::{Joint, Pose},
};
use std::f64::consts::{PI, TAU};

type Vec3 = [f64; 3];

/// Seconds, the way to go as yaw or none, the yaw to face, and whether they run.
type Beat = (f64, Option<f64>, Option<f64>, bool);

/// Go through `beats` at `rate` steps a second and look at every moment.
fn go(rate: f64, beats: &[Beat], mut look: impl FnMut(f64, &Person, &Pose)) {
    let firm = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let mut world = Domain::new_box(firm, [[-2., -2.], [2., 2.]]);
    let mut who = Person::new(Location::ZERO, 0.);
    let mut time = 0.;
    for &(whole, way, face, run) in beats {
        who.intent = Intent {
            go: way.map_or([0.; 2], |yaw| [yaw.sin(), yaw.cos()]),
            face,
            run,
            ..Intent::default()
        };
        for _ in 0..(whole * rate).round() as usize {
            let at = who.at();
            world.step_among(1. / rate, Default::default(), Some(at), &mut [&mut who]);
            time += 1. / rate;
            look(time, &who, &who.shown().pose());
        }
    }
}
fn at(pose: &Pose, joint: Joint) -> Vec3 {
    pose.joints[joint as usize].at
}
/// Shortest way between two straight pieces.
fn between([a, b]: [Vec3; 2], [c, d]: [Vec3; 2]) -> f64 {
    let (u, v, w) = (sub(b, a), sub(d, c), sub(a, c));
    let (uu, uv, vv, uw, vw) = (dot(u, u), dot(u, v), dot(v, v), dot(u, w), dot(v, w));
    let flat = uu * vv - uv * uv;
    let mut s = if flat > 1e-9 {
        ((uv * vw - vv * uw) / flat).clamp(0., 1.)
    } else {
        0.
    };
    let t = ((uv * s + vw) / vv).clamp(0., 1.);
    s = ((uv * t - uw) / uu).clamp(0., 1.);
    norm(sub(add(a, scale(u, s)), add(c, scale(v, t))))
}
/// Degrees by which a joint is bent.
fn bend(pose: &Pose, [a, b, c]: [Joint; 3]) -> f64 {
    let (u, v) = (sub(at(pose, b), at(pose, a)), sub(at(pose, c), at(pose, b)));
    norm(cross(u, v)).atan2(dot(u, v)).to_degrees()
}
/// Numbers from 0 to 1 that look random and are the same each time.
fn chance(seed: &mut u64) -> f64 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (*seed >> 40) as f64 / (1u64 << 24) as f64
}

/// How near shins and boots come to each other, m, how fast a foot goes, m/s, and the share
/// of all moments in which the legs would touch. Shins under trousers and boots are 9 to
/// 11 cm wide, and cloth gives.
fn legs(rate: f64, beats: &[Beat]) -> (f64, f64, f64) {
    use Joint::*;
    let (mut near, mut quick, mut last) = (9_f64, 0_f64, None);
    let (mut touch, mut all) = (0., 0.);
    go(rate, beats, |_, _, pose| {
        let place = pose.place.relative_to(Location::ZERO);
        let now = [FootL, FootR].map(|j| add(place, at(pose, j)));
        let was: [Vec3; 2] = last.replace(now).unwrap_or(now);
        quick = [0, 1]
            .map(|i| rate * norm(sub(now[i], was[i])))
            .into_iter()
            .fold(quick, f64::max);
        let shins = [[ShinL, FootL], [ShinR, FootR]].map(|l| l.map(|j| at(pose, j)));
        let boots = [[FootL, ToesL], [FootR, ToesR]].map(|l| l.map(|j| at(pose, j)));
        let gap = between(shins[0], shins[1]).min(between(boots[0], boots[1]));
        near = near.min(gap);
        touch += f64::from(u8::from(gap < 0.06));
        all += 1.;
    });
    (near, quick, touch / all)
}

/// The user: "they can cross into each other", above all when turning around.
#[test]
fn legs_never_go_through_each_other() {
    let on = |long, way: f64| (long, Some(way * PI), None, false);
    let aside = |long, way: f64| (long, Some(way * PI), Some(0.), false);
    let spin = |face: f64| (1.5, None, Some(face * PI), false);
    let ways: [(&str, Vec<Beat>); 6] = [
        ("around", vec![on(2., 0.), on(2., 1.), on(2., 0.)]),
        (
            "in a square",
            vec![on(1.3, 0.), on(1.5, 0.5), on(1.5, 1.), on(1.5, -0.5)],
        ),
        (
            "in a circle",
            (0..24).map(|k| on(0.25, f64::from(k) / 12.)).collect(),
        ),
        ("aside", vec![aside(2.2, 0.5), aside(2.2, -0.5)]),
        ("back", vec![aside(3., 1.)]),
        (
            "on the spot",
            vec![spin(0.5), spin(-0.5), spin(1.), spin(0.)],
        ),
    ];
    let mut faults = vec![];
    for rate in [15., 60., 240.] {
        for (name, beats) in &ways {
            let (near, quick, _) = legs(rate, beats);
            if near < 0.08 || quick > 12. {
                faults.push(format!(
                    "{name} at {rate} Hz: {near:.3} m, a foot at {quick:.1} m/s"
                ));
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// Whoever changes their mind several times a second may brush one leg with the other, for
/// no longer than that.
#[test]
fn legs_hardly_touch_in_a_wild_run() {
    let mut seed = 7;
    for rate in [15., 60., 240.] {
        let (mut most, mut touch) = (0_f64, 0.);
        for _ in 0..12 {
            let beats: Vec<Beat> = (0..9)
                .map(|_| {
                    let [long, way, stop, face, run] = [(); 5].map(|()| chance(&mut seed));
                    let turned = (face < 0.4).then_some(TAU * (stop * 7.).fract());
                    let way = (stop > 0.2).then_some(TAU * way);
                    (0.25 + 0.9 * long, way, turned, run < 0.35)
                })
                .collect();
            let (_, quick, share) = legs(rate, &beats);
            most = most.max(quick);
            touch += share / 12.;
        }
        assert!(
            touch < 0.01 && most < 20.,
            "{rate} Hz: legs touch in {:.2} % of all moments, a foot goes at {most:.1} m/s",
            100. * touch
        );
    }
}

/// Arms stood off like those of a doll, or flew up to the face in a run.
#[test]
fn arms_swing_against_the_legs_and_stay_down() {
    use Joint::*;
    let mut wide = vec![];
    for rate in [15., 60., 240.] {
        for run in [false, true] {
            let beats = [(2., Some(0.), None, run), (3., Some(0.), None, run)];
            let (mut range, mut high, mut with) = ([9_f64, -9_f64], -9_f64, 0.);
            let mut last: Option<(f64, Vec3)> = None;
            let mut quick = 0_f64;
            go(rate, &beats, |time, _, pose| {
                if time < 2. {
                    return;
                }
                let hand = sub(at(pose, HandL), at(pose, Chest));
                let feet = at(pose, FootL)[2] - at(pose, FootR)[2];
                range = [range[0].min(hand[2]), range[1].max(hand[2])];
                high = high.max(at(pose, HandL)[1] - at(pose, UpperArmL)[1]);
                with += feet * (hand[2] - at(pose, HandR)[2] + at(pose, Chest)[2]);
                if let Some((then, was)) = last {
                    quick = quick.max(norm(sub(hand, was)) / (time - then));
                }
                last = Some((time, hand));
            });
            let swing = range[1] - range[0];
            wide.push((run, rate, swing));
            let what = if run { "a run" } else { "a walk" };
            assert!(
                with < 0.,
                "{what} at {rate} Hz: arm and leg of a side go together"
            );
            assert!(
                high < if run { -0.05 } else { -0.3 },
                "{what} at {rate} Hz: a hand comes to {high:.2} m over the shoulder"
            );
            // A sprinter's hand goes about 6 m/s past the body.
            assert!(
                quick < if run { 7. } else { 3.5 },
                "{what} at {rate} Hz: a hand moves at {quick:.1} m/s"
            );
            let [least, most] = if run { [0.25, 0.75] } else { [0.2, 0.6] };
            assert!(
                (least..most).contains(&swing),
                "{what} at {rate} Hz: hands swing over {swing:.2} m"
            );
        }
    }
    for run in [false, true] {
        let same: Vec<_> = wide.iter().filter(|w| w.0 == run).map(|w| w.2).collect();
        let [least, most] = same
            .iter()
            .fold([9_f64, 0.], |[a, b], &s| [a.min(s), b.max(s)]);
        assert!(
            most - least < 0.08,
            "it depends on the step of time: {wide:.2?}"
        );
    }
}

/// They stood on bent knees with their arms held off, as if to draw.
#[test]
fn who_stands_stands_at_ease() {
    use Joint::*;
    go(
        60.,
        &[(1., Some(0.), None, false), (6., None, None, false)],
        |time, _, pose| {
            if time < 6.5 {
                return;
            }
            for leg in [[ThighL, ShinL, FootL], [ThighR, ShinR, FootR]] {
                let knee = bend(pose, leg);
                assert!(
                    knee < 13.,
                    "a knee is bent by {knee:.0} degrees at {time:.1} s"
                );
            }
            for arm in [[UpperArmL, ForearmL, HandL], [UpperArmR, ForearmR, HandR]] {
                let elbow = bend(pose, arm);
                assert!(
                    (3.0..30.).contains(&elbow),
                    "an elbow is bent by {elbow:.0} degrees"
                );
            }
            let hands = norm(sub(at(pose, HandL), at(pose, HandR)));
            assert!(
                (0.38..0.56).contains(&hands),
                "hands are {hands:.2} m apart"
            );
            let feet = norm(sub(at(pose, FootL), at(pose, FootR)));
            assert!((0.12..0.3).contains(&feet), "ankles are {feet:.2} m apart");
        },
    );
}

/// Knees went to the chest and boots over the hips.
#[test]
fn the_free_leg_swings_as_low_as_that_of_real_people() {
    use Joint::*;
    for (run, knee, sole) in [(false, 0.75, 0.32), (true, 0.98, 0.75)] {
        let (mut knees, mut ankles) = (0_f64, 0_f64);
        go(60., &[(4., Some(0.), None, run)], |time, _, pose| {
            // The first stride has its own way.
            if time > 1.5 {
                let ground = pose.place.relative_to(Location::ZERO)[1];
                knees = knees.max(at(pose, ShinL)[1] + ground);
                ankles = ankles.max(at(pose, FootL)[1] + ground);
            }
        });
        assert!(
            knees < knee && ankles < sole,
            "run {run}: the knee comes to {knees:.2} m, the ankle to {ankles:.2} m"
        );
    }
}

/// The head went with the camera, so on foot they always looked into it.
#[test]
fn the_head_looks_where_they_go() {
    let nose = |pose: &Pose| {
        let turn = pose.joints[Joint::Head as usize].turn;
        oxel_systems::math::rotate(turn, [0., 0., 1.])
    };
    let beats = [
        (1., Some(0.), None, false),
        (2., Some(0.5 * PI), None, false),
    ];
    go(60., &beats, |time, who, pose| {
        let [x, y, z] = nose(pose);
        assert!(y.abs() < 0.35, "they look {y:.2} up at {time:.1} s");
        // The way they are told to go, but for the moment of the turn.
        let way = if time < 1.05 { 0. } else { 0.5 * PI };
        let aside = (x.atan2(z) - way).abs();
        if !(1.0..1.8).contains(&time) {
            assert!(aside < 0.35, "they look {aside:.2} aside at {time:.1} s");
        }
        assert!(who.velocity()[1].abs() < 1.);
    });
}

/// Who looked down at their boots got their eyes into the collar: the neck nodded all the
/// way, where eyes take a part of it.
#[test]
fn eyes_that_look_down_stay_over_the_collar() {
    let mut world = Domain::new_box(|_| Column::default(), [[-2., -2.], [2., 2.]]);
    let mut who = Person::new(Location::ZERO, 0.);
    for down in [0., 0.4, 0.8, 1.2, 1.5] {
        who.intent = Intent {
            face: Some(0.),
            gaze: -down,
            ..Intent::default()
        };
        for _ in 0..120 {
            world.step_among(1. / 60., Default::default(), None, &mut [&mut who]);
        }
        let [_, up, ahead] = who.eye().relative_to(Location::ZERO);
        // The collar ends at 1.53 m, 9 cm ahead of the neck, and the chest at 17 cm.
        assert!(
            up > 1.54 && ahead > 0.13,
            "looking {down} down the eyes are {up:.3} m up and {ahead:.3} m ahead"
        );
    }
}

/// Each number of the menu at both ends of its range, in the middle of a run with a jump, and
/// while they swim.
#[test]
fn no_parameter_breaks_it() {
    let firm = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let lake = move |at: [f64; 2]| Column {
        height: -4.,
        water_level: Some(0.),
        ..firm(at)
    };
    for deep in [false, true] {
        let mut world = if deep {
            Domain::new_box(lake, [[-2., -2.], [2., 2.]])
        } else {
            Domain::new_box(firm, [[-2., -2.], [2., 2.]])
        };
        let mut who = Person::new(Location::ZERO, 0.);
        let mut board = Board::default();
        board.read(&mut who);
        assert!(board.rows.len() > 30 && board.astray().next().is_none());
        for (turn, row) in board.rows.iter().enumerate() {
            let ends = row.spec.range.map(Value::Number);
            let orders = ends.map(|end| Order::Set(row.path.clone(), end));
            for order in orders.into_iter().chain([Order::Reset(row.path.clone())]) {
                assert!(order.obey(&mut who).is_empty());
                for tick in 0..24 {
                    let yaw = f64::from(turn as u32 % 4) * 0.5 * PI;
                    who.intent = Intent {
                        go: [yaw.sin(), yaw.cos()],
                        run: turn % 3 > 0,
                        jump: tick == 5,
                        crouch: turn % 5 == 4,
                        ..Intent::default()
                    };
                    let at = who.at();
                    world.step_among(1. / 60., Default::default(), Some(at), &mut [&mut who]);
                }
                let high = who.hips().relative_to(Location::ZERO)[1];
                let pose = who.shown().pose();
                let may = if deep { -4.0..0.6 } else { 0.05..2.5 };
                assert!(
                    may.contains(&high) && pose.joints.iter().all(|j| norm(j.at) < 2.),
                    "after {order:?}: hips at {high} m"
                );
            }
        }
    }
}

/// The legs of those who lay on their face went into the ground, and while they got up
/// the body spun half around.
#[test]
fn who_falls_lies_on_the_ground_and_gets_up_without_a_spin() {
    let firm = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let mut faults = vec![];
    for rate in [15., 60., 240.] {
        for way in 0..4 {
            let mut world = Domain::new_box(firm, [[-4., -4.], [4., 4.]]);
            let mut who = Person::new(Location::ZERO, 0.4);
            let (sin, cos) = (0.4 + 0.5 * PI * f64::from(way)).sin_cos();
            let (mut low, mut fast) = ((9_f64, 0, 0.), (0_f64, 0, 0.));
            let mut last: Option<(Vec3, Pose)> = None;
            let mut rose = false;
            for tick in 0..(9. * rate) as usize {
                if tick == 5 {
                    who.shove([330. * sin, 0., 330. * cos], 0.4);
                }
                let at = who.at();
                world.step_among(1. / rate, Default::default(), Some(at), &mut [&mut who]);
                let pose = who.shown().pose();
                let place = pose.place.relative_to(Location::ZERO);
                let time = tick as f64 / rate;
                for (k, joint) in pose.joints.iter().enumerate() {
                    let high = place[1] + joint.at[1];
                    if who.lies() && high < low.0 {
                        low = (high, k, time);
                    }
                    // And in the moment in which they are up.
                    let was = last.filter(|_| who.rises() || rose);
                    let moved = was.map_or(0., |(from, was)| {
                        let went = sub(add(place, joint.at), add(from, was.joints[k].at));
                        rate * norm(went)
                    });
                    // The tips of the fingers turn with the hand, a hand's length away.
                    let moved = moved * if k > 20 { 11. / 12. } else { 1. };
                    if moved > fast.0 {
                        fast = (moved, k, time);
                    }
                }
                last = Some((place, pose));
                rose = who.rises();
            }
            assert!(who.books().falls == 1 && !who.lies());
            if low.0 < -0.02 || fast.0 > 11. {
                faults.push(format!(
                    "way {way}, {rate} Hz: low {low:.2?} (m, joint, s), fast {fast:.2?} (m/s, joint, s)"
                ));
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}
