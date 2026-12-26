//! Regression tests for edge cases in scheduling, sleep, inboxes, and multi-rate
//! exchanges. Mistakes that are caught at compile time are tested as doctests in
//! `lib.rs`.
use oxel_systems::*;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

const ONE: Slot = Slot::fixed(0);
type Log<T> = Arc<Mutex<Vec<T>>>;
fn log<T>() -> Log<T> {
    Arc::new(Mutex::new(vec![]))
}
/// Gives the whole of a store over its first step.
fn give_once(w: &mut Wires, inbox: &Port<Inbox<f64>>, store: &Port<f64>) -> impl System + use<> {
    let (inbox, store) = (w.gives(inbox), w.writes(store));
    move |io: &Io, over: Span| {
        let mut store = io.write(&store);
        if *store > 0. {
            let all = *store;
            io.give(&inbox).give(ONE, 0, draw(&mut store, all), over);
        }
        Next::Again
    }
}
/// Takes what is due and wants to sleep at once.
fn take(
    w: &mut Wires,
    inbox: &Port<Inbox<f64>>,
    store: &Port<f64>,
    next: Next,
) -> impl System + use<> {
    let (inbox, store) = (w.takes(inbox), w.writes(store));
    move |io: &Io, over: Span| {
        let mut store = io.write(&store);
        io.take(&inbox).take(ONE, over, |_, a| *store += a);
        next
    }
}
fn asleep(g: &Graph, name: &str) -> bool {
    g.systems()
        .iter()
        .find(|s| s.name == name)
        .expect("a system of this name")
        .asleep
}
fn waiting(g: &Graph, inbox: &Port<Inbox<f64>>) -> f64 {
    g.look(inbox).all().map(|a| a.2).sum()
}

/// A fast sleeper must not go to sleep before receiving all shares of a slow amount.
#[test]
fn a_sleeper_gets_all_of_a_slow_amount() {
    let mut g = Graph::new(Time(0));
    let (heat, giver, taker) = (
        g.port("heat", "J", Inbox::default()),
        g.port("giver", "J", 64.),
        g.port("taker", "J", 0.),
    );
    g.add("giver", Step::new(6), |w| give_once(w, &heat, &giver));
    g.add("taker", Step::new(0), |w| {
        take(w, &heat, &taker, Next::Sleep)
    });
    g.advance();
    assert_eq!(
        (*g.look(&taker), waiting(&g, &heat), asleep(&g, "taker")),
        (1., 63., false)
    );
    (0..79).for_each(|_| g.advance());
    assert_eq!(
        (*g.look(&taker), waiting(&g, &heat), asleep(&g, "taker")),
        (64., 0., true)
    );
}

/// A slow taker that asks to sleep must wake when a fast giver keeps filling its inbox.
#[test]
fn a_slow_sleeper_wakes_for_a_fast_giver() {
    let mut g = Graph::new(Time(0));
    let (mass, giver, taker) = (
        g.port("mass", "kg", Inbox::default()),
        g.port("giver", "kg", 10.),
        g.port("taker", "kg", 0.),
    );
    g.add("giver", Step::new(0), |w| {
        let (mass, giver) = (w.gives(&mass), w.writes(&giver));
        move |io: &Io, over: Span| {
            io.give(&mass)
                .give(ONE, 0, draw(&mut io.write(&giver), 0.1), over);
            Next::Again
        }
    });
    g.add("taker", Step::new(2), |w| {
        take(w, &mass, &taker, Next::Sleep)
    });
    for _ in 0..20 {
        g.advance();
        let sum = *g.look(&giver) + *g.look(&taker) + waiting(&g, &mass);
        assert!((sum - 10.).abs() < 1e-14);
    }
    assert!((*g.look(&taker) - 1.6).abs() < 1e-14);
}

