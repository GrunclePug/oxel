//! Sound events: what the simulation asks to be heard each tick (SPEC 5.21).
//!
//! The simulation only emits them in its snapshot; the runner mixes them.
//! Nothing about audio is read back, and dumps don't include it.

use glam::DVec3;

/// A sound in the game's sound bank, by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SoundId(pub u32);

/// One sound to start this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundEvent {
    /// Which sound.
    pub sound: SoundId,
    /// Where it is in the realm; `None` for an unplaced sound (a loop of ambience or music).
    pub pos: Option<DVec3>,
    /// Linear gain, 0..=16.
    pub volume: f32,
    /// Playback speed, 1 for the sound's own pitch.
    pub pitch: f32,
}

impl SoundEvent {
    /// A sound at `pos` at full volume and its own pitch.
    pub fn at(sound: SoundId, pos: DVec3) -> Self {
        Self {
            sound,
            pos: Some(pos),
            volume: 1.0,
            pitch: 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_is_full_volume_and_pitch() {
        let e = SoundEvent::at(SoundId(3), DVec3::X);
        assert_eq!(
            (e.sound, e.pos, e.volume, e.pitch),
            (SoundId(3), Some(DVec3::X), 1.0, 1.0)
        );
    }
}
