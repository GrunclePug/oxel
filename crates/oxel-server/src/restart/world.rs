//! One authoritative Grounds domain. Each network turn serves one complete
//! view per peer. Nobody can write a cell, choose a clock or move a guest.
mod near;
use super::{
    HZ, Keys, Rig,
    cadence::{Cadence, millis},
    store::*,
};
use crate::{rig::DT, save::Saves};
use anyhow::{Context, Result, ensure};
use near::{Pictures, Receipt};
use oxel_ground::systems::state;
use oxel_ground::{Brush, Domain, Guest, Location, Tool};
use oxel_net::transport::local::{Call, Event, Listener};
use oxel_server::{
    Frame, Input, certificate,
    grounds::{Grounds, strips},
};
use oxel_walker::Person;
use std::{
    net::SocketAddrV4,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

fn steps(film: u8) -> u32 {
    if film == 0 { 3 } else { 1 }
}

fn mud(x: f64, z: f64) -> Location {
    Location::new(strips::middle(4) + x, 0., z)
}

struct Game {
    domain: Domain,
    land: Pictures,
    tick: u64,
    cadence: Cadence,
    cars: [Rig; 2],
    people: [Person; 2],
    dug: [u32; 2],
    saves: Saves,
    lag: u32,
}

impl Game {
    fn open(file: &Path, period: u32) -> Result<Self> {
        let db = Arc::new(open(file)?);
        let mut domain = Domain::new_empty(Grounds);
        let head = db.head()?;
        let saves = Saves::new(db.clone())?;
        let land = Pictures::open(&db, head)?;
        let mut game = if head.version == 0 {
            let people = std::array::from_fn(|i| {
                let mut p = Person::new(mud(if i == 0 { -4. } else { 4. }, 20.), 0.);
                p.prints = 12 + 4 * i;
                p.intent.go = [0., 1.];
                p
            });
            Self {
                domain,
                land,
                tick: 0,
                cadence: Cadence::new(period)?,
                cars: [
                    Rig::on_map(0, mud(-1.8, 24.)),
                    Rig::on_map(1, mud(1.8, 24.)),
                ],
                people,
                dug: [0; 2],
                saves,
                lag: 0,
            }
        } else {
            let (tick, cadence, dug) = state::decode(*b"MAPS", 3, &read(&db, head, CLOCK, 0)?)?;
            domain.restore(&read(&db, head, SOIL, 0)?)?;
            let person =
                |i| -> Result<_> { Ok(oxel_walker::state::decode(&read(&db, head, PERSON, i)?)?) };
            let car = |i| -> Result<_> {
                let mut rig = Rig::decode(&read(&db, head, RIG, i)?)?;
                ensure!(
                    rig.body.wheels.len() == 4 && rig.body.first == 4 + 4 * i,
                    "unexpected guest vehicle"
                );
                rig.abandon();
                Ok(rig)
            };
            Self {
                domain,
                land,
                tick,
                cadence,
                cars: [car(0)?, car(1)?],
                people: [person(0)?, person(1)?],
                dug,
                saves,
                lag: 0,
            }
        };
        if head.version == 0 {
            game.save(true)?;
        }
        Ok(game)
    }

    fn step(&mut self) {
        let focus = self.cars[0].at();
        let mut guests: Vec<_> = self
            .cars
            .iter_mut()
            .map(|r| r as &mut (dyn Guest + Send))
            .chain(self.people.iter_mut().map(|p| p as &mut (dyn Guest + Send)))
            .collect();
        self.domain
            .step_among(DT, Default::default(), Some(focus), &mut guests);
        self.tick += 1;
    }

    // A film may have stopped on any tick, including one or two ticks
    // before a scheduled save. Keep that exact boundary in live play.
    fn advance(&mut self, count: u32) -> Result<()> {
        for i in 0..count {
            self.step();
            if i + 1 < count && self.tick.is_multiple_of(u64::from(HZ)) {
                self.save(false)?;
            }
        }
        self.save(false)
    }

    fn save(&mut self, stop: bool) -> Result<()> {
        self.land.scan(&self.domain)?;
        let now = millis(self.tick);
        if self.cadence.due(self.tick) || stop {
            for (i, person) in self.people.iter().enumerate() {
                let p = person.clone();
                self.saves.row(now, (PERSON, i), size_of_val(&p), move || {
                    Ok(oxel_walker::state::encode(&p)?)
                });
            }
        }
        for (i, rig) in self.cars.iter_mut().enumerate() {
            self.cadence
                .capture(&mut self.saves, self.tick, i, rig, stop);
        }
        if stop || self.tick.is_multiple_of(u64::from(HZ)) || self.saves.urgent() {
            let clock = (self.tick, self.cadence, self.dug);
            let data = self.domain.checkpoint()?;
            self.saves
                .row(now, (SOIL, 0), data.len(), move || Ok(data.clone()));
            self.saves
                .row(now, (CLOCK, 0), size_of_val(&clock), move || {
                    Ok(state::encode(*b"MAPS", 3, &clock)?)
                });
            self.land.save(&mut self.saves, now);
        }
        self.lag = self.saves.tick(now);
        Ok(())
    }

    fn apply(&mut self, i: usize, input: Input) -> Result<()> {
        if input.leave {
            self.cars[i].leave(i as u64);
            return Ok(());
        }
        self.cars[i].drive(i as u64, input.drive)?;
        if let Some([x, z]) = input.dig {
            let [cx, _, cz] = self.cars[i].at().relative_to(Location::ZERO);
            if libm::hypot(x - cx, z - cz) <= 6. {
                self.domain.brush(
                    Location::new(x, 0., z),
                    Brush {
                        tool: Tool::Excavate,
                        radius: 0.65,
                        strength: 0.5,
                        ..Brush::default()
                    },
                    f64::from(steps(input.film)) * DT,
                );
                self.dug[i] += 1;
            }
        }
        Ok(())
    }

    fn view(&self, i: usize, since: Option<Receipt>) -> Result<Frame> {
        let area = self.land.receipt(self.cars[i].at()).area;
        Ok(Frame {
            area,
            tick: self.tick,
            seat: i as u8,
            cars: self.cars.each_ref().map(Rig::picture),
            walkers: self.people.each_ref().map(Guest::at),
            dug: self.dug,
            lag_ms: self.lag,
            cells: self.land.changes(since, area)?,
        })
    }
}

#[derive(Default)]
struct Seat {
    peer: Option<u64>,
    session: u64,
    gone: Option<Instant>,
    sample: Option<Input>,
    last: Option<Instant>,
    seen: Option<Receipt>,
    reply: Option<Call>,
}

pub fn serve(at: SocketAddrV4, file: &Path, period: u32) -> Result<()> {
    let listener = Listener::bind(at)?;
    run(listener, file, period, None).map(drop)
}

fn run(
    mut listener: Listener,
    file: &Path,
    period: u32,
    ready: Option<std::sync::mpsc::Sender<(SocketAddrV4, Frame)>>,
) -> Result<Option<Frame>> {
    let mut game = Game::open(file, period)?;
    let cert = certificate(listener.address);
    let mut temp = tempfile::NamedTempFile::new_in(std::env::temp_dir())?;
    std::io::Write::write_all(&mut temp, &listener.certificate)?;
    temp.persist(&cert)?;
    println!("Grounds on {}, tick {}", listener.address, game.tick);
    if let Some(tx) = &ready {
        let loaded = game.view(0, None)?;
        tx.send((listener.address, loaded))?;
    }
    let result = play(&mut game, &mut listener);
    let _ = std::fs::remove_file(cert);
    for car in &mut game.cars {
        car.abandon();
    }
    game.save(true)?;
    // The proof compares the final live world with a fresh host's first
    // view. A standalone host does not need a second copy of every cell.
    let stopped = ready.map(|_| game.view(0, None)).transpose()?;
    let (at, w) = game.saves.finish()?;
    println!(
        "digs {:?}, pickups {:?}",
        game.dug,
        game.cars
            .each_ref()
            .map(|r| r.at().relative_to(Location::ZERO))
    );
    println!("stopped at tick {} commit {} {w:?}", game.tick, at.version);
    result.map(|()| stopped)
}

#[expect(
    clippy::disallowed_methods,
    reason = "Pace the loopback host and brake on network silence. The solver takes fixed steps."
)]
fn play(game: &mut Game, listener: &mut Listener) -> Result<()> {
    let mut seats: [Seat; 2] = Default::default();
    let mut deadline = Instant::now();
    let mut idle = None;
    let mut first = true;
    let mut mode = None;
    let mut barrier = None;
    let mut finishing = false;
    loop {
        for seat in &mut seats {
            if seat
                .gone
                .is_some_and(|t| t.elapsed() > Duration::from_secs(30))
            {
                *seat = Seat::default();
            }
        }
        for _ in 0..16 {
            let Ok(event) = listener.events.try_recv() else {
                break;
            };
            let call = match event {
                Event::Gone(peer) => {
                    if let Some(i) = seats.iter().position(|s| s.peer == Some(peer)) {
                        game.cars[i].abandon();
                        let session = seats[i].session;
                        seats[i] = Seat {
                            session,
                            gone: (session != 0).then(Instant::now),
                            ..Default::default()
                        };
                    }
                    continue;
                }
                Event::Request(call) => call,
            };
            let Ok(input) = Input::parse(&call.input) else {
                call.refuse();
                continue;
            };
            if mode.is_some_and(|n| n != input.film) || finishing && !input.leave {
                call.refuse();
                continue;
            }
            let i = if let Some(i) = seats.iter().position(|s| s.peer == Some(call.peer)) {
                i
            } else {
                let count = seats.iter().filter(|s| s.peer.is_some()).count();
                let requested = |i| input.seat.is_none_or(|s| usize::from(s) == i);
                let Some(i) = (0..seats.len()).find(|&i| {
                    let slot = &seats[i];
                    let reclaim = input.session != 0 && input.session == slot.session;
                    requested(i)
                        && (reclaim || slot.peer.is_none() && slot.gone.is_none())
                        && (input.film == 0 || count < usize::from(input.film))
                }) else {
                    call.refuse();
                    continue;
                };
                if input.leave {
                    call.refuse();
                    continue;
                }
                if seats[i].peer.is_none() {
                    game.cars[i].take(i as u64, Keys::Owner)?;
                }
                seats[i] = Seat {
                    peer: Some(call.peer),
                    session: input.session,
                    ..Default::default()
                };
                mode = Some(input.film);
                i
            };
            if input.leave {
                game.apply(i, input)?;
                call.pages(game.view(i, seats[i].seen)?.pages());
                seats[i] = Seat::default();
                finishing = input.film != 0;
                continue;
            }
            seats[i].seen = seats[i].seen.filter(|r| Some(r.cut.root) == input.ack);
            seats[i].sample = Some(input);
            seats[i].last = Some(Instant::now());
            seats[i].reply = Some(call);
        }
        let film = mode.unwrap_or(0);
        let empty = seats.iter().all(|s| s.peer.is_none() && s.gone.is_none());
        if film != 0 && empty && (!first || finishing) {
            break;
        }
        let waiting =
            film != 0 && seats.iter().filter(|s| s.sample.is_some()).count() != usize::from(film);
        if waiting || first && empty {
            if waiting {
                ensure!(
                    barrier.get_or_insert_with(Instant::now).elapsed() < Duration::from_secs(55),
                    "film participant missing"
                );
            }
            std::thread::sleep(Duration::from_millis(1));
            deadline = Instant::now();
            continue;
        }
        barrier = None;
        // Apply a batch only once it is complete, in stable seat order.
        for (i, seat) in seats.iter_mut().enumerate() {
            if let Some(input) = seat.sample.take() {
                game.apply(i, input)?;
            } else if seat
                .last
                .is_some_and(|last| last.elapsed() > Duration::from_millis(500))
            {
                game.cars[i].brake();
            }
        }
        game.advance(if first { 0 } else { steps(film) })?;
        first = false;
        for (i, seat) in seats.iter_mut().enumerate() {
            if let Some(call) = seat.reply.take() {
                let frame = game.view(i, seat.seen)?;
                seat.seen = Some(game.land.receipt(game.cars[i].at()));
                call.pages(frame.pages());
            }
        }
        game.land
            .collect(seats.iter().filter_map(|s| s.seen.map(|r| r.cut)))?;
        if empty {
            let start = *idle.get_or_insert(game.tick);
            if game.tick - start >= 3 * u64::from(HZ) {
                break;
            }
        } else {
            idle = None;
        }
        if film == 0 {
            deadline += Duration::from_millis(50);
            let now = Instant::now();
            if now < deadline {
                std::thread::sleep(deadline - now);
            } else {
                deadline = now;
            }
        }
    }
    Ok(())
}