/// Changing giver or taker step sizes while amounts are in transit preserves the total.
#[test]
fn steps_may_change_while_amounts_wait() {
    let mut g = Graph::new(Time(0));
    let (heat, giver, taker) = (
        g.port("heat", "J", Inbox::default()),
        g.port("giver", "J", 64.),
        g.port("taker", "J", 0.),
    );
    let slow = g.add("giver", Step::new(6), |w| give_once(w, &heat, &giver));
    let fast = g.add("taker", Step::new(0), |w| {
        take(w, &heat, &taker, Next::Again)
    });
    for tick in 0..64 {
        match tick {
            7 => g.set_step(fast, Step::new(-2)),
            10 => g.set_step(slow, Step::new(3)),
            15 => g.set_step(fast, Step::new(3)),
            31 => g.set_step(fast, Step::new(0)),
            _ => {}
        }
        g.advance();
        assert_eq!(*g.look(&giver) + *g.look(&taker) + waiting(&g, &heat), 64.);
    }
    assert_eq!(*g.look(&taker), 64.);
}

/// An inbox with no taker swallows amounts and reports what was lost; removing a giver later loses nothing.
#[test]
fn without_a_taker_a_sink_reports_what_it_swallowed() {
    let mut g = Graph::new(Time(0));
    let (mass, giver, taker) = (
        g.port("mass", "kg", Inbox::default()),
        g.port("giver", "kg", 2.),
        g.port("taker", "kg", 0.),
    );
    let node = g.add("giver", Step::new(0), |w| give_once(w, &mass, &giver));
    g.advance();
    assert_eq!(
        g.check(),
        ["mass: given and never taken, lost so far: 2.0 kg"]
    );
    *g.edit(&giver) = 3.;
    g.add("taker", Step::new(0), |w| {
        take(w, &mass, &taker, Next::Sleep)
    });
    g.advance();
    g.remove(node).unwrap();
    g.advance();
    assert_eq!((*g.look(&taker), g.look(&mass).lost), (3., 2.));
}

/// A fast donor checking due amounts neither runs negative nor overfills a slow taker.
#[test]
fn a_fast_donor_neither_runs_dry_nor_overfills_a_slow_taker() {
    let mut g = Graph::new(Time(0));
    let (mass, donor, taker) = (
        g.port("mass", "kg", Inbox::default()),
        g.port("donor", "kg", 0.05),
        g.port("taker", "kg", 0.),
    );
    g.add("taker", Step::new(4), |w| {
        take(w, &mass, &taker, Next::Again)
    });
    g.add("donor", Step::new(-2), |w| {
        let (mass, donor, taker) = (w.gives(&mass), w.writes(&donor), w.reads(&taker));
        move |io: &Io, over: Span| {
            let (mut mass, mut donor) = (io.give(&mass), io.write(&donor));
            let room = (0.04 - *io.read(&taker) - mass.due(ONE, 0, over.to)).max(0.);
            let kg = over.dt().min(*donor).min(room);
            mass.give(ONE, 0, draw(&mut donor, kg), over);
            Next::Again
        }
    });
    for _ in 0..120 {
        g.advance();
        assert!(*g.look(&donor) >= 0. && *g.look(&taker) <= 0.04 + 1e-15);
    }
    assert!((*g.look(&taker) - 0.04).abs() < 1e-15 && (*g.look(&donor) - 0.01).abs() < 1e-15);
}

