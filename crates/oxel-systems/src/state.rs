//! Portable solver rows for a local save. Each owner chooses a four-byte
//! type and a revision. Change the revision when the fields or units change.
//! The surrounding world root also authenticates the row's address and bytes.
pub mod range;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, ErrorKind::InvalidData};

const LIMIT: usize = 64 << 20;

#[derive(Serialize, Deserialize)]
struct Row<'a> {
    kind: [u8; 4],
    version: u16,
    checksum: [u8; 4],
    data: &'a [u8],
}

pub fn invalid(why: &'static str) -> io::Error {
    io::Error::new(InvalidData, why)
}

pub fn encode(kind: [u8; 4], version: u16, value: &impl Serialize) -> io::Result<Vec<u8>> {
    let data = postcard::to_allocvec(value).map_err(|_| invalid("cannot encode state"))?;
    let bytes = envelope(kind, version, &data)?;
    if bytes.len() > LIMIT {
        return Err(invalid("state row exceeds 64 MiB"));
    }
    Ok(bytes)
}

/// Wrap a pre-encoded snapshot of many rows without a second length prefix.
/// The limit on a single actor in `encode` and `decode` still applies there.
pub fn envelope(kind: [u8; 4], version: u16, data: &[u8]) -> io::Result<Vec<u8>> {
    postcard::to_allocvec(&Row {
        kind,
        version,
        checksum: crc32fast::hash(data).to_le_bytes(),
        data,
    })
    .map_err(|_| invalid("cannot encode row"))
}

fn exact<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> io::Result<T> {
    match postcard::take_from_bytes(bytes) {
        Ok((value, [])) => Ok(value),
        _ => Err(invalid("malformed state or extra bytes")),
    }
}

pub fn decode<T: DeserializeOwned>(kind: [u8; 4], version: u16, bytes: &[u8]) -> io::Result<T> {
    if bytes.len() > LIMIT {
        return Err(invalid("state row exceeds 64 MiB"));
    }
    exact(payload(kind, version, bytes)?)
}

/// Borrow the checked bytes of a whole snapshot from its envelope.
/// The owner validates each row before replacing any live state.
pub fn payload(kind: [u8; 4], version: u16, bytes: &[u8]) -> io::Result<&[u8]> {
    let row: Row<'_> = exact(bytes)?;
    if (row.kind, row.version) != (kind, version)
        || crc32fast::hash(row.data).to_le_bytes() != row.checksum
    {
        return Err(invalid("wrong state type, revision or checksum"));
    }
    Ok(row.data)
}
