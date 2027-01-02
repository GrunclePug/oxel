//! Device input to input frames: the binding table and raw mouse counts.

use std::collections::BTreeMap;

use crate::input::{Action, InputFrame};
use serde::{Deserialize, Serialize};
pub use winit::event::MouseButton;
pub use winit::keyboard::KeyCode;

/// A physical input a game can bind to an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input {
    /// A key, by its position on the keyboard (layout-independent).
    Key(KeyCode),
    /// A mouse button.
    Mouse(MouseButton),
    /// One notch of the mouse wheel: `true` away from the player (up), `false`
    /// towards them. Each notch is a tap: the action is pressed for one tick.
    Wheel(bool),
}

const MAX_BINDINGS: usize = 64;

/// Replace the listed actions, keeping all other bindings in their original order.
pub fn rebound<A: Action>(
    current: &[(Input, A)],
    changes: &BTreeMap<A, Vec<Input>>,
) -> anyhow::Result<Vec<(Input, A)>> {
    let mut bindings: Vec<_> = current
        .iter()
        .copied()
        .filter(|(_, action)| !changes.contains_key(action))
        .collect();
    for (&action, inputs) in changes {
        anyhow::ensure!(A::ALL.contains(&action), "unknown action {action:?}");
        bindings.extend(inputs.iter().map(|&input| (input, action)));
    }
    anyhow::ensure!(
        bindings.len() <= MAX_BINDINGS,
        "at most {MAX_BINDINGS} bindings"
    );
    Ok(bindings)
}

/// The most screen commands queued at once; more are dropped.
const MAX_COMMANDS: usize = 64;

/// The most wheel notches waiting for a tick.
const MAX_NOTCHES: usize = 16;

/// Releases the pointer, then quits, unless a game screen claims it or the UI is open.
pub const RELEASE_KEY: KeyCode = KeyCode::Escape;

/// The most motion carried between ticks, in counts: far beyond any real mouse,
/// and inside `i32`.
const MAX_MOTION: f64 = 1e9;

/// Turns input events into one [`InputFrame`] per tick.
///
/// An input that goes down and up between two ticks still counts as held for
/// the next tick, so short taps are never lost. Mouse motion is summed and
/// split into whole counts, with the remainder carried to the next tick.
#[derive(Clone, Debug)]
pub struct InputState<A: Action> {
    bindings: Vec<(Input, A)>,
    // Bindings (by index) whose input is down now, and ones that went down since the last frame.
    down: u64,
    tapped: u64,
    previous: u64,
    look: [f64; 2],
    // One ordered stream. Opposite turns must not cancel within the same tick.
    notches: std::collections::VecDeque<bool>,
    // The wheel bindings held last tick, so the next notch waits a tick.
    previous_bindings: u64,
    // Screen commands not yet given a tick, oldest first.
    commands: std::collections::VecDeque<crate::input::Command>,
}

impl<A: Action> InputState<A> {
    /// An input state with nothing held.
    ///
    /// # Panics
    ///
    /// If there are more than 64 bindings.
    pub fn new(bindings: &[(Input, A)]) -> Self {
        assert!(bindings.len() <= MAX_BINDINGS, "at most 64 bindings");
        Self {
            bindings: bindings.to_vec(),
            down: 0,
            tapped: 0,
            previous: 0,
            look: [0.0; 2],
            notches: std::collections::VecDeque::new(),
            previous_bindings: 0,
            commands: std::collections::VecDeque::new(),
        }
    }

    /// Queues a screen command: each tick takes the oldest one.
    pub fn command(&mut self, command: crate::input::Command) {
        if self.commands.len() < MAX_COMMANDS {
            self.commands.push_back(command);
        }
    }

    /// The binding bits `input` holds.
    fn bound(&self, input: Input) -> u64 {
        self.bindings
            .iter()
            .enumerate()
            .filter(|(_, (bound, _))| *bound == input)
            .fold(0, |bits, (i, _)| bits | (1u64 << i))
    }

    /// Queues `count` wheel notches, away from the player when `up`. Each
    /// becomes one tick with the wheel's binding held, after a tick without it,
    /// so every notch is a separate press however fast the wheel spins.
    pub fn wheel(&mut self, up: bool, count: u32) {
        if self.bound(Input::Wheel(up)) != 0 {
            let room = MAX_NOTCHES - self.notches.len();
            self.notches
                .extend(std::iter::repeat_n(up, room.min(count as usize)));
        }
    }

