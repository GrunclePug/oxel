//! Places that meet and part, things that leave, saves, borrowed closures and
//! work spread over a step.
#[path = "common/bodies.rs"]
mod bodies;
use bodies::*;
use oxel_systems::*;

const HERE: Location = Location {
    chart: 1,
    cell: [0; 2],
    local: [0.; 3],
};
const THERE: Location = Location {
    chart: 2,
    cell: [1 << 80, -5],
    local: [0.; 3],
};
/// A quarter turn about the vertical: x becomes -z.
fn quarter() -> Turn {
    let half = std::f64::consts::FRAC_1_SQRT_2;
    Turn {
        origin: [HERE, THERE],
        by: [0., half, 0., half],
    }
}
fn close(a: &[f64], b: &[f64], by: f64) {
    assert!(
        a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by),
        "{a:?} is not {b:?}"
    );
}

#[test]
fn a_body_that_changes_places_takes_its_pushes_along() {
    let ((mut a, pa), (mut b, pb)) = (
        place(Time(0), Step::new(-2)),
        place(Time(0).ticks(64), Step::new(-2)),
    );
    let old = pa.add(
        &mut a,
        ball(HERE.translated([3., 1., 0.]), [2., 0., 0.], 10.),
    );
    // A slow push: half of it has arrived when the places meet.
    let over = Span {
        from: Time(0),
        to: Time(0).ticks(128),
    };
    a.edit(&pa.pushes)
        .give(old, 0, Push::at(1, [0., 0., 0.5], [40., 0., 0.]), over);
    a.advance_to(b.now());
    close(
        &a.look(&pa.bodies).get(old).unwrap().twist,
        &[4., 0., 0., 0., 10., 0.],
        1e-12,
    );
    let was = *a.look(&pa.bodies).get(old).unwrap();
    let new = hand_over((&mut a, &pa), (&mut b, &pb), old, &quarter());
    assert!(
        a.look(&pa.bodies).get(old).is_none() && a.look(&pa.look).at(old, 0, a.now()).is_none()
    );
    let now = *b.look(&pb.bodies).get(new).unwrap();
    let there = now.at.relative_to(THERE);
    close(&there, &[0., 1., -was.at.relative_to(HERE)[0]], 1e-12);
    b.advance_to(Time(0).ticks(128));
    close(
        &b.look(&pb.bodies).get(new).unwrap().twist,
        &[0., 0., -6., 0., 20., 0.],
        1e-12,
    );
    assert!(!b.look(&pb.pushes).waits());
    assert_eq!(b.check(), ["pushes: taken and never given"]);
    // A push to the slot that it had is not lost in silence.
    a.edit(&pa.pushes)
        .give(old, 0, Push::at(1, [0.; 3], [1., 0., 0.]), over);
    assert!(
        a.check()[0].contains("given to things that had left"),
        "{:?}",
        a.check()
    );
}

#[test]
fn a_place_waits_while_another_goes_on() {
    let ((mut truck, p), (mut ship, q)) =
        (place(Time(0), Step::new(0)), place(Time(0), Step::new(0)));
    let parked = p.add(&mut truck, ball(HERE, [0.; 3], 1000.));
    let flying = q.add(&mut ship, ball(THERE, [100., 0., 0.], 1000.));
    ship.advance_to(Time(0).ticks(6400));
    assert_eq!((truck.now(), ship.beat()), (Time(0), ship.now()));
    close(
        &ship
            .look(&q.bodies)
            .get(flying)
            .unwrap()
            .at
            .relative_to(THERE),
        &[6400. * TICK * 100., 0., 0.],
        1e-6,
    );
    truck.advance_to(ship.now());
    assert_eq!(truck.look(&p.bodies).get(parked).unwrap().at, HERE);
}

