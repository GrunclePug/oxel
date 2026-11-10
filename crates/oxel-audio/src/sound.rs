//! Sounds: mono samples at a sample rate, and the bank that holds them.

use crate::AudioError;

/// Index of a sound in a [`SoundBank`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SoundId(pub u32);

/// Highest sample rate a sound may have.
pub const MAX_RATE: u32 = 192_000;

/// A mono sound: samples in -1..1 (louder is allowed) at `rate` frames per second.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    rate: u32,
    samples: Vec<f32>,
}

impl Sound {
    /// A sound from its samples.
    ///
    /// # Errors
    ///
    /// [`AudioError::BadSound`] for no samples, a rate of 0 or over [`MAX_RATE`],
    /// or a sample that isn't finite.
    pub fn new(rate: u32, samples: Vec<f32>) -> Result<Self, AudioError> {
        if samples.is_empty() {
            return Err(AudioError::BadSound("no samples".into()));
        }
        if rate == 0 || rate > MAX_RATE {
            return Err(AudioError::BadSound(format!(
                "sample rate {rate} is outside 1..={MAX_RATE}"
            )));
        }
        if let Some(i) = samples.iter().position(|s| !s.is_finite()) {
            return Err(AudioError::BadSound(format!("sample {i} isn't finite")));
        }
        Ok(Self { rate, samples })
    }

    /// Frames per second.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The samples.
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }
}

/// The sounds a mixer can play, indexed by [`SoundId`] in the order added.
#[derive(Clone, Debug, Default)]
pub struct SoundBank {
    sounds: Vec<Sound>,
}

impl SoundBank {
    /// Adds a sound and returns its id.
    ///
    /// # Panics
    ///
    /// If the bank already holds `u32::MAX` sounds.
    pub fn add(&mut self, sound: Sound) -> SoundId {
        let id = u32::try_from(self.sounds.len()).expect("a bank holds fewer than 2^32 sounds");
        self.sounds.push(sound);
        SoundId(id)
    }

    /// The sound with `id`, if the bank has it.
    pub fn get(&self, id: SoundId) -> Option<&Sound> {
        self.sounds.get(usize::try_from(id.0).ok()?)
    }

    /// How many sounds the bank holds.
    pub fn len(&self) -> usize {
        self.sounds.len()
    }

    /// Whether the bank is empty.
    pub fn is_empty(&self) -> bool {
        self.sounds.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_sounds() {
        let cases: &[(u32, Vec<f32>)] = &[
            (48_000, vec![]),
            (0, vec![0.0]),
            (MAX_RATE + 1, vec![0.0]),
            (48_000, vec![0.0, f32::NAN]),
            (48_000, vec![f32::INFINITY]),
        ];
        for (rate, samples) in cases {
            assert!(
                Sound::new(*rate, samples.clone()).is_err(),
                "{rate} {samples:?}"
            );
        }
        assert!(Sound::new(MAX_RATE, vec![2.0]).is_ok());
    }

    #[test]
    fn bank_ids_follow_order() {
        let mut bank = SoundBank::default();
        let a = bank.add(Sound::new(1, vec![1.0]).unwrap());
        let b = bank.add(Sound::new(2, vec![2.0]).unwrap());
        assert_eq!((a, b), (SoundId(0), SoundId(1)));
        assert_eq!(bank.get(b).unwrap().rate(), 2);
        assert!(bank.get(SoundId(2)).is_none());
    }
}
