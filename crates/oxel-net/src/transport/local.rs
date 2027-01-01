//! A loopback-only Quinn request stream per game. One outstanding request
//! per connection bounds back pressure. A slow reader stalls only its stream.
use super::*;
use std::{net::SocketAddrV4, thread};
use tokio::sync::{mpsc, oneshot};

const INPUT: usize = 512;
const MAX_PAGE: usize = 8 << 20;
const MAX_PAGES: usize = 128;
// An offscreen film may wait for another renderer to start. Keep the
// shorter deadline for admission and input.
const VIEW_LIMIT: Duration = Duration::from_secs(60);
// Closing only asks for a last packet. Without a moment for it to leave, the
// other side waits until the connection has been idle for a minute.
const FAREWELL: Duration = Duration::from_millis(250);

fn local(address: SocketAddrV4) -> io::Result<SocketAddr> {
    if *address.ip() != Ipv4Addr::LOCALHOST {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok(address.into())
}

fn config() -> Arc<TransportConfig> {
    let mut t = TransportConfig::default();
    t.keep_alive_interval(Some(Duration::from_secs(2)))
        .max_idle_timeout(Some(quinn::VarInt::from_u32(60_000).into()))
        .max_concurrent_bidi_streams(1u8.into())
        .max_concurrent_uni_streams(0u8.into())
        .stream_receive_window(262_144u32.into())
        .receive_window(524_288u32.into())
        .send_window(524_288);
    Arc::new(t)
}

type Reply = Box<dyn ExactSizeIterator<Item = io::Result<Vec<u8>>> + Send>;

pub struct Call {
    pub peer: u64,
    pub input: Vec<u8>,
    reply: oneshot::Sender<Reply>,
}

impl Call {
    pub fn refuse(self) {
        self.pages(std::iter::empty());
    }
    /// Consume the immutable snapshot one page at a time on a worker.
    pub fn pages(self, pages: impl ExactSizeIterator<Item = io::Result<Vec<u8>>> + Send + 'static) {
        let _ = self.reply.send(Box::new(pages));
    }
}

pub enum Event {
    Request(Call),
    Gone(u64),
}

async fn serve(peer: u64, client: Connection, send: &mpsc::Sender<Event>) -> io::Result<()> {
    loop {
        let (mut out, mut incoming) = client.accept_bi().await.map_err(Error::other)?;
        let input = timeout(LIMIT, incoming.read_to_end(INPUT))
            .await?
            .map_err(Error::other)?;
        let (reply, rx) = oneshot::channel();
        send.send(Event::Request(Call { peer, input, reply }))
            .await
            .map_err(|_| ErrorKind::BrokenPipe)?;
        let mut pages = rx.await.map_err(|_| ErrorKind::ConnectionAborted)?;
        let n = pages.len();
        if n > MAX_PAGES {
            return Err(ErrorKind::InvalidInput.into());
        }
        timeout(VIEW_LIMIT, out.write_all(&[n as u8]))
            .await?
            .map_err(Error::other)?;
        for _ in 0..n {
            let (rest, page) = tokio::task::spawn_blocking(move || {
                let page = pages.next();
                (pages, page)
            })
            .await
            .map_err(Error::other)?;
            pages = rest;
            let bytes = page.ok_or(ErrorKind::UnexpectedEof)??;
            if bytes.is_empty() || bytes.len() > MAX_PAGE {
                return Err(ErrorKind::InvalidInput.into());
            }
            timeout(VIEW_LIMIT, async {
                out.write_all(&(bytes.len() as u32).to_le_bytes()).await?;
                out.write_all(&bytes).await
            })
            .await?
            .map_err(Error::other)?;
        }
        out.finish().map_err(Error::other)?;
    }
}

pub struct Listener {
    pub address: SocketAddrV4,
    pub certificate: Vec<u8>,
    pub events: mpsc::Receiver<Event>,
    stop: Option<oneshot::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Listener {
    pub fn bind(at: SocketAddrV4) -> io::Result<Self> {
        let at = local(at)?;
        let runtime = Builder::new_current_thread().enable_all().build()?;
        let identity =
            rcgen::generate_simple_self_signed(vec!["localhost".into()]).map_err(Error::other)?;
        let cert = identity.cert.der().clone();
        let certificate = cert.to_vec();
        let key = PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der());
        let mut cfg =
            ServerConfig::with_single_cert(vec![cert], key.into()).map_err(Error::other)?;
        cfg.transport_config(config());
        let endpoint = {
            let _enter = runtime.enter();
            Endpoint::server(cfg, at)?
        };
        let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, endpoint.local_addr()?.port());
        let (send, events) = mpsc::channel(16);
        let (stop, mut end) = oneshot::channel();
        let listen = async move {
            let mut peers = tokio::task::JoinSet::new();
            let mut id = 0;
            loop {
                tokio::select! {
                    _ = &mut end => break,
                    _ = peers.join_next(), if !peers.is_empty() => {}
                    Some(incoming) = endpoint.accept() => {
                        if peers.len() >= 8 || incoming.remote_address().ip() != Ipv4Addr::LOCALHOST {
                            incoming.refuse();
                            continue;
                        }
                        let send = send.clone();
                        id += 1;
                        peers.spawn(async move {
                            if let Ok(Ok(client)) = timeout(LIMIT, incoming.into_future()).await {
                                let _ = serve(id, client, &send).await;
                                let _ = send.send(Event::Gone(id)).await;
                            }
                        });
                    }
                }
            }
            endpoint.close(0u8.into(), b"world stopped");
            let _ = timeout(FAREWELL, endpoint.wait_idle()).await;
        };
        let worker = thread::Builder::new()
            .name("local players".into())
            .spawn(move || runtime.block_on(listen))?;
        Ok(Self {
            address,
            certificate,
            events,
            stop: Some(stop),
            worker: Some(worker),
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub struct Link {
    client: Connection,
    _endpoint: Endpoint,
    runtime: tokio::runtime::Handle,
    stop: Option<oneshot::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Link {
    pub fn connect(at: SocketAddrV4, cert: Vec<u8>) -> io::Result<Self> {
        let at = local(at)?;
        let runtime = Builder::new_current_thread().enable_all().build()?;
        let (client, endpoint) = runtime.block_on(async {
            let mut roots = RootCertStore::empty();
            roots.add(cert.into()).map_err(Error::other)?;
            let mut cfg =
                ClientConfig::with_root_certificates(Arc::new(roots)).map_err(Error::other)?;
            cfg.transport_config(config());
            let endpoint = Endpoint::client((Ipv4Addr::LOCALHOST, 0).into())?;
            let attempt = endpoint
                .connect_with(cfg, at, "localhost")
                .map_err(Error::other)?;
            let client = timeout(LIMIT, attempt).await?.map_err(Error::other)?;
            Ok::<_, Error>((client, endpoint))
        })?;
        // A caller between pictures may not enter exchange for seconds.
        // Keep servicing acknowledgements and timers throughout that gap.
        let handle = runtime.handle().clone();
        let (stop, end) = oneshot::channel();
        let leaves = endpoint.clone();
        let worker = thread::Builder::new()
            .name("local Quinn".into())
            .spawn(move || {
                runtime.block_on(async {
                    let _ = end.await;
                    let _ = timeout(FAREWELL, leaves.wait_idle()).await;
                });
            })?;
        Ok(Self {
            client,
            _endpoint: endpoint,
            runtime: handle,
            stop: Some(stop),
            worker: Some(worker),
        })
    }

    /// Interrupt a blocked exchange when a window closes.
    pub fn cancel(&self) -> impl Fn() + Send + Sync + use<> {
        let handle = self.client.clone();
        move || handle.close(0u8.into(), b"cancelled")
    }

    /// Read one reply to completion. The caller stages the pages until FIN.
    /// Count and length limits apply before allocating or decoding each page.
    pub fn exchange(
        &mut self,
        input: &[u8],
        mut receive: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<usize> {
        if input.len() > INPUT {
            return Err(ErrorKind::InvalidInput.into());
        }
        self.runtime.block_on(async {
            let (mut incoming, mut count) = timeout(VIEW_LIMIT, async {
                let (mut out, mut incoming) = self.client.open_bi().await.map_err(Error::other)?;
                out.write_all(input).await.map_err(Error::other)?;
                out.finish().map_err(Error::other)?;
                let mut count = [0];
                incoming
                    .read_exact(&mut count)
                    .await
                    .map_err(Error::other)?;
                Ok::<_, Error>((incoming, count))
            })
            .await??;
            let pages = usize::from(count[0]);
            if pages > MAX_PAGES {
                return Err(ErrorKind::InvalidData.into());
            }
            let mut buffer = Vec::new();
            let mut total = 1;
            for _ in 0..pages {
                let mut size = [0; 4];
                timeout(VIEW_LIMIT, incoming.read_exact(&mut size))
                    .await?
                    .map_err(Error::other)?;
                let len = u32::from_le_bytes(size) as usize;
                if !(1..=MAX_PAGE).contains(&len) {
                    return Err(ErrorKind::InvalidData.into());
                }
                buffer.resize(len, 0);
                timeout(VIEW_LIMIT, incoming.read_exact(&mut buffer))
                    .await?
                    .map_err(Error::other)?;
                receive(&buffer)?;
                total += 4 + len;
            }
            // In order like all before it, see the test below.
            let more = timeout(VIEW_LIMIT, incoming.read(&mut count)).await?;
            if more.map_err(Error::other)?.is_some() {
                return Err(ErrorKind::InvalidData.into());
            }
            Ok(total)
        })
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.client.close(0u8.into(), b"leaving");
        self.stop.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[test]
fn refuses_nonlocal_addresses_before_binding_or_dialling() {
    let other = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0);
    assert!(Listener::bind(other).is_err());
    assert!(Link::connect(other, vec![]).is_err());
}

/// Letting go of either end stopped its runtime before that had sent the farewell. The host kept
/// the seat, and the player waited, until the connection had been idle for a minute.
#[test]
fn both_ends_hear_at_once_that_the_other_left() -> io::Result<()> {
    let bind = || Listener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0));
    let soon = Duration::from_secs(2);
    let wait = Builder::new_current_thread().enable_all().build()?;
    for _ in 0..10 {
        let mut host = bind()?;
        let link = Link::connect(host.address, host.certificate.clone())?;
        drop(link);
        let heard = wait.block_on(async { timeout(soon, host.events.recv()).await });
        assert!(matches!(heard, Ok(Some(Event::Gone(_)))), "the host waits");
        let link = Link::connect(host.address, host.certificate.clone())?;
        drop(host);
        let heard = wait.block_on(async { timeout(soon, link.client.closed()).await });
        assert!(heard.is_ok(), "the player waits");
    }
    Ok(())
}

/// A datagram that comes late brings bytes that its repeat brought already. Quinn keeps the
/// second copy beyond the last read in order, and gives it out again to whoever reads to the end
/// without order. The exchange failed, and letting go of the stream panicked in a debug build.
#[test]
fn a_reply_that_arrives_twice_ends_once() -> io::Result<()> {
    use std::net::UdpSocket;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    /// Longer than the host waits before it repeats what nobody confirmed.
    const PAUSE: Duration = Duration::from_millis(120);
    /// A datagram with a page in it. Those that only confirm are smaller.
    const PAGE: usize = 400;
    let at = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);
    let mut listener = Listener::bind(at)?;
    let cert = listener.certificate.clone();
    let to_host = SocketAddr::V4(listener.address);
    let relay = UdpSocket::bind(at)?;
    let SocketAddr::V4(door) = relay.local_addr()? else {
        unreachable!()
    };
    relay.set_read_timeout(Some(Duration::from_millis(50)))?;
    let (holds, twice) = <(AtomicBool, AtomicU32)>::default();
    let host = move || {
        while let Some(Event::Request(call)) = listener.events.blocking_recv() {
            // The last page leaves in a datagram of its own.
            let pages = [0_u8, 1].map(|n| (n, PAUSE / 4 * u32::from(n)));
            call.pages(pages.into_iter().map(|(n, after)| {
                thread::sleep(after);
                Ok(vec![n; PAGE])
            }));
        }
    };
    let late = |done: &AtomicBool| {
        let mut data = vec![0; 65_535];
        let (mut peer, mut held) = (None, None::<Vec<u8>>);
        let mut n = 0_u32;
        while !done.load(Relaxed) {
            let Ok((len, from)) = relay.recv_from(&mut data) else {
                continue;
            };
            let sent = &data[..len];
            if from != to_host {
                peer = Some(from);
                let _ = relay.send_to(sent, to_host);
                continue;
            }
            let Some(player) = peer else { continue };
            let page = len >= PAGE && holds.load(Relaxed);
            n += u32::from(page);
            // Every second page waits until the host has repeated it.
            if page && n.is_multiple_of(2) && held.is_none() {
                held = Some(sent.to_vec());
                continue;
            }
            let _ = relay.send_to(sent, player);
            if page && let Some(old) = held.take() {
                let _ = relay.send_to(&old, player);
                twice.fetch_add(1, Relaxed);
            }
        }
    };
    let done = AtomicBool::new(false);
    thread::scope(|s| {
        let host = s.spawn(host);
        s.spawn(|| late(&done));
        let play = || -> io::Result<()> {
            let mut link = Link::connect(door, cert)?;
            holds.store(true, Relaxed);
            for _ in 0..8 {
                let mut got = Vec::new();
                link.exchange(b"?", |page| {
                    got.push(page.to_vec());
                    // Meanwhile both copies of the last page come in.
                    thread::sleep(PAUSE);
                    Ok(())
                })?;
                assert_eq!(got, [0, 1].map(|n| vec![n; PAGE]));
            }
            Ok(())
        };
        let played = play();
        // The relay still has to bring the host the farewell.
        host.join().expect("host");
        done.store(true, Relaxed);
        played
    })?;
    assert!(twice.load(Relaxed) > 2, "no page came twice");
    Ok(())
}
