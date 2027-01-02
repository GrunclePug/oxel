//! Interactive play never waits for a picture. The mailbox replaces poses
//! and folds the intervening edits, even if shader compilation takes seconds.
use super::*;
use anyhow::Result;
use std::net::SocketAddrV4;
use std::{
    collections::{BTreeMap, BTreeSet},
    hash::{BuildHasher, RandomState},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
#[cfg(test)]
use {anyhow::ensure, oxel_ground::Location, std::net::Ipv4Addr};

const SILENCE: Duration = Duration::from_millis(500);
const RETRY: Duration = Duration::from_millis(250);

struct Mail {
    cancel: Box<dyn Fn() + Send + Sync>,
    input: Input,
    sampled: Instant,
    arrival: Option<Instant>,
    latest: Option<Frame>,
    edits: BTreeMap<Key, Option<Surface>>,
    reset: bool,
    delivered: BTreeSet<Key>,
    centre: Key,
}

#[expect(
    clippy::disallowed_methods,
    reason = "Timestamp completed network turns independently of simulation time."
)]
impl Mail {
    fn controls(&mut self) -> Input {
        let mut next = self.input;
        self.input.dig = None;
        self.input.action = None;
        self.input.jump = false;
        if self.sampled.elapsed() > SILENCE {
            next = Input {
                seat: next.seat,
                session: next.session,
                map: next.map,
                craft: next.craft,
                finish: next.finish,
                leave: next.leave,
                ..Default::default()
            };
            next.drive.brake = true;
        }
        next
    }
    fn install(&mut self, mut frame: Frame, reset: bool) {
        if reset {
            self.edits.clear();
            self.delivered.clear();
            self.reset = true;
        }
        // A renderer may miss the whole trip out of a tile and back.
        // Evict even edits already drawn. Re-entry sends positive rows
        // only, so a missing row must restore the generator.
        if self.centre != frame.area.centre {
            self.centre = frame.area.centre;
            self.edits
                .retain(|&k, _| frame.area.contains(tile(k)) || self.delivered.contains(&k));
            for &key in &self.delivered {
                if !frame.area.contains(tile(key)) {
                    self.edits.insert(key, None);
                }
            }
        }
        self.edits.extend(frame.cells.drain(..));
        self.latest = Some(frame);
        self.arrival = Some(Instant::now());
    }
}

pub struct Player {
    mail: Arc<Mutex<Mail>>,
    ended: std::sync::mpsc::Receiver<()>,
    worker: Option<thread::JoinHandle<()>>,
}

#[expect(
    clippy::disallowed_methods,
    reason = "Detect stale player input and stalled network delivery in real time."
)]
impl Player {
    pub fn connect(at: SocketAddrV4, first: Input) -> Result<(Self, Frame)> {
        Self::with_address(at, first, move || Ok(at))
    }
    pub fn with_address(
        at: SocketAddrV4,
        mut first: Input,
        resolve: impl Fn() -> Result<SocketAddrV4> + Send + 'static,
    ) -> Result<(Self, Frame)> {
        let mut client = Client::connect(at)?;
        // Local, connection-scoped reservation. Keep the server-assigned
        // seat across a redial, never fall back to somebody else's.
        first.session = RandomState::new().hash_one(());
        let view = client.exchange(first)?;
        first.seat = Some(view.seat);
        first.dig = None;
        first.action = None;
        first.jump = false;
        let mail = Arc::new(Mutex::new(Mail {
            cancel: Box::new(client.link.cancel()),
            input: first,
            sampled: Instant::now(),
            arrival: Some(Instant::now()),
            latest: None,
            edits: BTreeMap::new(),
            delivered: view
                .cells
                .iter()
                .filter_map(|(k, v)| v.map(|_| *k))
                .collect(),
            centre: view.area.centre,
            reset: false,
        }));
        let shared = mail.clone();
        let (end, ended) = std::sync::mpsc::channel::<()>();
        let worker = thread::Builder::new()
            .name("world updates".into())
            .spawn(move || {
                let _end = end;
                let mut total = 0;
                let mut reset = false;
                loop {
                    let next = shared.lock().expect("player input").controls();
                    if next.leave {
                        let _ = client.exchange(next);
                        break;
                    }
                    match client.exchange(next) {
                        Ok(view) => {
                            shared.lock().expect("snapshot").install(view, reset);
                            reset = false;
                        }
                        Err(err) => {
                            if shared.lock().expect("connection").input.leave {
                                return;
                            }
                            eprintln!("Connection lost. Rejoining seat {:?}: {err}", first.seat);
                            shared.lock().expect("connection").arrival = None;
                            total += client.received;
                            drop(client);
                            loop {
                                thread::park_timeout(RETRY);
                                if shared.lock().expect("player input").input.leave {
                                    return;
                                }
                                if let Ok(back) = resolve().and_then(Client::connect) {
                                    let mut m = shared.lock().expect("new connection");
                                    if m.input.leave {
                                        return;
                                    }
                                    m.cancel = Box::new(back.link.cancel());
                                    client = back;
                                    break;
                                }
                            }
                            reset = true;
                        }
                    }
                }
                eprintln!("Grounds received {} bytes", total + client.received);
            })?;
        Ok((
            Self {
                mail,
                ended,
                worker: Some(worker),
            },
            view,
        ))
    }

