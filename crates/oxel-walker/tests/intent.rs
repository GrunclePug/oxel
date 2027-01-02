//! From a change of control to the first pressure shift, step and new speed.
//! On a force plate we can see which part of which boot took the load.
use oxel_ground::{Contact, Ground, Location};
use oxel_systems::{
    ground::{Strength, Surface},
    math::rotate,
};
use oxel_walker::{Intent, Person, Touch, skeleton::Joint};
use std::f64::consts::{PI, TAU};

const RATES: [i32; 3] = [30, 60, 144];

struct Plate {
    grade: f64,
    grip: f64,
    moment: [f64; 3],
}
impl Ground for Plate {
    fn sample(&self, _: f64, z: f64) -> Surface {
        let len = self.grade.hypot(1.);
        Surface {
            height: z * self.grade,
            normal: [0., 1. / len, -self.grade / len],
            ..Surface::default()
        }
    }
    fn strength(&self, _: f64, _: f64, pressure: f64, _: f64) -> Option<Strength> {
        Some(Strength {
            shear_pa: pressure * self.grip,
            ..Strength::default()
        })
    }
    fn apply(&mut self, c: Contact) {
        for (m, p) in self.moment.iter_mut().zip([c.point[0], 1., c.point[2]]) {
            *m += p * c.normal_load;
        }
    }
}
struct Trial {
    who: Person,
    floor: Plate,
    hz: i32,
}
fn run() -> Intent {
    Intent {
        go: [0., 1.],
        run: true,
        ..Intent::default()
    }
}
fn reverse() -> Intent {
    Intent {
        go: [0., -1.],
        ..run()
    }
}
impl Trial {
    fn new(hz: i32) -> Self {
        let mut t = Self {
            hz,
            who: Person::new(Location::ZERO, 0.),
            floor: Plate {
                grip: 0.8,
                grade: 0.,
                moment: [0.; 3],
            },
        };
        for _ in 0..3 * hz {
            t.step();
        }
        t
    }
    fn step(&mut self) {
        self.floor.moment = [0.; 3];
        self.who
            .meet(&mut self.floor, Location::ZERO, 1. / f64::from(self.hz));
    }
    fn z(&self) -> f64 {
        self.who.at().relative_to(Location::ZERO)[2]
    }
    fn reach(&mut self, target: impl Fn(&Self) -> bool) -> f64 {
        for i in 0..5 * self.hz {
            if target(self) {
                return f64::from(i) / f64::from(self.hz);
            }
            self.step();
        }
        panic!(
            "{} Hz: never reached target, at {} and {:?} m/s",
            self.hz,
            self.z(),
            self.who.velocity()
        );
    }
    fn run_in(&mut self) {
        self.who.intent = run();
        for _ in 0..3 * self.hz {
            self.step();
        }
    }
}
fn yaw(who: &Person, joint: Joint) -> f64 {
    let p = who.shown().pose();
    let [x, _, z] = rotate(p.joints[joint as usize].turn, [0., 0., 1.]);
    x.atan2(z)
}
fn delta(a: f64, b: f64) -> f64 {
    (a - b + PI).rem_euclid(TAU) - PI
}
fn up(who: &Person) -> [f64; 3] {
    rotate(
        who.shown().pose().joints[Joint::Chest as usize].turn,
        [0., 1., 0.],
    )
}

#[test]
fn weight_goes_back_and_towards_the_foot_that_will_swing() {
    for hz in RATES {
        for run in [false, true] {
            let mut t = Trial::new(hz);
            let mut rest = Trial::new(hz);
            t.who.intent = Intent {
                go: [0., 1.],
                run,
                ..Intent::default()
            };
            let mut back = 0_f64;
            let mut side = [0_f64; 2];
            let mut last = 0_f64;
            let mut first = None;
            for i in 1..=hz / 2 {
                t.step();
                rest.step();
                let soles = t.who.soles();
                if let Some(swing) = soles.iter().position(|f| !f.down) {
                    first = Some((swing, i));
                    break;
                }
                let [left, load, ahead] = t.floor.moment;
                let x = left / load;
                side[0] = side[0].max(x);
                side[1] = side[1].min(x);
                back = back.min(ahead / load);
                last = x;
                if i == 2 {
                    let leans = up(&t.who)[2] - up(&rest.who)[2];
                    assert!(
                        leans > 0.025 && t.who.velocity()[2] > 0.,
                        "{hz} Hz, run={run}: early lean {leans}"
                    );
                }
            }
            let (leg, tick) = first.expect("must leave the ground");
            let sign = if leg == 0 { 1. } else { -1. };
            let delay = f64::from(tick) / f64::from(hz);
            assert!(
                back < -0.012 && side[leg] * sign > 0.009 && last * sign < -0.018,
                "{hz} Hz run={run}, leg {leg}: pressure {back} {side:?} {last} at {delay}s"
            );
            assert!((0.08..0.37).contains(&delay));
        }
    }
}