#[test]
fn a_slot_fits_nothing_once_its_thing_has_left() {
    let mut store = Store::default();
    let (a, b) = (store.add('a'), store.add('b'));
    assert_eq!(store.remove(a), Some('a'));
    let c = store.add('c');
    assert_eq!(store.remove(a), None);
    assert_eq!(
        (store.get(a), store.get(b), store.get(c)),
        (None, Some(&'b'), Some(&'c'))
    );
    let mut look = Look::default();
    look.set(a, vec![1.]);
    look.set(c, vec![2.]);
    assert_eq!(
        (look.at(a, 0, Time(0)), look.at(c, 0, Time(0)), look.last(a)),
        (None, Some(2.), None)
    );
    let (mut inbox, over) = (
        Inbox::default(),
        Span {
            from: Time(0),
            to: Time(0).ticks(1),
        },
    );
    inbox.give(a, 3, 1., over);
    inbox.give(c, 0, 2., over); // The first left without its amount.
    inbox.give(a, 0, 4., over); // And is given another.
    assert_eq!(
        (
            inbox.lost,
            inbox.due(a, 0, over.to),
            inbox.due(c, 0, over.to)
        ),
        (5., 0., 2.)
    );
}

#[test]
#[should_panic(expected = "axes 1 meet axes 2")]
fn impulses_in_different_axes_do_not_add() {
    let _ = Push::at(1, [0.; 3], [1.; 3]).plus(Push::at(2, [0.; 3], [1.; 3]));
}

/// A slow wind and a stiff brake. The brake answers what has arrived of the
/// wind by the end of its step, not all of it, or it would push back.
#[test]
fn a_brake_does_not_push_against_a_wind_to_come() {
    let (mut g, p) = place(Time(0), Step::new(-2));
    let body = p.add(&mut g, ball(HERE, [0.; 3], 100.));
    g.add("wind", Step::new(6), |w| {
        let pushes = w.gives(&p.pushes);
        move |io: &Io, over: Span| {
            io.give(&pushes)
                .give(body, 0, Push::at(1, [0.; 3], [1000., 0., 0.]), over);
            Next::Again
        }
    });
    g.add("brake", Step::new(-2), |w| {
        let (pushes, look) = (w.gives(&p.pushes), w.reads(&p.look));
        move |io: &Io, over: Span| {
            let mut pushes = io.give(&pushes);
            let row = [1., 0., 0., 0., 0., 0.];
            let side =
                io.read(&look).last(body).unwrap()[0].side(&row, pushes.due(body, 0, over.to));
            let j = settle(
                side,
                Side {
                    level: 0.,
                    capacity: f64::INFINITY,
                },
                1e3,
                over.dt(),
            );
            pushes.give(
                body,
                0,
                Push {
                    axes: 1,
                    six: row.map(|v| -j * v),
                },
                over,
            );
            Next::Again
        }
    });
    for _ in 0..200 {
        g.advance();
        let v = g.look(&p.bodies).get(body).unwrap().twist[0];
        assert!((-1e-9..1.).contains(&v), "{v} m/s");
    }
    // The wind's 937.5 N against 1000 kg/s.
    close(
        &[g.look(&p.bodies).get(body).unwrap().twist[0]],
        &[0.9375],
        0.02,
    );
}

/// A stranger's rope and thruster. The rope is as stiff as steel, sees both
/// bodies through their mobility, and needs no place inside their engine.
#[test]
fn a_stiff_rope_tows_a_heavy_body() {
    let (mut g, p) = place(Time(0), Step::new(-2));
    let (light, heavy) = (
        p.add(&mut g, ball(HERE.translated([5., 0., 0.]), [0.; 3], 50.)),
        p.add(&mut g, ball(HERE, [0.; 3], 5000.)),
    );
    g.add("thruster", Step::new(-2), |w| {
        let pushes = w.gives(&p.pushes);
        move |io: &Io, over: Span| {
            io.give(&pushes).give(
                light,
                0,
                Push::at(1, [0.; 3], [20200. * over.dt(), 0., 0.]),
                over,
            );
            Next::Again
        }
    });
    g.add("rope", Step::new(-2), |w| {
        let (pushes, look) = (w.gives(&p.pushes), w.reads(&p.look));
        w.rank(0);
        move |io: &Io, over: Span| {
            let (mut pushes, look, h) = (io.give(&pushes), io.read(&look), over.dt());
            let [a, b] = [light, heavy].map(|s| look.last(s).unwrap()[0]);
            let apart = a.at.relative_to(b.at);
            let length = apart.iter().map(|v| v * v).sum::<f64>().sqrt();
            let row = [
                apart[0] / length,
                apart[1] / length,
                apart[2] / length,
                0.,
                0.,
                0.,
            ];
            let [a, b] =
                [(a, light), (b, heavy)].map(|(x, s)| x.side(&row, pushes.due(s, 0, over.to)));
            // A spring of 10 MN/m at the end of the step.
            let k = 1e7 * h;
            let j = k * (length - 5. + h * (a.level - b.level))
                / (1. + k * h * (1. / a.capacity + 1. / b.capacity));
            for (slot, sign) in [(light, -1.), (heavy, 1.)] {
                pushes.give(
                    slot,
                    0,
                    Push {
                        axes: 1,
                        six: row.map(|v| sign * j.max(0.) * v),
                    },
                    over,
                );
            }
            Next::Again
        }
    });
    for tick in 1..=120 {
        g.advance();
        let bodies = g.look(&p.bodies);
        let [a, b] = [light, heavy].map(|s| *bodies.get(s).unwrap());
        let stretch = a.at.relative_to(b.at)[0] - 5.;
        assert!((0. ..0.01).contains(&stretch), "{stretch} m at tick {tick}");
        // Both together: 20,200 N on 5050 kg.
        close(&[b.twist[0]], &[4. * f64::from(tick) * TICK], 0.06);
    }
}

