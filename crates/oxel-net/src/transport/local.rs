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
        let worker = thread::Builder::new()
            .name("local Quinn".into())
            .spawn(move || {
                let _ = runtime.block_on(end);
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
            let (mut incoming, count) = timeout(VIEW_LIMIT, async {
                let (mut out, mut incoming) = self.client.open_bi().await.map_err(Error::other)?;
                out.write_all(input).await.map_err(Error::other)?;
                out.finish().map_err(Error::other)?;
                let mut count = [0];
                incoming
                    .read_exact(&mut count)
                    .await
                    .map_err(Error::other)?;
                Ok::<_, Error>((incoming, usize::from(count[0])))
            })
            .await??;
            if count > MAX_PAGES {
                return Err(ErrorKind::InvalidData.into());
            }
            let mut buffer = Vec::new();
            let mut total = 1;
            for _ in 0..count {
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
            timeout(VIEW_LIMIT, incoming.read_to_end(0))
                .await?
                .map_err(Error::other)?;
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