#[test]
fn a_runner_brakes_over_the_plant_and_turns_only_once() {
    for hz in RATES {
        for offset in [0., 0.002, -0.002] {
            let mut t = Trial::new(hz);
            t.run_in();
            let mut p = t.who.soles();
            let mut previous = t.who.yaw();
            let mut travel = 0.;
            let mut contacts = 0;
            let mut plant = 0_f64;
            let mut low = t.who.hips().local[1];
            let mut lean = 1_f64;
            let before = [
                yaw(&t.who, Joint::Head),
                yaw(&t.who, Joint::Chest),
                previous,
            ];
            let mut order = [f64::INFINITY; 3];
            for i in 1..=3 * hz {
                let jitter = if i % 2 == 0 { offset } else { -offset };
                t.who.intent = Intent {
                    go: [jitter, -1.],
                    ..run()
                };
                t.step();
                let who = &t.who;
                let now = [yaw(who, Joint::Head), yaw(who, Joint::Chest), who.yaw()];
                let s = f64::from(i) / f64::from(hz);
                for j in 0..3 {
                    if delta(now[j], before[j]).abs() > 0.24 {
                        order[j] = order[j].min(s);
                    }
                }
                if i == 2 {
                    let head = delta(now[0], before[0]).abs();
                    assert!(
                        head > 0.035,
                        "{hz} Hz, head still after two pictures: {head}"
                    );
                }
                travel += delta(now[2], previous).abs();
                previous = now[2];
                let next = who.soles();
                if who.velocity()[2] > 0. {
                    low = low.min(who.hips().local[1]);
                    lean = lean.min(up(who)[2]);
                    for k in 0..2 {
                        if next[k].down && !p[k].down {
                            plant = plant.max(next[k].at.relative_to(who.hips())[2]);
                            contacts += 1;
                        }
                    }
                }
                p = next;
            }
            eprintln!(
                "{hz} Hz, {offset}: {order:?}, {contacts} braking steps, forward reach {plant}, low {low}, lean {lean}, yaw {travel}"
            );
            assert!(
                order[0] < order[1] && order[1] <= order[2] && order[2] < 0.55,
                "{hz} Hz {order:?}"
            );
            assert!((1..=3).contains(&contacts) && (0.27..0.72).contains(&plant));
            assert!(low < 0.83 && low > 0.62 && lean < -0.055);
            assert!(travel < PI + 0.36 && previous.abs() > 2.92);
            assert_eq!(t.who.books().falls, 0);
        }
    }
}

