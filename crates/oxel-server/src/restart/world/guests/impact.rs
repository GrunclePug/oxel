//! Real loopback sessions, with presentation delayed by four network turns
//! on the approaching driver's machine. One host tick is one picture.
use super::*;
use crate::{
    Client,
    presentation::{MAX_SHIFT, Neighbours, between, blend, correct},
};
use std::{net::Ipv4Addr, thread};

type Pair = [Pose; 2];
const SPEED: f64 = 30. / 3.6;
const TURNS: usize = 32;
const DELAY: usize = 12;
const STEP: usize = 3;

fn flat(_: [f64; 2]) -> oxel_ground::Column {
    oxel_ground::Column::default()
}

fn cars(rows: &[GuestRow]) -> Pair {
    std::array::from_fn(|i| rows[i].pose.clone())
}

fn gap([a, b]: &Pair) -> f64 {
    b.at.relative_to(a.at)[2]
}

fn start(game: &mut Game, parked: bool) -> Result<()> {
    for seat in 0..2 {
        game.apply(seat, Input::default())?;
    }
    if parked {
        game.apply(
            1,
            Input {
                craft: Some(Kind::Person),
                ..Input::default()
            },
        )?;
    }
    for (i, entry) in game.guests.entries[..2].iter_mut().enumerate() {
        let Actor::Rig(r) = &mut entry.actor else {
            anyhow::bail!("missing pickup")
        };
        let facing = i == 1 && !parked;
        let yaw = if facing { std::f64::consts::PI } else { 0. };
        let lane = Location::new(0., 0., if i == 0 { 0. } else { 8.5 });
        let mut rig = Rig::on_map(i, lane, first(i), oxel_vehicle::fleet::pickup());
        if i == 1 && parked {
            for _ in 0..480 {
                rig.step(&mut crate::restart::Concrete);
                if rig.park.asleep() {
                    break;
                }
            }
            ensure!(rig.park.asleep(), "second truck never parked");
        } else {
            rig.take(i as u64, Keys::Owner)?;
            rig.body.orientation = DQuat::from_rotation_y(yaw).to_array();
            rig.body.velocity[2] = if facing { -SPEED } else { SPEED };
            for w in &mut rig.body.wheels {
                w.omega = SPEED / w.mount.tyre.radius;
            }
            rig.body.sync_wheels();
        }
        **r = rig;
    }
    Ok(())
}

struct Sample {
    tick: usize,
    received: usize,
    pair: Pair,
}

fn driver(at: SocketAddrV4, seat: u8, hold: usize) -> Result<Vec<Sample>> {
    let mut c = Client::connect(at)?;
    let mut trace = vec![];
    for turn in 0..=TURNS {
        if seat == 0 && turn > hold && turn <= hold + DELAY / STEP {
            continue;
        }
        let f = c.exchange(Input {
            seat: Some(seat),
            ..Input::default()
        })?;
        ensure!(f.seat == seat && f.tick == (turn * STEP) as u64 && f.mine().is_some());
        let tick = f.tick as usize;
        let received = if seat == 0 && turn == hold {
            tick + DELAY
        } else {
            tick
        };
        trace.push(Sample {
            tick,
            received,
            pair: cars(&f.guests),
        });
    }
    Ok(trace)
}

