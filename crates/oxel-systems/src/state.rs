//! Portable solver rows for a local save. Each owner chooses a four-byte
//! type and a revision. Change the revision when the fields or units change.
//! The surrounding world root also authenticates the row's address and bytes.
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
    let bytes = postcard::to_allocvec(&Row {
        kind,
        version,
        checksum: crc32fast::hash(&data).to_le_bytes(),
        data: &data,
    })
    .map_err(|_| invalid("cannot encode row"))?;
    if bytes.len() > LIMIT {
        return Err(invalid("state row exceeds 64 MiB"));
    }
    Ok(bytes)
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
    let row: Row<'_> = exact(bytes)?;
    if (row.kind, row.version) != (kind, version)
        || crc32fast::hash(row.data).to_le_bytes() != row.checksum
    {
        return Err(invalid("wrong state type, revision or checksum"));
    }
    exact(row.data)
}

#[test]
fn exact_even_for_negative_zero_and_nan_payloads() -> io::Result<()> {
    let bits = [(-0_f64).to_bits(), 0x7ff8_0000_0000_0042];
    let mut row = encode(*b"TEST", 1, &bits.map(f64::from_bits))?;
    let read = |b: &[u8]| decode::<[f64; 2]>(*b"TEST", 1, b);
    assert_eq!(read(&row)?.map(f64::to_bits), bits);
    assert!(decode::<[f64; 2]>(*b"TEST", 2, &row).is_err());
    assert!(decode::<[f64; 2]>(*b"PEST", 1, &row).is_err());
    assert!((0..row.len()).all(|n| read(&row[..n]).is_err()));
    row.push(0);
    assert!(read(&row).is_err());
    row.pop();
    *row.last_mut().expect("payload") ^= 1;
    assert!(read(&row).is_err());
    Ok(())
}
