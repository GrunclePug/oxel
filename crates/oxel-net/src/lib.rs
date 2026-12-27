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