/// A borrowed closure guest called several times a tick.
#[test]
fn a_closure_that_borrows_takes_its_turn() {
    for serial in [true, false] {
        let mut g = Graph::new(Time(0));
        (g.serial, g.alone_us) = (serial, 0.);
        let (ground, seen) = (g.port("ground", "m", 0.), g.port("seen", "m", 0.));
        let (driver, handle) = g.guest("driver", Step::new(-2), |w| w.writes(&ground));
        g.add("other", Step::new(0), |_| |_: &Io, _: Span| Next::Again);
        g.add("reader", Step::new(-2), |w| {
            let (ground, seen) = (w.reads(&ground), w.writes(&seen));
            move |io: &Io, _: Span| {
                *io.write(&seen) = *io.read(&ground);
                Next::Again
            }
        });
        let mut truck = [1., 2.];
        for tick in 1..=3 {
            g.advance_with(driver, &mut |io, over| {
                truck[0] += over.dt();
                *io.write(&handle) += truck[1];
            });
            assert_eq!(
                (*g.look(&ground), *g.look(&seen)),
                (8. * f64::from(tick), 8. * f64::from(tick))
            );
        }
        assert!((truck[0] - 1. - 3. * TICK).abs() < 1e-15);
        g.advance(); // Without its guest the place goes on.
        assert_eq!(*g.look(&ground), 24.);
    }
}

/// It may hold what cannot leave the thread that calls, and what it does not
/// survive leaves the place in one piece.
#[test]
fn a_guest_stays_on_its_thread_and_a_panic_is_no_end() {
    let mut g = Graph::new(Time(0));
    g.alone_us = 0.;
    let ground = g.port("ground", "m", 0.);
    let (driver, handle) = g.guest("driver", Step::new(0), |w| w.writes(&ground));
    let nodes = ["a", "b"].map(|name| g.add(name, Step::new(0), |_| |_: &Io, _: Span| Next::Again));
    let (home, visits) = (
        std::thread::current().id(),
        std::rc::Rc::new(std::cell::Cell::new(0)),
    );
    for tick in 0..4 {
        let ends = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            g.advance_with(driver, &mut |io, _| {
                *io.write(&handle) += 1.;
                let _open = io.write(&handle);
                assert_ne!(tick, 1, "lost a wheel");
                assert_eq!(std::thread::current().id(), home);
                visits.set(visits.get() + 1);
            });
        }));
        assert_eq!(ends.is_err(), tick == 1);
    }
    assert_eq!(
        (visits.get(), *g.look(&ground), g.now()),
        (3, 4., Time(0).ticks(3))
    );
    assert!(
        g.systems()
            .iter()
            .filter(|s| nodes.contains(&s.node))
            .all(|s| s.steps == 3)
    );
}

