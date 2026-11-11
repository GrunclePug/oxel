//! 32-bit float stereo WAV files, for listening to headless runs.

use std::path::Path;

use crate::{AudioError, CHANNELS, SAMPLE_RATE};

/// `samples` (interleaved stereo at [`SAMPLE_RATE`]) as a WAV file's bytes.
///
/// # Errors
///
/// [`AudioError::BadParam`] when the data is over 4 GiB or holds a partial frame.
pub fn encode(samples: &[f32]) -> Result<Vec<u8>, AudioError> {
    if !samples.len().is_multiple_of(CHANNELS) {
        return Err(AudioError::BadParam("a partial stereo frame".into()));
    }
    let data = samples
        .len()
        .checked_mul(4)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n <= u32::MAX - 36)
        .ok_or_else(|| AudioError::BadParam("over 4 GiB of samples".into()))?;
    let channels: u16 = 2;
    let block: u16 = channels * 4;
    let mut out = Vec::with_capacity(44 + samples.len() * 4);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * u32::from(block)).to_le_bytes());
    out.extend_from_slice(&block.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    Ok(out)
}

/// Writes `samples` to `path` as a WAV file ([`encode`]).
///
/// # Errors
///
/// The errors of [`encode`] and the write's I/O errors.
pub fn write(path: &Path, samples: &[f32]) -> Result<(), AudioError> {
    std::fs::write(path, encode(samples)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_data() {
        let bytes = encode(&[0.5, -0.5]).unwrap();
        assert_eq!(bytes.len(), 52);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 44);
        assert_eq!(u16::from_le_bytes([bytes[20], bytes[21]]), 3);
        assert_eq!(
            u32::from_le_bytes(bytes[24..28].try_into().unwrap()),
            48_000
        );
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 8);
        assert_eq!(f32::from_le_bytes(bytes[48..52].try_into().unwrap()), -0.5);
        assert!(encode(&[0.0]).is_err());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        write(&path, &[0.0, 0.0]).unwrap();
        assert_eq!(std::fs::read(&path).unwrap().len(), 52);
    }
}
