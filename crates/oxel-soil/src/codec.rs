//! Exact little-endian IEEE-754 binary codecs for persisted soil and snow state.
use std::io::{Error, ErrorKind, Result};

/// Encode a versioned fixed-size `f64` record with a 4-byte ASCII magic header.
pub(crate) fn encode<const N: usize>(magic: [u8; 4], version: u32, fields: [f64; N]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + 8 * N);
    out.extend_from_slice(&magic);
    out.extend_from_slice(&version.to_le_bytes());
    for value in fields {
        out.extend_from_slice(&value.to_bits().to_le_bytes());
    }
    out
}

/// Decode a versioned fixed-size `f64` record, rejecting wrong magic, version or length.
pub(crate) fn decode<const N: usize>(
    magic: [u8; 4],
    version: u32,
    bytes: &[u8],
) -> Result<[f64; N]> {
    let expected = 8 + 8 * N;
    if bytes.len() != expected {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("expected {expected} checkpoint bytes, got {}", bytes.len()),
        ));
    }
    if bytes[..4] != magic {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "checkpoint header magic mismatch",
        ));
    }
    let found = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if found != version {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("unsupported checkpoint version {found} (expected {version})"),
        ));
    }
    let mut fields = [0.; N];
    for (i, slot) in fields.iter_mut().enumerate() {
        let start = 8 + 8 * i;
        let raw = u64::from_le_bytes([
            bytes[start],
            bytes[start + 1],
            bytes[start + 2],
            bytes[start + 3],
            bytes[start + 4],
            bytes[start + 5],
            bytes[start + 6],
            bytes[start + 7],
        ]);
        *slot = f64::from_bits(raw);
    }
    Ok(fields)
}