#[test]
fn sprint_stop_and_reversal_cover_human_distances() {
    for hz in RATES {
        let mut sprint = Trial::new(hz);
        sprint.who.build.mass = 75.;
        sprint.who.build.drive = 6.55;
        sprint.who.build.run = 8.26;
        sprint.who.build.fades = 8.26;
        sprint.who.intent = run();
        let race = sprint.reach(|t| t.z() >= 20.);
        // Which foot is down makes a difference of 0.3 s, so take the mean
        // over the two steps of a stride.
        const STARTS: i32 = 12;
        let [mut time, mut distance] = [0.; 2];
        for k in 0..STARTS {
            let mut stop = Trial::new(hz);
            stop.who.build.run = 5.3;
            stop.run_in();
            for _ in 0..(0.72 * f64::from(hz * k) / f64::from(STARTS)).round() as i32 {
                stop.step();
            }
            let from = stop.z();
            stop.who.intent = Intent::default();
            time += stop.reach(|t| t.who.velocity()[0].hypot(t.who.velocity()[2]) < 0.15)
                / f64::from(STARTS);
            distance += (stop.z() - from) / f64::from(STARTS);
        }

        // First acceleration and turnaround of a modified 505. Give the
        // runner the reverse command on reaching the measured entry speed.
        let mut t = Trial::new(hz);
        t.who.intent = run();
        t.reach(|t| t.who.velocity()[2] >= 0.2);
        let start = t.z();
        let run_in = t.reach(|t| t.who.velocity()[2] >= 4.49);
        let entry = t.z();
        t.who.intent = reverse();
        let brake = t.reach(|t| t.who.velocity()[2] <= 0.);
        let apex = t.z();
        let exit = t.reach(|t| t.z() <= apex - 5.);
        eprintln!(
            "{hz} Hz: sprint {race}, stop {time} s {distance} m, 505 {run_in} s {} m, {brake} s {} m, exit {exit}",
            entry - start,
            apex - entry
        );
        assert!((race - 3.67).abs() < 0.18);
        assert!((time - 1.01).abs() < 0.09 && (distance - 3.03).abs() < 0.41);
        assert!((run_in - 0.92).abs() < 0.23 && (entry - start - 2.66).abs() < 0.43);
        assert!((brake - 0.76).abs() < 0.17 && (apex - entry - 2.14).abs() < 0.4);
        assert!((exit - 1.34).abs() < 0.25);
    }
}

#[test]
fn a_step_aside_or_back_begins_above_the_belt() {
    for hz in RATES {
        for dir in [[1., 0.], [-1., 0.], [0., -1.]] {
            let mut trial = Trial::new(hz);
            let before = up(&trial.who);
            trial.who.intent = Intent {
                go: dir,
                face: Some(0.),
                ..Intent::default()
            };
            trial.step();
            trial.step();
            let chest = up(&trial.who);
            let lean = dir[0] * (chest[0] - before[0]) + dir[1] * (chest[2] - before[2]);
            assert!(lean > 0.02, "{hz} Hz {dir:?}: {lean}");
            assert!(trial.who.soles().iter().all(|f| f.down));
            for _ in 2..hz {
                trial.step();
            }
            let [x, _, z] = trial.who.velocity();
            assert!(dir[0] * x + dir[1] * z > 0.72);
            assert_eq!(trial.who.books().falls, 0);
        }
    }
}

#[test]
fn the_stride_can_turn_with_full_hands_and_on_a_grade() {
    for hz in RATES {
        for (load, grade) in [(20., 0.), (0., 0.15), (0., -0.15)] {
            let mut t = Trial::new(hz);
            t.floor.grade = grade;
            t.who.build.load = load;
            for i in 0..6 * hz {
                if load > 0. {
                    let (s, c) = t.who.yaw().sin_cos();
                    t.who.hands = [0.19_f64, -0.19].map(|x| {
                        let out = x.signum();
                        Some(Touch {
                            at: [c * x + s * 0.37, 0.16, -s * x + c * 0.37],
                            palm: [-c * out, 0., s * out],
                            along: [s, 0., c],
                            curl: 0.6,
                        })
                    });
                }
                t.who.intent = if i < 3 * hz { run() } else { reverse() };
                t.step();
                if load > 0. && i > hz {
                    let pose = t.who.shown().pose();
                    for (j, touch) in [Joint::HandL, Joint::HandR].into_iter().zip(t.who.hands) {
                        let error = oxel_systems::math::norm(oxel_systems::math::sub(
                            pose.joints[j as usize].at,
                            touch.expect("hand touch").at,
                        ));
                        assert!(error < 0.22, "{hz} Hz, hand slipped {error} m");
                    }
                }
            }
            assert_eq!(t.who.books().falls, 0);
            assert!(t.who.velocity()[2] < -2.5 && t.who.yaw().abs() > 2.9);
        }
    }
}

