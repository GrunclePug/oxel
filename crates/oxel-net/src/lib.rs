//! Messages shared by local and remote play. See docs/server.md.
//! Addresses and record bytes belong to the place store. No game, physics or device imports.

/// A held control sample. The server assigns the seat and the length of the step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drive {
    pub seq: u32,
    pub throttle: u8,
    pub steer: i8,
    pub brake: bool,
}

/// One 36-byte pose relative to the agreed local origin. Never transmit Rust padding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mover {
    pub id: u32,
    pub position_mm: [i32; 3],
    pub orientation: [i16; 4],
    pub velocity_cm_s: [i16; 3],
    pub angular_mrad_s: [i16; 3],
}

/// Each client has a separate acknowledgement, even on the same boat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub time_us: u64,
    pub applied: u32,
    pub mover: Mover,
}

/// The host binds a verified identity to a seat before accepting commands.
pub trait Identity {
    type Player;
    fn verify(&self, ticket: &[u8]) -> Option<Self::Player>;
}

/// A session scopes short mover IDs and cube handles to one world epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Drive(Drive),
    /// Last version installed, including zero for a missing baseline.
    Have {
        handle: u32,
        version: u64,
    },
    Leave,
}

/// A reliable introduction precedes use of a handle in this session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Update<'a, Address> {
    Welcome {
        protocol: u16,
        epoch: u64,
        seed: u64,
        generator: u32,
    },
    Place {
        handle: u32,
        address: Address,
    },
    /// Unmodified bytes from the store, including its version.
    Record(&'a [u8]),
    State(Snapshot),
    Gone(u32),
}

pub mod loopback;

impl Request {
    /// Little endian. The largest request is an acknowledgement.
    pub fn encode(self, buf: &mut [u8; 13]) -> &[u8] {
        match self {
            Self::Drive(d) => {
                buf[0] = 1;
                buf[1..5].copy_from_slice(&d.seq.to_le_bytes());
                buf[5..8].copy_from_slice(&[d.throttle, d.steer as u8, d.brake.into()]);
                &buf[..8]
            }
            Self::Have { handle, version } => {
                buf[0] = 2;
                buf[1..5].copy_from_slice(&handle.to_le_bytes());
                buf[5..].copy_from_slice(&version.to_le_bytes());
                buf
            }
            Self::Leave => {
                buf[0] = 3;
                &buf[..1]
            }
        }
    }

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        Some(match bytes {
            [1, a, b, c, d, throttle, steer, brake @ 0..=1] => Self::Drive(Drive {
                seq: u32::from_le_bytes([*a, *b, *c, *d]),
                throttle: *throttle,
                steer: *steer as i8,
                brake: *brake == 1,
            }),
            [2, a, b, c, d, rest @ ..] => Self::Have {
                handle: u32::from_le_bytes([*a, *b, *c, *d]),
                version: u64::from_le_bytes(rest.try_into().ok()?),
            },
            [3] => Self::Leave,
            _ => return None,
        })
    }
}

impl Snapshot {
    pub const SIZE: usize = 49;

