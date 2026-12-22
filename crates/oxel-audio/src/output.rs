//! Outputs for the mixer, including silent playback and in-memory capture.

use crate::mixer::Mixer;
use crate::{AudioError, CHANNELS, FRAMES_PER_TICK};

/// A sink for mixed 48 kHz interleaved stereo frames.
///
/// A device backend implements this by queueing the frames for its device;
/// the mixer never waits on it, and nothing it does reaches the simulation.
pub trait Output {
    /// A short name for logs.
    fn name(&self) -> &str;

    /// Takes the next block of frames.
    ///
    /// # Errors
    ///
    /// [`AudioError::Output`] when the device fails.
    fn submit(&mut self, frames: &[f32]) -> Result<(), AudioError>;
}

impl<T: Output + ?Sized> Output for Box<T> {
    fn name(&self) -> &str {
        (**self).name()
    }

    fn submit(&mut self, frames: &[f32]) -> Result<(), AudioError> {
        (**self).submit(frames)
    }
}

/// Keeps every frame in memory, for headless runs and tests.
#[derive(Clone, Debug, Default)]
pub struct MemoryOutput {
    /// Every frame submitted, interleaved left, right.
    pub samples: Vec<f32>,
}

impl Output for MemoryOutput {
    fn name(&self) -> &str {
        "memory"
    }

    fn submit(&mut self, frames: &[f32]) -> Result<(), AudioError> {
        self.samples.extend_from_slice(frames);
        Ok(())
    }
}

/// Drops every frame: play is silent. Says so once in the log.
#[derive(Clone, Debug, Default)]
pub struct NullOutput {
    logged: bool,
}

impl NullOutput {
    /// Whether it has logged that sound is off.
    pub fn logged(&self) -> bool {
        self.logged
    }
}

impl Output for NullOutput {
    fn name(&self) -> &str {
        "null"
    }

    fn submit(&mut self, _: &[f32]) -> Result<(), AudioError> {
        if !self.logged {
            self.logged = true;
            log::debug!("audio: silent output");
        }
        Ok(())
    }
}

/// A mixer feeding an output one tick of frames at a time.
pub struct Audio<O: Output> {
    /// The mixer.
    pub mixer: Mixer,
    /// The output.
    pub output: O,
    block: Vec<f32>,
}

impl<O: Output> Audio<O> {
    /// Feeds `output` from `mixer`.
    pub fn new(mixer: Mixer, output: O) -> Self {
        Self {
            mixer,
            output,
            block: vec![0.0; FRAMES_PER_TICK * CHANNELS],
        }
    }

    /// Renders one tick's [`FRAMES_PER_TICK`] frames and submits them.
    ///
    /// # Errors
    ///
    /// The output's error.
    pub fn tick(&mut self) -> Result<(), AudioError> {
        self.mixer.render(&mut self.block);
        self.output.submit(&self.block)
    }
}

#[cfg(test)]
mod tests {
    use glam::DVec3;

    use super::*;
    use crate::mixer::Play;
    use crate::sound::{Sound, SoundBank, SoundId};

    fn mixer() -> Mixer {
        let mut bank = SoundBank::default();
        bank.add(Sound::new(48_000, vec![0.5; 1000]).unwrap());
        let mut m = Mixer::new(bank);
        m.play(Play {
            pos: None,
            ..Play::at(SoundId(0), DVec3::ZERO)
        })
        .unwrap();
        m
    }

    #[test]
    fn memory_keeps_every_tick() {
        let mut a = Audio::new(mixer(), MemoryOutput::default());
        for _ in 0..3 {
            a.tick().unwrap();
        }
        let s = &a.output.samples;
        assert_eq!(s.len(), 3 * FRAMES_PER_TICK * CHANNELS);
        let h = 0.5 * core::f32::consts::FRAC_1_SQRT_2;
        // 1000 frames of sound, then silence.
        assert!(s[..2000].iter().all(|&x| x == h));
        assert!(s[2000..].iter().all(|&x| x == 0.0));
    }

    #[test]
    fn null_is_silent_and_logs_once() {
        let mut a = Audio::new(mixer(), NullOutput::default());
        assert!(!a.output.logged());
        a.tick().unwrap();
        assert!(a.output.logged());
        a.tick().unwrap();
        assert_eq!(a.output.name(), "null");
    }
}
