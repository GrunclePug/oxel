//! Per-tick input frames, and the text format for input scripts and recordings.

use std::fmt;
use std::marker::PhantomData;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// A game's input actions, usually a fieldless enum.
///
/// Each action has a fixed index below 64, which is its bit in [`InputFrame`].
/// Indices must be unique, and `ALL` must list every action.
/// Actions appear by name in input scripts, through serde.
pub trait Action: Copy + Ord + fmt::Debug + Serialize + DeserializeOwned + 'static {
    /// Every action, in index order.
    const ALL: &'static [Self];

    /// The action's bit index, below 64.
    fn index(self) -> u32;
}

/// The longest script accepted: 24 hours at 60 Hz.
pub const MAX_TICKS: u64 = 24 * 60 * 60 * 60;

/// The complete input for one simulation tick, for a game whose actions are `A`.
///
/// Invariant: `pressed == held & !previous_held`, so a key that goes down and up
/// within one tick counts as held for that tick. Producers (scripts and the
/// windowed recorder) keep it, and recordings rely on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputFrame<A> {
    /// Actions held during this tick, one bit per [`Action::index`].
    pub held: u64,
    /// Actions held this tick but not the previous one.
    pub pressed: u64,
    /// Look delta in mouse counts: (right, down).
    pub look: [i32; 2],
    /// What the player did in a game screen this tick, if anything.
    pub command: Option<Command>,
    actions: PhantomData<fn() -> A>,
}

/// Something the player did with the mouse in a game screen, such as moving
/// a stack from one slot to another. The game gives `kind`, `a` and `b` their
/// meaning. It goes through the input like a key, so it records and replays
/// exactly; a tick carries at most one, and the runner queues the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    /// Which command, in the game's numbering.
    pub kind: u32,
    /// Its first argument.
    pub a: u32,
    /// Its second argument.
    pub b: u32,
}

impl<A> Default for InputFrame<A> {
    fn default() -> Self {
        Self {
            held: 0,
            pressed: 0,
            look: [0, 0],
            command: None,
            actions: PhantomData,
        }
    }
}

impl<A: Action> InputFrame<A> {
    /// A frame with these bits.
    pub fn new(held: u64, pressed: u64, look: [i32; 2]) -> Self {
        Self {
            held,
            pressed,
            look,
            command: None,
            actions: PhantomData,
        }
    }

    /// This frame carrying `command`.
    #[must_use]
    pub fn with_command(mut self, command: Option<Command>) -> Self {
        self.command = command;
        self
    }

    /// Whether `action` is held this tick.
    pub fn held(&self, action: A) -> bool {
        self.held & bit(action) != 0
    }

    /// Whether `action` went down this tick.
    pub fn pressed(&self, action: A) -> bool {
        self.pressed & bit(action) != 0
    }
}

fn bit<A: Action>(action: A) -> u64 {
    1u64.checked_shl(action.index())
        .expect("Action::index is below 64")
}

/// Errors from reading or compiling an input script.
#[derive(Debug, thiserror::Error)]
pub enum InputError {
    /// The text isn't a valid script.
    #[error("{0}")]
    Parse(#[from] ron::error::SpannedError),
    /// A segment's tick range is empty or outside the script.
    #[error(
        "segment {index}: ticks {from}..={to} must be ordered and below the script's {ticks} ticks"
    )]
    Range {
        /// Segment position in the list.
        index: usize,
        /// First tick.
        from: u64,
        /// Last tick.
        to: u64,
        /// Script length.
        ticks: u64,
    },
    /// An action's index is 64 or more, or shared with another action.
    #[error("action {0} has index {1}; indices must be unique and below 64")]
    ActionIndex(String, u32),
    /// The script is longer than [`MAX_TICKS`].
    #[error("script length {0} ticks is over the limit of {MAX_TICKS}")]
    Length(u64),
}

/// One run of ticks with the same input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Segment<A> {
    /// First tick, inclusive.
    pub from: u64,
    /// Last tick, inclusive.
    pub to: u64,
    /// Actions held for every tick of the segment.
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    pub hold: Vec<A>,
    /// Actions held for the segment's first tick only.
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    pub press: Vec<A>,
    /// Look delta per tick, in mouse counts.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub look: (i32, i32),
    /// A game-screen command on the segment's first tick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Command>,
}

fn is_zero(look: &(i32, i32)) -> bool {
    *look == (0, 0)
}

/// An input script or recording: a seed, a length, and segments of input.
///
/// Overlapping segments combine: held actions are merged and look deltas add.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputScript<A> {
    /// Optional scene identity; older scripts are accepted in any scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    /// Simulation seed the script was written or recorded with.
    pub seed: u64,
    /// Number of ticks.
    pub ticks: u64,
    /// Input segments.
    pub segments: Vec<Segment<A>>,
}

impl<A: Action> InputScript<A> {
    /// Parses a script from RON text.
    ///
    /// # Errors
    ///
    /// Returns [`InputError::Parse`] with a line and column for invalid text.
    pub fn parse(text: &str) -> Result<Self, InputError> {
        Ok(ron::from_str(text)?)
    }

