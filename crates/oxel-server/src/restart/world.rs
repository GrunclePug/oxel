//! One authoritative Grounds domain. Each network turn serves one complete
//! view per peer. Nobody can write a cell, choose a clock or move a guest.
mod guests;
mod near;
pub mod traffic;
use super::{
    HZ, Keys, Rig,
    cadence::{Cadence, millis},
    store::*,
};
use crate::{
    Frame, Input, Map, SEATS, certificate,
    grounds::{Grounds, strips},
};
use crate::{rig::DT, save::Saves};
use anyhow::{Context, Result, ensure};
use guests::Roster;
use near::{Pictures, Receipt};
use oxel_ground::systems::state;
use oxel_ground::{Brush, Domain, Guest, Location, Tool};
use oxel_net::transport::local::{Call, Event, Listener};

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

/// A game supplies its own generator. Both host and player sample the
/// very same map, including any game-specific land cover.
#[derive(Clone, Copy)]
pub struct Scene {
    pub map: Map,
    pub create: fn() -> Domain,
}
impl Scene {
    pub const GROUNDS: Self = Self {
        map: Map::Grounds,
        create: || Domain::new_empty(Grounds),
    };
}

struct Game {
    domain: Domain,
    land: Pictures,
    tick: u64,
    cadence: Cadence,
    guests: Roster,
    map: Map,
    dug: [u32; SEATS],
    saves: Saves,
    lag: u32,
}

impl Game {
    fn open(file: &Path, period: u32, scene: Scene) -> Result<Self> {
        let db = Arc::new(open(file)?);
        let mut domain = (scene.create)();
        let head = db.head()?;
        let saves = Saves::new(db.clone())?;
        let mut guests = Roster::new(scene.map, &mut domain);
        let land = Pictures::open(&db, head)?;
        let (tick, cadence, dug) = if head.version == 0 {
            (0, Cadence::new(period)?, [0; SEATS])
        } else {
            domain.restore_with_body_rows(&read(&db, head, SOIL, 0)?)?;
            guests.read(&mut domain, &db, head)?;
            state::decode(*b"MAPS", 4, &read(&db, head, CLOCK, 0)?)?
        };
        let mut game = Self {
            domain,
            land,
            tick,
            cadence,
            guests,
            map: scene.map,
            dug,
            saves,
            lag: 0,
        };
        if head.version == 0 {
            game.save(true)?;
        }
        Ok(game)
    }

    fn step(&mut self) {
        self.guests.step(&mut self.domain);
        self.guests.coats(&mut self.domain);
        self.finish_step();
    }

    fn finish_step(&mut self) {
        self.guests.after_contact(&mut self.domain);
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
        self.checkpoint(stop)
    }

    fn checkpoint(&mut self, stop: bool) -> Result<()> {
        let now = millis(self.tick);
        self.guests
            .save(&self.domain, &mut self.saves, self.tick, self.cadence, stop)?;
        if stop || self.tick.is_multiple_of(u64::from(HZ)) || self.saves.urgent() {
            let clock = (self.tick, self.cadence, self.dug);
            let data = self.domain.checkpoint_with_body_rows()?;
            self.saves
                .row(now, (SOIL, 0), data.len(), move || Ok(data.clone()));
            self.saves
                .row(now, (CLOCK, 0), size_of_val(&clock), move || {
                    Ok(state::encode(*b"MAPS", 4, &clock)?)
                });
            self.land.save(&mut self.saves, now);
        }
        self.lag = self.saves.tick(now);
        Ok(())
    }

    fn leave(&mut self, i: usize) {
        self.guests.release(i as u8, &mut self.domain);
    }