#[test]
fn intending_to_reverse_in_the_air_must_wait_for_the_ground() {
    for hz in RATES {
        let mut t = Trial::new(hz);
        t.who.intent = Intent {
            jump: true,
            ..Intent::default()
        };
        t.reach(|t| !t.who.grounded());
        t.who.intent = reverse();
        let takeoff = t.who.velocity();
        for _ in 0..hz / 5 {
            t.step();
        }
        let v = t.who.velocity();
        assert!(v[1] < takeoff[1] && v[2].abs() < 0.01);
        assert!(yaw(&t.who, Joint::Head).abs() > 0.45);
        t.reach(|t| t.who.grounded());
        t.reach(|t| t.who.velocity()[2] < -3.);
        assert_eq!(t.who.books().falls, 0);
    }
}

#[test]
fn a_sideways_shove_calls_for_the_near_foot() {
    for hz in RATES {
        for dir in [-1_f64, 1.] {
            let mut t = Trial::new(hz);
            let initial = t.who.soles();
            let out = usize::from(dir < 0.);
            t.who.shove([dir * 1.1 * t.who.mass(), 0., 0.], 0.);
            let mut first = None;
            let mut caught = None;
            let mut steps = 0;
            let mut previous = initial;
            for i in 1..=2 * hz {
                t.step();
                let next = t.who.soles();
                for k in 0..2 {
                    if previous[k].down && !next[k].down {
                        first.get_or_insert(k);
                        steps += 1;
                    }
                    if !previous[k].down && next[k].down {
                        let time = f64::from(i) / f64::from(hz);
                        let across = dir * next[k].at.relative_to(initial[k].at)[0];
                        caught.get_or_insert((time, across));
                    }
                }
                previous = next;
            }
            assert_eq!(first, Some(out), "{hz} Hz: pushed towards foot {out}");
            let (time, across) = caught.expect("the foot must come down");
            assert!(
                (0.13..0.65).contains(&time) && (0.15..0.55).contains(&across),
                "{hz} Hz: took a {across} m step in {time} s"
            );
            // One step to catch the body. A second to bring the feet together.
            assert!(
                steps <= 2 && previous.iter().all(|s| s.down),
                "{hz} Hz took {steps} steps"
            );
            assert!(t.who.velocity()[0].abs() < 0.1);
            assert_eq!(t.who.books().falls, 0);
        }
        let mut nudge = Trial::new(hz);
        nudge.who.shove([0.18 * nudge.who.mass(), 0., 0.], 0.);
        for _ in 0..hz {
            nudge.step();
            assert!(nudge.who.soles().iter().all(|f| f.down));
        }
        let mut hard = Trial::new(hz);
        hard.who.shove([3.5 * hard.who.mass(), 0., 0.], 0.36);
        hard.step();
        assert_eq!(hard.who.books().falls, 1);
    }
}

/// Seconds from the change in input to one half and nine tenths of
/// the speed asked for. A turn must actually reach those speeds on the
/// way back. Interpolate crossings between adjacent observations.
fn response(mut trial: Trial, intent: Intent, target: f64) -> [f64; 2] {
    let hz = trial.hz;
    let old = trial.who.velocity()[2];
    trial.who.intent = intent;
    let progress = |v: f64| {
        if target == 0. {
            1. - v / old
        } else {
            v / target
        }
    };
    let mut was = progress(old);
    let mut times = [f64::INFINITY; 2];
    for i in 0..4 * hz {
        trial.step();
        let is = progress(trial.who.velocity()[2]);
        for (time, mark) in times.iter_mut().zip([0.5, 0.9]) {
            if was < mark && is >= mark && time.is_infinite() {
                *time = (f64::from(i) + (mark - was) / (is - was)) / f64::from(hz);
            }
        }
        if times[1].is_finite() {
            break;
        }
        was = is;
    }
    times
}

