//! Impair QUIC datagrams below the reliable game stream.
use anyhow::Result;
use oxel_server::{Frame, Input, Player, certificate};
use std::{
    io::{ErrorKind, Write},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const LOSS: u8 = 1;
const REORDER: u8 = 2;
const DELAY: Duration = Duration::from_millis(20);
/// A player who leaves says so once. Without that packet the host keeps
/// the seat for its whole idle timeout, longer than the test waits.
const FAREWELL: Duration = Duration::from_millis(500);

pub struct Relay {
    events: Arc<AtomicU8>,
    stop: mpsc::Sender<()>,
    worker: Option<thread::JoinHandle<std::io::Result<()>>>,
}

impl Relay {
    pub fn impaired(&self) -> bool {
        self.events.load(Ordering::Relaxed) == (LOSS | REORDER)
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "Release late datagrams by elapsed time independent of the game clock"
    )]
    pub fn join(host: SocketAddrV4, input: Input) -> Result<(Self, Player, Frame)> {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        let SocketAddr::V4(at) = socket.local_addr()? else {
            unreachable!()
        };
        socket.set_read_timeout(Some(DELAY))?;
        let mut cert = tempfile::NamedTempFile::new_in(std::env::temp_dir())?;
        cert.write_all(&std::fs::read(certificate(host))?)?;
        cert.into_temp_path().persist_noclobber(certificate(at))?;
        let (stop, rx) = mpsc::channel();
        let events = Arc::new(AtomicU8::new(0));
        let flag = events.clone();
        let worker = thread::spawn(move || {
            let mut peer = None;
            let mut data = vec![0; 65535];
            let mut n = 0usize;
            let mut late: Option<(Instant, SocketAddr, Vec<u8>)> = None;
            let mut reordered = 0;
            let mut delayed = 0;
            let mut heard = Instant::now();
            let mut leaving = false;
            loop {
                leaving |= rx.try_recv() != Err(mpsc::TryRecvError::Empty);
                if leaving && heard.elapsed() >= FAREWELL {
                    break;
                }
                if late
                    .as_ref()
                    .is_some_and(|(sent, _, _)| sent.elapsed() >= DELAY)
                {
                    let (_, to, bytes) = late.take().expect("held datagram");
                    socket.send_to(&bytes, to)?;
                }
                let (len, from) = match socket.recv_from(&mut data) {
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                        continue;
                    }
                    r => r?,
                };
                let to = if from == SocketAddr::V4(host) {
                    let Some(client) = peer else { continue };
                    client
                } else if from.ip() == Ipv4Addr::LOCALHOST && *peer.get_or_insert(from) == from {
                    SocketAddr::V4(host)
                } else {
                    continue;
                };
                n += 1;
                heard = Instant::now();
                if leaving {
                    socket.send_to(&data[..len], to)?;
                    continue;
                }
                if n.is_multiple_of(43) {
                    flag.fetch_or(LOSS, Ordering::Relaxed);
                    continue;
                }
                if n.is_multiple_of(13) && late.is_none() {
                    late = Some((Instant::now(), to, data[..len].to_vec()));
                    delayed += 1;
                    continue;
                }
                socket.send_to(&data[..len], to)?;
                if late.as_ref().is_some_and(|(_, dest, _)| *dest == to) {
                    let (_, _, bytes) = late.take().expect("held datagram");
                    socket.send_to(&bytes, to)?;
                    reordered += 1;
                    flag.fetch_or(REORDER, Ordering::Relaxed);
                }
            }
            eprintln!(
                "{n} packets, {} lost, {delayed} held, {reordered} overtaken",
                n / 43
            );
            Ok(())
        });
        let relay = Self {
            events,
            stop,
            worker: Some(worker),
        };
        let joined = Player::connect(at, input);
        std::fs::remove_file(certificate(at))?;
        let (player, frame) = joined?;
        Ok((relay, player, frame))
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            worker.join().expect("relay").expect("loopback packet");
        }
    }
}