    /// Compiles the script into one frame per tick.
    ///
    /// # Errors
    ///
    /// Returns an error for a script over [`MAX_TICKS`], a segment outside the
    /// script, or action indices that are 64 or more or not unique.
    pub fn compile(&self) -> Result<Vec<InputFrame<A>>, InputError> {
        check_actions::<A>()?;
        if self.ticks > MAX_TICKS {
            return Err(InputError::Length(self.ticks));
        }
        let len = usize::try_from(self.ticks).map_err(|_| InputError::Length(self.ticks))?;
        let mut frames = vec![InputFrame::default(); len];
        for (index, seg) in self.segments.iter().enumerate() {
            if seg.from > seg.to || seg.to >= self.ticks {
                return Err(InputError::Range {
                    index,
                    from: seg.from,
                    to: seg.to,
                    ticks: self.ticks,
                });
            }
            let hold = mask(&seg.hold);
            // Range checked above, so both ends fit in `len`.
            let from = usize::try_from(seg.from).expect("from < ticks fits in usize");
            let to = usize::try_from(seg.to).expect("to < ticks fits in usize");
            for frame in &mut frames[from..=to] {
                frame.held |= hold;
                frame.look[0] = frame.look[0].saturating_add(seg.look.0);
                frame.look[1] = frame.look[1].saturating_add(seg.look.1);
            }
            frames[from].held |= mask(&seg.press);
            if seg.command.is_some() {
                frames[from].command = seg.command;
            }
        }
        let mut previous = 0;
        for frame in &mut frames {
            frame.pressed = frame.held & !previous;
            previous = frame.held;
        }
        Ok(frames)
    }

    /// Builds a script from frames, merging runs of identical ticks into segments.
    ///
    /// Compiling the result gives back `frames`, given the [`InputFrame`] invariant.
    pub fn record(seed: u64, frames: &[InputFrame<A>]) -> Self {
        let mut segments: Vec<Segment<A>> = Vec::new();
        let mut start = 0;
        for i in 1..=frames.len() {
            // A tick with a command is a segment of its own.
            let run_ends = i == frames.len()
                || frames[i].held != frames[start].held
                || frames[i].look != frames[start].look
                || frames[i].command.is_some()
                || frames[start].command.is_some();
            if !run_ends {
                continue;
            }
            let f = frames[start];
            if f.held != 0 || f.look != [0, 0] || f.command.is_some() {
                segments.push(Segment {
                    from: to_u64(start),
                    to: to_u64(i - 1),
                    hold: A::ALL.iter().copied().filter(|&a| f.held(a)).collect(),
                    press: Vec::new(),
                    look: (f.look[0], f.look[1]),
                    command: f.command,
                });
            }
            start = i;
        }
        Self {
            seed,
            ticks: to_u64(frames.len()),
            scene: None,
            segments,
        }
    }

    /// Writes the script as RON, one segment per line.
    pub fn to_ron(&self) -> String {
        let mut out = format!(
            "InputScript(\n    seed: {},\n    ticks: {},\n    segments: [\n",
            self.seed, self.ticks
        );
        for seg in &self.segments {
            let line =
                crate::one_line(seg).expect("segments of plain enums and integers serialize");
            out.push_str("        ");
            out.push_str(&line);
            out.push_str(",\n");
        }
        out.push_str("    ],\n)\n");
        if let Some(scene) = &self.scene {
            let encoded = ron::to_string(scene).expect("strings serialize as RON");
            out = out.replacen(
                "    seed:",
                &format!("    scene: Some({encoded}),\n    seed:"),
                1,
            );
        }
        out
    }
}

/// Checks that `A`'s indices are below 64 and unique, as [`Action`] requires.
///
/// # Errors
///
/// Returns [`InputError::ActionIndex`] naming the first action that breaks the rule.
pub fn check_actions<A: Action>() -> Result<(), InputError> {
    let mut seen = 0u64;
    for &action in A::ALL {
        let bit = 1u64.checked_shl(action.index()).unwrap_or(0);
        if bit == 0 || seen & bit != 0 {
            return Err(InputError::ActionIndex(
                format!("{action:?}"),
                action.index(),
            ));
        }
        seen |= bit;
    }
    Ok(())
}

fn to_u64(n: usize) -> u64 {
    u64::try_from(n).expect("usize fits in u64")
}

