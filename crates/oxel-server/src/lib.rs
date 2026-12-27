//! Shared by the standalone host, its two-process proof and the lab.
pub mod grounds;
#[cfg(test)]
mod portable;
use anyhow::{Result, ensure};
use oxel_ground::{GroundCell, Location, systems::state};
use oxel_net::transport::local::Link;
use oxel_vehicle::Controls;
use serde::{Deserialize, Serialize};
use std::{
    net::{Ipv4Addr, SocketAddrV4},
    path::PathBuf,
};

pub type Cell = ([i128; 2], GroundCell);

/// A local seat preference is honored only on admission. The connection,
/// never a subsequent packet, selects the truck that a player controls.
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
pub struct Input {
    pub seat: Option<u8>,
    pub drive: Controls,
    pub dig: Option<[f64; 2]>,
    pub leave: bool,
}

impl Input {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let input: Self = state::decode(*b"PLAY", 1, bytes)?;
        ensure!(
            input.seat.is_none_or(|s| s < 2)
                && [input.drive.steer, input.drive.throttle]
                    .into_iter()
                    .all(|x| (-1.0..=1.0).contains(&x))
                && input.dig.is_none_or(|at| at.iter().all(|x| x.is_finite())),
            "invalid controls"
        );
        Ok(input)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Pickup {
    pub at: Location,
    pub turn: [f64; 4],
    pub velocity: [f64; 3],
    pub hubs: [(Location, [f64; 4]); 4],
    pub occupied: bool,
    pub asleep: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Frame {
    pub tick: u64,
    pub seat: u8,
    pub cars: [Pickup; 2],
    pub walkers: [Location; 2],
    pub dug: [u32; 2],
    pub lag_ms: u32,
    pub cells: Vec<Cell>,
}

impl Frame {
    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(state::encode(*b"VIEW", 1, self)?)
    }
}

/// A short-lived public DER certificate shared only between processes on
/// this computer. The private key never leaves the server endpoint.
pub fn certificate(at: SocketAddrV4) -> PathBuf {
    std::env::temp_dir().join(format!("oxel-loopback-{}.der", at.port()))
}

pub struct Client {
    link: Link,
    pub received: usize,
}

impl Client {
    pub fn connect(at: SocketAddrV4) -> Result<Self> {
        ensure!(
            *at.ip() == Ipv4Addr::LOCALHOST && at.port() != 0,
            "expected 127.0.0.1:<port>"
        );
        let cert = std::fs::read(certificate(at))?;
        ensure!(cert.len() <= 4096, "bad local certificate");
        Ok(Self {
            link: Link::connect(at, cert)?,
            received: 0,
        })
    }

    pub fn exchange(&mut self, input: Input) -> Result<Frame> {
        let bytes = self.link.exchange(&state::encode(*b"PLAY", 1, &input)?)?;
        self.received += bytes.len();
        ensure!(!bytes.is_empty(), "host refused seat or input");
        let frame: Frame = state::decode(*b"VIEW", 1, &bytes)?;
        ensure!(frame.seat < 2, "bad seat");
        Ok(frame)
    }
}

#[test]
fn only_finite_controls_and_local_seats() {
    let mut input = Input::default();
    let valid = |p: &Input| Input::parse(&state::encode(*b"PLAY", 1, p).unwrap()).is_ok();
    assert!(valid(&input));
    input.seat = Some(2);
    assert!(!valid(&input));
    input.seat = Some(1);
    input.drive.throttle = -1.1;
    assert!(!valid(&input));
    input.drive.throttle = 1.;
    input.dig = Some([f64::NAN, 0.]);
    assert!(!valid(&input));
    input.dig = Some([0., -100.]);
    assert!(valid(&input));
}
