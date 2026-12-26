//! The tick of a graph is free, and may change while everything runs.
use oxel_systems::*;
use std::sync::{Arc, Mutex};

/// Ticks in a second, one after the other.
const RATES: [f64; 7] = [60., 72., 144., 30., 15., 120., 60.];

type Log = Arc<Mutex<Vec<Span>>>;
/// A system that only notes when it steps.
fn watch(place: &mut Graph, name: &str, step: Step) -> Log {
    let log = Log::default();
    let own = log.clone();
    place.add(name, step, |_| {
        move |_: &Io, over: Span| {
            own.lock()
                .expect("no holder of the lock panicked")
                .push(over);
            Next::Again
        }
    });
    log
}

#[test]
fn a_new_tick_loses_no_time_and_keeps_every_law_in_its_range() {
    let mut place = Graph::new(Time(0));
    let steps = [
        (Step::new(0), 1.),
        (Step::new(-2), 1.),
        (Step::within(1. / 240.), 1. / 240.),
        (Step::within(0.01), 0.01),
        (Step::within(1.), 1.),
    ];
    let logs: Vec<_> = steps
        .iter()
        .map(|s| watch(&mut place, &format!("{s:?}"), s.0))
        .collect();
    let mut time = 0.;
    for (i, rate) in RATES.into_iter().enumerate() {
        place.set_tick(1. / rate);
        assert!((place.ladder().tick() * rate - 1.).abs() < 1e-15, "{rate}");
        // An odd number, so that slow ones are in the middle of a step.
        for _ in 0..37 + i {
            place.advance();
            time += 1. / rate;
            assert!((place.now().seconds() - time).abs() < 1e-9);
        }
    }
    for (log, (step, most)) in logs.iter().zip(steps) {
        let log = log.lock().unwrap();
        assert!(
            log.windows(2).all(|w| w[0].to == w[1].from) && log[0].from == Time(0),
            "{step:?} left a gap"
        );
        assert!(log[log.len() - 1].to >= place.now());
        let [low, high] = log
            .iter()
            .map(|s| s.dt())
            .fold([1., 0.], |[a, b], dt| [f64::min(a, dt), f64::max(b, dt)]);
        assert!(
            high < most * (1. + 1e-9) && low > 1. / 144. / 4. / 4.1,
            "{step:?} took {low} to {high} s"
        );
    }
    // Each has found the grid of the last tick again.
    let ticks = logs[0].lock().unwrap();
    assert!(
        ticks[ticks.len() - 43..]
            .iter()
            .all(|s| (s.dt() * 60. - 1.).abs() < 1e-12)
    );
}

#[test]
fn the_longest_step_that_a_law_allows_is_taken_on_any_ladder() {
    for (rate, most, takes) in [
        (60., 1. / 60., 1. / 60.),
        (30., 1. / 60., 1. / 60.),
        (72., 1. / 60., 1. / 72.),
        (144., 1. / 60., 1. / 72.),
        (144., 1., 128. / 144.),
        (15., 1. / 240., 1. / 240.),
    ] {
        let mut place = Graph::new(Time(0));
        place.set_tick(1. / rate);
        let log = watch(&mut place, "law", Step::within(most));
        place.advance_to(Time(0).after(4.));
        let dt = log.lock().unwrap().last().unwrap().dt();
        assert!(
            (dt / takes - 1.).abs() < 1e-12,
            "{dt} s instead of {takes} at {rate} ticks a second"
        );
    }
}

#[test]
fn a_system_asks_for_shorter_steps_while_it_needs_them() {
    let mut place = Graph::new(Time(0));
    let log = Log::default();
    let own = log.clone();
    place.add("kettle", Step::within(1.), |_| {
        move |_: &Io, over: Span| {
            own.lock().unwrap().push(over);
            if (2. ..3.).contains(&over.to.seconds()) {
                Next::Within(0.1)
            } else {
                Next::Again
            }
        }
    });
    place.advance_to(Time(0).after(8.));
    let log = log.lock().unwrap();
    assert!(log.windows(2).all(|w| w[0].to == w[1].from));
    for s in log.iter() {
        let busy = (2.2..3.).contains(&s.from.seconds());
        assert!(!busy || s.dt() < 0.1, "{s:?}");
    }
    assert!(log[0].dt() > 0.5 && log.last().unwrap().dt() > 0.5);
}

