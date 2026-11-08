//! Animation state (SPEC 5.15): which clips a character plays, not its pose.
//!
//! The simulation owns one [`AnimState`] per character and hands it to the
//! renderer in snapshots; the renderer samples it with `oxel-anim`. Nothing
//! here computes bones, so the simulation never depends on `oxel-anim`.

use oxel_asset::AnimId;
use serde::{Deserialize, Serialize};

use crate::sim::Tick;

/// One playing clip: an animation, the tick it started on and how fast it runs.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// The animation.
    pub anim: AnimId,
    /// The tick the clip's time 0 falls on.
    pub start: Tick,
    /// Clip ticks per simulation tick: 1 plays at its authored rate, 2 twice
    /// as fast, 0.5 half as fast.
    pub speed: f32,
}

impl Clip {
    /// A clip of `anim` starting at `start` at its authored rate.
    pub fn new(anim: AnimId, start: Tick) -> Self {
        Self {
            anim,
            start,
            speed: 1.0,
        }
    }
}

/// A character's animation state: the current clip, the one it is fading
/// from, and how long the fade lasts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimState {
    /// The clip playing now.
    pub current: Clip,
    /// The clip `current` replaced, still blended in while the fade lasts.
    pub previous: Option<Clip>,
    /// Ticks from `current.start` over which `current` fades in fully over
    /// `previous`; 0 switches at once.
    pub fade: u32,
}

impl AnimState {
    /// A state playing `clip` alone.
    pub fn new(clip: Clip) -> Self {
        Self {
            current: clip,
            previous: None,
            fade: 0,
        }
    }

    /// Switches to `clip`, fading from the current clip over `fade` ticks.
    /// A fade still in progress is cut short: its older clip drops out.
    pub fn play(&mut self, clip: Clip, fade: u32) {
        self.previous = Some(self.current);
        self.current = clip;
        self.fade = fade;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_moves_current_to_previous() {
        let walk = Clip::new(AnimId(0), Tick(10));
        let mut state = AnimState::new(walk);
        assert_eq!(state.previous, None);
        let run = Clip {
            anim: AnimId(1),
            start: Tick(40),
            speed: 2.0,
        };
        state.play(run, 12);
        assert_eq!(
            state,
            AnimState {
                current: run,
                previous: Some(walk),
                fade: 12
            }
        );
    }
}