/// Multiple stiff givers settling against the same body bring it to rest without overshoot.
#[test]
fn stiff_givers_to_one_body_bring_it_to_rest() {
    for n in 1..=4 {
        let mut g = Graph::new(Time(0));
        let (push, speed) = (
            g.port("push", "N s", Inbox::<f64>::default()),
            g.port("speed", "m/s", 1.),
        );
        for i in 0..n {
            g.add(format!("blade {i}"), Step::new(-2), |w| {
                let (push, speed) = (w.gives(&push), w.reads(&speed));
                move |io: &Io, over: Span| {
                    let mut push = io.give(&push);
                    let body = Side {
                        level: *io.read(&speed) + push.due(ONE, 0, over.to) / 100.,
                        capacity: 100.,
                    };
                    let water = Side {
                        level: 0.,
                        capacity: f64::INFINITY,
                    };
                    push.give(ONE, 0, -settle(body, water, 1e6, over.dt()), over);
                    Next::Again
                }
            });
        }
        g.add("bodies", Step::new(-2), |w| {
            let (push, speed) = (w.takes(&push), w.writes(&speed));
            move |io: &Io, over: Span| {
                let mut v = io.write(&speed);
                io.take(&push).take(ONE, over, |_, j| *v += j / 100.);
                Next::Again
            }
        });
        for _ in 0..5 {
            g.advance();
            assert!(
                g.look(&speed).abs() < 1e-9,
                "{n} givers: {} m/s",
                *g.look(&speed)
            );
        }
    }
}

/// A short 0.1 s burn arrives promptly even beside a slow 1 s wind in the same inbox.
#[test]
fn a_burn_arrives_while_it_burns_beside_a_slow_wind() {
    let mut g = Graph::new(Time(0));
    let push = g.port("push", "N s", Inbox::<f64>::default());
    let got = log();
    g.add("wind", Step::new(6), |w| {
        let push = w.gives(&push);
        move |io: &Io, over: Span| {
            io.give(&push).give(ONE, 0, 64., over);
            Next::Again
        }
    });
    g.add("engine", Step::new(-2), |w| {
        let push = w.gives(&push);
        move |io: &Io, over: Span| {
            if over.from < Time(0).ticks(6) {
                io.give(&push).give(ONE, 0, 1000. * over.dt() / 0.1, over);
            }
            Next::Again
        }
    });
    g.add("bodies", Step::new(-2), |w| {
        let (push, got, mut sum) = (w.takes(&push), got.clone(), 0.);
        move |io: &Io, over: Span| {
            io.take(&push).take(ONE, over, |_, a| sum += a);
            got.lock().unwrap().push((over.to, sum));
            Next::Again
        }
    });
    (0..180).for_each(|_| g.advance());
    for (t, sum) in got.lock().unwrap().iter() {
        // Bodies go before the engine by name, so a burn is one step late.
        let burnt = (t.seconds() - TICK / 4.).clamp(0., 0.1) * 1e4;
        let wind = 60. * t.seconds();
        assert!(
            (sum - burnt - wind).abs() < 1e-9,
            "at {} s: {sum} of {}",
            t.seconds(),
            burnt + wind
        );
    }
}

/// Shortening a system's step takes effect within one beat; lengthening aligns to the grid.
#[test]
fn a_new_step_begins_within_a_beat() {
    let begins = log();
    let mut g = Graph::new(Time(0));
    let node = g.add("ground", Step::new(6), |_| {
        let begins = begins.clone();
        move |_: &Io, over: Span| {
            begins.lock().unwrap().push(over.from);
            Next::Again
        }
    });
    g.advance();
    g.set_step(node, Step::new(0));
    (0..64).for_each(|_| g.advance());
    assert_eq!(*begins.lock().unwrap(), [Time(0), Time(0).ticks(64)]);
    g.set_step(node, Step::new(3));
    (0..15).for_each(|_| g.advance());
    assert_eq!(
        begins.lock().unwrap()[2..],
        [65, 66, 68, 72].map(|n| Time(0).ticks(n))
    );
    assert!(
        catch_unwind(|| Step::new(7)).is_err() && catch_unwind(|| Step::within(f64::NAN)).is_err()
    );
}