    /// Records `input` going down or up. Unbound inputs are ignored.
    pub fn input(&mut self, input: Input, down: bool) {
        for (i, (bound, _)) in self.bindings.iter().enumerate() {
            if *bound != input {
                continue;
            }
            let bit = 1u64 << i;
            if down {
                self.down |= bit;
                self.tapped |= bit;
            } else {
                self.down &= !bit;
            }
        }
    }

    /// Adds raw pointer motion: right and down, in device counts.
    pub fn motion(&mut self, dx: f64, dy: f64) {
        if dx.is_finite() && dy.is_finite() {
            self.look[0] = (self.look[0] + dx).clamp(-MAX_MOTION, MAX_MOTION);
            self.look[1] = (self.look[1] + dy).clamp(-MAX_MOTION, MAX_MOTION);
        }
    }

    /// Lets go of everything, as when the pointer is released or focus is lost.
    /// Taps since the last frame still count for it.
    pub fn release_all(&mut self) {
        self.down = 0;
        self.look = [0.0; 2];
        self.notches.clear();
    }

    /// Discard even pending taps and commands when replacing the world.
    pub fn reset(&mut self) {
        self.release_all();
        self.tapped = 0;
        self.previous = 0;
        self.previous_bindings = 0;
        self.commands.clear();
    }

    /// Replaces the inputs of each listed action. An empty list unbinds it.
    /// Release old inputs while preserving the previous frame for replay edges.
    ///
    /// # Errors
    ///
    /// Fails without changing input for unknown actions or more than 64 bindings.
    pub fn rebind(&mut self, changes: &BTreeMap<A, Vec<Input>>) -> anyhow::Result<()> {
        self.bindings = rebound(&self.bindings, changes)?;
        self.release_all();
        self.tapped = 0;
        self.previous_bindings = 0;
        Ok(())
    }

    /// The input for the next tick.
    pub fn frame(&mut self) -> InputFrame<A> {
        let mut held = 0;
        let mut wheel = 0;
        if let Some(&up) = self.notches.front() {
            let bits = self.bound(Input::Wheel(up));
            if bits & self.previous_bindings == 0 {
                wheel = bits;
                self.notches.pop_front();
            }
        }
        self.previous_bindings = wheel;
        for (i, &(_, action)) in self.bindings.iter().enumerate() {
            if (self.down | self.tapped | wheel) & (1u64 << i) != 0 {
                // An index of 64 or more (which `check_actions` rejects) holds nothing.
                held |= 1u64.checked_shl(action.index()).unwrap_or(0);
            }
        }
        self.tapped = 0;
        let pressed = held & !self.previous;
        self.previous = held;
        let look = [whole(&mut self.look[0]), whole(&mut self.look[1])];
        InputFrame::new(held, pressed, look).with_command(self.commands.pop_front())
    }
}

/// Takes the whole counts out of `acc`, toward zero, leaving the fraction.
fn whole(acc: &mut f64) -> i32 {
    let n = acc.trunc().clamp(f64::from(i32::MIN), f64::from(i32::MAX));
    *acc -= n;
    // Clamped to i32's range and whole, so the cast is exact.
    n as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
    enum Act {
        Forward,
        Use,
    }

    impl Action for Act {
        const ALL: &'static [Self] = &[Act::Forward, Act::Use];
        fn index(self) -> u32 {
            match self {
                Act::Forward => 0,
                Act::Use => 3,
            }
        }
    }

    const BINDINGS: &[(Input, Act)] = &[
        (Input::Key(KeyCode::KeyW), Act::Forward),
        (Input::Key(KeyCode::ArrowUp), Act::Forward),
        (Input::Mouse(MouseButton::Left), Act::Use),
    ];

    #[test]
    fn mouse_motion_carries_its_remainder() {
        let mut s = InputState::new(BINDINGS);
        let mut looks = Vec::new();
        for _ in 0..5 {
            s.motion(0.4, -0.75);
            looks.push(s.frame().look);
        }
        // Running totals 0.4, 0.8, 1.2, 1.6, 2.0 and -0.75, -1.5, -2.25, -3.0, -3.75.
        assert_eq!(looks, [[0, 0], [0, -1], [1, -1], [0, -1], [1, 0]]);
        s.motion(f64::NAN, 1.0);
        s.motion(1e300, 0.0);
        assert_eq!(s.frame().look, [1_000_000_000, 0], "huge motion saturates");
        assert_eq!(s.frame().look, [0, 0], "and isn't carried");
    }
}