#[test]
fn independent_systems_can_overlap_on_a_guest_tick() {
    use std::{
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc::channel,
        },
        time::Duration,
    };

    let crew = rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .expect("graph workers");
    crew.install(|| {
        let mut graph = Graph::new(Time(0));
        graph.alone_us = 0.;
        let road = graph.port("road", "", 0_u32);
        let permit = graph.port("permit", "", false);
        let toll = graph.port("toll", "", false);
        graph.add("prepare", Step::new(0), |w| {
            let road = w.writes(&road);
            move |io: &Io, _: Span| {
                *io.write(&road) += 1;
                Next::Again
            }
        });
        let (route_open, ready_route) = channel();
        graph.add("route", Step::new(0), |w| {
            let (road, permit) = (w.reads(&road), w.writes(&permit));
            move |io: &Io, _: Span| {
                *io.write(&permit) = *io.read(&road) == 1;
                route_open.send(()).expect("the toll system listens");
                Next::Again
            }
        });
        graph.add("toll", Step::new(0), |w| {
            let toll = w.writes(&toll);
            move |io: &Io, _: Span| {
                *io.write(&toll) = ready_route.recv_timeout(Duration::from_secs(1)).is_ok();
                Next::Again
            }
        });
        let (guest, (permit, toll)) = graph.guest("guest", Step::new(0), |w| {
            w.rank(1);
            (w.reads(&permit), w.reads(&toll))
        });
        let (send_a, heard_a) = channel();
        let (send_b, heard_b) = channel();
        let met = std::sync::Arc::new(AtomicBool::new(false));
        let system_met = met.clone();
        graph.add("independent", Step::new(0), |_| {
            move |_: &Io, _: Span| {
                send_a.send(()).expect("the guest listens");
                system_met.store(
                    heard_b.recv_timeout(Duration::from_secs(1)).is_ok(),
                    Ordering::Relaxed,
                );
                Next::Again
            }
        });
        let home = std::thread::current().id();
        graph.advance_with(guest, &mut |io, _| {
            assert_eq!(std::thread::current().id(), home);
            assert!(*io.read(&permit));
            assert!(*io.read(&toll), "conflict-free predecessors ran in series");
            send_b.send(()).expect("the system listens");
            assert!(heard_a.recv_timeout(Duration::from_secs(1)).is_ok());
        });
        assert!(
            met.load(Ordering::Relaxed),
            "disjoint systems ran in series"
        );
    });
}

struct Counter(Write<f64>, f64);
impl System for Counter {
    fn step(&mut self, io: &Io, _: Span) -> Next {
        self.1 += 1.;
        *io.write(&self.0) += self.1;
        Next::Again
    }
    fn keep(&mut self, tape: &mut Tape) {
        self.1.keep(tape);
    }
}
#[test]
fn a_save_goes_on_with_the_same_bits() {
    let build = |swapped: bool, rename: bool| {
        let (mut g, p) = place(Time(0), Step::new(1));
        let count = g.port("count", "", 0.);
        let wind = |g: &mut Graph| {
            let (pushes, look) = (&p.pushes, &p.look);
            g.add("wind", Step::new(6), |w| {
                let (pushes, look) = (w.gives(pushes), w.reads(look));
                move |io: &Io, over: Span| {
                    let look = io.read(&look);
                    let Some(b) = look.at(Slot::fixed(0), 0, over.from) else {
                        return Next::Sleep;
                    };
                    io.give(&pushes).give(
                        Slot::fixed(0),
                        0,
                        Push::at(1, [0.1, 0., 0.], [1. / (1. + b.twist[0]), 0.3, 0.]),
                        over,
                    );
                    Next::Again
                }
            });
        };
        if swapped {
            wind(&mut g)
        }
        g.add(
            if rename { "tally" } else { "counter" },
            Step::new(0),
            |w| Counter(w.writes(&count), 0.),
        );
        if !swapped {
            wind(&mut g)
        }
        // Sleeps from the first step on until the count is high, after the save.
        let woken = g.port("woken", "", vec![]);
        g.add("watch", Step::new(0), |w| {
            let (count, woken) = (
                w.senses(&count, |c| *c > 3e4, |was, is| was != is),
                w.writes(&woken),
            );
            move |io: &Io, _: Span| {
                let _count = io.read(&count);
                io.write(&woken).push(io.slept);
                Next::Sleep
            }
        });
        (g, p, woken)
    };
    let (mut g, p, _) = build(false, false);
    p.add(&mut g, ball(HERE, [0.3, 0., 0.1], 3.));
    (0..137).for_each(|_| g.advance());
    let save = g.save().unwrap();
    let (mut h, _, woken) = build(true, false);
    h.load(&save).unwrap();
    assert_eq!(h.save().unwrap(), save);
    (0..300).for_each(|_| {
        g.advance();
        h.advance()
    });
    assert_eq!(g.save().unwrap(), h.save().unwrap());
    assert_ne!(g.save().unwrap(), save);
    assert_eq!(*h.look(&woken), [0., 243. * TICK]);
    assert_eq!(
        build(false, true).0.load(&save).unwrap_err(),
        "only in the save: counter; only in the graph: tally"
    );
    assert!(build(false, false).0.load(&save[..save.len() - 9]).is_err());
}