    pub fn encode(self) -> [u8; Self::SIZE] {
        let mut buf = [0; Self::SIZE];
        let m = self.mover;
        buf[0] = 4;
        buf[1..9].copy_from_slice(&self.time_us.to_le_bytes());
        buf[9..13].copy_from_slice(&self.applied.to_le_bytes());
        buf[13..17].copy_from_slice(&m.id.to_le_bytes());
        for (dst, x) in buf[17..29]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(m.position_mm)
        {
            dst.copy_from_slice(&x.to_le_bytes());
        }
        let fields = m
            .orientation
            .into_iter()
            .chain(m.velocity_cm_s)
            .chain(m.angular_mrad_s);
        for (dst, x) in buf[29..].as_chunks_mut::<2>().0.iter_mut().zip(fields) {
            dst.copy_from_slice(&x.to_le_bytes());
        }
        buf
    }

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let [4, tail @ ..] = bytes else {
            return None;
        };
        if bytes.len() != Self::SIZE {
            return None;
        }
        let mut data = tail;
        fn take<const N: usize>(data: &mut &[u8]) -> [u8; N] {
            let (head, rest) = data.split_first_chunk().expect("fixed size snapshot");
            *data = rest;
            *head
        }
        Some(Self {
            time_us: u64::from_le_bytes(take(&mut data)),
            applied: u32::from_le_bytes(take(&mut data)),
            mover: Mover {
                id: u32::from_le_bytes(take(&mut data)),
                position_mm: std::array::from_fn(|_| i32::from_le_bytes(take(&mut data))),
                orientation: std::array::from_fn(|_| i16::from_le_bytes(take(&mut data))),
                velocity_cm_s: std::array::from_fn(|_| i16::from_le_bytes(take(&mut data))),
                angular_mrad_s: std::array::from_fn(|_| i16::from_le_bytes(take(&mut data))),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_have_exact_lengths_and_no_implicit_padding() {
        let drive = Request::Drive(Drive {
            seq: 0x12345678,
            throttle: 255,
            steer: -2,
            brake: true,
        });
        assert_eq!(
            drive.encode(&mut [0; 13]),
            &[1, 120, 86, 52, 18, 255, 254, 1]
        );
        for request in [
            drive,
            Request::Have {
                handle: 6,
                version: u64::MAX,
            },
            Request::Leave,
        ] {
            let mut buf = [0; 13];
            let bytes = request.encode(&mut buf);
            assert_eq!(Request::parse(bytes), Some(request));
            for n in 0..bytes.len() {
                assert_eq!(Request::parse(&bytes[..n]), None);
            }
            assert_eq!(Request::parse(&[bytes, &[0]].concat()), None);
        }
        assert_eq!(Request::parse(&[1, 0, 0, 0, 0, 0, 0, 2]), None);
    }

    #[test]
    fn motion_uses_49_bytes_including_clock_and_ack() {
        let state = Snapshot {
            time_us: 70_000_000_000,
            applied: 413,
            mover: Mover {
                id: 42,
                position_mm: [-4, 87, i32::MAX],
                orientation: [0, 0, 0, 32767],
                velocity_cm_s: [i16::MIN, 0, 19],
                angular_mrad_s: [2, 22, -99],
            },
        };
        let bytes = state.encode();
        assert_eq!(bytes.len(), 49);
        assert_eq!(Snapshot::parse(&bytes), Some(state));
        for n in 0..bytes.len() {
            assert_eq!(Snapshot::parse(&bytes[..n]), None);
        }
        assert_eq!(Snapshot::parse(&[4; 50]), None);
    }

    #[test]
    fn delivery_uses_simulation_time_and_counts_lost_bytes() -> std::io::Result<()> {
        use loopback::{Conditions, Link, MAX};
        let mut link = Link::new(Conditions {
            one_way_ms: 15,
            lose_every: std::num::NonZeroU32::new(2),
        })?;
        assert!(link.send(0, &[1; MAX + 1]).is_err());
        for n in 1..=3 {
            link.send(n, &[n as u8])?;
        }
        assert!(link.receive(15).is_none());
        assert_eq!(link.receive(16).unwrap().bytes(), &[1]);
        assert!(link.receive(17).is_none());
        assert_eq!(link.receive(18).unwrap().bytes(), &[3]);
        assert_eq!(link.traffic().lost, 1);
        assert_eq!(link.traffic().bytes, 3);
        Ok(())
    }
}

/// A bounded fetch from the currently authorised world. No client inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fetch<'a> {
    pub objects: &'a [[u8; 32]],
    pub levels: u8,
}

/// An ordered stream starts a batch with this header. Publish only when
/// every slice has arrived and the parent is the current visible root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Publication {
    pub version: u64,
    pub parent: [u8; 32],
    pub root: [u8; 32],
    pub slices: u32,
}

/// A seat may propose changes, never assign their committed version.
/// Each element names an authorised handle, quantity and a store diff.
#[derive(Clone, Copy, Debug)]
pub struct Proposal<'a, Diff> {
    pub action: u64,
    pub edits: &'a [(u32, u16, Diff)],
}