fn run(parked: bool) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let scene = Scene {
        create: || Domain::new_empty(flat),
        ..Scene::GROUNDS
    };
    let mut game = Game::open(&dir.path().join("contact"), 5, scene)?;
    start(&mut game, parked)?;
    let mut host = vec![cars(&game.guests.view(&game.domain))];
    let mut listener = Listener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))?;
    let at = listener.address;
    let mut file = tempfile::NamedTempFile::new_in(std::env::temp_dir())?;
    std::io::Write::write_all(&mut file, &listener.certificate)?;
    file.into_temp_path().persist(certificate(at))?;
    // Withhold a real reply just before impact. The blocked peer cannot
    // request another frame. The other peer and the host keep stepping.
    let hold = if parked { 7 } else { 3 };
    let mut delayed = None;
    let peers = [0, 1].map(|seat| thread::spawn(move || driver(at, seat, hold)));
    let mut seen = [None; 2];
    for turn in 0..=TURNS {
        let mut calls = [None, None];
        let waiting = delayed.is_some();
        for _ in 0..if waiting { 1 } else { 2 } {
            let Some(Event::Request(call)) = listener.events.blocking_recv() else {
                anyhow::bail!("driver disconnected")
            };
            let input = Input::parse(&call.input)?;
            let i = usize::from(input.seat.context("missing seat")?);
            ensure!(i < 2 && calls[i].is_none());
            calls[i] = Some((call, input));
        }
        for (i, request) in calls.iter().enumerate() {
            if waiting && i == 0 {
                ensure!(request.is_none());
                continue;
            }
            let input = request.as_ref().context("missing controls")?.1;
            ensure!(input.ack == seen[i].map(|r: Receipt| r.cut.root));
            game.apply(i, input)?;
        }
        if turn != 0 {
            for _ in 0..STEP {
                game.step();
                host.push(cars(&game.guests.view(&game.domain)));
            }
        }
        game.land.scan(&mut game.domain)?;
        game.checkpoint(false, None)?;
        for (i, request) in calls.into_iter().enumerate() {
            let Some((call, _)) = request else { continue };
            let frame = game.view(i, seen[i])?;
            seen[i] = Some(game.land.receipt(game.focus(i as u8)));
            if turn == hold && i == 0 {
                delayed = Some((call, frame));
            } else {
                call.pages(frame.pages());
            }
        }
        if turn == hold + DELAY / STEP {
            let (call, frame) = delayed.take().context("no delayed reply")?;
            call.pages(frame.pages());
        }
    }
    let [one, two] = peers.map(|p| p.join().expect("driver"));
    let (one, two) = (one?, two?);
    std::fs::remove_file(certificate(at))?;
    ensure!(one.len() + DELAY / STEP == two.len());
    for f in &one {
        ensure!(
            f.pair == two[f.tick / STEP].pair,
            "client pictures disagree"
        );
    }
    for f in &two {
        let (wire, truth) = (&f.pair, &host[f.tick]);
        for (a, b) in wire.iter().zip(truth) {
            ensure!(
                a.at == b.at
                    && a.turn == b.turn
                    && a.velocity == b.velocity
                    && a.asleep == b.asleep
                    && a.hubs.len() == b.hubs.len(),
                "host pose mismatch"
            );
            for ((p, q), (r, s)) in a.hubs.iter().zip(&b.hubs) {
                ensure!(
                    p.relative_to(*r).iter().all(|x| x.abs() <= 0.000501)
                        && DQuat::from_array(*q).abs_diff_eq(DQuat::from_array(*s), 0.00005)
                );
            }
        }
    }
    let minimum = host.iter().map(gap).reduce(f64::min).context("no drive")?;
    let impact = host
        .iter()
        .position(|p| p[1].velocity[2] - host[0][1].velocity[2] > 1.)
        .context("no impulse to second truck")?;
    let last = &host[host.len() - 1];
    let moved = last[1].at.relative_to(host[0][1].at)[2];
    println!(
        "{}: {} shared frames, impact tick {impact}, minimum centre gap {minimum:.3} m, second truck {moved:.3} m, approach {:.2?} km/h",
        if parked { "parked" } else { "head-on" },
        one.len(),
        host[impact - 1].each_ref().map(|p| p.velocity[2] * 3.6)
    );
    // Pickup shell in rigid/hull.rs, 2.28 m forward and 2.49 m aft.
    let length = 2.28 + if parked { 2.49 } else { 2.28 };
    ensure!(minimum >= length && host[0][1].asleep == parked);
    ensure!((hold * STEP..hold * STEP + DELAY).contains(&impact));
    if parked {
        ensure!(moved > 0.2 && !host[impact][1].asleep, "no push");
    } else {
        ensure!(
            host.iter()
                .skip(impact)
                .any(|p| p[0].velocity[2] < 0. && p[1].velocity[2] > 0.),
            "no rebound"
        );
    }
    game.save(true)?;
    game.saves.finish()?;
    replay(&one, &host, impact, length, 0)?;
    if parked {
        // The other driver has stepped out. Both trucks use ordinary
        // interpolation with the same fraction, a convex mix of gaps.
        for pair in two.windows(2) {
            for j in 0..STEP {
                let shown = std::array::from_fn(|i| {
                    between(&pair[0].pair[i], &pair[1].pair[i], j as f64 / STEP as f64)
                });
                ensure!(gap(&shown) >= length);
            }
        }
    } else {
        replay(&two, &host, impact, length, 1)?;
    }
    Ok(())
}