/// Writing an unchanged value to a Look port does not wake sleeping readers.
#[test]
fn a_write_that_changes_nothing_wakes_nobody() {
    let steps = log();
    let mut g = Graph::new(Time(0));
    let mut still = Look::default();
    still.set(ONE, vec![280.]);
    let air = g.port("air", "K", still);
    let warmer = g.port("warmer", "K", 0.);
    g.add("air", Step::new(0), |w| {
        let (air, warmer) = (w.writes(&air), w.reads(&warmer));
        move |io: &Io, over: Span| {
            io.write(&air).step(ONE, over).unwrap().1[0] += *io.read(&warmer);
            Next::Again
        }
    });
    for (name, by) in [("any", 0.), ("coarse", 1.)] {
        g.add(name, Step::new(0), |w| {
            let steps = steps.clone();
            let _air = w.senses(
                &air,
                |a| a.last(ONE).unwrap()[0],
                move |was, is| (is - was).abs() > by,
            );
            move |_: &Io, _: Span| {
                steps.lock().unwrap().push(name);
                Next::Sleep
            }
        });
    }
    g.add("whole", Step::new(0), |w| {
        let steps = steps.clone();
        let _air = w.reads(&air);
        move |_: &Io, _: Span| {
            steps.lock().unwrap().push("whole");
            Next::Sleep
        }
    });
    let count = |name: &str| steps.lock().unwrap().iter().filter(|s| **s == name).count();
    (0..600).for_each(|_| g.advance());
    assert_eq!((count("any"), count("coarse"), count("whole")), (1, 1, 1));
    *g.edit(&warmer) = 0.01;
    (0..250).for_each(|_| g.advance());
    assert_eq!((count("any"), count("coarse")), (251, 3));
}

/// A graph where all systems sleep skips straight to the target time in constant time.
#[test]
fn a_place_at_rest_gets_to_any_moment_at_once() {
    let mut g = Graph::new(Time(0));
    for i in 0..60 {
        g.add(format!("s{i}"), Step::new(i % 7), |_| {
            |_: &Io, _: Span| Next::Sleep
        });
    }
    g.advance();
    let begin = std::time::Instant::now();
    g.advance_to(Time(0).ticks(1_000_000_000));
    assert!(begin.elapsed().as_secs_f64() < 0.1);
    assert_eq!(g.now(), Time(0).ticks(1_000_000_000));
}

/// A stiff exchange between two systems at different rates stays bounded and conserved
/// when settled as one amount.
#[test]
fn a_stiff_pair_at_two_rates_shares_one_amount() {
    for (fast, slow) in [(0, 1), (0, 2), (0, 4), (-2, 2), (-6, 6)] {
        for s in [0.5, 0.9, 50.] {
            let mut g = Graph::new(Time(0));
            let (heat, a, b) = (
                g.port("heat", "J", Inbox::default()),
                g.port("a", "K", 1.),
                g.port("b", "K", 0.),
            );
            let conductance = s / (TICK * 2_f64.powi(fast.into()) * 2.);
            g.add("slow", Step::new(slow), |w| take(w, &heat, &b, Next::Again));
            g.add("fast", Step::new(fast), |w| {
                let (heat, a, b) = (w.gives(&heat), w.writes(&a), w.reads(&b));
                move |io: &Io, over: Span| {
                    let (mut heat, mut a) = (io.give(&heat), io.write(&a));
                    let other = Side {
                        level: *io.read(&b) + heat.due(ONE, 0, over.to),
                        capacity: 1.,
                    };
                    let q = settle(
                        Side {
                            level: *a,
                            capacity: 1.,
                        },
                        other,
                        conductance,
                        over.dt(),
                    );
                    heat.give(ONE, 0, draw(&mut a, q), over);
                    Next::Again
                }
            });
            for _ in 0..400 {
                g.advance();
                let (a, b) = (*g.look(&a), *g.look(&b) + waiting(&g, &heat));
                assert!(
                    (a + b - 1.).abs() < 1e-14 && a >= 0.5 - 1e-14 && b <= 0.5 + 1e-14,
                    "{fast} {slow} {s}: {a} {b}"
                );
            }
        }
    }
}