pub fn proof() -> Result<()> {
    use oxel_server::Client;
    use std::{collections::BTreeMap, thread};
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("grounds");
    let start = || -> Result<_> {
        let listener = Listener::bind(SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, 0))?;
        let path = file.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let host = thread::spawn(move || run(listener, &path, 5, Some(tx)));
        match rx.recv() {
            Ok((at, loaded)) => Ok((host, at, loaded)),
            Err(_) => {
                host.join().expect("starting host")?;
                anyhow::bail!("host closed before admission")
            }
        }
    };
    let (host, at, _) = start()?;
    let mut a = Client::connect(at)?;
    let mut b = Client::connect(at)?;
    let mut views = [BTreeMap::new(), BTreeMap::new()];
    let mut together = 0;
    let mut kinds = [0; 2];
    let mut finish = None;
    let mut first = None;
    for k in 0..52 {
        let input = |i| Input {
            seat: Some(i),
            drive: oxel_vehicle::Controls {
                throttle: if (6..37).contains(&k) { 0.65 } else { 0. },
                brake: !(6..37).contains(&k),
                ..Default::default()
            },
            dig: (2..5).contains(&k).then(|| [strips::middle(4), 26.]),
            ..Default::default()
        };
        let (one, two) = thread::scope(|s| -> Result<_> {
            let other = s.spawn(|| b.exchange(input(1)));
            Ok((a.exchange(input(0))?, other.join().expect("second game")?))
        })?;
        ensure!((one.seat, two.seat) == (0, 1), "seats swapped");
        first.get_or_insert((one.tick, one.cars, one.walkers));
        for (i, f) in [&one, &two].into_iter().enumerate() {
            kinds[i] += f.cells.len();
            views[i].retain(|&k, _| f.area.contains(oxel_server::tile(k)));
            for &(k, p) in &f.cells {
                if let Some(v) = p {
                    views[i].insert(k, v);
                } else {
                    views[i].remove(&k);
                }
            }
        }
        if one.tick == two.tick {
            ensure!(
                one.cars == two.cars
                    && one.walkers == two.walkers
                    && one.dug == two.dug
                    && views[0]
                        .iter()
                        .all(|(k, p)| !two.area.contains(oxel_server::tile(*k))
                            || views[1].get(k) == Some(p))
                    && views[1]
                        .iter()
                        .all(|(k, p)| !one.area.contains(oxel_server::tile(*k))
                            || views[0].get(k) == Some(p)),
                "clients disagree at tick {}",
                one.tick
            );
            together += 1;
            finish = Some((one.tick, one.cars, one.dug, one.walkers));
        }
    }
    let (start_tick, initial, people) = first.context("no frames")?;
    let (tick, cars, dug, walkers) = finish.context("no shared frame")?;
    ensure!(
        together >= 2 && dug == [3, 3] && people != walkers,
        "guests or digs did not advance"
    );
    let distance = std::array::from_fn::<_, 2, _>(|i| cars[i].at.relative_to(initial[i].at)[2]);
    ensure!(
        distance.iter().all(|&z| z > 0.2),
        "pickups did not drive: {distance:?}"
    );
    let base = Domain::new_empty(Grounds);
    let pit = mud(0., 26.).cell;
    let depth = views[0]
        .get(&pit)
        .context("no shared excavation")?
        .apply(base.generated_cell(pit))
        .surface()
        .height;
    ensure!(depth < -0.01, "no pit: {depth}");
    let ruts = views[0]
        .iter()
        .filter(|(key, c)| {
            let [x, z] = key.map(|v| (v as f64 + 0.5) * oxel_ground::CELL);
            (0.9..3.2).contains(&(x - strips::middle(4)).abs())
                && (20.0..35.).contains(&z)
                && c.apply(base.generated_cell(**key)).surface().height < -0.001
        })
        .count();
    ensure!(ruts > 0, "no wheel marks");
    let seconds = (tick - start_tick) as f64 * DT;
    println!(
        "{together} identical shared frames, pickups {distance:?} m, {dug:?} digs, pit {:.3} m, {ruts} rut cells, {seconds:.2} simulated s",
        -depth
    );
    println!(
        "visible changes {kinds:?}, frame payloads [{}, {}] B",
        a.received, b.received
    );
    a.exchange(Input {
        leave: true,
        ..Default::default()
    })?;
    let alone = b.exchange(Input::default())?;
    ensure!(!alone.cars[0].occupied, "driver stayed behind");
    b.exchange(Input {
        leave: true,
        ..Default::default()
    })?;
    let stopped = host
        .join()
        .expect("first host")?
        .context("no stopped view")?;
    let (host, at, loaded) = start()?;
    ensure!(loaded.cars.iter().all(|c| !c.occupied), "parked owners");
    ensure!(
        loaded.cars == stopped.cars
            && loaded.walkers == stopped.walkers
            && loaded.cells == stopped.cells
            && loaded.tick == stopped.tick,
        "saved world differs from the stopped host"
    );
    let (parked, land, tick) = (loaded.cars, loaded.cells, loaded.tick);
    let mut back = Client::connect(at)?;
    let welcome = back.exchange(Input {
        seat: Some(0),
        ..Default::default()
    })?;
    ensure!(welcome.tick == tick && welcome.cells == land && welcome.dug == dug);
    for (car, was) in welcome.cars.iter().zip(parked) {
        ensure!(
            car.at == was.at && car.hubs == was.hubs,
            "parked vehicle moved"
        );
    }
    ensure!(welcome.cells.iter().any(|&(k, c)| k == pit
        && c.is_some_and(|p| p.apply(base.generated_cell(k)).surface().height < -0.01)));
    println!(
        "rejoined tick {tick}: {} identical cells, sleep {:?}, {} B",
        land.len(),
        parked.map(|p| p.asleep),
        back.received
    );
    back.exchange(Input {
        leave: true,
        ..Default::default()
    })?;
    host.join().expect("second host")?;
    Ok(())
}

