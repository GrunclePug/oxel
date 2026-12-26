//! Heat in a long bar that is cut into chunks. Each chunk has its own step or
//! sleeps. It has to cost what moves and not what is there, to keep all heat,
//! and to give what a bar gives whose chunks are all awake at the shortest step.
use oxel_systems::*;
use std::sync::Arc;

const N: usize = 16;
/// Diffusion number of the shortest step.
const FAST: f64 = 0.02;
/// Largest step of any chunk, and the change in K per step that it aims for.
const LONGEST: i8 = 4;
const AIM: f64 = 0.01;
/// Changes in K per tick that nobody would notice.
const NOTICE: f64 = 1e-7;

#[derive(Clone)]
struct Bar {
    heat: Port<Vec<[f64; N]>>,
    given: Port<Inbox<f64>>,
    agenda: Port<Agenda<i64>>,
    turns: Port<u64>,
    slots: Arc<Vec<Slot>>,
}
#[derive(Clone, Copy, PartialEq)]
enum How {
    /// Every chunk at every step.
    All,
    Chunks,
}

/// Chunks are loaded in the order that `order` gives.
fn bar(chunks: usize, how: How, order: impl Fn(usize) -> usize) -> (Graph, Bar) {
    let mut place = Graph::new(Time(0));
    let mut slots = vec![Slot::fixed(0); chunks];
    let mut agenda = Agenda::new(Step::new(0));
    for (slot, i) in (0..chunks).map(order).enumerate() {
        slots[i] = Slot::fixed(slot as u32);
        agenda.enter(slots[i], i as i64, Step::new(0), Time(0));
    }
    let bar = Bar {
        heat: place.port("heat", "K", vec![[0.; N]; chunks]),
        given: place.port("given", "K", Inbox::default()),
        agenda: place.port("agenda", "", agenda),
        turns: place.port("turns", "", 0),
        slots: Arc::new(slots),
    };
    let mut chunk = vec![0; chunks];
    bar.slots
        .iter()
        .enumerate()
        .for_each(|(i, s)| chunk[place_of(*s)] = i);
    place.add("bar", Step::new(0), |w| {
        let (heat, takes) = (w.writes(&bar.heat), w.takes(&bar.given));
        let (agenda, turns, slots) = (
            w.writes(&bar.agenda),
            w.writes(&bar.turns),
            bar.slots.clone(),
        );
        move |io: &Io, over: Span| {
            let (mut heat, mut agenda, mut takes) =
                (io.write(&heat), io.write(&agenda), io.take(&takes));
            takes
                .news()
                .into_iter()
                .for_each(|slot| agenda.wake(slot, over.from));
            // What leaves each cell, worked out while all of them stand.
            let mut changes: Vec<(usize, usize, f64)> = vec![];
            let mut all = vec![];
            loop {
                let due = agenda.turn(over.to);
                if due.is_empty() {
                    break;
                }
                let mut reached = vec![];
                for d in &due {
                    let me = chunk[place_of(d.slot)];
                    let ticks = d.over.dt() / TICK;
                    for c in 0..N - 1 {
                        let q = FAST * ticks * (heat[me][c] - heat[me][c + 1]);
                        changes.extend([(me, c, -q), (me, c + 1, q)]);
                    }
                    for (mine, theirs, next) in
                        [(0, N - 1, me.checked_sub(1)), (N - 1, 0, Some(me + 1))]
                    {
                        let Some((next, &slot)) = next.and_then(|i| Some((i, slots.get(i)?)))
                        else {
                            continue;
                        };
                        let border = agenda.border(d, slot);
                        let ticks = border.over.dt() / TICK;
                        let q = FAST * ticks * (heat[me][mine] - heat[next][theirs]);
                        changes.push((me, mine, -q));
                        if !border.both {
                            changes.push((next, theirs, q));
                            // Enough for the other one to go on at once.
                            let most = if agenda.sleeps(slot) { NOTICE } else { AIM };
                            if q.abs() > most * ticks {
                                reached.push(slot);
                            }
                        }
                    }
                }
                reached
                    .into_iter()
                    .for_each(|slot| agenda.wake(slot, over.to));
                all.extend(due);
            }
            *io.write(&turns) += all.len() as u64;
            // The order in which they come is that of the keys, so the sums are too.
            let mut most = std::collections::BTreeMap::<usize, [f64; N]>::new();
            for (i, c, change) in changes {
                heat[i][c] += change;
                most.entry(i).or_insert([0.; N])[c] += change;
            }
            for d in &all {
                let me = chunk[place_of(d.slot)];
                let mut got = 0_f64;
                takes.take(d.slot, over, |c, a| {
                    heat[me][c] += a;
                    got = got.max(a.abs());
                });
                if how == How::Chunks {
                    let ticks = (d.over.dt() / TICK).max(1.);
                    let rate = most[&me].iter().fold(got, |m, v| m.max(v.abs())) / ticks;
                    // The largest change that is allowed, and what stays stable.
                    let n = (AIM / rate.max(1e-12))
                        .log2()
                        .min((0.4 / FAST).log2())
                        .floor();
                    agenda.pace(d.slot, Step::new(n.clamp(0., LONGEST.into()) as i8));
                    let waits = (0..N).any(|c| takes.due(d.slot, c, Time(i64::MAX)) != 0.);
                    if rate < NOTICE && !waits {
                        agenda.sleep(d.slot);
                    }
                }
            }
            agenda.next(over.to)
        }
    });
    (place, bar)
}
fn place_of(slot: Slot) -> usize {
    (0..)
        .find(|i| Slot::fixed(*i) == slot)
        .expect("some number names the slot") as usize
}
/// Everything, with what is on its way.
fn read(place: &Graph, bar: &Bar) -> Vec<f64> {
    let (heat, given) = (place.look(&bar.heat), place.look(&bar.given));
    let cell = |i: usize, c: usize| heat[i][c] + given.due(bar.slots[i], c, Time(i64::MAX));
    (0..bar.slots.len())
        .flat_map(|i| (0..N).map(move |c| (i, c)))
        .map(|(i, c)| cell(i, c))
        .collect()
}
fn warm(place: &mut Graph, bar: &Bar, chunk: usize, by: f64) {
    let over = Span {
        from: place.now(),
        to: place.now().ticks(8),
    };
    for cell in 4..8 {
        place
            .edit(&bar.given)
            .give(bar.slots[chunk], cell, by, over);
    }
}
/// Warm spots at three places and times, some of them on sleepers.
fn play(place: &mut Graph, bar: &Bar, beats: i64) {
    let middle = bar.slots.len() / 2;
    warm(place, bar, middle, 10.);
    place.advance_to(Time(0).ticks(64 * beats + 7));
    warm(place, bar, middle + 3, -4.);
    place.advance_to(Time(0).ticks(64 * 2 * beats + 21));
    warm(place, bar, middle - 2, 2.);
    place.advance_to(Time(0).ticks(64 * 4 * beats));
}