/// A two-system spring loop with one-step delay stays bounded below its stability limit.
#[test]
fn a_spring_one_step_late_stays_bounded() {
    let mut g = Graph::new(Time(0));
    let (x, v, f) = (
        g.port("x", "m", 1.),
        g.port("v", "m/s", 0.),
        g.port("f", "N", 0.),
    );
    let k = (0.99 / TICK).powi(2);
    g.add("body", Step::new(0), |w| {
        let (x, v, f) = (w.writes(&x), w.writes(&v), w.reads(&f));
        move |io: &Io, over: Span| {
            let mut v = io.write(&v);
            *v += *io.read(&f) * over.dt();
            *io.write(&x) += *v * over.dt();
            Next::Again
        }
    });
    g.add("spring", Step::new(0), |w| {
        let (x, f) = (w.reads(&x), w.writes(&f));
        move |io: &Io, _: Span| {
            *io.write(&f) = -k * *io.read(&x);
            Next::Again
        }
    });
    for _ in 0..3600 {
        g.advance();
        assert!(g.look(&x).abs() < 1.2);
    }
}

/// Multiple givers settling against a small taker in one long step stay within bounds
/// when each sees what the others already gave.
#[test]
fn settle_holds_for_extreme_stores_and_many_givers() {
    for (c, tiny) in [
        ([1., 1., 1.], 1.),
        ([1., 100., 1.], 1.),
        ([1., 1., 1.], 0.01),
        ([1., 1e6, 1.], 1e-3),
    ] {
        let (mut t, mut air) = ([10., 0., 5.], 0.);
        let sum = |t: [f64; 3], air: f64| (0..3).map(|i| t[i] * c[i]).sum::<f64>() + air * tiny;
        let start = sum(t, air);
        for _ in 0..200 {
            let mut due = 0.;
            for i in 0..3 {
                let q = settle(
                    Side {
                        level: t[i],
                        capacity: c[i],
                    },
                    Side {
                        level: air + due / tiny,
                        capacity: tiny,
                    },
                    1e3,
                    100.,
                );
                t[i] -= q / c[i];
                due += q;
            }
            air += due / tiny;
            assert!((0. ..=10.).contains(&air) && t.iter().all(|t| (0. ..=10.).contains(t)));
        }
        assert!((sum(t, air) / start - 1.).abs() < 1e-9);
    }
    let one = |c1: f64, c2: f64, k: f64, dt: f64| {
        settle(
            Side {
                level: 10.,
                capacity: c1,
            },
            Side {
                level: 0.,
                capacity: c2,
            },
            k,
            dt,
        )
    };
    assert!((one(1e-18, 1e-18, 1., 1e9) - 5e-18).abs() < 1e-30);
    assert_eq!(one(f64::INFINITY, f64::INFINITY, 2., 3.), 60.);
    assert_eq!(one(0., 1., 1., 1.), 0.);
    assert!(
        catch_unwind(|| one(f64::NAN, 1., 1., 1.)).is_err()
            && catch_unwind(|| one(1., 1., 1., f64::NAN)).is_err()
    );
}

