//! Audio for the Oxel engine.
//!
//! A pure-Rust mixer renders 48 kHz stereo `f32` frames from mono sounds:
//! positional sounds attenuated with distance and panned around a listener,
//! ambient loops and music, each on a bus with its own gain. The mixer is
//! driven from the simulation's sound events and never feeds anything back.
//! It renders the same bits on every run for the same calls, so headless runs
//! and tests check it exactly, and hands each block to an [`Output`]: memory
//! for tests and headless runs, or a device supplied by the client.

mod ambience;
#[cfg(feature = "device")]
pub mod device;
pub mod live;
pub mod mixer;
pub mod occlusion;
pub mod output;
mod recording;
pub use recording::Recording;
mod rustle;
pub mod sound;
pub mod spatial;
pub mod synth;
pub mod wav;
pub mod weather;

/// Copy calls, runoff and outdoor recordings before connecting a live scene.
pub fn prepare_recordings() {
    live::calls::prepare();
    ambience::prepare();
}

pub use mixer::{Bus, MAX_VOICES, Mixer, Play, STOP_FADE_FRAMES, VoiceId};
pub use output::{Audio, MemoryOutput, NullOutput, Output};
pub use sound::{Sound, SoundBank, SoundId};
pub use spatial::{Falloff, Listener, spatial_gains};
pub use synth::{Envelope, Layer, Source, Synth};

/// Output sample rate, frames per second.
pub const SAMPLE_RATE: u32 = 48_000;

/// Output channels: left and right, interleaved.
pub const CHANNELS: usize = 2;

/// Frames per simulation tick at 60 Hz: 48000 / 60.
pub const FRAMES_PER_TICK: usize = 800;

/// Audio errors.
#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    /// A sound with no samples, a zero or too high sample rate, or a sample that isn't finite.
    #[error("bad sound: {0}")]
    BadSound(String),
    /// A [`SoundId`] that isn't in the bank.
    #[error("unknown sound {0}")]
    UnknownSound(u32),
    /// Volume or pitch out of range or not finite.
    #[error("bad parameter: {0}")]
    BadParam(String),
    /// Every voice is busy with a loop, so a new sound can't steal one.
    #[error("all {0} voices are playing loops")]
    NoVoice(usize),
    /// A synth recipe that doesn't parse or doesn't make sense.
    #[error("synth: {0}")]
    Synth(String),
    /// An output device error.
    #[error("output: {0}")]
    Output(String),
    /// File I/O.
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// A 64-bit FNV-1a checksum over the samples' bits, little-endian: equal
/// buffers give equal sums, and any changed bit changes it.
pub fn checksum(samples: &[f32]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for s in samples {
        for b in s.to_bits().to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_sees_every_bit() {
        let a = [0.0f32, 1.0, -0.5];
        let mut b = a;
        b[2] = f32::from_bits(b[2].to_bits() ^ 1);
        assert_eq!(checksum(&a), checksum(&a));
        assert_ne!(checksum(&a), checksum(&b));
        // Pinned: the empty sum is FNV-1a's offset basis.
        assert_eq!(checksum(&[]), 0xcbf2_9ce4_8422_2325);
    }

    #[test]
    fn a_tick_is_whole_frames() {
        assert_eq!(FRAMES_PER_TICK * 60, usize::try_from(SAMPLE_RATE).unwrap());
    }
}