// Replay the actual response sequence on a 60 Hz picture clock. The
// pending reply has no influence until the host releases it. At each
// missing sample the local pickup continues with its last controls.
fn replay(wire: &[Sample], host: &[Pair], impact: usize, length: f64, seat: usize) -> Result<()> {
    let peer = 1 - seat;
    let sign = if seat == 0 { 1. } else { -1. };
    let mut world = Domain::new_with_pickup(flat);
    world.relocate(wire[0].pair[seat].at, 0.);
    correct(&mut world, &wire[0].pair[seat], 0., 1.);
    let mut neighbours = Neighbours::default();
    let mut prev_other = wire[0].pair[peer].clone();
    neighbours.show(
        peer,
        &mut prev_other,
        wire[0].pair[seat].at,
        world.pose().position,
        0.,
    );
    let mut worst = 0_f64;
    let mut travel = [0_f64; 2];
    let mut minimum = f64::INFINITY;
    let mut error = 0_f64;
    let mut at_hit = 0_f64;
    let mut last = 0_f64;
    let mut remote = 0.;
    let mut now = 0;
    for (tick, truth) in host.iter().enumerate().skip(1) {
        let old = world.pose().position;
        world.step(DT, Default::default());
        if wire.get(now + 1).is_some_and(|f| f.received == tick) {
            now += 1;
        }
        let prev = now.saturating_sub(1);
        let age = (tick - wire[now].received) as f64 * DT;
        let interval = if now == 0 {
            0.05
        } else {
            (wire[now].received - wire[prev].received) as f64 * DT
        };
        let t = (age / interval).min(1.);
        let from = &wire[prev].pair;
        let to = &wire[now].pair;
        if age < 0.25 {
            let shift = correct(&mut world, &to[seat], age, blend(DT));
            worst = worst.max(shift);
        }
        let mine = world.pose().position;
        let reference = between(&from[seat], &to[seat], t);
        let mut other = between(&from[peer], &to[peer], t);
        neighbours.show(peer, &mut other, reference.at, mine, DT);
        minimum = minimum.min(sign * other.at.relative_to(mine)[2]);
        for (max, d) in travel
            .iter_mut()
            .zip([mine.relative_to(old), other.at.relative_to(prev_other.at)])
        {
            *max = max.max(glam::DVec3::from(d).length());
        }
        remote = other.at.relative_to(truth[peer].at)[2].abs();
        prev_other = other;
        last = mine.relative_to(truth[seat].at)[2].abs();
        error = error.max(last);
        if tick == impact {
            at_hit = last;
        }
    }
    println!(
        "seat {seat}, {} ms held reply: impact error {at_hit:.3} m, worst {error:.3} m, end {last:.3}/{remote:.3} m, minimum drawn gap {minimum:.3} m, largest correction {:.2} cm, largest local/remote step {:.2?} cm",
        if seat == 0 { 200 } else { 0 },
        worst * 100.,
        travel.map(|x| x * 100.)
    );
    ensure!(
        now + 1 == wire.len()
            && worst <= MAX_SHIFT + 1e-9
            && minimum >= length
            && last < 0.1
            && remote < 0.25
    );
    ensure!(travel.iter().all(|x| *x <= SPEED * DT + MAX_SHIFT + 0.001));
    Ok(())
}

pub fn proof() -> Result<()> {
    run(true)?;
    run(false)
}

#[test]
fn two_drivers_through_a_stalled_reply() -> Result<()> {
    proof()
}

#[test]
fn a_glancing_blow_keeps_its_moment_across_a_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("glance");
    let scene = Scene {
        create: || Domain::new_empty(flat),
        ..Scene::GROUNDS
    };
    let mut g = Game::open(&path, 5, scene)?;
    start(&mut g, false)?;
    let truck = |guests: &mut Roster, dx: f64| {
        let Actor::Rig(r) = &mut guests.entries[1].actor else {
            unreachable!()
        };
        r.body.translate([dx, 0., 0.]);
    };
    truck(&mut g.guests, 0.65);
    let mut hit = false;
    for _ in 0..24 {
        g.step();
        let (_, slot) = g.guests.collisions.slots(0).next().context("no slot")?;
        let due = Time(g.domain.graph().now().0 + 1);
        let remaining = g
            .domain
            .graph()
            .look(&g.domain.ports().pushes)
            .due(slot, 0, due);
        if remaining.six[4].abs() > 1. {
            let pending =
                oxel_bodies::state::pending(&g.guests.bodies, &g.domain, slot, g.focus(0));
            ensure!(
                pending.six[3..] != remaining.six[3..],
                "moment did not move"
            );
            hit = true;
            break;
        }
    }
    ensure!(hit, "no off-centre blow");
    for seat in 0..2 {
        g.leave(seat);
    }
    g.save(true)?;
    g.saves.finish()?;
    let mut back = Game::open(&path, 5, scene)?;
    // Isolate the remainder of this impact from a second contact.
    let resume = |world: &mut Domain, guests: &mut Roster| {
        truck(guests, 15.);
        guests.step(world);
        let Actor::Rig(v) = &guests.entries[0].actor else {
            unreachable!()
        };
        v.body.angular_velocity
    };
    let want = resume(&mut g.domain, &mut g.guests);
    let have = resume(&mut back.domain, &mut back.guests);
    assert!(want[1].abs() > 0.05, "{want:?}");
    assert!(
        glam::DVec3::from(want).abs_diff_eq(have.into(), 1e-8),
        "{want:?} vs {have:?}"
    );
    back.saves.finish()?;
    Ok(())
}