#[test]
fn chunks_of_any_step_keep_all_heat_and_agree_with_one_step() {
    let ((mut a, all), (mut b, some)) = (bar(40, How::All, |i| i), bar(40, How::Chunks, |i| i));
    play(&mut a, &all, 10);
    play(&mut b, &some, 10);
    let (x, y) = (read(&a, &all), read(&b, &some));
    for heat in [&x, &y] {
        let sum: f64 = heat.iter().sum();
        assert!((sum - 32.).abs() < 1e-10, "{sum} K");
    }
    let most = x.iter().fold(0., |m: f64, v| m.max(v.abs()));
    let apart = x
        .iter()
        .zip(&y)
        .map(|(a, b)| (a - b).abs())
        .fold(0., f64::max);
    println!("{apart} of {most} K apart");
    assert!(apart < 0.02 * most, "{apart} of {most} K apart");
    let (all, some) = (*a.look(&all.turns), *b.look(&some.turns));
    println!("{some} turns instead of {all}");
    assert!(some * 5 < all, "{some} turns instead of {all}");
}

#[test]
fn it_costs_what_moves_and_not_what_is_there() {
    let turns = |chunks| {
        let (mut place, bar) = bar(chunks, How::Chunks, |i| i);
        play(&mut place, &bar, 4);
        // Everybody looks around once.
        (
            *place.look(&bar.turns) - chunks as u64,
            place.look(&bar.agenda).awake(),
        )
    };
    let small = turns(40);
    assert_eq!(turns(4000), small);
    assert!(small.1 < 20, "{} awake", small.1);
}