    fn apply(&mut self, i: usize, input: Input) -> Result<()> {
        if input.leave {
            self.leave(i);
            return Ok(());
        }
        let at = self.guests.apply(&mut self.domain, i as u8, input)?;
        if let Some([x, z]) = input.dig {
            let [cx, _, cz] = at.relative_to(Location::ZERO);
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

    fn focus(&self, seat: u8) -> Location {
        self.guests
            .focus(&self.domain, seat)
            .unwrap_or(Location::ZERO)
    }
    fn view(&self, i: usize, since: Option<Receipt>) -> Result<Frame> {
        let area = self.land.receipt(self.focus(i as u8)).area;
        Ok(Frame {
            area,
            tick: self.tick,
            seat: i as u8,
            guests: self.guests.view(&self.domain),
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
    finishes: Finishes,
}

#[derive(Default)]
struct Finishes(std::collections::BTreeMap<usize, (u64, crate::Finish)>);
impl Finishes {
    /// Only the adjacent window sees a coat. Reset on reconnection. The
    /// stream accepts exactly one request at a time in order.
    fn delta(&mut self, frame: &mut Frame) {
        for row in &mut frame.guests {
            let Some(f) = row.finish.take() else { continue };
            if !row.shows_finish(frame.seat, frame.area) {
                continue;
            }
            if let Some(&(tick, old)) = self.0.get(&row.id) {
                if f == old || frame.tick.saturating_sub(tick) < crate::FINISH_TICKS {
                    continue;
                }
            } else if f == Default::default() {
                continue;
            }
            self.0.insert(row.id, (frame.tick, f));
            row.finish = Some(f);
        }
    }
}

pub fn serve(at: SocketAddrV4, file: &Path, period: u32, scene: Scene) -> Result<()> {
    let listener = Listener::bind(at)?;
    run(listener, file, period, scene, None, None).map(drop)
}

/// Launch a private session for the Places menu. The writer owns the
/// database lock for the entire time the address is advertised.
pub fn local(file: &Path, port: &Path, scene: Scene) -> Result<()> {
    // The old host withdraws its address before draining the last save.
    // Serialize *writers* through that drain, independently of the short
    // election lock shared by the launching windows.
    let writer = std::fs::File::create(port.with_extension("writer"))?;
    writer.lock()?;
    let listener = Listener::bind(SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, 0))?;
    run(listener, file, 5, scene, Some(port), None).map(drop)
}

fn run(
    mut listener: Listener,
    file: &Path,
    period: u32,
    scene: Scene,
    advertise: Option<&Path>,
    ready: Option<std::sync::mpsc::Sender<(SocketAddrV4, Frame)>>,
) -> Result<Option<Frame>> {
    let mut game = Game::open(file, period, scene)?;
    let cert = certificate(listener.address);
    let mut temp = tempfile::NamedTempFile::new_in(std::env::temp_dir())?;
    std::io::Write::write_all(&mut temp, &listener.certificate)?;
    temp.persist(&cert)?;
    if let Some(path) = advertise {
        let mut temp =
            tempfile::NamedTempFile::new_in(path.parent().context("missing world directory")?)?;
        std::io::Write::write_all(&mut temp, listener.address.to_string().as_bytes())?;
        temp.persist(path)?;
    }
    println!(
        "{:?} on {}, tick {}",
        scene.map, listener.address, game.tick
    );
    if let Some(tx) = &ready {
        let loaded = game.view(0, None)?;
        tx.send((listener.address, loaded))?;
    }
    let result = play(&mut game, &mut listener, advertise.is_some());
    if let Some(path) = advertise {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_file(cert);
    for i in 0..SEATS {
        game.leave(i);
    }
    game.save(true)?;
    // The proof compares the final live world with a fresh host's first
    // view. A standalone host does not need a second copy of every cell.
    let stopped = ready.map(|_| game.view(0, None)).transpose()?;
    let (at, w) = game.saves.finish()?;
    // A menu host outlives the window which read its startup pipe.
    if advertise.is_none() {
        println!(
            "digs {:?}, guests {:?}",
            game.dug,
            game.guests
                .view(&game.domain)
                .iter()
                .map(|g| (g.kind, g.pose.at.relative_to(Location::ZERO)))
                .collect::<Vec<_>>()
        );
        println!("stopped at tick {} commit {} {w:?}", game.tick, at.version);
    }
    result.map(|()| stopped)
}

#[expect(
    clippy::disallowed_methods,
    reason = "Pace the loopback host and brake on network silence. The solver takes fixed steps."
)]
fn play(game: &mut Game, listener: &mut Listener, local: bool) -> Result<()> {
    let opened = Instant::now();
    let mut seats: [Seat; SEATS] = Default::default();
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
                        game.leave(i);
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
            if input.map != game.map
                || mode.is_some_and(|n| n != input.film)
                || finishing && !input.leave
            {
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
                let mut frame = game.view(i, seats[i].seen)?;
                seats[i].finishes.delta(&mut frame);
                call.pages(frame.pages());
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
        if local && first && empty && opened.elapsed() > Duration::from_secs(45) {
            break;
        }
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
                game.guests.brake(i as u8);
            }
        }
        game.advance(if first { 0 } else { steps(film) })?;
        first = false;
        for (i, seat) in seats.iter_mut().enumerate() {
            if let Some(call) = seat.reply.take() {
                let mut frame = game.view(i, seat.seen)?;
                seat.finishes.delta(&mut frame);
                seat.seen = Some(game.land.receipt(game.focus(i as u8)));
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
    use crate::Client;
    use std::{collections::BTreeMap, thread};
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("grounds");
    let start = || -> Result<_> {
        let listener = Listener::bind(SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, 0))?;
        let path = file.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let host = thread::spawn(move || run(listener, &path, 5, Scene::GROUNDS, None, Some(tx)));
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
    let pit = mud(0., 26.).cell;
    let mut observed_pit = None;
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
        let pair = |f: &Frame| {
            [0, 1].map(|i| {
                f.guests
                    .iter()
                    .find(|g| g.owner == Some(i))
                    .map(|g| g.pose.at)
            })
        };
        if let [Some(a), Some(b)] = pair(&one) {
            first.get_or_insert((one.tick, [a, b]));
        }
        for (i, f) in [&one, &two].into_iter().enumerate() {
            kinds[i] += f.cells.len();
            views[i].retain(|&k, _| f.area.contains(crate::tile(k)));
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
                one.guests == two.guests
                    && one.dug == two.dug
                    && views[0]
                        .iter()
                        .all(|(k, p)| !two.area.contains(crate::tile(*k))
                            || views[1].get(k) == Some(p))
                    && views[1]
                        .iter()
                        .all(|(k, p)| !one.area.contains(crate::tile(*k))
                            || views[0].get(k) == Some(p)),
                "clients disagree at tick {}",
                one.tick
            );
            if one.area.contains(crate::tile(pit)) && two.area.contains(crate::tile(pit)) {
                observed_pit = views[0].get(&pit).copied();
            }
            together += 1;
            finish = Some((one.tick, pair(&one), one.dug));
        }
    }
    let (start_tick, initial) = first.context("no frames")?;
    let (tick, cars, dug) = finish.context("no shared frame")?;
    ensure!(
        together >= 2 && dug[..2] == [3, 3],
        "guests or digs did not advance"
    );
    let distance = std::array::from_fn::<_, 2, _>(|i| {
        cars[i].expect("both drivers").relative_to(initial[i])[2]
    });
    ensure!(
        distance.iter().all(|&z| z > 0.2),
        "pickups did not drive: {distance:?}"
    );
    let base = Domain::new_empty(Grounds);
    let depth = observed_pit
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
    ensure!(
        alone.guests.iter().all(|g| g.driver != Some(0)),
        "driver stayed behind"
    );
    b.exchange(Input {
        leave: true,
        ..Default::default()
    })?;
    let stopped = host
        .join()
        .expect("first host")?
        .context("no stopped view")?;
    // The trucks can coast beyond the original dig before parking. Read
    // the committed bands at the excavation even if the seat is far away.
    let saved_pit = {
        let disk = open(&file)?;
        let land = Pictures::open(&disk, disk.head()?)?;
        let local = land.receipt(mud(0., 26.));
        land.changes(None, local.area)?
            .into_iter()
            .find_map(|(k, p)| (k == pit).then_some(p).flatten())
            .context("excavation missing from saved bands")?
    };
    ensure!(
        saved_pit.apply(base.generated_cell(pit)).surface().height < -0.01,
        "saved hole filled in"
    );
    let (host, at, loaded) = start()?;
    ensure!(
        loaded.guests.iter().all(|c| c.driver.is_none()),
        "parked owners"
    );
    ensure!(
        loaded.guests == stopped.guests
            && loaded.cells == stopped.cells
            && loaded.tick == stopped.tick,
        "saved world differs from the stopped host"
    );
    let (parked, land, tick) = (loaded.guests, loaded.cells, loaded.tick);
    let mut back = Client::connect(at)?;
    let welcome = back.exchange(Input {
        seat: Some(0),
        ..Default::default()
    })?;
    ensure!(welcome.tick == tick && welcome.cells == land && welcome.dug == dug);
    for (car, was) in welcome.guests.iter().zip(&parked) {
        ensure!(
            car.pose.at == was.pose.at
                && car.pose.hubs.len() == was.pose.hubs.len()
                && car
                    .pose
                    .hubs
                    .iter()
                    .zip(&was.pose.hubs)
                    .all(|((a, q), (b, r))| {
                        a.relative_to(*b).into_iter().all(|d| d.abs() <= 0.000501)
                            && glam::DQuat::from_array(*q)
                                .abs_diff_eq(glam::DQuat::from_array(*r), 0.00005)
                    }),
            "parked vehicle moved"
        );
    }
    let nearby = welcome.area.contains(crate::tile(pit));
    let returned = welcome
        .cells
        .iter()
        .find(|(key, _)| *key == pit)
        .map(|(_, p)| *p);
    ensure!(
        returned == nearby.then_some(Some(saved_pit)),
        "wrong excavation for the parked seat's window"
    );
    println!("saved excavation verified, in first view {nearby}");
    println!(
        "rejoined tick {tick}: {} identical cells, sleep {:?}, {} B",
        land.len(),
        parked.iter().map(|p| p.pose.asleep).collect::<Vec<_>>(),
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
mod tests {
    use super::*;
    use crate::{Action, Kind};

    #[test]
    fn mixed_fleet_and_cut_pieces_keep_their_rows() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("fleet");
        let mut g = Game::open(&file, 5, Scene::GROUNDS)?;
        let kinds = [
            Kind::Pickup,
            Kind::Motorcycle,
            Kind::Buggy,
            Kind::Sixwheeler,
            Kind::Rally,
            Kind::Sedan,
            Kind::Person,
            Kind::Person,
        ];
        for (i, kind) in kinds.into_iter().enumerate() {
            let mut cmd = Input {
                craft: Some(kind),
                ..Default::default()
            };
            cmd.drive.throttle = 0.35;
            g.apply(i, cmd)?;
        }
        let rows = g.view(0, None)?.guests;
        assert_eq!(rows.len(), SEATS + 2);
        for (i, build) in oxel_vehicle::fleet::all().iter().enumerate() {
            assert_eq!(rows[i].kind.build().unwrap().name, build.name);
            assert_eq!(
                rows[i].pose.hubs.len(),
                oxel_vehicle::Vehicle::new(build.clone()).wheels.len()
            );
        }
        let grab = Input {
            action: Some(Action::Grab),
            ..Default::default()
        };
        g.apply(6, grab)?;
        let held = |g: &Game| {
            g.view(6, None)
                .unwrap()
                .guests
                .into_iter()
                .find(|r| r.driver == Some(6) && r.kind == Kind::Wood)
        };
        let board = held(&g).context("empty hands")?;
        for _ in 0..12 {
            g.step();
        }
        assert_ne!(held(&g).unwrap().pose.at, board.pose.at);
        g.apply(
            6,
            Input {
                action: Some(Action::Cut),
                ..Default::default()
            },
        )?;
        assert!(held(&g).is_none());
        for _ in 0..15 {
            g.step();
        }
        for i in 0..SEATS {
            g.leave(i);
        }
        g.save(true)?;
        let stopped = g.view(0, None)?.guests;
        let pieces: Vec<_> = stopped.iter().filter(|r| r.kind == Kind::Wood).collect();
        assert_eq!(pieces.len(), 3);
        assert_eq!(
            pieces.iter().map(|r| r.length).sum::<f64>(),
            2. * board.length
        );
        g.saves.finish()?;
        let mut back = Game::open(&file, 5, Scene::GROUNDS)?;
        assert_eq!(back.view(0, None)?.guests, stopped);
        back.apply(
            1,
            Input {
                craft: Some(Kind::Motorcycle),
                ..Default::default()
            },
        )?;
        assert_eq!(back.view(1, None)?.mine().unwrap().id, 1);
        back.step();
        back.saves.finish()?;
        Ok(())
    }
}

#[cfg(test)]
mod network_tests {
    use super::*;
    use crate::{Client, Player};
    use std::thread;

    #[test]
    fn live_batch_crosses_a_film_save_boundary() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("clocks");
        let mut game = Game::open(&file, 5, Scene::GROUNDS)?;
        game.tick = 298;
        game.save(true)?;
        game.saves.finish()?;
        let mut game = Game::open(&file, 5, Scene::GROUNDS)?;
        game.advance(3)?;
        assert_eq!(game.tick, 301);
        game.saves.finish()?;
        let restored = Game::open(&file, 5, Scene::GROUNDS)?;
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
        let host = thread::spawn(move || run(listener, &path, 5, Scene::GROUNDS, None, Some(tx)));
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
        assert_eq!(end.dug[..2], [0, 1]);
        Ok(())
    }
}

#[test]
fn coat_reaches_only_neighbours_once_and_washes_off() -> Result<()> {
    use crate::{Finish, Kind, Window};
    let mut world = Domain::new_empty(Grounds);
    let mut guests = Roster::new(Map::Grounds, &mut world);
    let dirt = Finish([[77; 32]; 8]);
    let mut input = Input {
        craft: Some(Kind::Pickup),
        finish: Some((Kind::Pickup, dirt)),
        ..Default::default()
    };
    input.drive.brake = true;
    let at = guests.apply(&mut world, 0, input)?;
    let mut frame = Frame {
        tick: 0,
        seat: 1,
        guests: guests.view(&world),
        dug: [0; SEATS],
        lag_ms: 0,
        cells: vec![],
        area: Window::new(at, [0; 32]),
    };
    let mut seen = Finishes::default();
    let mut distant = Finishes::default();
    frame.area = Window::new(at.translated([1e3, 0., 0.]), [0; 32]);
    distant.delta(&mut frame);
    assert_eq!(frame.guests[0].finish, None);
    frame.area = Window::new(at, [0; 32]);
    for expected in [Some(dirt), None] {
        frame.guests = guests.view(&world);
        seen.delta(&mut frame);
        assert_eq!(frame.guests[0].finish, expected);
        assert!(frame.guests[0].trim.unwrap().brake);
    }
    let mut cache = std::collections::BTreeMap::from([(frame.guests[0].id, dirt)]);
    frame.area = Window::new(at.translated([1e3, 0., 0.]), [0; 32]);
    frame.apply_finishes(&mut cache);
    assert_eq!(frame.guests[0].finish, None);
    frame.area = Window::new(at, [0; 32]);
    frame.apply_finishes(&mut cache);
    assert_eq!(frame.guests[0].finish, Some(dirt));
    frame.guests = guests.view(&world);
    distant.delta(&mut frame);
    assert_eq!(frame.guests[0].finish, Some(dirt));
    guests.apply(
        &mut world,
        0,
        Input {
            finish: Some((Kind::Pickup, Default::default())),
            ..input
        },
    )?;
    frame.guests = guests.view(&world);
    seen.delta(&mut frame);
    assert_eq!(frame.guests[0].finish, None);
    frame.tick = crate::FINISH_TICKS;
    frame.guests = guests.view(&world);
    seen.delta(&mut frame);
    assert_eq!(frame.guests[0].finish, Some(Default::default()));
    // An outstanding picture belongs to the craft being parked, even
    // when the same input also places its driver on foot.
    let dismount = Input {
        craft: Some(Kind::Person),
        ..input
    };
    guests.apply(&mut world, 0, dismount)?;
    guests.apply(&mut world, 0, dismount)?;
    let rows = guests.view(&world);
    assert_eq!(rows[0].finish, Some(dirt));
    assert!(
        rows.iter()
            .filter(|g| g.kind == Kind::Person)
            .all(|g| g.finish.is_none())
    );
    Ok(())
}