/// The work of a long step spread over its ticks, saved in the middle.
#[test]
fn a_step_may_spread_its_work() {
    let build = || {
        let mut g = Graph::new(Time(0));
        let (cells, calls) = (g.port("cells", "", vec![1.; 40]), g.port("calls", "", 0.));
        g.add("slow", Step::new(3), |w| {
            let (cells, calls) = (w.writes(&cells), w.writes(&calls));
            move |io: &Io, over: Span| {
                *io.write(&calls) += 1.;
                let size = 40usize.div_ceil(io.parts);
                io.write(&cells)
                    .chunks_mut(size)
                    .nth(io.part)
                    .into_iter()
                    .flatten()
                    .for_each(|c| *c += over.dt());
                if io.part + 1 < io.parts {
                    Next::More
                } else {
                    Next::Again
                }
            }
        });
        (g, cells, calls)
    };
    let (mut g, cells, calls) = build();
    (0..13).for_each(|_| g.advance());
    assert_eq!(g.look(&cells).iter().filter(|c| **c > 1.2).count(), 25);
    let (mut h, again, _) = build();
    h.load(&g.save().unwrap()).unwrap();
    (0..3).for_each(|_| {
        g.advance();
        h.advance()
    });
    assert_eq!(*g.look(&calls), 16.);
    assert!(
        g.look(&cells).iter().all(|c| *c == 1. + 16. * TICK) && *g.look(&cells) == *h.look(&again)
    );
    assert_eq!(g.systems()[0].steps, 2);
}

/// A ball flies into a wall, and only the wall knows when. The ball takes its turn
/// after the wall's and moves on with what it finds, in ticks of any length.
#[test]
fn a_blow_leaves_its_taker_where_it_got_to() {
    for rate in [15., 60., 240.] {
        let (mut g, p) = place(Time(0), Step::new(0));
        g.set_tick(1. / rate);
        let body = p.add(&mut g, ball(HERE, [60., 0., 0.], 100.));
        const WALL: f64 = 31.7;
        g.add("wall", Step::new(0), |w| {
            let (pushes, look) = (w.gives(&p.pushes), w.reads(&p.look));
            move |io: &Io, over: Span| {
                let (mut pushes, now) = (io.give(&pushes), io.read(&look).last(body).unwrap()[0]);
                let speed = now.twist[0] + pushes.due(body, 0, over.to).six[0] / 100.;
                let far = WALL - now.at.relative_to(HERE)[0];
                if speed > 1e-6 && speed * over.dt() > far {
                    let all = Push::at(1, [0.; 3], [-100. * speed, 0., 0.]);
                    pushes.blow(body, 0, all.times(1. - far / speed / over.dt()), all, over);
                }
                Next::Again
            }
        });
        for _ in 0..rate as usize {
            g.advance();
            let at = g.look(&p.bodies).get(body).unwrap().at.relative_to(HERE)[0];
            assert!(
                at < WALL + 1e-9,
                "{at} m is behind the wall at {rate} ticks a second"
            );
        }
        let end = *g.look(&p.bodies).get(body).unwrap();
        close(
            &[end.at.relative_to(HERE)[0], end.twist[0]],
            &[WALL, 0.],
            1e-9,
        );
    }
}
