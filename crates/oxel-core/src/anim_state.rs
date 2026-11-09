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
    /// Ticks from `fade_start` over which `current` fades in fully over
    /// `previous`; 0 switches at once.
    pub fade: u32,
    /// The tick `current`'s weight over `previous` is 0 on: `current.start`
    /// for a fresh switch, earlier when a fade was reversed (see
    /// [`AnimState::play`]).
    pub fade_start: Tick,
}

impl AnimState {
    /// A state playing `clip` alone.
    pub fn new(clip: Clip) -> Self {
        Self {
            current: clip,
            previous: None,
            fade: 0,
            fade_start: clip.start,
        }
    }

    /// Switches to `clip` on tick `clip.start`, fading from the current clip
    /// over `fade` ticks. A fade still in progress is cut short: its older
    /// clip drops out. The exception is a switch back to the anim the running
    /// fade comes from: the two clips swap, the returning clip keeps its own
    /// start (its phase) and takes `clip`'s speed, and the fade reverses from
    /// the weight it stands at, so the pose stays continuous.
    pub fn play(&mut self, clip: Clip, fade: u32) {
        let now = clip.start;
        let old = u64::from(self.fade);
        if let Some(previous) = self.previous
            && previous.anim == clip.anim
            && old > 0
            && fade > 0
            && now.0 < self.fade_start.0 + old
        {
            // Ticks of the running fade the returning clip still holds,
            // rescaled to the new fade length (rounded).
            let left = old - now.0.saturating_sub(self.fade_start.0);
            let shown = (left * u64::from(fade) + old / 2) / old;
            self.previous = Some(self.current);
            self.current = Clip {
                speed: clip.speed,
                ..previous
            };
            self.fade = fade;
            self.fade_start = Tick(now.0.saturating_sub(shown));
            return;
        }
        self.previous = Some(self.current);
        self.current = clip;
        self.fade = fade;
        self.fade_start = now;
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
                fade: 12,
                fade_start: Tick(40),
            }
        );
    }

    #[test]
    fn switching_back_mid_fade_reverses_it() {
        let run = Clip::new(AnimId(1), Tick(10));
        let mut state = AnimState::new(run);
        state.play(Clip::new(AnimId(0), Tick(100)), 8);
        state.play(Clip::new(AnimId(1), Tick(101)), 8);
        assert_eq!(state.current, run, "run keeps its start");
        assert_eq!(state.previous, Some(Clip::new(AnimId(0), Tick(100))));
        assert_eq!(state.fade, 8);
        // One tick into idle, run stands at 7/8: its fade began 7 ticks ago.
        assert_eq!(state.fade_start, Tick(94));
    }

    #[test]
    fn third_clip_mid_fade_drops_the_older_one() {
        let run = Clip::new(AnimId(1), Tick(10));
        let idle = Clip::new(AnimId(0), Tick(100));
        let walk = Clip::new(AnimId(2), Tick(103));
        let mut state = AnimState::new(run);
        state.play(idle, 8);
        state.play(walk, 8);
        assert_eq!(
            state,
            AnimState {
                current: walk,
                previous: Some(idle),
                fade: 8,
                fade_start: Tick(103),
            }
        );
    }

    #[test]
    fn switching_back_after_the_fade_restarts() {
        let mut state = AnimState::new(Clip::new(AnimId(1), Tick(10)));
        state.play(Clip::new(AnimId(0), Tick(100)), 8);
        let again = Clip::new(AnimId(1), Tick(108));
        state.play(again, 8);
        assert_eq!(state.current, again);
        assert_eq!(state.fade_start, Tick(108));
    }
}