#[test]
fn preparing_the_step_does_not_slow_the_controls() {
    // On a level plate with friction 0.8 before the weight transfer,
    // in order of increasing sample rate.
    let before = [
        [
            [0.127, 0.294],
            [0.353, 1.019],
            [0.611, 1.057],
            [1.820, 2.472],
        ],
        [
            [0.127, 0.293],
            [0.350, 1.019],
            [0.606, 1.050],
            [1.819, 2.470],
        ],
        [
            [0.127, 0.293],
            [0.346, 1.004],
            [0.571, 1.014],
            [1.775, 2.420],
        ],
    ];
    for (hz, limits) in RATES.into_iter().zip(before) {
        let mut runner = Trial::new(hz);
        let top = runner.who.build.run;
        let walk = oxel_walker::effort::stroll(
            runner.who.build.walk,
            oxel_walker::effort::Way {
                weight: 1.,
                ..Default::default()
            },
            &Default::default(),
        );
        runner.run_in();
        let mut second = Trial::new(hz);
        second.run_in();
        let measured = [
            response(
                Trial::new(hz),
                Intent {
                    run: false,
                    ..run()
                },
                walk,
            ),
            response(Trial::new(hz), run(), top),
            response(runner, Intent::default(), 0.),
            response(second, reverse(), -top),
        ];
        for ((what, got), previous) in ["walk", "run", "stop", "reverse"]
            .into_iter()
            .zip(measured)
            .zip(limits)
        {
            eprintln!("{hz} Hz: {what} reached 50% and 90% in {got:?} s");
            for (time, limit) in got.into_iter().zip(previous) {
                assert!(
                    time <= limit,
                    "{hz} Hz {what}: {got:?} s, previously {previous:?}"
                );
            }
        }
    }
}

/// Somebody who runs in a circle turns along with it, however quickly the
/// direction goes round and at whatever rate it is asked.
#[test]
fn a_direction_that_keeps_turning_takes_the_hips_along() {
    for quick in [2., 4., 6.5] {
        let turned = RATES.map(|hz| {
            let mut t = Trial::new(hz);
            t.run_in();
            let (mut was, mut turned) = (t.who.yaw(), 0.);
            for i in 1..=hz {
                let to = quick * f64::from(i) / f64::from(hz);
                t.who.intent = Intent {
                    go: [to.sin(), to.cos()],
                    ..run()
                };
                t.step();
                turned += delta(t.who.yaw(), was);
                was = t.who.yaw();
            }
            turned
        });
        eprintln!("{quick} rad/s: {turned:?} rad after one second");
        for by in turned {
            assert!(
                by > 1.5 && (by - turned[1]).abs() < 0.15,
                "{quick} rad/s: {turned:?}"
            );
        }
    }
}

#[test]
fn a_burst_costs_distance_and_cannot_last_a_minute() {
    let flat = oxel_walker::effort::Way {
        weight: 1.,
        ..Default::default()
    };
    for hz in RATES {
        let mut t = Trial::new(hz);
        t.who.intent = run();
        t.who.air = 0.;
        let mut speeds = [0.; 6];
        let mut distance = 0.;
        let mut sample = 0;
        for i in 1..=90 * hz {
            t.step();
            let v = t.who.velocity()[2];
            distance += (v - 2.75).max(0.) / f64::from(hz);
            if [4, 10, 20, 30, 60, 90].contains(&(i / hz)) && i % hz == 0 {
                speeds[sample] = v;
                sample += 1;
            }
        }
        eprintln!(
            "{hz} Hz at 4,10,20,30,60,90s: {speeds:.3?} m/s, distance above critical {distance:.1} m, {:.1}% reserve",
            100. * t.who.stamina()
        );
        assert!(
            (5.4..6.3).contains(&speeds[0])
                && speeds[2] < speeds[1]
                && speeds[3] < 4.6
                && speeds[4] < 3.5
                && speeds[5] < 3.05
        );
        assert!((75.0..135.).contains(&distance));
        assert!(t.who.stamina() < 0.15);
        let exhausted = t.who.stamina();
        t.who.intent = Intent::default();
        for _ in 0..15 * hz {
            t.step();
        }
        let brief = t.who.stamina();
        for _ in 0..285 * hz {
            t.step();
        }
        assert!(brief > exhausted && brief < 0.35 && t.who.stamina() > 0.85);
        let fresh = oxel_walker::effort::Wind::default();
        let cost = |way| fresh.run(5.8, way, &Default::default());
        for (kind, way) in [
            ("pack", oxel_walker::effort::Way { load: 0.25, ..flat }),
            ("hill", oxel_walker::effort::Way { grade: 0.1, ..flat }),
            ("drag", oxel_walker::effort::Way { drag: 0.3, ..flat }),
            ("snow", oxel_walker::effort::Way { rough: 0.3, ..flat }),
        ] {
            assert!(cost(way) < 0.92 * cost(flat), "{kind}: {} m/s", cost(way));
        }
    }
}

