//! The rig owns both ends of one authenticated connection. Every frame goes
//! through Quinn before a simulated delivery time is attached to it.
pub mod local;
use crate::net::Identity;
use crate::net::loopback::MAX;
use quinn::{ClientConfig, Connection, Endpoint, ServerConfig, TransportConfig};
use rustls::{RootCertStore, pki_types::PrivatePkcs8KeyDer};
use std::io::{self, Error, ErrorKind};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::{Builder, Runtime};
use tokio::time::timeout;

#[derive(Clone, Copy)]
pub enum Direction {
    ToHost,
    ToPlayer,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Latest,
    Ordered,
}

/// One bounded transfer across the two endpoints in the headless harness.
/// A real game drives the two halves independently outside the physics tick.
pub trait Transport {
    fn transfer(&self, way: Direction, delivery: Delivery, data: &[u8]) -> io::Result<Vec<u8>>;
}

pub struct Quinn {
    host: Connection,
    player: Connection,
    _endpoints: [Endpoint; 2],
    runtime: Runtime,
}

const LIMIT: Duration = Duration::from_secs(5);

fn settings() -> Arc<TransportConfig> {
    let mut config = TransportConfig::default();
    config
        .max_concurrent_bidi_streams(0_u8.into())
        .max_concurrent_uni_streams(8_u8.into())
        .stream_receive_window(4096_u32.into())
        .receive_window(65_536_u32.into())
        .datagram_receive_buffer_size(Some(65_536))
        .datagram_send_buffer_size(65_536);
    Arc::new(config)
}

async fn stream(
    tx: &Connection,
    rx: &Connection,
    data: &[u8],
    limit: usize,
) -> io::Result<Vec<u8>> {
    let mut send = tx.open_uni().await.map_err(Error::other)?;
    send.write_all(data).await.map_err(Error::other)?;
    send.finish().map_err(Error::other)?;
    rx.accept_uni()
        .await
        .map_err(Error::other)?
        .read_to_end(limit)
        .await
        .map_err(Error::other)
}

impl Quinn {
    pub fn connect<I: Identity>(issuer: &I, ticket: &[u8]) -> io::Result<(I::Player, Self)> {
        if ticket.is_empty() || ticket.len() > 128 {
            return Err(ErrorKind::InvalidInput.into());
        }
        let runtime = Builder::new_current_thread().enable_all().build()?;
        let (player, host, endpoints, id) = runtime.block_on(async {
            timeout(LIMIT, async {
                let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
                let identity = rcgen::generate_simple_self_signed(vec!["localhost".into()])
                    .map_err(Error::other)?;
                let cert = identity.cert.der().clone();
                let key = PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der());
                let mut roots = RootCertStore::empty();
                roots.add(cert.clone()).map_err(Error::other)?;
                let mut server =
                    ServerConfig::with_single_cert(vec![cert], key.into()).map_err(Error::other)?;
                server.transport_config(settings());
                let server = Endpoint::server(server, addr)?;
                let mut config =
                    ClientConfig::with_root_certificates(Arc::new(roots)).map_err(Error::other)?;
                config.transport_config(settings());
                let mut client = Endpoint::client(addr)?;
                client.set_default_client_config(config);
                let outgoing = client
                    .connect(server.local_addr()?, "localhost")
                    .map_err(Error::other)?;
                let incoming = server.accept().await.ok_or(ErrorKind::ConnectionAborted)?;
                let (player, host) =
                    tokio::try_join!(outgoing, incoming.accept().map_err(Error::other)?)
                        .map_err(Error::other)?;
                let ticket = stream(&player, &host, ticket, 128).await?;
                let id = issuer.verify(&ticket).ok_or(ErrorKind::PermissionDenied)?;
                Ok::<_, Error>((player, host, [client, server], id))
            })
            .await
            .map_err(|_| Error::from(ErrorKind::TimedOut))?
        })?;
        Ok((
            id,
            Self {
                host,
                player,
                _endpoints: endpoints,
                runtime,
            },
        ))
    }
}

impl Transport for Quinn {
    fn transfer(&self, way: Direction, delivery: Delivery, data: &[u8]) -> io::Result<Vec<u8>> {
        if data.is_empty() || data.len() > MAX {
            return Err(ErrorKind::InvalidInput.into());
        }
        let (tx, rx) = match way {
            Direction::ToHost => (&self.player, &self.host),
            Direction::ToPlayer => (&self.host, &self.player),
        };
        self.runtime.block_on(async {
            timeout(LIMIT, async {
                if delivery == Delivery::Ordered {
                    stream(tx, rx, data, MAX).await
                } else {
                    tx.send_datagram(data.to_vec().into())
                        .map_err(Error::other)?;
                    let msg = rx.read_datagram().await.map_err(Error::other)?;
                    Ok(msg.to_vec())
                }
            })
            .await
            .map_err(|_| Error::from(ErrorKind::TimedOut))?
        })
    }
}

/// Deterministic tickets for local scripted seats only. The game supplies
/// its identity provider before admitting players from outside the harness.
pub struct LocalIssuer(pub u8);

impl LocalIssuer {
    pub fn ticket(&self) -> [u8; 5] {
        [b'O', b'X', b'E', b'L', self.0]
    }
}

impl Identity for LocalIssuer {
    type Player = u8;
    fn verify(&self, ticket: &[u8]) -> Option<u8> {
        (ticket == self.ticket()).then_some(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admit_before_any_game_data() -> io::Result<()> {
        let issuer = LocalIssuer(3);
        assert!(
            matches!(Quinn::connect(&issuer, &LocalIssuer(1).ticket()), Err(e) if e.kind() == ErrorKind::PermissionDenied)
        );
        let (id, peer) = Quinn::connect(&issuer, &issuer.ticket())?;
        assert_eq!(id, 3);
        assert_eq!(
            peer.transfer(Direction::ToHost, Delivery::Latest, b"drive")?,
            b"drive"
        );
        assert_eq!(
            peer.transfer(Direction::ToPlayer, Delivery::Ordered, &[9; MAX])?,
            [9; MAX]
        );
        Ok(())
    }
}