/// Misused handles, double-open ports, cross-graph handles, and invalid calls panic clearly.
#[test]
fn mistakes_say_what_they_are() {
    let message = |run: &mut dyn FnMut()| {
        let e = catch_unwind(AssertUnwindSafe(run)).expect_err("it went through");
        e.downcast_ref::<String>()
            .cloned()
            .unwrap_or_else(|| e.downcast_ref::<&str>().unwrap().to_string())
    };
    let mut g = Graph::new(Time(0));
    let p = g.port("p", "", 1.);
    // A handle smuggled out of the system that declared it.
    let stolen = Arc::new(Mutex::new(None));
    g.add("owner", Step::new(0), |w| {
        *stolen.lock().unwrap() = Some(w.reads(&p));
        |_: &Io, _: Span| Next::Again
    });
    g.add("thief", Step::new(0), |_| {
        let stolen = stolen.clone();
        move |io: &Io, _: Span| {
            let _p = *io.read(stolen.lock().unwrap().as_ref().unwrap());
            Next::Again
        }
    });
    assert!(message(&mut || g.advance()).contains("was not declared by this system"));

    let mut g = Graph::new(Time(0));
    let p = g.port("p", "", 1.);
    g.add("twice", Step::new(0), |w| {
        let (p, q) = (w.writes(&p), w.reads(&p));
        move |io: &Io, _: Span| {
            let _first = io.write(&p);
            let _second = io.read(&q);
            Next::Again
        }
    });
    assert!(message(&mut || g.advance()).contains("already open in this step"));

    let (mut a, mut b) = (Graph::new(Time(0)), Graph::new(Time(0)));
    let p = a.port("p", "", 1.);
    assert!(
        message(&mut || {
            b.add("s", Step::new(0), |w| {
                let _p = w.reads(&p);
                |_: &Io, _: Span| Next::Again
            });
        })
        .contains("another graph")
    );
    assert!(message(&mut || drop(a.port("p", "", 2.))).contains("already"));
    let node = a.add("s", Step::new(0), |_| |_: &Io, _: Span| Next::Sleep);
    assert!(message(&mut || b.set_step(node, Step::new(1))).contains("a system of this graph"));
    let mut g = Graph::new(Time(0));
    g.add("lazy", Step::new(1), |_| |_: &Io, _: Span| Next::More);
    assert!(message(&mut || (0..3).for_each(|_| g.advance())).contains("more than the 2 calls"));
}

/// Coupled systems give the same result serially or in parallel, in any order of `add`.
#[test]
fn neither_threads_nor_the_order_of_add_change_a_result() {
    let run = |serial: bool, order: [usize; 3]| {
        let mut g = Graph::new(Time(0));
        (g.serial, g.alone_us) = (serial, 0.);
        let p = [
            g.port("a", "", 1.),
            g.port("b", "", 2.),
            g.port("c", "", 0.),
        ];
        for i in order {
            let (name, out, from) = [("left", 0, 1), ("right", 1, 0), ("sum", 2, 0)][i];
            g.add(name, Step::new(0), |w| {
                let (out, from) = (w.writes(&p[out]), w.reads(&p[from]));
                move |io: &Io, _: Span| {
                    *io.write(&out) = *io.read(&from) + 1.;
                    Next::Again
                }
            });
        }
        (0..50).for_each(|_| g.advance());
        p.map(|p| *g.look(&p))
    };
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        assert_eq!(run(true, order), [101., 102., 102.]);
        assert_eq!(run(false, order), [101., 102., 102.]);
    }
}

/// Something leaves and something new gets its slot, all within one tick.
#[test]
fn who_comes_to_the_place_of_another_has_news_and_a_box_of_its_own() {
    let over = Span {
        from: Time(0),
        to: Time(0).ticks(1),
    };
    let (mut store, mut inbox) = (Store::default(), Inbox::<f64>::default());
    let first = store.add("first");
    inbox.give(first, 0, 5., over);
    assert_eq!(inbox.leave(first).count(), 1);
    store.remove(first);
    let second = store.add("second");
    assert_eq!(second.index(), first.index());
    inbox.give(second, 0, 7., over);
    assert!(inbox.news().contains(&second));

    // This one leaves before anybody has given it anything. What comes too late for it is
    // lost, and does not keep its taker awake.
    let mut inbox = Inbox::<f64>::default();
    assert_eq!(inbox.leave(first).count(), 0);
    inbox.give(first, 0, 5., over);
    assert_eq!((inbox.lost, inbox.waits()), (5., false));
    inbox.give(second, 0, 7., over);
    assert!(inbox.waits());
}

/// A port that nobody has any more is in no save, and in no graph that loads one.
#[test]
fn a_port_that_is_gone_does_not_spoil_a_save() {
    let make = || {
        let mut g = Graph::new(Time(0));
        let kept = g.port("kept", "", 1.);
        drop(g.port("gone", "", 2.));
        (g, kept)
    };
    let ((mut a, kept), (mut b, same)) = (make(), make());
    *a.edit(&kept) = 3.;
    b.load(&a.save().unwrap()).unwrap();
    assert_eq!(*b.look(&same), 3.);
}