#[test]
fn neither_the_order_of_loading_nor_a_save_changes_a_bit() {
    let bits = |place: &Graph, bar: &Bar| {
        read(place, bar)
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>()
    };
    let (mut a, first) = bar(60, How::Chunks, |i| i);
    play(&mut a, &first, 3);
    let (mut b, second) = bar(60, How::Chunks, |i| (i * 37) % 60);
    play(&mut b, &second, 3);
    assert!(
        bits(&a, &first) == bits(&b, &second),
        "the order of loading shows"
    );
    let save = a.save().unwrap();
    let (mut c, third) = bar(60, How::Chunks, |i| i);
    c.load(&save).unwrap();
    for (place, bar) in [(&mut a, &first), (&mut c, &third)] {
        warm(place, bar, 11, 3.);
        place.advance_to(Time(0).ticks(64 * 20));
    }
    assert!(
        bits(&a, &first) == bits(&c, &third),
        "a save changes what follows"
    );
    assert!(a.save().unwrap() == c.save().unwrap());
}

/// A sleeper is due at its alarm and hears how long it slept. In between the
/// whole place rests.
#[test]
fn an_alarm_wakes_a_part_and_its_system() {
    let mut place = Graph::new(Time(0));
    let calls = place.port("calls", "", Vec::<i64>::new());
    let woken = place.port("woken", "s", Vec::<(i64, u64)>::new());
    let (puddle, stone) = (Slot::fixed(0), Slot::fixed(1));
    place.add("drying", Step::new(1), |w| {
        let (calls, woken) = (w.writes(&calls), w.writes(&woken));
        let mut agenda = Agenda::new(Step::new(1));
        agenda.enter(puddle, 7, Step::new(1), Time(0));
        agenda.enter(stone, 3, Step::new(1), Time(0));
        move |io: &Io, over: Span| {
            io.write(&calls)
                .push((over.to.seconds() / TICK).round() as i64);
            for d in agenda.turn(over.to) {
                io.write(&woken).push((
                    (over.to.seconds() / TICK).round() as i64,
                    (d.slept * 60.).round() as u64,
                ));
                if d.slot == puddle {
                    // It will be dry in 100.3 ticks.
                    agenda.sleep_until(puddle, over.to.after(100.3 * TICK));
                } else {
                    agenda.sleep(stone);
                }
            }
            agenda.next(over.to)
        }
    });
    place.advance_to(Time(0).ticks(250));
    assert_eq!(*place.look(&calls), [2, 104, 206]);
    assert_eq!(
        *place.look(&woken),
        [(2, 0), (2, 0), (104, 102), (206, 102)]
    );
}

/// Three neighbours with steps of 4, 2 and 1 ticks.
#[test]
fn every_moment_of_a_border_is_booked_once() {
    let [slow, medium, quick] = [0, 1, 2].map(Slot::fixed);
    let mut agenda = Agenda::new(Step::new(0));
    for (slot, n) in [(slow, 2), (medium, 1), (quick, 0)] {
        agenda.enter(slot, slot, Step::new(n), Time(0));
    }
    let span = |a: i64, b: i64| Span {
        from: Time(0).ticks(a),
        to: Time(0).ticks(b),
    };
    let turn = |agenda: &mut Agenda<Slot>, t: i64| -> Vec<(Slot, Span)> {
        agenda
            .turn(Time(0).ticks(t))
            .iter()
            .map(|d| (d.slot, d.over))
            .collect()
    };
    let border = |agenda: &Agenda<Slot>, me: (Slot, Span), other| {
        let b = agenda.border(
            &Due {
                slot: me.0,
                over: me.1,
                slept: 0.,
            },
            other,
        );
        (b.over, b.both)
    };
    let due = turn(&mut agenda, 1);
    assert_eq!(due, [(quick, span(0, 1))]);
    assert_eq!(border(&agenda, due[0], slow), (span(0, 1), false));
    let due = turn(&mut agenda, 2);
    assert_eq!(due, [(medium, span(0, 2)), (quick, span(1, 2))]);
    // The quick one has booked the first tick of theirs already.
    assert_eq!(border(&agenda, due[0], quick), (span(1, 2), true));
    assert_eq!(border(&agenda, due[1], medium), (span(1, 2), true));
    assert_eq!(border(&agenda, due[0], slow), (span(0, 2), false));
    // Something reaches the slow one. It ends its step early, and what the
    // others have booked just now is not open any more.
    agenda.wake(slow, Time(0).ticks(2));
    let due = turn(&mut agenda, 2);
    assert_eq!(due, [(slow, span(0, 2))]);
    assert_eq!(border(&agenda, due[0], medium), (span(2, 2), false));
    // Its next step ends where the grid of four ticks begins.
    agenda.sleep(quick);
    assert_eq!(turn(&mut agenda, 3), []);
    let due = turn(&mut agenda, 4);
    assert_eq!(due, [(slow, span(2, 4)), (medium, span(2, 4))]);
    assert_eq!(border(&agenda, due[0], quick), (span(2, 4), false));
    // The sleeper goes on from where it is touched. What it slept is not open.
    agenda.wake(quick, Time(0).ticks(5));
    let due = agenda.turn(Time(0).ticks(6));
    assert_eq!((due[1].over, due[1].slept * 60.), (span(5, 6), 3.));
    assert_eq!(
        agenda.border(&due[1], medium),
        Border {
            over: span(5, 6),
            both: true
        }
    );
    agenda.leave(medium);
    assert_eq!(turn(&mut agenda, 7), [(quick, span(6, 7))]);
    assert_eq!(
        turn(&mut agenda, 8),
        [(slow, span(4, 8)), (quick, span(7, 8))]
    );
}