/// A slow giver, a fast one and a taker in between, on ticks that change.
fn market() -> (Graph, Port<Inbox<f64>>, Port<f64>) {
    let mut place = Graph::new(Time(0));
    let (ware, got) = (
        place.port("ware", "kg", Inbox::default()),
        place.port("got", "kg", 0.),
    );
    for (name, step, rate) in [("slow", Step::within(1.), 3.), ("fast", Step::new(-2), 5.)] {
        place.add(name, step, |w| {
            let ware = w.gives(&ware);
            move |io: &Io, over: Span| {
                io.give(&ware)
                    .give(Slot::fixed(0), 0, rate * over.dt(), over);
                Next::Again
            }
        });
    }
    place.add("taker", Step::new(0), |w| {
        let (ware, got) = (w.takes(&ware), w.writes(&got));
        move |io: &Io, over: Span| {
            let mut got = io.write(&got);
            io.take(&ware).take(Slot::fixed(0), over, |_, a| *got += a);
            Next::Again
        }
    });
    (place, ware, got)
}

#[test]
fn amounts_arrive_whole_across_a_change_of_the_tick() {
    let (mut place, ware, got) = market();
    for (i, rate) in RATES.into_iter().enumerate() {
        place.set_tick(1. / rate);
        (0..50 + i).for_each(|_| place.advance());
        let (now, end) = (place.now(), Time(i64::MAX));
        let on_its_way = |t: Time| place.look(&ware).due(Slot::fixed(0), 0, t);
        // What has arrived is what was given up to now. A step of the fast giver
        // that comes after that of the taker waits for the next one.
        let whole = *place.look(&got) + on_its_way(now);
        assert!(
            (whole - 8. * now.seconds()).abs() < 1e-9,
            "{whole} at {rate}"
        );
        assert!(on_its_way(end) < 3. * 1.1 + 5. / 15.);
    }
}

/// Seconds from 1/240 to 1/30, each another one, as a game has them that steps by the
/// time that has passed.
fn uneven(k: usize) -> f64 {
    8_f64.powf((k * 7919 % 997) as f64 / 997.) / 240.
}

#[test]
fn ticks_of_any_length_lose_nothing_and_cost_slow_systems_no_steps() {
    let (mut place, ware, got) = market();
    let log = watch(&mut place, "calm", Step::within(1.));
    for k in 0..4000 {
        place.set_tick(uneven(k));
        place.advance();
        let now = place.now();
        let whole = *place.look(&got) + place.look(&ware).due(Slot::fixed(0), 0, now);
        assert!(
            (whole - 8. * now.seconds()).abs() < 1e-9,
            "{whole} at {}",
            now.seconds()
        );
    }
    let log = log.lock().unwrap();
    assert!(log.windows(2).all(|w| w[0].to == w[1].from) && log.iter().all(|s| s.dt() <= 1.));
    let mean = place.now().seconds() / log.len() as f64;
    assert!(mean > 0.5, "steps of {mean} s where one of 1 s would do");
}

#[test]
fn a_save_keeps_its_ladder() {
    let run = |place: &mut Graph, rates: &[f64]| {
        for rate in rates {
            place.set_tick(1. / rate);
            (0..41).for_each(|_| place.advance());
        }
    };
    let ((mut a, _, x), (mut b, _, y)) = (market(), market());
    run(&mut a, &RATES[..3]);
    let save = a.save().unwrap();
    b.load(&save).unwrap();
    assert_eq!((a.now(), a.ladder()), (b.now(), b.ladder()));
    (0..100).for_each(|_| [&mut a, &mut b].into_iter().for_each(Graph::advance));
    run(&mut a, &RATES[3..]);
    run(&mut b, &RATES[3..]);
    assert_eq!((a.now(), *a.look(&x)), (b.now(), *b.look(&y)));
}

/// Two parts that share a border while the tick changes. Each moment of it is
/// booked once.
#[test]
fn an_agenda_follows_the_tick() {
    let mut place = Graph::new(Time(0));
    let parts = [0, 1].map(Slot::fixed);
    let booked = place.port("booked", "s", [0.; 3]);
    place.add("pair", Step::new(0), |w| {
        let booked = w.writes(&booked);
        let mut agenda = Agenda::new(Step::new(0));
        agenda.enter(parts[0], 0, Step::within(0.2), Time(0));
        agenda.enter(parts[1], 1, Step::new(0), Time(0));
        move |io: &Io, over: Span| {
            agenda.follow(io.ladder);
            let mut booked = io.write(&booked);
            let due = agenda.turn(over.to);
            for d in &due {
                let i = d.slot.index() as usize;
                booked[i] += d.over.dt();
                let border = agenda.border(d, parts[1 - i]);
                booked[2] += border.over.dt() * if border.both { 0.5 } else { 1. };
                assert!(d.over.dt() < 0.2 + io.ladder.tick());
            }
            agenda.next(over.to)
        }
    });
    for rate in RATES {
        place.set_tick(1. / rate);
        (0..53).for_each(|_| place.advance());
    }
    // To the end of a step of both.
    while (place.look(&booked)[0] - place.now().seconds()).abs() > 1e-9 {
        place.advance();
    }
    let [a, b, border] = *place.look(&booked);
    assert!(
        (a - b).abs() < 1e-9 && (border - a).abs() < 1e-9,
        "{a} {b} {border}"
    );
}