fn mask<A: Action>(actions: &[A]) -> u64 {
    actions.iter().fold(0, |m, &a| m | bit(a))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_asset::rng::Rng;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
    enum Act {
        Forward,
        Back,
        Use,
    }

    impl Action for Act {
        const ALL: &'static [Self] = &[Act::Forward, Act::Back, Act::Use];
        fn index(self) -> u32 {
            self as u32
        }
    }

    #[test]
    fn compiles_segments() {
        let script = InputScript::<Act>::parse(
            r#"InputScript(
                seed: 5,
                ticks: 6,
                segments: [
                    (from: 0, to: 2, hold: [Forward]),
                    (from: 1, to: 1, press: [Use], look: (3, -1)),
                    (from: 1, to: 4, look: (1, 0)),
                ],
            )"#,
        )
        .expect("valid script");
        let frames = script.compile().expect("compiles");
        let held: Vec<u64> = frames.iter().map(|f| f.held).collect();
        let pressed: Vec<u64> = frames.iter().map(|f| f.pressed).collect();
        let look: Vec<[i32; 2]> = frames.iter().map(|f| f.look).collect();
        assert_eq!(held, [1, 5, 1, 0, 0, 0]);
        assert_eq!(pressed, [1, 4, 0, 0, 0, 0]);
        assert_eq!(look, [[0, 0], [4, -1], [1, 0], [1, 0], [1, 0], [0, 0]]);
        assert!(frames[1].pressed(Act::Use));
        assert!(!frames[2].held(Act::Use));
    }

    #[test]
    fn screen_commands_record_and_replay_exactly() {
        let take = Command {
            kind: 1,
            a: 3,
            b: 7,
        };
        let drop = Command {
            kind: 2,
            a: 7,
            b: 0,
        };
        let held = 1 << Act::Forward.index();
        let mut frames = vec![InputFrame::<Act>::new(held, 0, [0, 0]); 8];
        frames[0].pressed = held;
        frames[3].command = Some(take);
        frames[4].command = Some(drop);
        let script = InputScript::record(9, &frames);
        let text = script.to_ron();
        assert!(
            text.contains("command: Some((kind: 1, a: 3, b: 7))"),
            "{text}"
        );
        let back = InputScript::<Act>::parse(&text).expect("parses");
        assert_eq!(back.compile().expect("compiles"), frames);
    }

    #[test]
    fn rejects_bad_scripts() {
        let cases = [
            (
                "InputScript(seed: 0, ticks: 4, segments: [(from: 2, to: 1)])",
                "ordered",
            ),
            (
                "InputScript(seed: 0, ticks: 4, segments: [(from: 0, to: 4)])",
                "below",
            ),
            (
                "InputScript(seed: 0, ticks: 4, segments: [(from: 0, to: 1, hold: [Jump])])",
                "Jump",
            ),
            (
                "InputScript(seed: 0, ticks: 4, segments: [(from: 0, to: 1, typo: 1)])",
                "typo",
            ),
            (
                "InputScript(seed: 0, ticks: 4, segments: [(from: 0, to: 1)]",
                "1:",
            ),
            (
                "InputScript(seed: 0, ticks: 18446744073709551615, segments: [])",
                "over the limit",
            ),
        ];
        for (text, want) in cases {
            let err = InputScript::<Act>::parse(text)
                .and_then(|s| s.compile().map(|_| ()))
                .expect_err(text);
            let msg = err.to_string();
            assert!(msg.contains(want), "{text}: {msg:?} lacks {want:?}");
        }
    }

    #[test]
    fn accepts_the_last_tick() {
        let script = InputScript::<Act>::parse(
            "InputScript(seed: 0, ticks: 3, segments: [(from: 2, to: 2, press: [Use])])",
        )
        .expect("parses");
        let frames = script.compile().expect("compiles");
        assert!(frames[2].pressed(Act::Use));
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
    enum Clash {
        A,
        B,
    }

    impl Action for Clash {
        const ALL: &'static [Self] = &[Clash::A, Clash::B];
        fn index(self) -> u32 {
            7
        }
    }

    #[test]
    fn rejects_duplicate_action_indices() {
        let script = InputScript::<Clash> {
            scene: None,
            seed: 0,
            ticks: 1,
            segments: Vec::new(),
        };
        let err = script.compile().expect_err("indices clash");
        assert!(err.to_string().contains("unique"), "{err}");
    }

    #[test]
    fn record_round_trips() {
        let mut rng = Rng::new(11);
        let mut frames = Vec::new();
        let mut held = 0;
        for _ in 0..500 {
            if rng.chance(0.1) {
                held = u64::from(rng.below(8));
            }
            let look = if rng.chance(0.3) {
                [rng.range_i32(-5, 5), rng.range_i32(-5, 5)]
            } else {
                [0, 0]
            };
            frames.push(InputFrame::new(held, 0, look));
        }
        let mut previous = 0;
        for f in &mut frames {
            f.pressed = f.held & !previous;
            previous = f.held;
        }
        let script = InputScript::<Act>::record(3, &frames);
        let text = script.to_ron();
        let parsed = InputScript::<Act>::parse(&text).expect("recorded text parses");
        assert_eq!(parsed, script);
        assert_eq!(parsed.compile().expect("compiles"), frames);
    }

    #[test]
    fn optional_scene_preserves_legacy_bytes() {
        // Pinned from the serializer before scene identities were added.
        let legacy = "InputScript(\n    seed: 3,\n    ticks: 0,\n    segments: [\n    ],\n)\n";
        let mut script = InputScript::<Act>::parse(legacy).expect("legacy parses");
        assert_eq!(script.to_ron(), legacy);
        script.scene = Some("island\"\\\n".to_owned());
        let text = script.to_ron();
        assert_eq!(
            InputScript::<Act>::parse(&text).expect("scene parses"),
            script
        );
        assert!(text.contains("scene: Some("));
    }
}