    pub fn sample(&self, input: Input) -> Option<(Frame, bool)> {
        let mut mail = self.mail.lock().expect("player input");
        let action = input.action.or(mail.input.action);
        let dig = input.dig.or(mail.input.dig);
        let jump = input.jump || mail.input.jump;
        mail.input = Input {
            action,
            dig,
            jump,
            session: mail.input.session,
            seat: mail.input.seat,
            ..input
        };
        mail.sampled = Instant::now();
        let mut frame = mail.latest.take()?;
        let cells = std::mem::take(&mut mail.edits);
        for (&key, value) in &cells {
            if value.is_some() {
                mail.delivered.insert(key);
            } else {
                mail.delivered.remove(&key);
            }
        }
        let reset = std::mem::take(&mut mail.reset);
        drop(mail);
        frame.cells = cells.into_iter().collect();
        Some((frame, reset))
    }

    pub fn connected(&self) -> bool {
        self.mail
            .lock()
            .expect("connection")
            .arrival
            .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.mail.lock().expect("player input").input.leave = true;
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            // Allow for an in-flight update and the leave itself, including
            // a checkpoint boundary. Never wait for a full network timeout.
            let grace = if self.connected() {
                Duration::from_secs(1)
            } else {
                RETRY
            };
            if matches!(
                self.ended.recv_timeout(grace),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                (self.mail.lock().expect("connection").cancel)();
            } else {
                let _ = worker.join();
            }
        }
    }
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "Exercise the timed reconnect after a real lost QUIC exchange."
)]
fn redial_keeps_the_assigned_seat_and_drops_the_stale_view() -> Result<()> {
    use crate::net::transport::local::{Event, Listener};
    let mut server = Listener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))?;
    let at = server.address;
    let mut file = tempfile::NamedTempFile::new_in(std::env::temp_dir())?;
    std::io::Write::write_all(&mut file, &server.certificate)?;
    file.into_temp_path().persist(certificate(at))?;
    let run = thread::spawn(move || -> Result<()> {
        let mut index = 0;
        let mut session = None;
        while let Some(event) = server.events.blocking_recv() {
            let Event::Request(call) = event else {
                continue;
            };
            let next = Input::parse(&call.input)?;
            assert_eq!(next.session, *session.get_or_insert(next.session));
            assert_eq!(next.dig.is_some(), index == 0);
            if index != 0 {
                assert_eq!(next.seat, Some(1));
            }
            if index == 1 {
                call.refuse();
                index += 1;
                continue;
            }
            if next.leave {
                call.refuse();
                break;
            }
            let pos = Location::ZERO;
            call.pages(
                Frame {
                    seat: 1,
                    tick: index,
                    area: Window::new(pos, [0; 32]),
                    dug: [0; SEATS],
                    guests: vec![],
                    cells: vec![],
                    prints: None,
                    lag_ms: 0,
                    says: None,
                }
                .pages(),
            );
            index += 1;
        }
        Ok(())
    });
    let (player, _) = Player::connect(
        at,
        Input {
            dig: Some([1., 2.]),
            ..Input::default()
        },
    )?;
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some((view, reset)) = player.sample(Input::default()) {
            assert!(reset && view.seat == 1 && view.tick >= 2);
            break;
        }
        ensure!(Instant::now() < end, "reconnect timed out");
        thread::sleep(Duration::from_millis(10));
    }
    drop(player);
    run.join().expect("server")?;
    std::fs::remove_file(certificate(at))?;
    Ok(())
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "Initialise the paused worker's clock without opening a connection."
)]
fn leaving_and_returning_between_pictures_retires_drawn_cells() {
    let key = [0, 0];
    let mut mail = Mail {
        cancel: Box::new(|| {}),
        input: Input::default(),
        sampled: Instant::now(),
        arrival: None,
        latest: None,
        edits: BTreeMap::new(),
        reset: false,
        delivered: BTreeSet::from([key]),
        centre: key,
    };
    let frame = |x| {
        let at = Location::at_cell(x, 0);
        Frame {
            tick: 0,
            seat: 0,
            guests: vec![],
            dug: [0; SEATS],
            prints: None,
            lag_ms: 0,
            says: None,
            cells: vec![],
            area: Window::new(at, [0; 32]),
        }
    };
    mail.input.drive.steer = 1.;
    mail.input.run = crate::Run::Distance;
    mail.input.crew.row = [true; 2];
    mail.input.lift = 1;
    mail.input.action = Some(Action::Grab);
    mail.sampled -= SILENCE;
    let stopped = mail.controls();
    assert!(
        stopped.drive.brake
            && stopped.run == crate::Run::Walk
            && stopped.drive.steer == 0.
            && stopped.action.is_none()
            && stopped.lift == 0
            && stopped.crew.row == [false; 2]
    );
    mail.install(frame(400), false);
    mail.install(frame(0), false);
    assert_eq!(mail.edits.get(&key), Some(&None));
}