#[test]
fn a_sprinter_drives_the_arms_and_changes_foot_strike() {
    use Joint::*;
    fn measure(hz: i32, speed: f64) -> [f64; 9] {
        let mut t = Trial::new(hz);
        t.who.build.run = speed;
        t.run_in();
        let mut range = [[10_f64, -10_f64]; 4];
        let mut lean = 0.;
        let mut last = t.who.soles()[0].down;
        let mut strike = 0.;
        let mut count = 0;
        let mut airborne = 0;
        let mut cycles = 0;
        let steps = t.who.books().steps;
        let start = t.z();
        for _ in 0..hz * 3 {
            t.step();
            let p = t.who.shown().pose();
            let at = |j: Joint| p.joints[j as usize].at;
            let points = |j: Joint| rotate(p.joints[j as usize].turn, [0., 0., 1.]);
            let down = t.who.soles()[0].down;
            if down && !last {
                strike += points(FootL)[1].asin().to_degrees();
                count += 1;
            }
            last = down;
            lean += up(&t.who)[2].asin().to_degrees();
            let arm = std::array::from_fn::<_, 3, _>(|k| at(ForearmL)[k] - at(UpperArmL)[k]);
            for (out, x) in range.iter_mut().zip([
                arm[2].atan2(-arm[1]).to_degrees(),
                at(HandL)[2] - at(Chest)[2],
                at(ShinL)[1] + p.place.local[1],
                points(Head)[1].asin().to_degrees(),
            ]) {
                out[0] = out[0].min(x);
                out[1] = out[1].max(x);
            }
            if !t.who.grounded() {
                airborne += 1;
            }
            cycles += 1;
        }
        let steps = (t.who.books().steps - steps) as f64;
        let [arm, hand, knee, head] = range.map(|[lo, hi]| hi - lo);
        let result = [
            arm,
            hand,
            knee,
            head,
            lean / f64::from(cycles),
            strike / f64::from(count),
            20. * steps,
            1000. * f64::from(airborne) / f64::from(hz) / steps,
            (t.z() - start) / steps,
        ];
        eprintln!(
            "{hz} Hz {speed} m/s, arm °, hand m, knee m, head °, lean °, strike °, steps/min, flight ms, step m: {result:.3?}"
        );
        result
    }
    for hz in RATES {
        let [jog, run, sprint] = [2.4, 2.95, 5.8].map(|v| measure(hz, v));
        assert!((150. ..=180.).contains(&jog[6]) && (0.78..1.04).contains(&jog[8]));
        assert!((180. ..=240.).contains(&sprint[6]) && (1.43..1.97).contains(&sprint[8]));
        assert!(sprint[0] > jog[0] + 18. && sprint[1] > jog[1] + 0.09 && sprint[2] > jog[2] + 0.06);
        assert!(sprint[3] > run[3] && sprint[4] > jog[4] + 2. && sprint[5] < jog[5] - 3.);
        assert!(sprint[6] > jog[6] && sprint[7] > jog[7]);
    }
}

#[test]
fn a_weary_runner_drops_the_shoulders_and_keeps_breathing() {
    for hz in RATES {
        let bow = |t: &Trial| up(&t.who)[2].asin();
        let mut t = Trial::new(hz);
        let upright = bow(&t);
        t.who.intent = run();
        for _ in 0..45 * hz {
            t.step();
        }
        t.who.intent = Intent::default();
        for _ in 0..4 * hz {
            t.step();
        }
        let (mut low, mut high) = (1_f64, 0_f64);
        for _ in 0..3 * hz {
            t.step();
            let angle = bow(&t);
            low = low.min(angle);
            high = high.max(angle);
        }
        eprintln!("{hz} Hz at rest {upright:.3} rad, winded {low:.3} to {high:.3}");
        assert!(high - low > 0.042 && 0.5 * (low + high) > upright + 0.055);
        assert!(t.who.stamina() < 0.5);
    }
}