/// Two neighbours, one with steps of a tick and one with long ones, while no two ticks
/// are alike. As in the window, where a tick covers the time since the last one.
#[test]
fn uneven_ticks_book_a_border_once_and_let_long_steps_go_on() {
    const MOST: f64 = 1. / 15.;
    let mut agenda = Agenda::new(Step::within(1. / 960.));
    let slots = [0, 1].map(Slot::fixed);
    let (mut now, mut turns, mut booked) = (Time(0), [0; 2], [0; 2]);
    agenda.enter(slots[0], 0, Step::within(MOST), now);
    agenda.enter(slots[1], 1, Step::new(0), now);
    for k in 0..4000 {
        let ladder = Ladder::new(8_f64.powf(f64::from(k * 7919 % 997) / 997.) / 240., now);
        agenda.follow(ladder);
        let end = ladder.after(now, 1);
        while let Some(at) = agenda.soonest().filter(|t| *t <= end) {
            now = now.max(at);
            for due in agenda.turn(now) {
                assert!(due.over.dt() <= MOST * (1. + 1e-9), "{due:?}");
                let i = due.slot.index() as usize;
                turns[i] += usize::from(due.over.dt() > 0.);
                // Whoever is due alone books both sides.
                let border = agenda.border(&due, slots[1 - i]);
                booked[i] += border.over.to.0 - border.over.from.0;
                if !border.both {
                    booked[1 - i] += border.over.to.0 - border.over.from.0;
                }
            }
        }
        now = end;
    }
    // But for the step that the long one is in, which only the other has booked so far.
    assert_eq!(booked, [now.0; 2]);
    let [long, short] = turns.map(|n| now.seconds() / n as f64);
    assert!(
        long > 0.6 * MOST && turns[1] == 4000,
        "steps of {long} and {short} s"
    );
}

/// What an agenda costs, in microseconds per tick. Run it with --nocapture.
#[test]
#[ignore = "a measurement"]
fn what_it_costs() {
    for (asleep, awake) in [(0, 100), (100_000, 100), (0, 10_000), (100_000, 10_000)] {
        let mut agenda = Agenda::new(Step::new(0));
        for i in 0..asleep + awake {
            let slot = Slot::fixed(i);
            agenda.enter(
                slot,
                [i128::from(i % 300), i128::from(i / 300)],
                Step::new((i % 3) as i8),
                Time(0),
            );
            if i % (asleep / awake + 1) != 0 {
                agenda.sleep(slot);
            }
        }
        agenda.turn(Time(0));
        let begin = std::time::Instant::now();
        let (mut due, ticks) = (0, 4096);
        for t in 1..=ticks {
            due += agenda.turn(Time(0).ticks(t)).len();
        }
        let us = begin.elapsed().as_secs_f64() * 1e6 / ticks as f64;
        println!(
            "{asleep} asleep, {} awake, {} due: {us:.1} us",
            agenda.awake(),
            due as i64 / ticks
        );
    }
}