#[cfg(test)]
mod network_tests {
    use super::*;
    use oxel_server::{Client, Player};
    use std::thread;

    #[test]
    fn live_batch_crosses_a_film_save_boundary() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("clocks");
        let mut game = Game::open(&file, 5)?;
        game.tick = 298;
        game.save(true)?;
        game.saves.finish()?;
        let mut game = Game::open(&file, 5)?;
        game.advance(3)?;
        assert_eq!(game.tick, 301);
        game.saves.finish()?;
        let restored = Game::open(&file, 5)?;
        assert_eq!(restored.tick, 300);
        restored.saves.finish()?;
        Ok(())
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "Reproduce a blocked renderer while the loopback worker continues to exchange frames."
    )]
    fn twenty_seconds_without_a_picture_keeps_the_seat() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("shaders");
        let listener = Listener::bind(SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, 0))?;
        let (tx, rx) = std::sync::mpsc::channel();
        let host = thread::spawn(move || run(listener, &path, 5, Some(tx)));
        let (at, initial) = rx.recv()?;
        drop(initial);
        let mut controls = Input {
            seat: Some(1),
            ..Default::default()
        };
        controls.drive.brake = true;
        let (player, first) = Player::connect(at, controls)?;
        thread::sleep(Duration::from_secs(20));
        assert!(player.connected());
        let (current, rejoined) = player.sample(controls).context("no fresh picture")?;
        assert!(!rejoined && current.seat == 1 && current.tick > first.tick + 6);
        assert!(Client::connect(at)?.exchange(controls).is_err());
        println!(
            "20 s without a picture, still in seat 1, host tick {} to {}",
            first.tick, current.tick
        );
        controls.dig = Some([strips::middle(4), 26.]);
        player.sample(controls);
        controls.dig = None;
        let limit = Instant::now() + Duration::from_secs(10);
        loop {
            thread::sleep(Duration::from_millis(20));
            if player
                .sample(controls)
                .is_some_and(|(view, _)| view.dug[1] == 1)
            {
                break;
            }
            ensure!(Instant::now() < limit, "lost dig");
        }
        drop(player);
        let end = host.join().expect("host")?.context("no last frame")?;
        assert_eq!(end.dug, [0, 1]);
        Ok(())
    }
}
