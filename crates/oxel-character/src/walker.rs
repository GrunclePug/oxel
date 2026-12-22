//! A walking player: movement relative to the camera, the body's
//! heading in each mode, and the camera rig placed against the physics world.

use std::num::NonZeroU32;

use oxel_core::glam::{self, DVec3};
use oxel_core::{CameraMode, CameraState, PlayerRig, TICK_DT, libm, turn_toward};
use serde::{Deserialize, Serialize};

use crate::{Capsule, Character, Physics};

#[cfg(test)]
#[path = "../tests/support/legacy_history.rs"]
mod legacy_history;
#[cfg(test)]
#[expect(
    dead_code,
    reason = "compatibility tests use only serialized differential state"
)]
#[path = "../tests/support/legacy_motion.rs"]
mod legacy_motion;
#[cfg(test)]
#[path = "../tests/support/legacy_motion_bake.rs"]
mod legacy_motion_bake;
#[cfg(test)]
#[path = "../tests/support/legacy_walker_save.rs"]
mod legacy_walker_save;

// Composed crossfades differ from interpolated reach markers by up to 6.4 mm.
// Keep a centimetre of compression instead of balancing at full extension.
const REACH_RESERVE: f64 = 0.01;

/// One tick of walking input, as a game reads it from its actions.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stride {
    /// Jump went down this tick (tap or hold).
    pub jump_pressed: bool,
    /// Jump is held; also requests a ledge climb while moving into it.
    pub jump_held: bool,
    /// Look change in radians: (yaw, pitch); positive yaw turns left, positive pitch looks up.
    pub look: [f64; 2],
    /// Switch between first and third person.
    pub toggle: bool,
    /// Walk forward.
    pub forward: bool,
    /// Walk backward.
    pub back: bool,
    /// Step left.
    pub left: bool,
    /// Step right.
    pub right: bool,
    /// Sprint was pressed this tick; a press released within [`Gaits::tap`]
    /// ticks is a tap, which turns sprint on until movement stops.
    pub sprint_pressed: bool,
    /// Sprint is held: it sprints while held.
    pub sprint_held: bool,
    /// Walk is held: it walks instead of running or sprinting.
    pub walk_held: bool,
}

/// How a walker moves this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gait {
    /// No walk input.
    #[default]
    Idle,
    /// Walk held.
    Walk,
    /// The default gait.
    Run,
    /// Sprint on, with stamina to spend.
    Sprint,
}

/// A game's gait speeds and stamina rules; rates are per second and advance per tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gaits {
    /// Walking speed in m/s.
    pub walk: f64,
    /// Running speed in m/s.
    pub run: f64,
    /// Sprinting speed in m/s.
    pub sprint: f64,
    /// Full stamina; stamina runs from 0 to this.
    pub stamina: f64,
    /// Stamina spent per second of sprinting.
    pub drain: f64,
    /// Stamina regained per second of anything else.
    pub regen: f64,
    /// Stamina needed to sprint again after running out.
    pub restart: f64,
    /// The longest sprint press, in ticks, that counts as a tap.
    pub tap: u32,
}

impl Default for Gaits {
    /// Walk 1.6, run 3.5, sprint 6 m/s; stamina 100, draining 12.5/s (8 s
    /// from full), regenerating 8.33/s (12 s from empty), restarting at 70;
    /// a press of up to 15 ticks (0.25 s) is a tap.
    fn default() -> Self {
        Self {
            tap: 15,
            walk: 1.6,
            run: 3.5,
            sprint: 6.0,
            stamina: 100.0,
            drain: 12.5,
            regen: 8.33,
            restart: 70.0,
        }
    }
}

/// An in-place stepping turn, split into pairs of at most 90 degrees.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TurnState {
    /// Heading at the start of the step pair.
    pub from: f64,
    /// Signed turn angle, at most a quarter turn.
    pub angle: f64,
    /// Gameplay heading selected for this pair or its continuation.
    pub target: f64,
    /// Elapsed ticks of the current step pair.
    pub tick: u32,
    /// Duration of the current step pair.
    #[serde(
        default = "default_turn_ticks",
        skip_serializing_if = "is_default_turn_ticks"
    )]
    pub duration: NonZeroU32,
    /// Initial left and right marker positions, captured at first probe.
    pub soles: Option<[[f64; 3]; 2]>,
    /// Sole clearance above support when starting from planned terrain contacts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearance: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    swing_right_first: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anchors: Option<[TurnFoot; 2]>,
    // Captured rate when the pair has its own timing or retargeted contacts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quarter_turn_ticks: Option<NonZeroU32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    heading_tangent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    heading_tail_blend: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    heading_ramp: Option<TurnHeadingRamp>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    queued_reaim: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_aim: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct TurnHeadingRamp {
    first: f64,
    peak: f64,
    speed_change: f64,
    rising_ticks: u32,
    falling_ticks: u32,
}

impl TurnHeadingRamp {
    fn new(first: f64, duration: u32, peak: f64) -> Self {
        // A short arc may need a higher peak even at constant speed after
        // the first sample. Keep its duration and exact endpoint.
        let peak = peak.max((1.0 - first) / f64::from(duration - 1));
        let mut ramp = Self {
            first,
            peak,
            speed_change: 0.0,
            rising_ticks: 0,
            falling_ticks: 0,
        };
        // Each tick is limited by the rise from the first sample and the
        // fall to zero on the following idle tick. A peak below the unit
        // arc can also limit speeds between the rise and fall. Solve for
        // the speed change required by each split. The largest requirement
        // determines where the limits cross.
        for rising_ticks in 0..=duration {
            let rise = f64::from(rising_ticks);
            let remaining = duration - rising_ticks;
            let minimum_fall = if peak < 1.0 { 0 } else { remaining };
            for falling_ticks in minimum_fall..=remaining {
                let hold = f64::from(remaining - falling_ticks);
                let arc = 1.0 - rise * first - hold * peak;
                let fall = f64::from(falling_ticks);
                let weight = (rise * (rise - 1.0) + fall * (fall + 1.0)) * 0.5;
                if weight > 0.0 && arc > ramp.speed_change * weight {
                    ramp.speed_change = arc / weight;
                    ramp.rising_ticks = rising_ticks;
                    ramp.falling_ticks = falling_ticks;
                }
            }
        }
        ramp
    }

    fn progress(self, tick: u32, duration: u32) -> f64 {
        let rising_ticks = tick.min(self.rising_ticks);
        let rise = f64::from(rising_ticks);
        let falling_ticks = tick.saturating_sub(duration - self.falling_ticks);
        let hold = f64::from(tick - rising_ticks - falling_ticks);
        let fall = f64::from(falling_ticks);
        let weight =
            rise * (rise - 1.0) * 0.5 + fall * (f64::from(self.falling_ticks) - (fall - 1.0) * 0.5);
        rise * self.first + hold * self.peak + weight * self.speed_change
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct TurnFoot {
    // World positions captured together at the beginning of the pair.
    start: [f64; 3],
    end: [f64; 3],
    yaw: f64,
    lift: f64,
}

const fn default_turn_ticks() -> NonZeroU32 {
    NonZeroU32::new(60).expect("the default turn duration is positive")
}

fn is_default_turn_ticks(ticks: &NonZeroU32) -> bool {
    *ticks == default_turn_ticks()
}

const TURN_HEADING_EPSILON: f64 = 1e-10;
const TURN_AIM_DEADBAND: f64 = 0.1_f64.to_radians();
const MIN_TURN_PAIR_TICKS: u32 = 4;
// Body metres. At unit scale this allows over twice the default sprint travel
// per tick and room for support correction.
const MAX_TURN_ORIGIN_DRIFT: f64 = 0.25;

fn turn_delta(from: f64, target: f64) -> f64 {
    let delta = target - from;
    libm::atan2(libm::sin(delta), libm::cos(delta))
}

fn smoothstep(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

impl TurnState {
    fn new(from: f64, delta: f64, target: f64, quarter_ticks: NonZeroU32) -> Self {
        let quarter = std::f64::consts::FRAC_PI_2;
        let angle = delta.clamp(-quarter, quarter);
        let fraction = angle.abs() / quarter;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the rounded count is between zero and the captured u32 quarter-turn ticks"
        )]
        let ticks = (f64::from(quarter_ticks.get()) * fraction).round() as u32;
        let floor = MIN_TURN_PAIR_TICKS.min(quarter_ticks.get());
        let duration = NonZeroU32::new(ticks.max(floor)).expect("the duration floor is positive");
        Self {
            from,
            angle,
            target,
            tick: 0,
            duration,
            soles: None,
            clearance: None,
            swing_right_first: None,
            anchors: None,
            quarter_turn_ticks: (duration != quarter_ticks).then_some(quarter_ticks),
            heading_tangent: None,
            heading_tail_blend: None,
            heading_ramp: None,
            queued_reaim: false,
            pending_aim: None,
        }
    }

    fn retarget(self, facing: f64, delta: f64, target: f64) -> Self {
        let quarter_ticks = self.quarter_turn_ticks.unwrap_or(self.duration);
        let mut next = Self::new(facing, delta, target, quarter_ticks);
        next.quarter_turn_ticks = Some(quarter_ticks);
        next.swing_right_first = Some(self.right_first() == (self.progress() < 0.5));
        if self.tick > 0 && delta * self.angle > 0.0 {
            // Carry speed in the same direction, capped to keep a short arc monotone.
            let speed = facing - self.heading_at(self.tick - 1);
            let tangent = (speed * f64::from(next.duration.get()) / next.angle).clamp(0.0, 3.0);
            next.heading_tangent = Some(next.angle * tangent);
        }
        next
    }

    fn carry_chain_speed(&mut self, completed: Self) {
        if self.anchored() && self.duration.get() > 1 && self.angle * completed.angle > 0.0 {
            let speed = self.from - completed.heading_at(completed.duration.get() - 1);
            let t = 1.0 / f64::from(self.duration.get());
            let first = (speed / self.angle).max(0.0);
            let eased = smoothstep(t);
            let quarter_ticks = self.quarter_turn_ticks.unwrap_or(self.duration);
            let fast = quarter_ticks < default_turn_ticks();
            // Equal quarters already match by symmetry, up to rounding.
            if fast && (first - eased).abs() <= eased * 1e-9 {
                return;
            }
            if first < eased {
                if fast {
                    // After a retarget, keep the peak of the nominal eased
                    // quarter turn where the remaining arc permits it.
                    let peak = if completed.queued_reaim || completed.swing_right_first.is_some() {
                        1.5 * std::f64::consts::FRAC_PI_2
                            / (f64::from(quarter_ticks.get()) * self.angle.abs())
                    } else {
                        1.0
                    };
                    self.heading_ramp =
                        Some(TurnHeadingRamp::new(first, self.duration.get(), peak));
                } else {
                    self.heading_tail_blend = Some(1.0 - first / eased);
                }
            } else {
                let weight = t * (1.0 - t) * (1.0 - t);
                let tangent = ((first - eased) / weight).min(3.0);
                self.heading_tangent = Some(self.angle * tangent);
            }
        }
    }

    fn heading_at(&self, tick: u32) -> f64 {
        let duration = f64::from(self.duration.get());
        if !self.anchored() {
            // Keep the original heading samples at the default timing.
            return self.from + self.angle * f64::from(tick) / duration;
        }
        if let Some(ramp) = self.heading_ramp {
            let progress = ramp.progress(tick, self.duration.get());
            return self.from + self.angle * progress;
        }
        let progress = f64::from(tick) / duration;
        let eased = smoothstep(progress);
        let eased = self.heading_tail_blend.map_or(eased, |blend| {
            let tail = ((f64::from(tick) - 1.0) / (duration - 1.0)).max(0.0);
            eased + (tail - eased) * blend
        });
        let heading = self.from + self.angle * eased;
        self.heading_tangent.map_or(heading, |tangent| {
            heading + tangent * progress * (1.0 - progress) * (1.0 - progress)
        })
    }

    fn anchored(&self) -> bool {
        self.duration != default_turn_ticks()
            || self.quarter_turn_ticks.is_some()
            || self.swing_right_first.is_some()
    }

    fn right_first(&self) -> bool {
        self.swing_right_first.unwrap_or(self.angle < 0.0)
    }

    fn progress(&self) -> f64 {
        f64::from(self.tick) / f64::from(self.duration.get())
    }

    fn foot_phase(&self, foot: usize) -> f64 {
        let start = if foot == usize::from(self.right_first()) {
            0.0
        } else {
            0.5
        };
        ((self.progress() - start) * 2.0).clamp(0.0, 1.0)
    }

    fn reaches_target(&self, facing: f64) -> bool {
        turn_delta(facing, self.target).abs() <= TURN_HEADING_EPSILON
    }

    fn accepts_aim(&self, facing: f64, delta: f64) -> bool {
        if self.tick >= self.duration.get() && self.reaches_target(facing) {
            delta.abs() >= std::f64::consts::FRAC_PI_4
        } else {
            delta.abs() >= TURN_AIM_DEADBAND
        }
    }
}

/// A capsule character, camera rig, heading and gait.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Walker {
    /// Creature clearance; absent for existing human saves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creature: Option<crate::CreatureEnvelope>,
    /// Remaining coyote ticks after losing support; zero while grounded.
    #[serde(default, skip_serializing_if = "crate::jump::zero")]
    pub coyote: u32,
    /// Jump tuning; default settings are omitted from existing saves.
    #[serde(default, skip_serializing_if = "crate::jump::Jump::is_default")]
    pub jump: crate::jump::Jump,
    /// Active jump, buffered input or scripted climb, including replay history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub airborne: Option<crate::jump::Airborne>,
    /// Fixed eight-tick transition, saved for identical continuation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_transition: Option<oxel_core::anim_state::GroundingTransition>,
    /// Previous support mode: inactive, ordinary, or procedural turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_mode: Option<oxel_core::anim_state::GroundSupportMode>,
    /// Previous clip while terrain correction is active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_clip: Option<oxel_asset::AnimId>,
    /// Authored markers corresponding to the last published contacts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_authored: Option<[[f64; 3]; 2]>,
    /// The body.
    pub body: Character,
    /// The camera rig; its yaw and pitch are the look.
    pub rig: PlayerRig,
    /// The body's heading about +Y, in radians (0 faces -Z).
    pub facing: f64,
    /// The gait of the last step.
    pub gait: Gait,
    /// Stamina, from 0 to [`Gaits::stamina`].
    pub stamina: f64,
    /// Sprint turned on by a tap; it stays on until movement stops.
    pub sprint_on: bool,
    /// Ticks the sprint press has been held, while it is.
    pub sprint_hold: Option<u32>,
    /// Stamina ran out and hasn't yet regained [`Gaits::restart`].
    pub exhausted: bool,
    /// Ticks for a quarter-turn step pair. Shorter pairs scale by their arc.
    /// Changes apply to the next turn. The default of 60 ticks is omitted
    /// from saves and dumps.
    #[serde(
        default = "default_turn_ticks",
        skip_serializing_if = "is_default_turn_ticks"
    )]
    pub turn_ticks: NonZeroU32,
    /// Procedural contact state, including the final sample. Use
    /// [`Self::is_turning`] to check gameplay completion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turning: Option<TurnState>,
}

impl Walker {
    /// Creates a creature walker. `feet` is the lowest authored rest-bound height.
    pub fn new_creature(
        envelope: crate::CreatureEnvelope,
        feet: DVec3,
        yaw: f64,
        stamina: f64,
    ) -> Self {
        Self {
            creature: Some(envelope),
            ..Self::new(envelope.clearance(), feet, yaw, 0.0, stamina)
        }
    }

    /// Shape and feet for the existing door-swing policy.
    pub fn envelope(&self) -> (crate::Envelope, DVec3) {
        (
            self.creature.map_or(
                crate::Envelope::Human(self.body.capsule),
                crate::Envelope::Creature,
            ),
            self.body.feet,
        )
    }

    /// Presentation gait: creatures walk while turning in place.
    pub fn animation_gait(&self) -> Gait {
        if self.creature.is_some() && self.turning.is_some() {
            Gait::Walk
        } else {
            self.gait
        }
    }
    /// Plans stair contacts from the current input and exact baked gait clocks.
    /// Save `history` with the walker. Increment `epoch` on collision changes.
    /// `movement` is the requested horizontal travel in world metres per tick,
    /// before collision response. Only idle/walk clocks represented by `tracks`
    /// are supported. An infeasible current prefix returns no pose and does not
    /// replace the previously applied correction history.
    pub fn probe_stair_ground(
        &self,
        physics: &mut Physics,
        history: &mut oxel_core::anim_state::StairHistory,
        tracks: &oxel_core::anim_state::StairTracks,
        request: oxel_core::anim_state::GroundingRequest,
        movement: DVec3,
        epoch: u64,
    ) -> oxel_core::anim_state::GroundingResult {
        stairs::probe(physics, *self, history, tracks, request, movement, epoch)
    }

    /// Prepares stair contacts and a viable starting phase for a fresh walk.
    /// The returned animation state must accompany the returned contacts in
    /// the snapshot. Phase trials precede any fade weight and all use the same
    /// last applied history. Reversed fades keep their returning clip phase.
    /// Other clocks use [`Self::probe_stair_ground`] without phase selection.
    pub fn prepare_stair_ground(
        &self,
        physics: &mut Physics,
        history: &mut oxel_core::anim_state::StairHistory,
        tracks: &oxel_core::anim_state::StairTracks,
        request: oxel_core::anim_state::GroundingRequest,
        movement: DVec3,
        epoch: u64,
    ) -> (oxel_core::AnimState, oxel_core::anim_state::GroundingResult) {
        stairs::prepare(physics, *self, history, tracks, request, movement, epoch)
    }

    /// Requests a stepping turn to a gameplay heading in radians.
    /// Camera look alone never requests a turn. Movement, lost support or
    /// first-person mode cancels the request on the next step.
    /// Starting from rest requires at least 45 degrees. During a turn, only
    /// the latest request before the next step applies. Aims less than 0.1
    /// degrees from the current heading clear the turn. Between chained pairs,
    /// an aim outside that deadband continues the chain. Pair durations scale
    /// with their arcs, including remainders and retargets.
    pub fn request_turn(&mut self, target: f64) {
        if !target.is_finite() {
            return;
        }
        if let Some(turn) = &mut self.turning
            && (turn.tick != 0 || turn.swing_right_first.is_some())
        {
            // Resolve requests against the last simulated pair, including
            // when a superseded request would have cancelled it.
            turn.pending_aim = (turn.target != target).then_some(target);
            return;
        }
        let delta = turn_delta(self.facing, target);
        self.turning = (delta.abs() >= std::f64::consts::FRAC_PI_4)
            .then(|| TurnState::new(self.facing, delta, target, self.turn_ticks));
    }

    /// Whether a stepping turn is requested or still in progress. Clears on
    /// the tick that reaches the requested heading or cancels the turn.
    pub fn is_turning(&self) -> bool {
        self.turning.is_some_and(|turn| {
            turn.pending_aim.map_or_else(
                || turn.tick < turn.duration.get() || !turn.reaches_target(self.facing),
                |target| turn.accepts_aim(self.facing, turn_delta(self.facing, target)),
            )
        })
    }

    fn apply_turn_aim(&mut self) {
        let Some(turn) = &mut self.turning else {
            return;
        };
        let Some(target) = turn.pending_aim.take() else {
            return;
        };
        let delta = turn_delta(self.facing, target);
        if !turn.accepts_aim(self.facing, delta) {
            self.turning = None;
            return;
        }
        let completed = turn.tick >= turn.duration.get();
        let remaining = (turn.from + turn.angle - self.facing).abs();
        if completed && turn.reaches_target(self.facing) {
            *turn = TurnState::new(self.facing, delta, target, self.turn_ticks);
        } else if delta * turn.angle < 0.0
            || (!completed && delta.abs() + TURN_HEADING_EPSILON < remaining)
        {
            *turn = turn.retarget(self.facing, delta, target);
        } else {
            turn.target = target;
            turn.queued_reaim =
                turn.quarter_turn_ticks.unwrap_or(turn.duration) < default_turn_ticks();
        }
    }
    /// Probes foot support using baked clip geometry and eases pelvis lowering.
    /// Gait and support-mode changes blend over eight ticks; procedural turns
    /// retain planted world-space targets. Missing tracks return no correction.
    /// Store and pass back the result, including across saves, to preserve history.
    pub fn probe_animation_ground(
        &mut self,
        physics: &mut Physics,
        previous: Option<oxel_core::anim_state::GroundPose>,
        tracks: &[oxel_core::anim_state::SoleTrack],
        state: &oxel_core::AnimState,
        tick: oxel_core::Tick,
        scale: f64,
    ) -> Option<oxel_core::anim_state::GroundPose> {
        self.probe_animation_ground_lod(
            physics,
            previous,
            tracks,
            oxel_core::anim_state::GroundingRequest {
                state: *state,
                tick,
                scale,
                planned: true,
                active: true,
                work_limit: u32::MAX,
            },
        )
        .pose
    }

    /// Probes support beneath each foot using baked marker geometry.
    /// Pose evaluation and two-bone IK remain in the renderer.
    pub fn probe_animation_ground_lod(
        &mut self,
        physics: &mut Physics,
        previous: Option<oxel_core::anim_state::GroundPose>,
        tracks: &[oxel_core::anim_state::SoleTrack],
        mut request: oxel_core::anim_state::GroundingRequest,
    ) -> oxel_core::anim_state::GroundingResult {
        request.active &= self.body.grounded && !self.is_climbing();
        use oxel_core::anim_state::{
            GroundingResult, GroundingTransition, sample_reach, sample_soles,
        };
        let empty = GroundingResult {
            pose: None,
            work: 0,
            feasible: false,
            forecast_feasible: false,
        };
        let Some((soles, weights)) = sample_soles(tracks, &request.state, request.tick) else {
            self.clear_grounding();
            return empty;
        };
        let Some(legs) = sample_reach(tracks, &request.state, request.tick) else {
            self.clear_grounding();
            return empty;
        };
        if !request.scale.is_finite()
            || request.scale <= 0.0
            || !self.facing.is_finite()
            || !self.body.feet.is_finite()
            || soles.iter().any(|s| !s.is_finite())
            || weights.iter().any(|weight| !weight.is_finite())
            || legs.iter().any(|leg| {
                !leg.length.is_finite()
                    || !leg.upper.is_finite()
                    || !leg.flex.is_finite()
                    || leg
                        .hip
                        .iter()
                        .chain(&leg.ankle)
                        .chain(&leg.sole)
                        .any(|v| !v.is_finite())
                    || leg.length <= 0.0
                    || leg.upper <= 0.0
                    || leg.upper >= leg.length
            })
        {
            self.clear_grounding();
            return empty;
        }
        let previous = if request.active {
            self.anchored_turn_history(previous, request.scale)
        } else {
            previous
        };
        use oxel_core::anim_state::GroundSupportMode;
        let mode = if !request.active {
            GroundSupportMode::Inactive
        } else if self.turning.is_some() {
            GroundSupportMode::ProceduralTurn
        } else {
            GroundSupportMode::Ordinary
        };
        // Linear marker interpolation underestimates exact crossfade reach by
        // up to 2.66 cm in the cancellation recordings. Prepare compression
        // across the known fade clock; this needs no pose or future input.
        let fade = if request.state.previous.is_some() && request.state.fade > 0 {
            (f64::from(
                u32::try_from(request.tick.0.saturating_sub(request.state.fade_start.0))
                    .unwrap_or(u32::MAX),
            ) / f64::from(request.state.fade))
            .min(1.0)
        } else {
            1.0
        };
        // Prepare that clearance during the turn too, so an early walking
        // cancellation does not introduce it on the first crossfade tick.
        let turn_preparation = if mode == GroundSupportMode::ProceduralTurn {
            if self.ground_mode != Some(GroundSupportMode::ProceduralTurn) {
                1
            } else {
                self.ground_transition
                    .map_or(8, |t| t.elapsed.saturating_add(1).min(8))
            }
        } else {
            0
        };
        let mut candidate = if request.active {
            self.probe_ground_with_history(
                physics,
                previous,
                soles,
                weights,
                request.scale,
                Some(legs),
            )
        } else {
            None
        };
        // The crossfade and turn allowance only matter where terrain
        // correction is active; flat support pays the base reserve alone.
        let uneven = |pose: &Option<oxel_core::anim_state::GroundPose>| {
            pose.is_some_and(|p| {
                p.feet
                    .iter()
                    .any(|f| f.normal[1] < 0.99999 || f.height_offset.abs() > 0.001)
            })
        };
        let terrain = uneven(&candidate) || uneven(&previous);
        let reserve = REACH_RESERVE
            + if terrain {
                0.03 * libm::sin(std::f64::consts::PI * fade).max(f64::from(turn_preparation) / 8.0)
            } else {
                0.0
            };
        if let Some(pose) = &mut candidate {
            pose.lowering = pose
                .lowering
                .max(
                    oxel_core::anim_state::GroundPose::required_blended_reach(&pose.feet, legs)
                        + reserve,
                )
                .min(oxel_core::anim_state::GroundPose::MAX_LOWERING);
        }
        if previous.is_none() && candidate.is_none() {
            self.clear_grounding();
            return empty;
        }
        if self.ground_mode != Some(mode) || self.ground_clip != Some(request.state.current.anim) {
            self.ground_transition = Some(GroundingTransition {
                from: previous,
                authored: self.ground_authored.unwrap_or(soles.map(|s| s.to_array())),
                elapsed: 0,
            });
            self.ground_mode = Some(mode);
            self.ground_clip = Some(request.state.current.anim);
        }
        let mut pose = candidate;
        if let Some(mut transition) = self.ground_transition {
            let reference = self.support_reference(physics, request.scale);
            transition.elapsed = transition.elapsed.saturating_add(1).min(8);
            let weight = f64::from(transition.elapsed) / 8.0;
            let rotation = glam::DQuat::from_rotation_y(self.facing);
            let neutral = oxel_core::anim_state::GroundPose {
                shape: None,
                flat_ticks: 0,
                origin: self.body.feet.to_array(),
                facing: self.facing,
                elevation: self.body.feet.y,
                lowering: 0.0,
                feet: std::array::from_fn(|i| oxel_core::anim_state::FootContact {
                    yaw: 0.0,
                    authored_height: soles[i].y,
                    height_offset: 0.0,
                    sole: soles[i].to_array(),
                    normal: DVec3::Y.to_array(),
                    weight: weights[i],
                }),
            };
            let from = transition.from.unwrap_or(neutral);
            let mut to = candidate.unwrap_or(neutral);
            let anchored = mode == GroundSupportMode::ProceduralTurn
                && self.turning.as_ref().is_some_and(TurnState::anchored);
            for (i, foot) in to.feet.iter_mut().enumerate() {
                // Anchored turns already start from the published world contacts.
                // Blending horizontal correction again would drag the planted foot.
                if anchored {
                    continue;
                }
                let correction = glam::DQuat::from_rotation_y(from.facing)
                    * (DVec3::from_array(from.feet[i].sole)
                        - DVec3::from_array(transition.authored[i]))
                    * request.scale;
                let world = self.body.feet + rotation * soles[i] * request.scale + correction;
                let local = rotation.inverse() * (world - self.body.feet) / request.scale;
                let final_at = local.lerp(DVec3::from_array(foot.sole), weight);
                foot.sole[0] = final_at.x;
                foot.sole[2] = final_at.z;
                let old_normal = rotation.inverse()
                    * glam::DQuat::from_rotation_y(from.facing)
                    * DVec3::from_array(from.feet[i].normal);
                foot.normal = old_normal
                    .lerp(DVec3::from_array(foot.normal), weight)
                    .normalize_or_zero()
                    .to_array();
                let old_yaw = from.feet[i].yaw + from.facing - self.facing;
                foot.yaw = old_yaw + (foot.yaw - old_yaw) * weight;
                if request.active {
                    let at =
                        self.body.feet + rotation * DVec3::from_array(foot.sole) * request.scale;
                    if let Some(hit) =
                        physics.ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, crate::HitFilter::WORLD)
                    {
                        foot.sole[1] = (hit.point.y - self.body.feet.y) / request.scale
                            + soles[i].y
                            - reference;
                        foot.height_offset = foot.sole[1] - soles[i].y;
                    }
                } else {
                    foot.sole[1] = soles[i].y + (local.y - soles[i].y) * (1.0 - weight);
                    foot.height_offset = foot.sole[1] - soles[i].y;
                    foot.weight = from.feet[i].weight * (1.0 - weight);
                }
            }
            if request.active {
                let desired = oxel_core::anim_state::GroundPose::required_lowering(
                    to.feet.map(|f| f.height_offset),
                )
                .max(
                    oxel_core::anim_state::GroundPose::required_blended_reach(&to.feet, legs)
                        + reserve,
                );
                let old = previous.map_or(0.0, |p| {
                    p.lowering + (self.body.feet.y - p.elevation) / request.scale
                });
                let reach =
                    oxel_core::anim_state::GroundPose::required_blended_reach(&to.feet, legs)
                        + reserve;
                to.lowering = (old + (desired - old).clamp(-0.015, 0.015))
                    .max(reach)
                    .clamp(0.0, oxel_core::anim_state::GroundPose::MAX_LOWERING);
            } else {
                to.lowering = from.lowering * (1.0 - weight);
            }
            pose = if mode == GroundSupportMode::Inactive && transition.elapsed == 8 {
                None
            } else {
                Some(to)
            };
            self.ground_transition = (transition.elapsed < 8).then_some(transition);
        }
        self.ground_authored = Some(soles.map(|s| s.to_array()));
        if pose.is_none() {
            self.clear_grounding();
        }
        GroundingResult {
            pose,
            feasible: pose.is_some(),
            ..empty
        }
    }

    /// The controller's skin clearance above flat support beneath the body,
    /// in body metres (zero or negative, at most 2.5 cm). Every support probe
    /// subtracts it, so only differences from that support become correction.
    fn support_reference(&self, physics: &mut Physics, scale: f64) -> f64 {
        physics
            .ray_cast(
                self.body.feet + DVec3::Y * (0.5 * scale),
                -DVec3::Y,
                scale,
                crate::HitFilter::WORLD,
            )
            .filter(|hit| hit.normal.y > 0.99999)
            .map(|hit| ((hit.point.y - self.body.feet.y) / scale).clamp(-0.025 / scale, 0.0))
            .unwrap_or(0.0)
    }

    /// Clears contact preparation when the body is not drawn, such as first
    /// person. Visible mode changes use the inactive request to fade instead.
    pub fn clear_grounding(&mut self) {
        self.ground_transition = None;
        self.ground_mode = None;
        self.ground_clip = None;
        self.ground_authored = None;
    }

    fn anchored_turn_history(
        &mut self,
        previous: Option<oxel_core::anim_state::GroundPose>,
        scale: f64,
    ) -> Option<oxel_core::anim_state::GroundPose> {
        if !self
            .turning
            .is_some_and(|turn| turn.anchored() && turn.anchors.is_none())
        {
            return previous;
        }
        // A fresh gait pose may have a wide stride at the same body origin.
        let limit = MAX_TURN_ORIGIN_DRIFT * scale;
        let fresh = previous.filter(|pose| {
            self.body
                .feet
                .distance_squared(DVec3::from_array(pose.origin))
                <= limit * limit
        });
        if previous.is_some() && fresh.is_none() {
            self.clear_grounding();
        }
        fresh
    }

    /// Probes under left and right authored sole positions and eases terrain
    /// correction deterministically. `soles` are in body metres, `weights`
    /// are stance weights (zero in swing), and `scale` is instance scale.
    /// Call once per simulation tick after movement. The caller stores the
    /// returned record in its state and copies it into `Skinned.ground`.
    /// Flat contacts return `None` once the correction has eased out.
    /// Missing support fades that foot out rather than stretching its leg.
    /// `reach` supplies baked leg geometry for eased pelvis reach correction.
    /// For terrain animation, use [`Self::probe_animation_ground`] so the
    /// saved eight-tick transitions can bridge contact and mode changes.
    pub fn probe_ground(
        &mut self,
        physics: &mut Physics,
        previous: Option<oxel_core::anim_state::GroundPose>,
        soles: [DVec3; 2],
        weights: [f64; 2],
        scale: f64,
        reach: Option<[oxel_core::anim_state::LegReach; 2]>,
    ) -> Option<oxel_core::anim_state::GroundPose> {
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let previous = self.anchored_turn_history(previous, scale);
        self.probe_ground_with_history(physics, previous, soles, weights, scale, reach)
    }

    fn probe_ground_with_history(
        &mut self,
        physics: &mut Physics,
        previous: Option<oxel_core::anim_state::GroundPose>,
        soles: [DVec3; 2],
        weights: [f64; 2],
        scale: f64,
        reach: Option<[oxel_core::anim_state::LegReach; 2]>,
    ) -> Option<oxel_core::anim_state::GroundPose> {
        use oxel_core::anim_state::{FootContact, GroundPose};
        let rotation = glam::DQuat::from_rotation_y(self.facing);
        let reference = self.support_reference(physics, scale);
        let authored = soles;
        let mut soles = soles;
        let mut yaws = [0.0; 2];
        let anchored = self.turning.as_ref().is_some_and(TurnState::anchored);
        if let Some(turn) = &mut self.turning
            && anchored
        {
            let from = glam::DQuat::from_rotation_y(turn.from);
            let end_yaw = turn.from + turn.angle;
            let to = glam::DQuat::from_rotation_y(end_yaw);
            let origin = self.body.feet;
            let anchors = *turn.anchors.get_or_insert_with(|| {
                std::array::from_fn(|i| {
                    let (start, yaw, lift) = previous.map_or_else(
                        || (origin + from * authored[i] * scale, turn.from, 0.0),
                        |p| {
                            let foot = p.feet[i];
                            let start = DVec3::from_array(p.origin)
                                + glam::DQuat::from_rotation_y(p.facing)
                                    * DVec3::from_array(foot.sole)
                                    * scale;
                            let yaw = end_yaw + turn_delta(end_yaw, p.facing + foot.yaw);
                            let lift = foot.sole[1] - foot.height_offset - foot.authored_height;
                            (start, yaw, lift)
                        },
                    );
                    TurnFoot {
                        start: start.to_array(),
                        end: (origin + to * authored[i] * scale).to_array(),
                        yaw,
                        lift,
                    }
                })
            });
            let uneven = previous.is_some_and(|p| p.feet.iter().any(|f| f.normal[1] < 0.99999));
            let swing_height = if turn.quarter_turn_ticks.is_some() {
                0.08 * (turn.angle.abs() / std::f64::consts::FRAC_PI_2)
            } else {
                0.08
            };
            for (i, anchor) in anchors.into_iter().enumerate() {
                let phase = turn.foot_phase(i);
                let smooth = smoothstep(phase);
                let swing = libm::sin(std::f64::consts::PI * phase);
                let lift = (swing_height - anchor.lift).max(0.0) * swing;
                let lift = if uneven {
                    lift.min((0.01 / scale - anchor.lift).max(0.0))
                } else {
                    lift
                };
                let point =
                    DVec3::from_array(anchor.start).lerp(DVec3::from_array(anchor.end), smooth);
                soles[i] = (rotation.inverse() * (point - origin) / scale)
                    .with_y(authored[i].y + anchor.lift * (1.0 - smooth) + lift);
                yaws[i] = anchor.yaw + (end_yaw - anchor.yaw) * smooth - self.facing;
            }
        } else if let Some(turn) = &mut self.turning {
            if turn.soles.is_none()
                && let Some(previous) =
                    previous.filter(|p| p.feet.iter().any(|f| f.normal[1] < 0.99999))
            {
                let from = glam::DQuat::from_rotation_y(turn.from);
                let points = previous.feet.map(|f| {
                    DVec3::from_array(previous.origin)
                        + glam::DQuat::from_rotation_y(previous.facing)
                            * DVec3::from_array(f.sole)
                            * scale
                });
                let clearance = points.map(|point| {
                    physics
                        .ray_cast(
                            point + DVec3::Y * scale,
                            -DVec3::Y,
                            2.0 * scale,
                            crate::HitFilter::WORLD,
                        )
                        .map(|hit| (point.y - hit.point.y) / scale)
                });
                if let [Some(left), Some(right)] = clearance {
                    turn.soles = Some(
                        points.map(|p| (from.inverse() * (p - self.body.feet) / scale).to_array()),
                    );
                    turn.clearance = Some([left, right]);
                }
            }
            let initial = *turn.soles.get_or_insert(soles.map(|s| s.to_array()));
            for i in 0..2 {
                let phase = turn.foot_phase(i);
                let smooth = smoothstep(phase);
                yaws[i] = turn.from + turn.angle * smooth - self.facing;
                let from = glam::DQuat::from_rotation_y(turn.from) * DVec3::from_array(initial[i]);
                let to = glam::DQuat::from_rotation_y(turn.from + turn.angle)
                    * DVec3::from_array(initial[i]);
                let lift = 0.08 * libm::sin(std::f64::consts::PI * phase);
                let lift = if turn.clearance.is_some() {
                    lift.min(0.01 / scale)
                } else {
                    lift
                };
                soles[i] = rotation.inverse() * (from.lerp(to, smooth) + DVec3::Y * lift);
                if let Some(clearance) = turn.clearance {
                    soles[i].y = authored[i].y + lift;
                    let _ = clearance;
                }
            }
        }
        let mut feet = [FootContact {
            yaw: 0.0,
            authored_height: 0.0,
            height_offset: 0.0,
            sole: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            weight: 0.0,
        }; 2];
        let mut heights = [0.0; 2];
        let mut changed = false;
        for i in 0..2 {
            let old = previous.map(|p| p.feet[i]);
            // Keep stance support on a tread until swing releases it. Slopes
            // have continuous support, so the authored horizontal arc suffices.
            if self.turning.is_none()
                && let Some(previous) = previous
                && previous.feet[i].normal[1] > 0.99999
            {
                let anchor = DVec3::from_array(previous.origin)
                    + glam::DQuat::from_rotation_y(previous.facing)
                        * DVec3::from_array(previous.feet[i].sole)
                        * scale;
                let anchor = rotation.inverse() * (anchor - self.body.feet) / scale;
                let delta = (soles[i] - anchor).with_y(0.0);
                let flat_release =
                    (f64::from(previous.flat_ticks.saturating_sub(8)) / 8.0).min(1.0);
                let release = 1.0 - weights[i] * (1.0 - flat_release);
                soles[i] = (anchor + delta * release).with_y(soles[i].y);
            }
            let point = self.body.feet + rotation * (soles[i] * scale);
            let hit = physics.ray_cast(
                point + DVec3::Y * (0.5 * scale),
                -DVec3::Y,
                scale,
                crate::HitFilter::WORLD,
            );
            let supported = self.body.grounded && hit.is_some();
            let (target, normal) = match hit {
                Some(hit) => {
                    let mut target = rotation.inverse() * (hit.point - self.body.feet) / scale;
                    target.y += soles[i].y - reference;
                    (target, rotation.inverse() * hit.normal)
                }
                None => (soles[i], DVec3::Y),
            };
            heights[i] = target.y - soles[i].y;
            changed |= heights[i].abs() > 0.001 || (normal - DVec3::Y).length() > 0.001;
            // Bound world-space terrain correction changes to 4 cm/tick.
            // Horizontal positions preserve stance anchors on stair treads.
            let old_offset = old.map(|p| p.height_offset).unwrap_or(0.0)
                + previous
                    .map(|p| (p.elevation - self.body.feet.y) / scale)
                    .unwrap_or(0.0);
            let height_offset = old_offset + (heights[i] - old_offset).clamp(-0.04, 0.04);
            let y = soles[i].y + height_offset;
            let old_normal = old
                .map(|p| {
                    let normal = DVec3::from_array(p.normal);
                    if anchored || self.turning.is_some_and(|t| t.clearance.is_some()) {
                        rotation.inverse()
                            * glam::DQuat::from_rotation_y(
                                previous.map_or(self.facing, |p| p.facing),
                            )
                            * normal
                    } else {
                        normal
                    }
                })
                .unwrap_or(DVec3::Y);
            let normal = old_normal.lerp(normal, 0.25).normalize_or_zero();
            let desired = if supported && self.turning.is_some() {
                1.0
            } else if supported {
                // Full contact at the planted phase; swing still releases
                // continuously as the authored sole lifts away from support.
                (weights[i] / 0.7).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let old_weight = old.map(|p| p.weight).unwrap_or(0.0);
            let weight = if supported {
                desired
            } else {
                old_weight + (desired - old_weight).clamp(-0.25, 0.25)
            };
            feet[i] = FootContact {
                yaw: if self.turning.is_some() {
                    yaws[i]
                } else {
                    old.map_or(0.0, |p| p.yaw) * 0.75
                },
                authored_height: authored[i].y,
                height_offset,
                sole: [target.x, y, target.z],
                normal: normal.to_array(),
                weight,
            };
        }
        let flat_ticks = if changed || self.turning.is_some() {
            0
        } else {
            previous.map_or(0, |p| p.flat_ticks).saturating_add(1)
        };
        let correcting = changed
            || feet
                .iter()
                .zip(authored)
                .any(|(f, s)| (DVec3::from_array(f.sole) - s).with_y(0.0).length() > 0.001);
        let desired = if self.body.grounded && correcting {
            GroundPose::required_lowering(heights).max(
                reach
                    .map(|legs| GroundPose::required_blended_reach(&feet, legs) + REACH_RESERVE)
                    .unwrap_or(0.0),
            )
        } else {
            0.0
        };
        let old = previous
            .map(|p| p.lowering + (self.body.feet.y - p.elevation) / scale)
            .unwrap_or(0.0);
        // Ease upward, but never let smoothing make a planted leg unreachable.
        // The foot targets already follow the fixed transition blend.
        let minimum = if self.body.grounded && correcting {
            reach.map_or(0.0, |legs| {
                GroundPose::required_blended_reach(&feet, legs) + REACH_RESERVE
            })
        } else {
            0.0
        };
        let lowering = (old + (desired - old).clamp(-0.015, 0.015))
            .max(minimum)
            .clamp(0.0, GroundPose::MAX_LOWERING);
        let settled = lowering.abs() < 0.001
            && feet.iter().zip(authored).all(|(f, s)| {
                (f.sole[1] - s.y).abs() < 0.001
                    && ((DVec3::from_array(f.sole) - s).with_y(0.0).length() * f.weight) < 0.001
                    && (DVec3::from_array(f.normal) - DVec3::Y).length() < 0.001
                    && f.yaw.abs() < 0.001
            });
        if !changed && settled && self.turning.is_none() {
            None
        } else {
            Some(GroundPose {
                shape: None,
                flat_ticks,
                origin: self.body.feet.to_array(),
                facing: self.facing,
                elevation: self.body.feet.y,
                feet,
                lowering,
            })
        }
    }

    /// A walker standing at `feet`, looking along `yaw` and `pitch` (radians),
    /// with `stamina` to start.
    pub fn new(capsule: Capsule, feet: DVec3, yaw: f64, pitch: f64, stamina: f64) -> Self {
        let mut rig = PlayerRig::default();
        rig.look(yaw, pitch);
        Self {
            creature: None,
            jump: crate::jump::Jump::default(),
            coyote: 0,
            airborne: None,
            ground_transition: None,
            ground_mode: None,
            ground_clip: None,
            ground_authored: None,
            body: Character::new(capsule, feet),
            rig,
            facing: yaw,
            gait: Gait::Idle,
            stamina,
            sprint_on: false,
            sprint_hold: None,
            exhausted: false,
            turn_ticks: default_turn_ticks(),
            turning: None,
        }
    }

    /// Times the sprint press and turns sprint on when it was a tap.
    fn time_tap(&mut self, stride: &Stride, gaits: &Gaits) {
        if stride.sprint_pressed {
            self.sprint_hold = Some(0);
        }
        self.sprint_hold = match (self.sprint_hold, stride.sprint_held) {
            (hold, true) => Some(hold.unwrap_or(0).saturating_add(1)),
            (Some(ticks), false) => {
                if ticks <= gaits.tap {
                    self.sprint_on = true;
                }
                None
            }
            (None, false) => None,
        };
    }

    /// Picks this tick's gait from the stride and the stamina, then spends or
    /// regains stamina, and returns the gait's speed in m/s.
    pub(crate) fn pace(&mut self, stride: &Stride, moving: bool, gaits: &Gaits) -> f64 {
        self.time_tap(stride, gaits);
        if !moving {
            self.sprint_on = false;
        }
        if self.exhausted && self.stamina >= gaits.restart {
            self.exhausted = false;
        }
        let wants = self.sprint_on || stride.sprint_held;
        self.gait = if !moving {
            Gait::Idle
        } else if stride.walk_held {
            Gait::Walk
        } else if wants && !self.exhausted {
            Gait::Sprint
        } else {
            Gait::Run
        };
        if self.gait == Gait::Sprint {
            self.stamina -= gaits.drain * TICK_DT;
            if self.stamina <= 0.0 {
                self.stamina = 0.0;
                self.exhausted = true;
            }
        } else {
            self.stamina = (self.stamina + gaits.regen * TICK_DT).min(gaits.stamina);
        }
        match self.gait {
            Gait::Idle => 0.0,
            Gait::Walk => gaits.walk,
            Gait::Run => gaits.run,
            Gait::Sprint => gaits.sprint,
        }
    }

    /// Steps one tick: turns the look, picks the gait and spends or regains
    /// stamina, walks at the gait's speed relative to the camera's yaw, turns
    /// the body (with the look in first person, toward the walk by at most
    /// `turn` radians in third person), and returns the camera.
    pub fn step(
        &mut self,
        physics: &mut Physics,
        stride: &Stride,
        gaits: &Gaits,
        turn: f64,
    ) -> CameraState {
        if self.is_climbing() {
            self.move_walker(physics, stride, DVec3::ZERO);
            return self.finish(physics, DVec3::ZERO, 0.0);
        }
        let wish = self.turn_look(stride);
        let speed = self.pace(stride, wish != DVec3::ZERO, gaits);
        let movement = wish.normalize_or_zero() * speed * TICK_DT;
        if let Some(envelope) = self.creature {
            self.body.fall = if self.body.grounded {
                0.0
            } else {
                self.body.fall - crate::GRAVITY * TICK_DT
            };
            let moved = physics.move_creature(
                envelope,
                self.body.feet,
                movement + DVec3::Y * self.body.fall * TICK_DT,
            );
            self.body.feet = moved.feet;
            self.body.grounded = moved.grounded;
        } else {
            self.move_walker(physics, stride, movement);
        }
        self.finish(physics, wish, turn)
    }

    /// Applies the look and the toggle, and returns the walk direction the
    /// held keys ask for, relative to the new yaw: horizontal, not normalized.
    pub(crate) fn turn_look(&mut self, stride: &Stride) -> DVec3 {
        self.rig.look(stride.look[0], stride.look[1]);
        if stride.toggle {
            self.rig.toggle();
        }
        // Yaw 0 looks along -Z.
        let yaw = self.rig.yaw();
        let forward = DVec3::new(-libm::sin(yaw), 0.0, -libm::cos(yaw));
        let right = DVec3::new(libm::cos(yaw), 0.0, -libm::sin(yaw));
        let mut wish = DVec3::ZERO;
        for (held, dir) in [
            (stride.forward, forward),
            (stride.back, -forward),
            (stride.right, right),
            (stride.left, -right),
        ] {
            if held {
                wish += dir;
            }
        }
        wish
    }

    /// Turns the body for the walk direction `wish` and updates the camera rig.
    pub(crate) fn finish(&mut self, physics: &mut Physics, wish: DVec3, turn: f64) -> CameraState {
        let yaw = self.rig.yaw();
        if self.rig.mode() == CameraMode::ThirdPerson && wish == DVec3::ZERO && self.body.grounded {
            self.apply_turn_aim();
            if let Some(completed) = self.turning.filter(|t| t.tick >= t.duration.get()) {
                self.turning = None;
                let delta = turn_delta(self.facing, completed.target);
                if delta.abs() > TURN_HEADING_EPSILON {
                    let quarter_ticks = completed.quarter_turn_ticks.unwrap_or(completed.duration);
                    let mut next =
                        TurnState::new(self.facing, delta, completed.target, quarter_ticks);
                    if completed.swing_right_first.is_some() {
                        next.swing_right_first = Some(delta < 0.0);
                    }
                    next.queued_reaim = completed.queued_reaim;
                    next.carry_chain_speed(completed);
                    self.turning = Some(next);
                } else {
                    self.facing = completed.target;
                }
            }
            if let Some(step) = &mut self.turning {
                step.tick += 1;
                self.facing = step.heading_at(step.tick);
                if step.tick == step.duration.get() && step.reaches_target(self.facing) {
                    self.facing = step.target;
                }
            }
        } else {
            self.turning = None;
        }
        self.facing = match self.rig.mode() {
            CameraMode::FirstPerson => yaw,
            CameraMode::ThirdPerson if wish != DVec3::ZERO => {
                turn_toward(self.facing, libm::atan2(-wish.x, -wish.z), turn)
            }
            CameraMode::ThirdPerson => self.facing,
        };
        let camera = self.rig.update(self.body.feet, |from, to, r| {
            physics.sphere_cast(from, to, r)
        });
        if self.rig.mode() == CameraMode::FirstPerson {
            self.turning = None;
        }
        camera
    }
}

// Causal stair contacts: exact baked gait clocks, fixed stance supports and
// norm-preserving constrained correction. No pose evaluation occurs here.
mod stairs {
    use super::*;
    use crate::HitFilter;
    use oxel_core::Tick;
    use oxel_core::anim_state::{
        FootContact, GroundPose, GroundShape, GroundingRequest, GroundingResult, LegReach,
        StairBody, StairHistory, StairMotion, StairMotionMetric, StairSupport, StairTracks,
        sample_soles,
    };
    use oxel_core::glam::DQuat;
    const DOF: usize = 8;
    // Allow half a millimetre of reconstruction error inside the 30 mm limit.
    const CONTACT_LIMIT: f64 = 0.0295;
    type SupportCell = StairSupport;
    #[derive(Clone, Copy)]
    struct Shape {
        upper: f64,
        lower: f64,
        flex: f64,
        axis: DVec3,
        inactive_bias: DVec3,
    }

    fn beta(s: Shape, angle: f64) -> f64 {
        libm::atan2(
            s.lower * libm::sin(angle),
            s.upper + s.lower * libm::cos(angle),
        )
    }

    fn angles(v: DVec3) -> (f64, f64) {
        (
            libm::atan2(v.z, -v.y),
            libm::asin((v.x / v.length().max(1e-12)).clamp(-1.0, 1.0)),
        )
    }

    fn direction(pitch: f64, lateral: f64) -> DVec3 {
        DVec3::new(
            libm::sin(lateral),
            -libm::cos(lateral) * libm::cos(pitch),
            libm::cos(lateral) * libm::sin(pitch),
        )
    }

    #[derive(Clone, Copy)]
    struct FutureLimit {
        authored: DVec3,
        radius: f64,
    }

    #[derive(Clone)]
    struct LandingGuard {
        // A free foot may choose any of the probed treads at its next landing.
        choices: Vec<SupportCell>,
        samples: Vec<FutureLimit>,
    }

    #[derive(Clone)]
    struct Input<'a> {
        origin: DVec3,
        rotation: DQuat,
        scale: f64,
        legs: [LegReach; 2],
        shape: [Shape; 2],
        weights: [f64; 2],
        planted: [bool; 2],
        cells: [SupportCell; 2],
        recovery: [bool; 2],
        stop: [Vec<FutureLimit>; 2],
        landing: [Option<LandingGuard>; 2],
        atlas: &'a StairMotionMetric,
    }

    impl Input<'_> {
        // Recovery may use the measured interior of the patch, retaining a
        // micrometre for the exact bake's reconstruction error.
        fn inset(&self, foot: usize) -> f64 {
            if self.recovery[foot] { 1e-6 } else { 0.002 }
        }
    }

    #[derive(Clone, Copy)]
    struct Response {
        root: DVec3,
        endpoints: [DVec3; 2],
        pitch: [f64; 2],
        lateral: [f64; 2],
        motion: [StairMotion; 2],
    }

    fn response(mut p: [f64; DOF], f: &Input) -> Response {
        // The renderer ignores controls on an inactive leg. Model that operation
        // for intermediate iterates too; the legal-control box still forces the
        // published angles to zero.
        for i in 0..2 {
            if f.weights[i] == 0.0 {
                p[2 + 3 * i..5 + 3 * i].fill(0.0);
            }
        }
        let root = DVec3::new(0.0, -p[0], p[1]);
        let endpoints = std::array::from_fn(|i| {
            let leg = f.legs[i];
            let s = f.shape[i];
            let base = DVec3::from_array(leg.ankle) - DVec3::from_array(leg.hip);
            let (theta, phi) = angles(base);
            let alpha = (s.flex + p[4 + 3 * i]).clamp(-std::f64::consts::PI, std::f64::consts::PI);
            let r = (s.upper * s.upper
                + s.lower * s.lower
                + 2.0 * s.upper * s.lower * libm::cos(alpha))
            .max(0.0)
            .sqrt();
            // Apply a radius *difference*, preserving the neutral interpolated
            // marker even when a crossfade is not a rigid endpoint interpolation.
            let original_radius = (s.upper * s.upper
                + s.lower * s.lower
                + 2.0 * s.upper * s.lower * libm::cos(s.flex))
            .max(0.0)
            .sqrt();
            root + direction(theta + p[2 + 3 * i], phi + p[3 + 3 * i])
                * (base.length() + r - original_radius)
                - base
        });
        Response {
            root,
            endpoints,
            pitch: std::array::from_fn(|i| {
                p[2 + 3 * i] - beta(f.shape[i], f.shape[i].flex + p[4 + 3 * i])
                    + beta(f.shape[i], f.shape[i].flex)
            }),
            lateral: std::array::from_fn(|i| p[3 + 3 * i]),
            motion: std::array::from_fn(|i| {
                let leg = f.legs[i];
                let shape = f.shape[i];
                let (theta, phi) =
                    angles(DVec3::from_array(leg.ankle) - DVec3::from_array(leg.hip));
                let inactive = f.weights[i] == 0.0;
                StairMotion {
                    root: root.to_array(),
                    angles: [
                        theta + p[2 + 3 * i],
                        phi + p[3 + 3 * i],
                        beta(shape, shape.flex + p[4 + 3 * i]),
                    ],
                    authored_axis: shape.axis.to_array(),
                    inactive_bias: if inactive {
                        shape.inactive_bias.to_array()
                    } else {
                        [0.0; 3]
                    },
                    upper: shape.upper,
                }
            }),
        }
    }

    fn local(p: [f64; DOF], f: &Input, g: Response) -> Vec<f64> {
        let shift = if f.cells.iter().any(|c| c.gradient != [0.0; 2]) {
            0.0
        } else {
            f.legs[0].length.min(f.legs[1].length) * 0.25
        };
        let mut out = vec![-p[0], p[0] - 0.6, p[1] - shift, -p[1] - shift];
        for i in 0..2 {
            let activation = f.weights[i];
            let alpha = f.shape[i].flex + p[4 + 3 * i];
            out.extend([-alpha - std::f64::consts::PI, alpha - std::f64::consts::PI]);
            if f.planted[i] {
                out.push(-alpha);
            }
            for value in &p[2 + 3 * i..5 + 3 * i] {
                let limit = if activation == 0.0 {
                    0.0
                } else {
                    2.0 * std::f64::consts::PI
                };
                out.push(value.abs() - limit);
            }
            {
                let leg = f.legs[i];
                let toe = DVec3::from_array(leg.sole) - DVec3::from_array(leg.ankle);
                out.push(
                    (g.endpoints[i] - g.root).length()
                        - 2.0 * (leg.length + toe.length()) * activation,
                );
            }
            if f.planted[i] {
                let sole = DVec3::from_array(f.legs[i].sole);
                let at = f.origin + f.rotation * (sole + g.endpoints[i]) * f.scale;
                let c = f.cells[i];
                let surface = c.height + c.gradient[0] * at.x + c.gradient[1] * at.z;
                out.push((at.y - sole.y * f.scale - surface).abs() - CONTACT_LIMIT);
                let inset = f.inset(i);
                for (a, component) in [0, 2].into_iter().enumerate() {
                    out.extend([
                        c.axes[a][0] + inset - at[component],
                        at[component] - c.axes[a][1] + inset,
                    ]);
                }
            }
        }
        out.extend(stop_constraints(g, f));
        out
    }

    fn stop_constraints(g: Response, f: &Input) -> Vec<f64> {
        let mut out = Vec::new();
        for i in 0..2 {
            let response = f.rotation * g.endpoints[i] * f.scale;
            if let Some(landing) = &f.landing[i] {
                let residual = landing
                    .choices
                    .iter()
                    .map(|cell| {
                        landing
                            .samples
                            .iter()
                            .map(|sample| future_distance(response, *cell, 1e-6, *sample))
                            .fold(f64::NEG_INFINITY, f64::max)
                    })
                    .fold(f64::INFINITY, f64::min);
                out.push(residual);
            }
            if !f.planted[i] || f.cells[i].gradient != [0.0; 2] {
                continue;
            }
            let inset = f.inset(i);
            for sample in &f.stop[i] {
                out.push(future_distance(response, f.cells[i], inset, *sample));
            }
        }
        out
    }

    fn support_bounds(cell: SupportCell, inset: f64, authored: DVec3) -> (DVec3, DVec3) {
        let lo = DVec3::new(
            cell.axes[0][0] + inset,
            cell.height - CONTACT_LIMIT,
            cell.axes[1][0] + inset,
        ) - authored;
        let hi = DVec3::new(
            cell.axes[0][1] - inset,
            cell.height + CONTACT_LIMIT,
            cell.axes[1][1] - inset,
        ) - authored;
        (lo, hi)
    }

    fn future_distance(response: DVec3, cell: SupportCell, inset: f64, sample: FutureLimit) -> f64 {
        let (lo, hi) = support_bounds(cell, inset, sample.authored);
        if lo.cmple(hi).all() {
            response.distance(response.clamp(lo, hi)) - sample.radius
        } else {
            1.0
        }
    }

    fn edge(g: Response, f: &Input, old: Response) -> Vec<f64> {
        let bound = CONTACT_LIMIT;
        let mut out = vec![g.root.distance(old.root) * f.scale - bound];
        for i in 0..2 {
            out.push(g.endpoints[i].distance(old.endpoints[i]) * f.scale - bound);
            out.push(
                f.atlas
                    .distance(old.motion[i], g.motion[i])
                    .unwrap_or(1000.0)
                    * f.scale
                    - bound,
            );
        }
        out
    }

    fn residual_sequence(p: &[[f64; DOF]], inputs: &[Input], mut old: Response) -> f64 {
        debug_assert_eq!(p.len(), inputs.len());
        let mut worst = 0.0_f64;
        for (&at, f) in p.iter().zip(inputs) {
            let current = response(at, f);
            for value in local(at, f, current)
                .into_iter()
                .chain(edge(current, f, old))
            {
                if !value.is_finite() {
                    return f64::INFINITY;
                }
                worst = worst.max(value);
            }
            old = current;
        }
        worst
    }

    mod conic {
        use super::*;

        const ACTIVE: usize = 8;
        const BAND: usize = 2 * ACTIVE;
        const DIFFERENCE: f64 = 1e-6;

        struct Row {
            terms: Vec<(usize, f64)>,
            offset: f64,
        }

        struct Group {
            start: usize,
            dimensions: usize,
            bound: f64,
        }

        fn planted(f: &Input, i: usize) -> bool {
            f.planted[i]
        }

        fn signed_local(p: [f64; DOF], f: &Input, g: Response) -> Vec<f64> {
            let shift = if f.cells.iter().any(|c| c.gradient != [0.0; 2]) {
                0.0
            } else {
                f.legs[0].length.min(f.legs[1].length) * 0.25
            };
            let mut out = vec![-p[0], p[0] - 0.6, p[1] - shift, -p[1] - shift];
            for i in 0..2 {
                let alpha = f.shape[i].flex + p[4 + 3 * i];
                out.extend([-alpha - std::f64::consts::PI, alpha - std::f64::consts::PI]);
                if planted(f, i) {
                    out.push(-alpha);
                }
                let limit = if f.weights[i] == 0.0 {
                    0.0
                } else {
                    2.0 * std::f64::consts::PI
                };
                for value in &p[2 + 3 * i..5 + 3 * i] {
                    out.extend([value - limit, -value - limit]);
                }
                if planted(f, i) {
                    let sole = DVec3::from_array(f.legs[i].sole);
                    let at = f.origin + f.rotation * (sole + g.endpoints[i]) * f.scale;
                    let cell = f.cells[i];
                    let error = at.y
                        - sole.y * f.scale
                        - cell.height
                        - cell.gradient[0] * at.x
                        - cell.gradient[1] * at.z;
                    let bound = CONTACT_LIMIT;
                    out.extend([error - bound, -error - bound]);
                    let inset = f.inset(i);
                    for (axis, component) in [0, 2].into_iter().enumerate() {
                        out.extend([
                            cell.axes[axis][0] + inset - at[component],
                            at[component] - cell.axes[axis][1] + inset,
                        ]);
                    }
                }
            }
            out.extend(stop_constraints(g, f));
            out
        }

        fn motion(group: usize, current: Response, previous: Response, f: &Input) -> DVec3 {
            (match group {
                0 => current.root - previous.root,
                1 | 3 => current.endpoints[(group - 1) / 2] - previous.endpoints[(group - 1) / 2],
                _ => {
                    let i = (group - 2) / 2;
                    f.atlas
                        .factor(previous.motion[i], current.motion[i])
                        .unwrap_or(DVec3::splat(1000.0))
                }
            }) * f.scale
        }

        fn step(p: &[[f64; DOF]], inputs: &[Input], old: Response) -> (Vec<[f64; DOF]>, f64) {
            let responses: Vec<_> = p.iter().zip(inputs).map(|(&p, f)| response(p, f)).collect();
            let shifted: Vec<[[Response; 2]; ACTIVE]> = p
                .iter()
                .zip(inputs)
                .map(|(&p, f)| {
                    std::array::from_fn(|axis| {
                        let mut plus = p;
                        plus[axis] += DIFFERENCE;
                        let mut minus = p;
                        minus[axis] -= DIFFERENCE;
                        [response(plus, f), response(minus, f)]
                    })
                })
                .collect();
            let mut rows = Vec::new();
            let mut groups = Vec::new();
            for t in 0..p.len() {
                let mut input = inputs[t].clone();
                for foot in 0..2 {
                    let endpoint = input.rotation * responses[t].endpoints[foot] * input.scale;
                    let Some(landing) = &mut input.landing[foot] else {
                        continue;
                    };
                    let mut selected: Option<(SupportCell, f64)> = None;
                    for &cell in &landing.choices {
                        let score = landing
                            .samples
                            .iter()
                            .map(|sample| future_distance(endpoint, cell, 1e-6, *sample))
                            .fold(f64::NEG_INFINITY, f64::max);
                        if selected.is_none_or(|(before, residual)| {
                            score < residual - 1e-7
                                || ((score - residual).abs() <= 1e-7 && cell.height < before.height)
                        }) {
                            selected = Some((cell, score));
                        }
                    }
                    // Hold this branch while differentiating the subproblem:
                    // a scalar minimum can cancel opposite tread derivatives.
                    // The original nonlinear union validates every trial.
                    if let Some((cell, _)) = selected {
                        landing.choices.clear();
                        landing.choices.push(cell);
                    }
                }
                let f = &input;
                let local = signed_local(p[t], f, responses[t]);
                let derivatives: [Vec<f64>; ACTIVE] = std::array::from_fn(|axis| {
                    let mut plus = p[t];
                    plus[axis] += DIFFERENCE;
                    let mut minus = p[t];
                    minus[axis] -= DIFFERENCE;
                    let [a, b] = shifted[t][axis];
                    signed_local(plus, f, a)
                        .into_iter()
                        .zip(signed_local(minus, f, b))
                        .map(|(a, b)| (a - b) / (2.0 * DIFFERENCE))
                        .collect()
                });
                for (index, offset) in local.into_iter().enumerate().filter(|(_, r)| *r > -0.1) {
                    groups.push(Group {
                        start: rows.len(),
                        dimensions: 1,
                        bound: 0.0,
                    });
                    let terms = (0..ACTIVE)
                        .filter_map(|axis| {
                            let value = derivatives[axis][index];
                            (value != 0.0).then_some((t * ACTIVE + axis, value))
                        })
                        .collect();
                    rows.push(Row { terms, offset });
                }
                let mut vector = |value: DVec3,
                                  current: [DVec3; ACTIVE],
                                  previous: Option<[DVec3; ACTIVE]>,
                                  bound: f64| {
                    groups.push(Group {
                        start: rows.len(),
                        dimensions: 3,
                        bound,
                    });
                    for component in 0..3 {
                        let mut terms = Vec::new();
                        for axis in 0..ACTIVE {
                            if current[axis][component] != 0.0 {
                                terms.push((t * ACTIVE + axis, current[axis][component]));
                            }
                            if let Some(previous) = previous
                                && previous[axis][component] != 0.0
                            {
                                terms.push(((t - 1) * ACTIVE + axis, previous[axis][component]));
                            }
                        }
                        rows.push(Row {
                            terms,
                            offset: value[component],
                        });
                    }
                };
                let g = responses[t];
                for foot in 0..2 {
                    // The zero-angle box already describes an inactive leg exactly.
                    // A redundant nonlinear zero-radius equality has an inconsistent
                    // affine approximation at a nonzero warm start.
                    if f.weights[foot] == 0.0 {
                        continue;
                    }
                    let value = (g.endpoints[foot] - g.root) * f.scale;
                    let derivative = std::array::from_fn(|axis| {
                        let [a, b] = shifted[t][axis];
                        ((a.endpoints[foot] - a.root) - (b.endpoints[foot] - b.root)) * f.scale
                            / (2.0 * DIFFERENCE)
                    });
                    let leg = f.legs[foot];
                    let toe = DVec3::from_array(leg.sole) - DVec3::from_array(leg.ankle);
                    vector(
                        value,
                        derivative,
                        None,
                        2.0 * (leg.length + toe.length()) * f.weights[foot] * f.scale,
                    );
                }
                let prior = if t == 0 { old } else { responses[t - 1] };
                for group in 0..5 {
                    let value = motion(group, g, prior, f);
                    let derivative = std::array::from_fn(|axis| {
                        let [a, b] = shifted[t][axis];
                        (motion(group, a, prior, f) - motion(group, b, prior, f))
                            / (2.0 * DIFFERENCE)
                    });
                    let previous = (t > 0).then(|| {
                        std::array::from_fn(|axis| {
                            let [a, b] = shifted[t - 1][axis];
                            (motion(group, g, a, f) - motion(group, g, b, f)) / (2.0 * DIFFERENCE)
                        })
                    });
                    let mut bound = CONTACT_LIMIT;
                    if group == 2 || group == 4 {
                        let i = (group - 2) / 2;
                        bound -= (g.motion[i].upper - prior.motion[i].upper).abs() * f.scale;
                    }
                    vector(value, derivative, previous, bound);
                }
            }
            if groups.iter().any(|g| g.bound < 0.0) {
                return (vec![[0.0; DOF]; p.len()], f64::INFINITY);
            }
            let n = p.len() * ACTIVE;
            let mut factor = vec![[0.0; BAND]; n];
            for row in &mut factor {
                row[0] = 1e-6;
            }
            for row in &rows {
                for &(a, av) in &row.terms {
                    for &(b, bv) in &row.terms {
                        if a >= b {
                            factor[a][a - b] += av * bv;
                        }
                    }
                }
            }
            for i in 0..n {
                for j in i.saturating_sub(BAND - 1)..=i {
                    let mut value = factor[i][i - j];
                    for k in i.saturating_sub(BAND - 1)..j {
                        value -= factor[i][i - k] * factor[j][j - k];
                    }
                    if i == j && (!value.is_finite() || value <= 0.0) {
                        return (vec![[0.0; DOF]; p.len()], f64::INFINITY);
                    }
                    factor[i][i - j] = if i == j {
                        libm::sqrt(value)
                    } else {
                        value / factor[j][0]
                    };
                }
            }
            let project = |values: &mut [f64]| {
                for group in &groups {
                    let start = group.start;
                    if group.dimensions == 1 {
                        values[start] = values[start].min(0.0);
                    } else {
                        let length = DVec3::from_slice(&values[start..start + 3]).length();
                        let scale = (group.bound / length.max(1e-24)).min(1.0);
                        for value in &mut values[start..start + 3] {
                            *value *= scale;
                        }
                    }
                }
            };
            let mut z: Vec<_> = rows.iter().map(|r| r.offset).collect();
            project(&mut z);
            let mut dual = vec![0.0; rows.len()];
            let mut x = vec![0.0; n];
            let mut values = vec![0.0; rows.len()];
            let mut stationarity = vec![0.0; n];
            let mut residual = f64::INFINITY;
            for iteration in 0..2048 {
                x.fill(0.0);
                for (j, row) in rows.iter().enumerate() {
                    let rhs = z[j] - row.offset - dual[j];
                    for &(axis, value) in &row.terms {
                        x[axis] += value * rhs;
                    }
                }
                for i in 0..n {
                    for j in i.saturating_sub(BAND - 1)..i {
                        x[i] -= factor[i][i - j] * x[j];
                    }
                    x[i] /= factor[i][0];
                }
                for i in (0..n).rev() {
                    for j in i + 1..(i + BAND).min(n) {
                        x[i] -= factor[j][j - i] * x[j];
                    }
                    x[i] /= factor[i][0];
                }
                for (j, row) in rows.iter().enumerate() {
                    values[j] = row.offset
                        + row
                            .terms
                            .iter()
                            .map(|&(axis, value)| value * x[axis])
                            .sum::<f64>();
                    z[j] = values[j] + dual[j];
                }
                project(&mut z);
                residual = 0.0_f64;
                for j in 0..z.len() {
                    dual[j] += values[j] - z[j];
                    residual = residual.max((values[j] - z[j]).abs());
                }
                if residual < 1e-8 {
                    break;
                }
                if iteration % 8 == 7 {
                    stationarity.fill(0.0);
                    let mut gap = 0.0;
                    for (row, &dual) in rows.iter().zip(&dual) {
                        gap += row.offset * dual;
                        for &(axis, value) in &row.terms {
                            stationarity[axis] += value * dual;
                        }
                    }
                    for group in &groups {
                        if group.dimensions == 3 {
                            gap -= group.bound
                                * DVec3::from_slice(&dual[group.start..group.start + 3]).length();
                        }
                    }
                    let error = stationarity
                        .iter()
                        .enumerate()
                        .map(|(axis, value)| {
                            let frame = axis / ACTIVE;
                            let coordinate = axis % ACTIVE;
                            let q = p[frame][coordinate];
                            let bound = match coordinate {
                                0 => q.abs().max((0.6 - q).abs()),
                                1 => {
                                    q.abs()
                                        + inputs[frame].legs[0]
                                            .length
                                            .min(inputs[frame].legs[1].length)
                                            * 0.25
                                }
                                _ => q.abs() + 2.0 * std::f64::consts::PI,
                            };
                            value.abs() * bound
                        })
                        .sum::<f64>();
                    if gap > error + 1e-10 * dual.iter().map(|v| v.abs()).sum::<f64>().max(1.0) {
                        break;
                    }
                }
            }
            let delta = x.as_chunks::<ACTIVE>().0.to_vec();
            (delta, residual)
        }

        pub(super) fn plan(
            mut p: Vec<[f64; DOF]>,
            inputs: &[Input],
            old: Response,
        ) -> (Vec<[f64; DOF]>, f64) {
            let mut before = residual_sequence(&p, inputs, old);
            for _ in 0..80 {
                if before < 1e-7 {
                    return (p, before);
                }
                let (delta, _) = step(&p, inputs, old);
                let largest = delta.iter().flatten().fold(0.0_f64, |a, b| a.max(b.abs()));
                let mut rate = (0.1 / largest.max(0.1)).min(1.0);
                let mut accepted = false;
                for _ in 0..16 {
                    let trial: Vec<_> = p
                        .iter()
                        .zip(&delta)
                        .map(|(p, d)| std::array::from_fn(|axis| p[axis] + rate * d[axis]))
                        .collect();
                    let score = residual_sequence(&trial, inputs, old);
                    if score < before {
                        p = trial;
                        before = score;
                        accepted = true;
                        break;
                    }
                    rate *= 0.5;
                }
                if !accepted {
                    break;
                }
            }
            (p, before)
        }

        #[cfg(test)]
        mod tests {
            use super::*;
            fn atlas() -> StairMotionMetric {
                // Synthetic differential field, sufficient for the straight-leg
                // affine fixtures; production accuracy is checked on the sampled rig.
                let row = [
                    0.0, -1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0,
                    0.0, 0.0, 0.0,
                ];
                StairMotionMetric::new(Box::leak(
                    vec![row; StairMotionMetric::PITCH_COUNT * StairMotionMetric::LATERAL_COUNT]
                        .into_boxed_slice(),
                ))
            }
            fn input(atlas: &StairMotionMetric, origin: f64) -> Input<'_> {
                let leg = LegReach {
                    hip: [0.1, 0.8, 0.0],
                    ankle: [0.1, 0.0, 0.0],
                    sole: [0.1, 0.0, 0.1],
                    axis: [0.0, -1.0, 0.0],
                    inactive_bias: [0.0; 3],
                    upper: 0.4,
                    length: 0.8,
                    flex: 0.0,
                };
                Input {
                    origin: DVec3::Y * origin,
                    rotation: DQuat::IDENTITY,
                    scale: 1.0,
                    legs: [leg; 2],
                    shape: [Shape {
                        upper: 0.4,
                        lower: 0.4,
                        flex: 0.0,
                        axis: -DVec3::Y,
                        inactive_bias: DVec3::ZERO,
                    }; 2],
                    weights: [1.0; 2],
                    planted: [true; 2],
                    cells: [SupportCell {
                        height: 0.0,
                        gradient: [0.0; 2],
                        axes: [[-100.0, 100.0]; 2],
                    }; 2],
                    recovery: [false; 2],
                    stop: [Vec::new(), Vec::new()],
                    landing: [None, None],
                    atlas,
                }
            }
            #[test]
            fn zero_motion_ball_is_preserved() {
                let atlas = atlas();
                let f = input(&atlas, 0.05);
                let old = response([0.0; DOF], &f);
                let (delta, residual) = step(&[[0.0; DOF]], std::slice::from_ref(&f), old);
                assert!(residual < 1e-7, "feasible affine step rejected: {residual}");
                assert!((0.0204..=0.0296).contains(&delta[0][0]));
                assert!(response(delta[0], &f).root.length() <= 0.0295001);
            }
            #[test]
            fn inconsistent_support_and_motion_is_rejected() {
                let atlas = atlas();
                let f = input(&atlas, 0.13);
                let old = response([0.0; DOF], &f);
                let (_, residual) = step(&[[0.0; DOF]], &[f], old);
                // Required 100.5 mm lowering and allowed 29.5 mm motion conflict.
                assert!(
                    residual >= 0.035,
                    "motion ball was linearized away: {residual}"
                );
            }
            #[test]
            fn inactive_controls_do_not_create_a_false_constraint() {
                let atlas = atlas();
                let mut f = input(&atlas, 0.025);
                f.weights = [0.0; 2];
                f.planted = [false; 2];
                let old = response([0.0; DOF], &f);
                let warm = [0.0, 0.0, 0.2, 0.1, 0.3, -0.2, -0.1, 0.3];
                assert_eq!(response(warm, &f).endpoints, old.endpoints);
                let (delta, residual) = step(&[warm], &[f], old);
                assert!(
                    residual < 1e-7,
                    "inactive warm controls made the affine solve infeasible: {residual}"
                );
                for axis in 2..8 {
                    assert!((warm[axis] + delta[0][axis]).abs() < 1e-7);
                }
            }

            #[test]
            fn diagonal_future_travel_uses_the_full_norm() {
                let cell = SupportCell {
                    height: 0.0515,
                    gradient: [0.0; 2],
                    axes: [[0.022, 1.0], [-1.0, 1.0]],
                };
                let sample = FutureLimit {
                    authored: DVec3::ZERO,
                    radius: 0.0295,
                };
                // Each 22 mm component fits separately, but their vector does not.
                assert!(future_distance(DVec3::ZERO, cell, 0.0, sample) > 0.0);
                assert!(future_distance(DVec3::new(0.005, 0.005, 0.0), cell, 0.0, sample) < 0.0);
            }

            #[test]
            fn landing_between_neighbouring_treads_has_a_feasible_direction() {
                let atlas = atlas();
                let mut f = input(&atlas, 0.5);
                f.origin.z = 0.9 - 1.6 / 60.0;
                for cell in &mut f.cells {
                    cell.height = 0.5;
                    cell.axes = [[-1.0, 1.0], [0.75, 1.0]];
                }
                f.landing[0] = Some(LandingGuard {
                    choices: vec![
                        SupportCell {
                            height: 0.5,
                            gradient: [0.0; 2],
                            axes: [[-1.0, 1.0], [0.75, 1.0]],
                        },
                        SupportCell {
                            height: 0.625,
                            gradient: [0.0; 2],
                            axes: [[-1.0, 1.0], [1.0, 1.25]],
                        },
                    ],
                    samples: vec![FutureLimit {
                        authored: DVec3::new(0.1, 0.5625, 1.0),
                        radius: 0.0295,
                    }],
                });
                let old = response([0.0; DOF], &f);
                let mut witness = [0.0; DOF];
                witness[0] = 0.004;
                assert!(residual_sequence(&[witness], std::slice::from_ref(&f), old) <= 1e-7);
                assert!(can_improve(std::slice::from_ref(&f), 1e-7));
                let (p, residual) = plan(vec![[0.0; DOF]], std::slice::from_ref(&f), old);
                assert!(
                    residual <= 1e-7,
                    "known feasible landing rejected: {residual}, {p:?}"
                );
            }

            #[test]
            fn contact_search_keeps_reachable_landings_and_accounts_for_slack() {
                let atlas = atlas();
                let mut first = input(&atlas, 0.0);
                let mut next = first.clone();
                first.planted[0] = false;
                let low = first.cells[0];
                let high = SupportCell {
                    height: 0.125,
                    ..low
                };
                first.landing[0] = Some(LandingGuard {
                    choices: vec![low],
                    samples: vec![FutureLimit {
                        authored: DVec3::ZERO,
                        radius: 0.0,
                    }],
                });
                next.cells[0] = high;
                let mut frames = [first, next];
                // The two contacts and the step between them each allow 29.5 mm
                // plus the best residual so far. A 125 mm rise needs 12.17 mm extra.
                assert!(!can_improve(&frames, 0.01216));
                assert!(can_improve(&frames, 0.01217));
                frames[0].landing[0].as_mut().unwrap().choices.push(high);
                assert!(can_improve(&frames, 1e-7));
                frames[1].stop[0].push(FutureLimit {
                    authored: DVec3::Y,
                    radius: 0.1,
                });
                assert!(!can_improve(&frames, 1e-7));
            }

            #[test]
            fn rejected_hypothesis_does_not_reject_the_physical_prefix() {
                let atlas = atlas();
                let mut f = input(&atlas, 0.025);
                let old = response([0.0; DOF], &f);
                let mut cell = f.cells[0];
                cell.height = 1.0;
                f.landing[0] = Some(LandingGuard {
                    choices: vec![cell],
                    samples: vec![FutureLimit {
                        authored: DVec3::ZERO,
                        radius: 0.0295,
                    }],
                });
                assert!(residual_sequence(&[[0.0; DOF]], std::slice::from_ref(&f), old) > 0.5);
                f.landing = [None, None];
                assert_eq!(residual_sequence(&[[0.0; DOF]], &[f], old), 0.0);
            }
        }
    }
    fn cached_region(
        physics: &mut Physics,
        at: DVec3,
        cache: &mut Vec<SupportCell>,
    ) -> Option<SupportCell> {
        let hit = physics.ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)?;
        let gradient = [-hit.normal.x / hit.normal.y, -hit.normal.z / hit.normal.y];
        let height = hit.point.y - gradient[0] * hit.point.x - gradient[1] * hit.point.z;
        if let Some(cell) = cache.iter().find(|c| {
            c.gradient == gradient
                && (c.height - height).abs() < 1e-10
                && [0, 2].into_iter().enumerate().all(|(axis, component)| {
                    at[component] > c.axes[axis][0] + 0.002
                        && at[component] < c.axes[axis][1] - 0.002
                })
        }) {
            return Some(*cell);
        }
        let mut axes = [[at.x - 1.2, at.x + 1.2], [at.z - 1.2, at.z + 1.2]];
        if gradient == [0.0; 2] {
            for (axis, component) in [0, 2].into_iter().enumerate() {
                for (end, sign) in [(0, -1.0), (1, 1.0)] {
                    for j in 1..=60 {
                        let mut probe = at;
                        probe[component] += sign * f64::from(j) * 0.02;
                        if physics
                            .ray_cast(probe + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                            .is_none_or(|h| (h.point.y - height).abs() > 0.001)
                        {
                            axes[axis][end] = probe[component] - sign * 0.02;
                            break;
                        }
                    }
                }
            }
        }
        let cell = SupportCell {
            height,
            gradient,
            axes,
        };
        cache.push(cell);
        Some(cell)
    }
    #[derive(Clone)]
    struct Contact {
        foot: usize,
        start: usize,
        end: usize,
        key: (usize, u64),
        choices: Vec<SupportCell>,
    }

    // A better plan must satisfy every constraint within the current residual.
    // Bound each foot's world-space correction, relaxing distance balls to boxes.
    // The rollout has constant yaw and scale, so the edge limit also bounds the
    // change in each world axis. Only an empty intersection rules out a plan.
    fn can_improve(inputs: &[Input], residual: f64) -> bool {
        if residual >= 1.0 {
            // An empty support patch has a finite penalty in future_distance.
            return true;
        }
        let slack = residual + 1e-7;
        let travel = DVec3::splat(CONTACT_LIMIT + slack);
        for foot in 0..2 {
            let mut lo = DVec3::NEG_INFINITY;
            let mut hi = DVec3::INFINITY;
            for f in inputs {
                lo -= travel;
                hi += travel;
                let cell = f.cells[foot];
                if f.planted[foot] && cell.gradient == [0.0; 2] {
                    let inset = f.inset(foot);
                    let sole = DVec3::from_array(f.legs[foot].sole);
                    let mut authored = f.origin + f.rotation * sole * f.scale;
                    authored.y = f.origin.y;
                    let (min, max) = support_bounds(cell, inset, authored);
                    // The exact check adds the correction before translating
                    // to world coordinates. Allow for rounding at distant origins.
                    let margin = f.origin.abs() * (8.0 * f64::EPSILON) + slack;
                    lo = lo.max(min - margin);
                    hi = hi.min(max + margin);
                    for sample in &f.stop[foot] {
                        let (min, max) = support_bounds(cell, inset, sample.authored);
                        lo = lo.max(min - (sample.radius + slack));
                        hi = hi.min(max + (sample.radius + slack));
                    }
                }
                if let Some(landing) = &f.landing[foot] {
                    // The foot can land on any one tread, but it must keep that
                    // tread for every sample. Enclose all surviving choices.
                    let mut lower = DVec3::INFINITY;
                    let mut upper = DVec3::NEG_INFINITY;
                    for &choice in &landing.choices {
                        let (mut a, mut b) = (lo, hi);
                        for sample in &landing.samples {
                            let (min, max) = support_bounds(choice, 1e-6, sample.authored);
                            a = a.max(min - (sample.radius + slack));
                            b = b.min(max + (sample.radius + slack));
                        }
                        if a.cmple(b).all() {
                            lower = lower.min(a);
                            upper = upper.max(b);
                        }
                    }
                    lo = lower;
                    hi = upper;
                }
                if lo.cmpgt(hi).any() {
                    return false;
                }
            }
        }
        true
    }

    fn solve_contacts(
        seed: Vec<[f64; DOF]>,
        inputs: &mut Vec<Input<'_>>,
        contacts: &[Contact],
        old: Response,
    ) -> (Vec<[f64; DOF]>, f64) {
        let (mut p, mut residual) = conic::plan(seed, inputs, old);
        if residual <= 1e-7 {
            return (p, residual);
        }
        // The retry without stop guards may start on non-default treads.
        // A single change is reusable only while its seed and other treads match.
        let mut reuse_singles = contacts
            .iter()
            .all(|c| inputs[c.start].cells[c.foot] == c.choices[0]);
        let improve = |p: &[[f64; DOF]], alternative: &[Input], residual| {
            if !can_improve(alternative, residual) {
                return None;
            }
            let (candidate, score) = conic::plan(p.to_vec(), alternative, old);
            (score < residual).then_some((candidate, score))
        };
        'alternatives: for contact in contacts {
            for choice in contact.choices.iter().skip(1) {
                if residual <= 1e-7 {
                    break 'alternatives;
                }
                let mut alternative = inputs.clone();
                for f in alternative.iter_mut().take(contact.end).skip(contact.start) {
                    f.cells[contact.foot] = *choice;
                }
                if let Some((candidate, score)) = improve(&p, &alternative, residual) {
                    reuse_singles = false;
                    *inputs = alternative;
                    p = candidate;
                    residual = score;
                }
            }
        }
        if residual > 1e-7 {
            // Enumerate combinations lazily: no exponential branch allocation.
            let mut branch = vec![0; contacts.len()];
            loop {
                let mut alternative = inputs.clone();
                for (contact, &choice) in contacts.iter().zip(&branch) {
                    for f in alternative.iter_mut().take(contact.end).skip(contact.start) {
                        f.cells[contact.foot] = contact.choices[choice];
                    }
                }
                let repeated = reuse_singles && branch.iter().filter(|&&i| i != 0).count() == 1;
                if !repeated && let Some((candidate, score)) = improve(&p, &alternative, residual) {
                    reuse_singles = false;
                    *inputs = alternative;
                    p = candidate;
                    residual = score;
                }
                if residual <= 1e-7 {
                    break;
                }
                let mut index = branch.len();
                while index > 0 {
                    index -= 1;
                    branch[index] += 1;
                    if branch[index] < contacts[index].choices.len() {
                        break;
                    }
                    branch[index] = 0;
                }
                if branch.iter().all(|&choice| choice == 0) {
                    break;
                }
            }
        }
        (p, residual)
    }

    fn snapshot(body: Character) -> StairBody {
        StairBody {
            feet: body.feet.to_array(),
            fall: body.fall,
            grounded: body.grounded,
        }
    }

    fn forecast(
        history: &mut StairHistory,
        physics: &mut Physics,
        current: Character,
        movement: DVec3,
        tick: Tick,
        epoch: u64,
        length: usize,
    ) -> Vec<Character> {
        let capsule = [current.capsule.radius, current.capsule.height];
        let reusable = history
            .tick
            .is_some_and(|old| old.0.checked_add(1) == Some(tick.0))
            && history.epoch == epoch
            && history.movement == movement.to_array()
            && history.capsule == capsule
            && history.bodies.get(1) == Some(&snapshot(current));
        if reusable {
            history.bodies.remove(0);
        } else {
            history.bodies.clear();
            history.bodies.push(snapshot(current));
        }
        let mut bodies: Vec<_> = history
            .bodies
            .iter()
            .map(|s| Character {
                capsule: current.capsule,
                feet: DVec3::from_array(s.feet),
                fall: s.fall,
                grounded: s.grounded,
            })
            .collect();
        bodies.truncate(length + 1);
        while bodies.len() <= length {
            let mut body = bodies.last().copied().unwrap_or(current);
            body.step(physics, movement);
            bodies.push(body);
        }
        history.bodies = bodies.iter().copied().map(snapshot).collect();
        history.tick = Some(tick);
        history.epoch = epoch;
        history.movement = movement.to_array();
        history.capsule = capsule;
        bodies
    }

    pub(super) fn prepare(
        physics: &mut Physics,
        walker: Walker,
        history: &mut StairHistory,
        tracks: &StairTracks,
        request: GroundingRequest,
        movement: DVec3,
        epoch: u64,
    ) -> (oxel_core::AnimState, GroundingResult) {
        let state = request.state;
        let fresh = state.current.anim == tracks.walk
            && state.current.start == request.tick
            && state.fade_start == request.tick
            && state.fade == tracks.fade
            && state.previous.is_some_and(|p| p.anim == tracks.idle);
        let previous = fresh.then(|| history.clone());
        let result = probe(physics, walker, history, tracks, request, movement, epoch);
        if (!result.forecast_feasible || history.viability_residual > 1e-7)
            && let Some(previous) = previous
        {
            for phase in 1..tracks.frames.len() {
                let Ok(phase) = u64::try_from(phase) else {
                    continue;
                };
                let Some(start) = request.tick.0.checked_sub(phase) else {
                    continue;
                };
                let mut candidate_state = state;
                candidate_state.current.start = Tick(start);
                let mut candidate = previous.clone();
                let trial = probe(
                    physics,
                    walker,
                    &mut candidate,
                    tracks,
                    GroundingRequest {
                        state: candidate_state,
                        ..request
                    },
                    movement,
                    epoch,
                );
                if trial.feasible && trial.forecast_feasible && candidate.viability_residual <= 1e-7
                {
                    *history = candidate;
                    return (candidate_state, trial);
                }
            }
        }
        (state, result)
    }

    pub(super) fn probe(
        physics: &mut Physics,
        walker: Walker,
        history: &mut StairHistory,
        tracks: &StairTracks,
        request: GroundingRequest,
        movement: DVec3,
        epoch: u64,
    ) -> GroundingResult {
        let failed = GroundingResult {
            pose: None,
            work: 0,
            feasible: false,
            forecast_feasible: false,
        };
        if !request.scale.is_finite()
            || request.scale <= 0.0
            || !movement.is_finite()
            || walker.turning.is_some()
            || !request.active
        {
            return failed;
        }
        let previous = history.clone();
        let Some(mut candidate) =
            plan_contacts(physics, walker, history, tracks, request, movement, epoch)
        else {
            return failed;
        };
        if (candidate.2 > 1e-7 || history.viability_residual > 1e-7)
            && history.recovery != [true; 2]
        {
            // A rejected forecast can invalidate the preparation before its
            // current prefix fails. Retry from the last published response,
            // using the same occupied treads and their conservative interiors.
            let mut recovery = previous;
            recovery.recovery = [true; 2];
            if let Some(repaired) = plan_contacts(
                physics,
                walker,
                &mut recovery,
                tracks,
                request,
                movement,
                epoch,
            ) {
                let better = if repaired.3 <= 1e-7 && candidate.3 > 1e-7 {
                    true
                } else if repaired.3 <= 1e-7 && candidate.3 <= 1e-7 {
                    if repaired.2 <= 1e-7 && candidate.2 <= 1e-7 {
                        recovery.viability_residual < history.viability_residual
                    } else {
                        repaired.2 < candidate.2
                    }
                } else {
                    false
                };
                if better {
                    *history = recovery;
                    candidate = repaired;
                }
            }
        }
        let (p, input, residual, current_residual) = candidate;
        if current_residual > 1e-7 || !p.iter().all(|v| v.is_finite()) {
            return GroundingResult {
                forecast_feasible: residual <= 1e-7,
                ..failed
            };
        }
        let applied = response(p, &input);
        history.response = Some([
            applied.root.to_array(),
            applied.endpoints[0].to_array(),
            applied.endpoints[1].to_array(),
        ]);
        history.motion = Some(applied.motion);
        history.applied_tick = Some(request.tick);
        let feet = std::array::from_fn(|i| {
            let authored = DVec3::from_array(input.legs[i].sole);
            FootContact {
                yaw: 0.0,
                authored_height: authored.y,
                height_offset: applied.endpoints[i].y,
                sole: (authored + applied.endpoints[i]).to_array(),
                normal: [0.0, 1.0, 0.0],
                weight: input.weights[i],
            }
        });
        GroundingResult {
            pose: Some(GroundPose {
                shape: Some(GroundShape {
                    pelvis_z: Some(p[1]),
                    canonical: true,
                    angles: std::array::from_fn(|i| [p[2 + 3 * i], p[3 + 3 * i], p[4 + 3 * i]]),
                    response: std::array::from_fn(|i| {
                        [
                            applied.endpoints[i].x,
                            applied.endpoints[i].y,
                            applied.endpoints[i].z,
                            applied.pitch[i],
                            applied.lateral[i],
                        ]
                    }),
                }),
                flat_ticks: 0,
                origin: walker.body.feet.to_array(),
                facing: walker.facing,
                elevation: walker.body.feet.y,
                feet,
                lowering: p[0],
            }),
            work: 0,
            feasible: true,
            forecast_feasible: residual <= 1e-7,
        }
    }

    fn plan_contacts<'a>(
        physics: &mut Physics,
        walker: Walker,
        history: &mut StairHistory,
        tracks: &'a StairTracks,
        request: GroundingRequest,
        travel: DVec3,
        epoch: u64,
    ) -> Option<([f64; DOF], Input<'a>, f64, f64)> {
        let GroundingRequest {
            state, tick, scale, ..
        } = request;
        if history.clip != Some(state.current) {
            history.supports.clear();
            history.clip = Some(state.current);
        }
        if travel != DVec3::ZERO {
            history.walk_movement = travel.to_array();
        } else if history.walk_movement == [0.0; 3] && history.movement != [0.0; 3] {
            history.walk_movement = history.movement;
        }
        let rotation = DQuat::from_rotation_y(walker.facing);
        let length = if walker.gait == Gait::Idle {
            8
        } else {
            3 * tracks.frames.len()
        };
        let rollout = forecast(history, physics, walker.body, travel, tick, epoch, length);
        let mut inputs = Vec::new();
        let mut regions = Vec::new();
        let rest = tracks
            .soles
            .get(usize::try_from(tracks.walk.0).ok()?)?
            .rest_height;
        let mut occupied = history.occupied;
        for (dt, body) in rollout.into_iter().enumerate() {
            // A future fall ends supported preparation. Always construct the
            // current sample: a predicted fall cannot exempt its contacts.
            if dt > 0
                && physics
                    .ray_cast(body.feet + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                    .is_none()
            {
                break;
            }
            let at = Tick(tick.0.checked_add(u64::try_from(dt).ok()?)?);
            let legs = tracks.sample(&state, at)?;
            let (_, mut weights) = sample_soles(tracks.soles, &state, at)?;
            for i in 0..2 {
                if legs[i].sole[1] > rest[i] + 0.005 {
                    occupied[i] = None;
                }
            }
            let mut supported = [true; 2];
            let cells = std::array::from_fn(|i| {
                let point = body.feet + rotation * DVec3::from_array(legs[i].sole) * scale;
                if let Some(hit) =
                    physics.ray_cast(point + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                {
                    let gradient = [-hit.normal.x / hit.normal.y, -hit.normal.z / hit.normal.y];
                    SupportCell {
                        height: hit.point.y - gradient[0] * hit.point.x - gradient[1] * hit.point.z,
                        gradient,
                        axes: [[-1000.0, 1000.0]; 2],
                    }
                } else if let Some(cell) = occupied[i].or_else(|| {
                    body.grounded
                        .then(|| cached_region(physics, body.feet, &mut regions))
                        .flatten()
                }) {
                    // An authored marker can cross the deck edge while the
                    // corrected planted sole still occupies the deck. Keep
                    // occupied support until actual lift, and let a new foot
                    // prepare against the measured patch under the body.
                    cell
                } else {
                    supported[i] = false;
                    weights[i] = 0.0;
                    SupportCell {
                        height: 0.0,
                        gradient: [0.0; 2],
                        axes: [[-1000.0, 1000.0]; 2],
                    }
                }
            });
            let planted =
                std::array::from_fn(|i| supported[i] && legs[i].sole[1] <= rest[i] + 0.005);
            let mut stop = [Vec::new(), Vec::new()];
            let mut landing = [None, None];
            let alternate = if state.current.anim == tracks.walk {
                Some((tracks.idle, DVec3::ZERO, tracks.fade))
            } else if state.previous.is_some_and(|p| p.anim == tracks.walk)
                && at.0.saturating_sub(state.fade_start.0).saturating_add(1) < u64::from(state.fade)
                && history.walk_movement != [0.0; 3]
            {
                Some((
                    tracks.walk,
                    DVec3::from_array(history.walk_movement),
                    u32::try_from(tracks.frames.len())
                        .ok()?
                        .checked_add(tracks.fade)?,
                ))
            } else {
                None
            };
            if let Some((clip, alternative_travel, horizon)) = alternate {
                let mut stopped = state;
                stopped.play(
                    oxel_core::Clip::new(clip, Tick(at.0.checked_add(1)?)),
                    tracks.fade,
                );
                let mut stopped_body = body;
                let mut occupied = planted;
                let mut future_samples = Vec::new();
                for elapsed in 1..=horizon {
                    stopped_body.step(physics, alternative_travel);
                    if physics
                        .ray_cast(
                            stopped_body.feet + DVec3::Y,
                            -DVec3::Y,
                            2.0,
                            HitFilter::WORLD,
                        )
                        .is_none()
                    {
                        break;
                    }
                    let future =
                        tracks.sample(&stopped, Tick(at.0.checked_add(u64::from(elapsed))?))?;
                    future_samples.push((elapsed, stopped_body.feet, future));
                    for foot in 0..2 {
                        occupied[foot] &= future[foot].sole[1] <= rest[foot] + 0.005;
                        if !occupied[foot] {
                            continue;
                        }
                        let mut authored = stopped_body.feet
                            + rotation * DVec3::from_array(future[foot].sole) * scale;
                        // The planted-sole error subtracts authored height.
                        authored.y = stopped_body.feet.y;
                        stop[foot].push(FutureLimit {
                            authored,
                            radius: f64::from(elapsed) * CONTACT_LIMIT,
                        });
                    }
                }
                for foot in 0..2 {
                    // The first interval after actual lift is a new landing.
                    // It has no occupied support to keep fixed yet.
                    let mut released = !planted[foot];
                    let mut start = None;
                    let mut end = future_samples.len();
                    for (index, (_, _, legs)) in future_samples.iter().enumerate() {
                        let planted = legs[foot].sole[1] <= rest[foot] + 0.005;
                        if !planted {
                            released = true;
                            if start.is_some() {
                                end = index;
                                break;
                            }
                        } else if released && start.is_none() {
                            start = Some(index);
                        }
                    }
                    let Some(start) = start else {
                        continue;
                    };
                    let samples = &future_samples[start..end];
                    let centroid = samples
                        .iter()
                        .map(|(_, origin, legs)| {
                            *origin + rotation * DVec3::from_array(legs[foot].sole) * scale
                        })
                        .sum::<DVec3>()
                        / f64::from(u32::try_from(samples.len()).ok()?);
                    let mut choices = Vec::new();
                    for distance in [0.0, -0.2, -0.1, 0.1, 0.2] {
                        if let Some(cell) = cached_region(
                            physics,
                            centroid + rotation * DVec3::Z * distance * scale,
                            &mut regions,
                        ) && cell.gradient == [0.0; 2]
                            && !choices
                                .iter()
                                .any(|c: &SupportCell| (c.height - cell.height).abs() < 0.001)
                        {
                            choices.push(cell);
                        }
                    }
                    if choices.is_empty() {
                        continue;
                    }
                    let samples = samples
                        .iter()
                        .map(|(elapsed, origin, legs)| {
                            let mut authored =
                                *origin + rotation * DVec3::from_array(legs[foot].sole) * scale;
                            authored.y = origin.y;
                            FutureLimit {
                                authored,
                                radius: f64::from(*elapsed) * CONTACT_LIMIT,
                            }
                        })
                        .collect();
                    landing[foot] = Some(LandingGuard { choices, samples });
                }
            }
            inputs.push(Input {
                origin: body.feet,
                rotation,
                scale,
                legs,
                weights,
                planted,
                cells,
                recovery: [false; 2],
                stop,
                landing,
                shape: legs.map(|leg| Shape {
                    upper: leg.upper,
                    lower: leg.length - leg.upper,
                    flex: leg.flex,
                    axis: DVec3::from_array(leg.axis),
                    inactive_bias: DVec3::from_array(leg.inactive_bias),
                }),
                atlas: tracks.motion,
            });
        }
        let mut contacts = Vec::new();
        let mut complete = 0;
        let planted = |f: &Input, i| f.planted[i];
        for foot in 0..2 {
            if !planted(&inputs[0], foot) {
                history.occupied[foot] = None;
                history.recovery[foot] = false;
            }
            let mut start = 0;
            let mut next_complete = false;
            while start < inputs.len() {
                if !planted(&inputs[start], foot) {
                    start += 1;
                    continue;
                }
                let end = (start + 1..inputs.len())
                    .find(|&k| !planted(&inputs[k], foot))
                    .unwrap_or(inputs.len());
                let key = (foot, tick.0 + u64::try_from(start).ok()?);
                let saved = if start == 0 {
                    history.occupied[foot].or_else(|| history.supports.get(&key).copied())
                } else {
                    history.supports.get(&key).copied()
                };
                let centroid = inputs[start..end]
                    .iter()
                    .map(|f| f.origin + rotation * DVec3::from_array(f.legs[foot].sole) * scale)
                    .sum::<DVec3>()
                    / f64::from(u32::try_from(end - start).ok()?);
                let mut probe =
                    |physics: &mut Physics, point| cached_region(physics, point, &mut regions);
                let initial = saved
                    .or_else(|| probe(physics, centroid))
                    .or_else(|| {
                        let f = &inputs[start];
                        probe(
                            physics,
                            f.origin + rotation * DVec3::from_array(f.legs[foot].sole) * scale,
                        )
                    })
                    .or_else(|| {
                        let cell = inputs[start].cells[foot];
                        (cell.axes != [[-1000.0, 1000.0]; 2]).then_some(cell)
                    })?;
                let mut choices = vec![initial];
                if saved.is_none() || start > 0 {
                    // Enumerate supported treads over the complete stance,
                    // including one neighbour in each travel direction.
                    for distance in [-0.2, -0.1, 0.1, 0.2] {
                        let Some(cell) =
                            probe(physics, centroid + rotation * DVec3::Z * distance * scale)
                        else {
                            continue;
                        };
                        if !choices
                            .iter()
                            .any(|c| (c.height - cell.height).abs() < 0.001)
                        {
                            choices.push(cell);
                        }
                    }
                }
                // A higher reachable tread leaves a climbing foot ready
                // for forward movement after an unknown pause. Occupied
                // treads have one choice and cannot change mid-stance.
                if saved.is_some() {
                    choices[1..].sort_by(|a, b| b.height.total_cmp(&a.height));
                } else {
                    choices.sort_by(|a, b| b.height.total_cmp(&a.height));
                }
                contacts.push(Contact {
                    foot,
                    start,
                    end,
                    key,
                    choices,
                });
                if start > 0 && end < inputs.len() && !next_complete {
                    complete = complete.max(end);
                    next_complete = true;
                }
                start = end;
            }
        }
        // The horizon includes the entire next planted interval for both
        // feet. Its endpoint is a known lift deadline, not a fixed tick grid.
        if complete > 0 {
            inputs.truncate(complete + 1);
        }
        contacts.retain(|contact| contact.start < inputs.len());
        for contact in &contacts {
            for f in inputs.iter_mut().take(contact.end).skip(contact.start) {
                f.cells[contact.foot] = contact.choices[0];
                f.recovery[contact.foot] = contact.start == 0 && history.recovery[contact.foot];
            }
        }

        let mut old = response([0.0; DOF], &inputs[0]);
        if let (Some(previous), Some(motion)) = (history.response, history.motion) {
            old.root = DVec3::from_array(previous[0]);
            old.endpoints = [
                DVec3::from_array(previous[1]),
                DVec3::from_array(previous[2]),
            ];
            old.motion = motion;
        }
        history.controls.resize(
            inputs.len(),
            history.controls.last().copied().unwrap_or([0.0; DOF]),
        );
        let (mut p, preparation_residual) =
            solve_contacts(history.controls.clone(), &mut inputs, &contacts, old);
        let mut physical_inputs = inputs.clone();
        for input in &mut physical_inputs {
            input.stop = [Vec::new(), Vec::new()];
            input.landing = [None, None];
        }
        let mut residual = residual_sequence(&p, &physical_inputs, old);
        if preparation_residual > 1e-7 && residual > 1e-7 {
            // A hypothetical input must not displace an admissible complete
            // preparation for the input actually being applied.
            let mut nominal_inputs = physical_inputs.clone();
            let (nominal, score) = solve_contacts(
                history.controls.clone(),
                &mut nominal_inputs,
                &contacts,
                old,
            );
            if score < residual {
                p = nominal;
                residual = score;
                physical_inputs = nominal_inputs;
                for (input, physical) in inputs.iter_mut().zip(&physical_inputs) {
                    input.cells = physical.cells;
                }
            }
        }
        if residual > 1e-7 {
            // Stop viability is speculative. It must never turn a valid
            // physical current prefix into a rejected publication.
            let mut current_input = inputs[0].clone();
            current_input.stop = [Vec::new(), Vec::new()];
            current_input.landing = [None, None];
            let (current, _) = conic::plan(vec![p[0]], std::slice::from_ref(&current_input), old);
            p[0] = current[0];
            residual = residual_sequence(&p, &physical_inputs, old);
        }
        let mut current_input = inputs[0].clone();
        current_input.stop = [Vec::new(), Vec::new()];
        current_input.landing = [None, None];
        let current_residual =
            residual_sequence(&p[..1], std::slice::from_ref(&current_input), old);
        if current_residual <= 1e-7 {
            for contact in contacts {
                let cell = inputs[contact.start].cells[contact.foot];
                if contact.start == 0 {
                    history.occupied[contact.foot] = Some(cell);
                } else if residual <= 1e-7 {
                    history.supports.insert(contact.key, cell);
                }
            }
            history.controls = p[1..].to_vec();
        }
        history
            .supports
            .retain(|(_, deadline), _| *deadline > tick.0);
        history.residual = residual;
        history.viability_residual = residual_sequence(&p, &inputs, old);
        Some((p[0], current_input, residual, current_residual))
    }

    #[cfg(test)]
    mod forecast_tests {
        use super::*;

        fn moving_world(door: &oxel_world::Door) -> Physics {
            let mut physics = Physics::new();
            for x in -3..=3 {
                for z in -3..=3 {
                    physics.add_box(
                        DVec3::new(f64::from(x), -0.1, f64::from(z)),
                        DQuat::IDENTITY,
                        DVec3::new(0.5, 0.1, 0.5),
                    );
                }
            }
            for i in 0..4 {
                physics.add_box(
                    DVec3::new(0.0, f64::from(i) * 0.15, -1.0 - f64::from(i) * 0.4),
                    DQuat::IDENTITY,
                    DVec3::new(0.8, 0.075, 0.2),
                );
            }
            physics.set_door(oxel_core::EntityKey(7), door);
            physics
        }

        #[test]
        fn moving_collision_save_keeps_exact_stair_forecasts() {
            use oxel_world::{Door, Hinge};
            // A broad sweep originally isolated this geometry (case 75): on
            // the old query tree save 5 first diverged at tick 21, with the
            // actual character still identical and only the suffix differing.
            for save_tick in [5, 17, 31] {
                let mut door = Door::new(
                    Hinge {
                        pos: DVec3::new(0.0, 0.0, -1.0 + 7.0 * 0.1),
                        yaw: 75.0 * 7.3,
                        swing: 90.0,
                    },
                    DVec3::new(1.0, 2.1, 0.06),
                );
                door.toggle();
                let mut physics = moving_world(&door);
                let mut body = Character::new(
                    Capsule {
                        radius: 0.2,
                        height: 1.8,
                    },
                    DVec3::new(0.1, 0.02, 1.0),
                );
                body.grounded = true;
                let mut history = StairHistory::default();
                let mut resumed: Option<(Physics, Door, Character, StairHistory)> = None;
                for tick in 0..90 {
                    let movement = DVec3::new(0.001, 0.0, -0.02);
                    physics.step_door(oxel_core::EntityKey(7), &mut door, &[]);
                    physics.step();
                    body.step(&mut physics, movement);
                    forecast(
                        &mut history,
                        &mut physics,
                        body,
                        movement,
                        Tick(tick),
                        tick.min(30),
                        48,
                    );
                    let dump = ron::to_string(&(door, body, &history)).unwrap();
                    if let Some((p, d, b, h)) = &mut resumed {
                        p.step_door(oxel_core::EntityKey(7), d, &[]);
                        p.step();
                        // The old failure was query ordering, not pose drift.
                        assert_eq!(
                            physics.collider_poses().collect::<Vec<_>>(),
                            p.collider_poses().collect::<Vec<_>>()
                        );
                        b.step(p, movement);
                        forecast(h, p, *b, movement, Tick(tick), tick.min(30), 48);
                        assert!(
                            dump == ron::to_string(&(*d, *b, &*h)).unwrap(),
                            "save {save_tick}, tick {tick}; body equal {}, forecast equal {}",
                            body == *b,
                            history.bodies == h.bodies
                        );
                    }
                    if tick == save_tick {
                        let (d, b, h): (Door, Character, StairHistory) =
                            ron::from_str(&dump).unwrap();
                        resumed = Some((moving_world(&d), d, b, h));
                    }
                }
            }
        }

        #[test]
        fn cached_suffix_matches_fresh_controller_after_changes() {
            let mut physics = Physics::new();
            physics.add_box(
                DVec3::new(0.0, -0.1, 0.0),
                DQuat::IDENTITY,
                DVec3::new(20.0, 0.1, 20.0),
            );
            let mut current = Character::new(
                Capsule {
                    radius: 0.2,
                    height: 1.8,
                },
                DVec3::new(0.0, 0.02, 0.0),
            );
            current.grounded = true;
            let mut history = StairHistory::default();
            for tick in 0..10 {
                let movement = if tick == 5 {
                    DVec3::ZERO
                } else {
                    DVec3::Z * 0.02
                };
                let epoch = u64::from(tick >= 3);
                if tick == 3 {
                    physics.add_box(
                        DVec3::new(0.0, 1.0, 0.8),
                        DQuat::IDENTITY,
                        DVec3::new(2.0, 1.0, 0.025),
                    );
                }
                if tick == 7 {
                    current.capsule.radius = 0.25;
                }
                if tick == 8 {
                    current.feet.z -= 0.1;
                }
                let cached = forecast(
                    &mut history,
                    &mut physics,
                    current,
                    movement,
                    Tick(tick),
                    epoch,
                    48,
                );
                let mut expected = vec![current];
                for _ in 0..48 {
                    let mut body = *expected.last().unwrap();
                    body.step(&mut physics, movement);
                    expected.push(body);
                }
                assert_eq!(cached, expected, "cached controller at tick {tick}");
                if tick == 3 {
                    assert!(
                        cached.last().unwrap().feet.z < 0.6,
                        "changed collision geometry was ignored"
                    );
                }
                current.step(&mut physics, movement);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_1_SQRT_2;

    use oxel_core::camera::BLEND_TICKS;

    use super::*;

    #[test]
    fn ground_probes_flat_slope_and_missing_support() {
        let mut physics = floor();
        let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        walker.body.grounded = true;
        let soles = [DVec3::new(-0.12, 0.0, 0.0), DVec3::new(0.12, 0.0, 0.0)];
        assert_eq!(
            walker.probe_ground(&mut physics, None, soles, [1.0; 2], 1.0, None),
            None
        );
        let mut slope = Physics::new();
        slope.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            glam::DQuat::from_rotation_z(20f64.to_radians()),
            DVec3::new(2.0, 0.1, 2.0),
        );
        let mut ground = None;
        for _ in 0..30 {
            let old = ground;
            ground = walker.probe_ground(&mut slope, old, soles, [1.0; 2], 1.0, None);
            if let (Some(old), Some(new)) = (old, ground) {
                assert!((new.lowering - old.lowering).abs() <= 0.015 + 1e-12);
                for (a, b) in old.feet.into_iter().zip(new.feet) {
                    assert!((a.sole[1] - b.sole[1]).abs() <= 0.04 + 1e-12);
                }
            }
        }
        let contact = ground.unwrap();
        let tangent = libm::tan(20f64.to_radians());
        let intercept = 0.1 / libm::cos(20f64.to_radians()) - 0.1;
        for (foot, sole) in contact.feet.into_iter().zip(soles) {
            assert!((foot.sole[1] - (sole.x * tangent + intercept)).abs() < 1e-8);
            assert_eq!(foot.weight, 1.0);
        }
        walker.body.grounded = false;
        for _ in 0..4 {
            ground = walker.probe_ground(&mut slope, ground, soles, [1.0; 2], 1.0, None);
        }
        assert!(ground.unwrap().feet.iter().all(|f| f.weight == 0.0));
    }

    #[test]
    fn controller_clearance_variation_on_flat_ground_needs_no_pose() {
        for scale in [1.4 / 1.8, 1.0, 2.1 / 1.8] {
            for clearance in [0.02, 0.023, 0.025] {
                let mut physics = floor();
                let mut walker = Walker::new(BODY, DVec3::Y * clearance, 0.0, 0.0, 100.0);
                walker.body.grounded = true;
                let soles = [DVec3::new(-0.12, 0.0, 0.0), DVec3::new(0.12, 0.0, 0.0)];
                assert_eq!(
                    walker.probe_ground(&mut physics, None, soles, [1.0; 2], scale, None),
                    None
                );
            }
        }
    }

    #[test]
    fn vertical_capsule_motion_does_not_drag_the_ground_target() {
        let mut physics = floor();
        let mut walker = Walker::new(BODY, DVec3::Y * 0.1, 0.0, 0.0, 100.0);
        walker.body.grounded = true;
        let soles = [DVec3::new(-0.12, 0.0, 0.0), DVec3::new(0.12, 0.0, 0.0)];
        let mut ground = None;
        for _ in 0..20 {
            ground = walker.probe_ground(&mut physics, ground, soles, [1.0; 2], 1.0, None);
        }
        let before = ground.unwrap();
        walker.body.feet.y += 0.03;
        let after = walker
            .probe_ground(&mut physics, ground, soles, [1.0; 2], 1.0, None)
            .unwrap();
        for i in 0..2 {
            let old_world = before.elevation + before.feet[i].sole[1];
            let new_world = after.elevation + after.feet[i].sole[1];
            assert!((new_world - old_world).abs() < 1e-10);
        }
        let pelvis_motion =
            (after.elevation - after.lowering) - (before.elevation - before.lowering);
        assert!(pelvis_motion.abs() <= 0.015 + 1e-10);
        for (lowering, rise, want) in [
            (
                oxel_core::anim_state::GroundPose::MAX_LOWERING,
                0.03,
                oxel_core::anim_state::GroundPose::MAX_LOWERING,
            ),
            (0.0, -0.03, 0.0),
        ] {
            let previous = oxel_core::anim_state::GroundPose { lowering, ..before };
            walker.body.feet.y = before.elevation + rise;
            let ground = walker
                .probe_ground(&mut physics, Some(previous), soles, [1.0; 2], 1.0, None)
                .unwrap();
            assert_eq!(
                ground.lowering, want,
                "world-height easing exceeded the pose limit"
            );
        }
    }

    #[test]
    fn camera_orbit_never_requests_a_gameplay_turn() {
        let mut physics = floor();
        let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        walker.step(
            &mut physics,
            &Stride {
                toggle: true,
                ..Stride::default()
            },
            &Gaits::default(),
            0.1,
        );
        for _ in 0..30 {
            walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
        }
        for _ in 0..300 {
            walker.step(
                &mut physics,
                &Stride {
                    look: [0.02, 0.0],
                    ..Stride::default()
                },
                &Gaits::default(),
                0.1,
            );
            assert!(walker.turning.is_none());
            assert_eq!(walker.facing, 0.0);
        }
        walker.request_turn(std::f64::consts::PI);
        for _ in 0..125 {
            walker.step(
                &mut physics,
                &Stride {
                    look: [-0.03, 0.0],
                    ..Stride::default()
                },
                &Gaits::default(),
                0.1,
            );
        }
        assert!((walker.facing - std::f64::consts::PI).abs() < 1e-10);
    }

    #[test]
    fn turn_chains_finish_small_remainders_and_queue_new_headings() {
        for (degrees, remainder_ticks) in [
            (-170.0_f64, 53),
            (-130.0, 27),
            (-120.0, 20),
            (120.0, 20),
            (130.0, 27),
            (170.0, 53),
        ] {
            let mut physics = floor();
            let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
            walker.step(
                &mut physics,
                &Stride {
                    toggle: true,
                    ..Default::default()
                },
                &Gaits::default(),
                0.1,
            );
            for _ in 0..30 {
                walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
            }
            let target = degrees.to_radians();
            walker.request_turn(target);
            for _ in 0..60 {
                walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
            }
            let quarter = degrees.signum() * std::f64::consts::FRAC_PI_2;
            assert!((walker.facing - quarter).abs() < TURN_HEADING_EPSILON);
            let first = walker.turning.unwrap();
            assert_eq!(first.tick, 60);
            assert_eq!(first.duration.get(), 60);
            for _ in 0..remainder_ticks {
                assert!(walker.is_turning());
                walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
            }
            assert!(!walker.is_turning());
            assert_eq!(walker.facing, target, "remainder {degrees}");
            walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
            assert!(walker.turning.is_none());
            walker.request_turn(target + std::f64::consts::FRAC_PI_2);
            for tick in 0..185 {
                if tick == 15 {
                    walker.request_turn(target - 0.2);
                }
                walker.step(
                    &mut physics,
                    &Stride {
                        look: [0.03, 0.0],
                        ..Default::default()
                    },
                    &Gaits::default(),
                    0.1,
                );
            }
            assert!(
                (walker.facing - (target - 0.2)).abs() < 1e-10,
                "queued {degrees}"
            );
            assert!(walker.turning.is_none());
        }
    }

    #[test]
    fn turn_chain_carries_heading_speed_across_the_pair_boundary() {
        let mut failures = Vec::new();
        // The short 40-degree remainder needs a higher bound at both fast
        // rates. With a fixed first sample and a stop after the last, each
        // speed is bounded by the rise from the first and the fall to zero.
        // The least bounds that cover 40 degrees are 8.74 and 2.95 deg/tick.
        // Round the measured chained-turn speeds up for the uncapped defaults.
        // The cap permits 1.15625 deg from an incoming 1.5 deg/tick at 92°.
        for (duration, degrees, remainder_ticks, boundary_limit, allowed_jump) in [
            (10, 130.0_f64, 4, 0.01, Some(8.741)),
            (10, 170.0, 9, 0.01, None),
            (10, 180.0, 10, 0.01, None),
            (15, 130.0, 7, 0.01, Some(2.952)),
            (15, 170.0, 13, 0.01, None),
            (15, 180.0, 15, 0.01, None),
            (30, 180.0, 30, 0.01, None),
            (60, 130.0, 27, 0.01, Some(0.209722325)),
            (60, 170.0, 53, 0.01, Some(0.112077674)),
            (60, 92.0, 4, 0.35, Some(0.57)),
        ] {
            for direction in [-1.0, 1.0] {
                let mut physics = floor();
                let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
                let gaits = Gaits::default();
                let idle = Stride::default();
                walker.turn_ticks = NonZeroU32::new(duration).unwrap();
                walker.step(
                    &mut physics,
                    &Stride {
                        toggle: true,
                        ..idle
                    },
                    &gaits,
                    0.1,
                );
                let target = direction * degrees.to_radians();
                walker.request_turn(target);
                let mut previous_speed: Option<f64> = None;
                let mut first_pair_jump = 0.0_f64;
                let mut first_pair_speeds = Vec::new();
                for _ in 0..duration {
                    let previous = walker.facing;
                    walker.step(&mut physics, &idle, &gaits, 0.1);
                    let speed = direction * turn_delta(previous, walker.facing).to_degrees();
                    if let Some(old) = previous_speed {
                        first_pair_jump = first_pair_jump.max((speed - old).abs());
                    }
                    previous_speed = Some(speed);
                    first_pair_speeds.push(speed);
                }
                let boundary = walker.facing;
                let quarter = direction * std::f64::consts::FRAC_PI_2;
                assert!((boundary - quarter).abs() < TURN_HEADING_EPSILON);
                let mut previous_speed = previous_speed.unwrap();
                let mut boundary_jump = 0.0;
                let mut chained_jump = 0.0_f64;
                let mut full_quarter_difference = 0.0_f64;
                for (tick, first_speed) in first_pair_speeds[..remainder_ticks].iter().enumerate() {
                    assert!(walker.is_turning());
                    let previous = walker.facing;
                    walker.step(&mut physics, &idle, &gaits, 0.1);
                    let speed = direction * turn_delta(previous, walker.facing).to_degrees();
                    assert!(speed > 0.0);
                    if degrees == 180.0 {
                        full_quarter_difference =
                            full_quarter_difference.max((speed - first_speed).abs());
                    }
                    let jump = (speed - previous_speed).abs();
                    chained_jump = chained_jump.max(jump);
                    previous_speed = speed;
                    if tick == 0 {
                        boundary_jump = jump;
                        let restored: Walker =
                            ron::from_str(&ron::to_string(&walker).unwrap()).unwrap();
                        assert_eq!(walker.turning, restored.turning);
                        assert_eq!(walker.facing, restored.facing);
                        walker = restored;
                    }
                }
                assert!(!walker.is_turning());
                assert_eq!(walker.facing, target);
                let stop_jump = previous_speed;
                walker.step(&mut physics, &idle, &gaits, 0.1);
                assert_eq!(walker.facing, target);
                chained_jump = chained_jump.max(stop_jump);
                let limit = allowed_jump.unwrap_or(first_pair_jump);
                let case = format!(
                    "{duration} ticks, {:+} degrees: boundary {boundary_jump:.9}, first pair {first_pair_jump:.9}, chained pair {chained_jump:.9}, stop {stop_jump:.9} deg/tick (limit {limit:.9}), full-quarter difference {full_quarter_difference:.9}",
                    direction * degrees
                );
                println!("{case}");
                if boundary_jump > boundary_limit
                    || chained_jump > limit + 1e-9
                    || full_quarter_difference > 1e-9
                {
                    failures.push(case);
                }
            }
        }
        assert!(
            failures.is_empty(),
            "heading speed jumps:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn turn_retargets_follow_the_short_arc_from_the_current_heading() {
        for (duration, retarget_at, degrees, finish) in [
            (60, 45, -150.0_f64, 140),
            (60, 45, -180.0, 120),
            (60, 45, 180.0, 120),
            (15, 11, -143.0, 36),
            (60, 45, 10.0, 83),
            (60, 45, 30.0, 70),
        ] {
            let mut physics = floor();
            let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
            let gaits = Gaits::default();
            let idle = Stride::default();
            walker.turn_ticks = NonZeroU32::new(duration).unwrap();
            walker.step(
                &mut physics,
                &Stride {
                    toggle: true,
                    ..idle
                },
                &gaits,
                0.1,
            );
            for _ in 0..30 {
                walker.step(&mut physics, &idle, &gaits, 0.1);
            }
            walker.request_turn(std::f64::consts::FRAC_PI_2);
            for _ in 0..retarget_at {
                walker.step(&mut physics, &idle, &gaits, 0.1);
                assert!(walker.is_turning());
            }
            let target = degrees.to_radians();
            let start = walker.facing;
            let short_arc = turn_delta(start, target);
            let mut travelled = 0.0;
            walker.request_turn(target);
            walker.request_turn(target);
            assert_eq!(walker.facing, start);
            for tick in retarget_at + 1..=finish {
                let previous = walker.facing;
                walker.step(&mut physics, &idle, &gaits, 0.1);
                let change = turn_delta(previous, walker.facing);
                assert!(
                    change * short_arc > 0.0,
                    "turn to {degrees} degrees moved away from the target at tick {tick}"
                );
                assert!(
                    change.abs() < 1.52 * std::f64::consts::FRAC_PI_2 / f64::from(duration),
                    "{duration} ticks per quarter, target {degrees}, tick {tick}: {} degrees/tick",
                    change.to_degrees()
                );
                travelled += change;
                assert_eq!(walker.is_turning(), tick < finish, "target {degrees}");
            }
            assert_eq!(walker.facing, target);
            assert!((travelled - short_arc).abs() < 1e-10, "target {degrees}");
        }
    }

    #[test]
    fn turn_reaims_continue_on_either_side_of_a_pair_boundary() {
        // Remaining ticks for each aim, one row per boundary offset. The
        // last row's reversal to zero needs a quarter turn and a four-tick
        // remainder. At the boundary the reversal needs just the quarter turn.
        let aims = [0.0_f64, 50.0, 60.0, 89.0, 91.0, 131.0];
        for (duration, remaining_ticks) in [
            (
                10,
                [
                    [10, 4, 4, 4, 5, 6],
                    [10, 4, 4, 4, 4, 5],
                    [14, 5, 4, 4, 4, 7],
                ],
            ),
            (
                15,
                [
                    [15, 6, 5, 4, 5, 8],
                    [15, 7, 5, 4, 4, 7],
                    [19, 7, 5, 4, 4, 10],
                ],
            ),
            (
                60,
                [
                    [59, 26, 19, 4, 5, 28],
                    [60, 27, 20, 4, 4, 27],
                    [64, 28, 21, 4, 4, 30],
                ],
            ),
        ] {
            for (reaim_at, ticks) in (duration - 1..=duration + 1).zip(remaining_ticks) {
                for direction in [-1.0_f64, 1.0] {
                    let mut physics = floor();
                    let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
                    let gaits = Gaits::default();
                    let idle = Stride::default();
                    walker.turn_ticks = NonZeroU32::new(duration).unwrap();
                    walker.step(
                        &mut physics,
                        &Stride {
                            toggle: true,
                            ..idle
                        },
                        &gaits,
                        0.1,
                    );
                    walker.request_turn(direction * 130.0_f64.to_radians());
                    for _ in 0..reaim_at {
                        walker.step(&mut physics, &idle, &gaits, 0.1);
                    }
                    for (degrees, expected) in aims.into_iter().zip(ticks) {
                        let target = direction * degrees.to_radians();
                        let mut reaimed = walker;
                        reaimed.request_turn(target);
                        assert!(
                            reaimed.is_turning(),
                            "{duration} ticks, re-aim to {} degrees at tick {reaim_at}",
                            direction * degrees
                        );
                        let mut elapsed = 0;
                        while reaimed.is_turning() && elapsed < 2 * duration {
                            reaimed.step(&mut physics, &idle, &gaits, 0.1);
                            elapsed += 1;
                        }
                        assert!(!reaimed.is_turning());
                        assert_eq!(reaimed.facing, target);
                        assert_eq!(
                            elapsed,
                            expected,
                            "{duration} ticks per quarter, re-aim to {} degrees at tick {reaim_at}",
                            direction * degrees
                        );
                    }
                    let start = walker.facing;
                    walker.request_turn(start + direction * 0.01_f64.to_radians());
                    assert!(!walker.is_turning());
                    walker.step(&mut physics, &idle, &gaits, 0.1);
                    assert!(!walker.is_turning());
                    assert_eq!(walker.facing, start);
                }
            }
        }
    }

    #[test]
    fn turn_reaims_scale_the_arc_and_carry_forward_heading_speed() {
        for (duration, retarget_ticks, remainder_ticks, speed_jump_limit) in
            [(10, 4, 4, 5.4), (15, 4, 4, 2.0), (60, 10, 13, 0.2)]
        {
            let mut physics = floor();
            let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
            let gaits = Gaits::default();
            let idle = Stride::default();
            walker.turn_ticks = NonZeroU32::new(duration).unwrap();
            walker.step(
                &mut physics,
                &Stride {
                    toggle: true,
                    ..idle
                },
                &gaits,
                0.1,
            );
            walker.request_turn(std::f64::consts::FRAC_PI_2);
            let mut previous = walker.facing;
            for _ in 0..duration / 2 {
                previous = walker.facing;
                walker.step(&mut physics, &idle, &gaits, 0.1);
            }
            let current = walker.facing;
            let before = (current - previous).to_degrees();
            let target = 60.0_f64.to_radians();
            walker.request_turn(target);
            walker.step(&mut physics, &idle, &gaits, 0.1);
            let after = (walker.facing - current).to_degrees();
            assert!(
                (after - before).abs() <= speed_jump_limit,
                "{duration} ticks: {before} to {after} degrees/tick"
            );
            let mut chained = walker;
            let next_target = 80.0_f64.to_radians();
            chained.request_turn(next_target);
            for _ in 1..retarget_ticks {
                assert!(walker.is_turning());
                walker.step(&mut physics, &idle, &gaits, 0.1);
            }
            assert!(
                !walker.is_turning(),
                "{duration} ticks: expected to finish after {retarget_ticks} ticks"
            );
            assert_eq!(walker.facing, target);
            println!(
                "{duration} ticks per quarter: {before:.3} to {after:.3} degrees/tick, {retarget_ticks} ticks for the retarget"
            );
            for _ in 1..retarget_ticks {
                chained.step(&mut physics, &idle, &gaits, 0.1);
            }
            assert!((chained.facing - target).abs() < 1e-10);
            for _ in 0..remainder_ticks {
                assert!(chained.is_turning());
                chained.step(&mut physics, &idle, &gaits, 0.1);
            }
            assert!(!chained.is_turning());
            assert_eq!(chained.facing, next_target);
        }
    }

    #[test]
    fn turn_reaims_in_one_tick_use_only_the_latest_heading() {
        for duration in [10, 15, 60] {
            let mut physics = floor();
            let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
            let gaits = Gaits::default();
            let idle = Stride::default();
            walker.turn_ticks = NonZeroU32::new(duration).unwrap();
            walker.step(
                &mut physics,
                &Stride {
                    toggle: true,
                    ..idle
                },
                &gaits,
                0.1,
            );
            let original = std::f64::consts::FRAC_PI_2;
            walker.request_turn(original);
            for _ in 0..duration / 2 {
                walker.step(&mut physics, &idle, &gaits, 0.1);
            }
            let start = walker.facing;
            let reverse = start - 10.0_f64.to_radians();
            let ahead = start + 10.0_f64.to_radians();
            let tiny = start + 0.01_f64.to_radians();
            for (first, last) in [
                (reverse, ahead),
                (ahead, reverse),
                (reverse, reverse),
                (reverse, original),
                (tiny, ahead),
                (reverse, tiny),
            ] {
                let mut expected = walker;
                expected.request_turn(last);
                let mut actual = walker;
                actual.request_turn(first);
                actual.request_turn(last);
                assert_eq!(actual.is_turning(), last != tiny);
                assert_eq!(actual.is_turning(), expected.is_turning());
                let mut restored: Walker =
                    ron::from_str(&ron::to_string(&actual).unwrap()).unwrap();
                for _ in 0..=duration {
                    actual.step(&mut physics, &idle, &gaits, 0.1);
                    expected.step(&mut physics, &idle, &gaits, 0.1);
                    restored.step(&mut physics, &idle, &gaits, 0.1);
                    assert_eq!(
                        actual, expected,
                        "{duration} ticks, first {first}, last {last}"
                    );
                    assert_eq!(restored, actual);
                }
                assert_eq!(actual.facing, if last == tiny { start } else { last });
                assert!(!actual.is_turning());
            }
        }
    }

    #[test]
    fn turn_reaims_ahead_stop_at_the_target_without_overshoot() {
        for (duration, short_ticks, remainder_ticks) in [(10, 4, 4), (15, 4, 4), (60, 10, 13)] {
            for (degrees, finish) in [
                (60.0_f64, duration / 2 + short_ticks),
                (110.0, duration + remainder_ticks),
            ] {
                let mut physics = floor();
                let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
                let gaits = Gaits::default();
                let idle = Stride::default();
                walker.turn_ticks = NonZeroU32::new(duration).unwrap();
                walker.step(
                    &mut physics,
                    &Stride {
                        toggle: true,
                        ..idle
                    },
                    &gaits,
                    0.1,
                );
                walker.request_turn(std::f64::consts::FRAC_PI_2);
                let reaim_at = duration / 2;
                for _ in 0..reaim_at {
                    walker.step(&mut physics, &idle, &gaits, 0.1);
                }
                let target = degrees.to_radians();
                let start = walker.facing;
                if duration == 60 {
                    assert!((start - 45.0_f64.to_radians()).abs() < 1e-10);
                }
                walker.request_turn(target);
                walker.request_turn(target);
                assert_eq!(walker.facing, start);
                let mut travelled = 0.0;
                for tick in reaim_at + 1..=finish {
                    let before = walker.facing;
                    walker.step(&mut physics, &idle, &gaits, 0.1);
                    let change = walker.facing - before;
                    assert!(
                        change > 0.0,
                        "{duration} ticks, {degrees} degrees: moved back"
                    );
                    // Rounding 20 degrees to 13 ticks at the default rate
                    // raises the eased peak slightly above 1.5 times the rate.
                    assert!(change <= 1.55 * std::f64::consts::FRAC_PI_2 / f64::from(duration));
                    assert!(
                        walker.facing <= target,
                        "{duration} ticks, {degrees} degrees: overshot"
                    );
                    assert_eq!(walker.is_turning(), tick < finish);
                    travelled += change;
                }
                assert_eq!(walker.facing, target);
                assert!((travelled - (target - start)).abs() < 1e-10);
            }
        }
    }

    #[test]
    fn turn_requests_cancel_a_new_pair_or_an_active_turn() {
        for duration in [10, 15, 60] {
            for (advance, offset) in [
                (0, 10.0_f64),
                (duration / 2, 0.0),
                (duration / 2, 0.01),
                (duration, -0.01),
            ] {
                let mut physics = floor();
                let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
                let gaits = Gaits::default();
                let idle = Stride::default();
                walker.turn_ticks = NonZeroU32::new(duration).unwrap();
                walker.step(
                    &mut physics,
                    &Stride {
                        toggle: true,
                        ..idle
                    },
                    &gaits,
                    0.1,
                );
                walker.request_turn(10.0_f64.to_radians());
                assert!(!walker.is_turning());
                walker.request_turn(std::f64::consts::PI);
                for _ in 0..advance {
                    walker.step(&mut physics, &idle, &gaits, 0.1);
                }
                if advance == duration / 2 {
                    walker.request_turn(-10.0_f64.to_radians());
                }
                assert!(walker.is_turning());
                let start = walker.facing;
                walker.request_turn(start + offset.to_radians());
                assert!(
                    !walker.is_turning(),
                    "{duration} ticks, advance {advance}, offset {offset}"
                );
                for _ in 0..=duration {
                    walker.step(&mut physics, &idle, &gaits, 0.1);
                    assert_eq!(walker.facing, start);
                    assert!(walker.turning.is_none());
                }
            }
        }
    }

    #[test]
    fn turn_requests_before_the_first_step_use_only_the_latest_heading() {
        for degrees in [-10.0_f64, -90.0] {
            let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
            let mut expected = walker;
            walker.request_turn(std::f64::consts::FRAC_PI_2);
            assert!(walker.is_turning());
            walker.request_turn(degrees.to_radians());
            expected.request_turn(degrees.to_radians());
            assert_eq!(walker.turning, expected.turning);
            assert_eq!(walker.is_turning(), degrees == -90.0);
        }
    }

    #[test]
    fn old_turn_state_loads_at_default_duration() {
        let saved = "(from:0.0,angle:1.57,target:1.57,tick:15,soles:None)";
        let turn: TurnState = ron::from_str(saved).unwrap();
        assert_eq!(turn.duration.get(), 60);
        assert_eq!(ron::to_string(&turn).unwrap(), saved);

        let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        walker.turning = Some(turn);
        let saved = ron::to_string(&walker).unwrap();
        assert!(!saved.contains("turn_ticks"));
        let restored: Walker = ron::from_str(&saved).unwrap();
        assert_eq!(restored.turn_ticks.get(), 60);
        assert_eq!(restored, walker);
    }

    #[test]
    fn turn_signal_clears_on_mode_or_support_change() {
        for lose_support in [false, true] {
            let mut physics = floor();
            let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
            let toggle = Stride {
                toggle: true,
                ..Default::default()
            };
            walker.step(&mut physics, &toggle, &Gaits::default(), 0.1);
            walker.request_turn(std::f64::consts::FRAC_PI_2);
            walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
            assert!(walker.is_turning());
            if lose_support {
                walker.body.grounded = false;
                walker.finish(&mut physics, DVec3::ZERO, 0.1);
            } else {
                walker.step(&mut physics, &toggle, &Gaits::default(), 0.1);
                assert_eq!(walker.rig.mode(), CameraMode::ThirdPerson);
                assert!(walker.is_turning());
                walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
                assert_eq!(walker.rig.mode(), CameraMode::FirstPerson);
            }
            assert!(!walker.is_turning());
        }
    }

    #[test]
    fn quarter_turn_keeps_the_planted_targets_fixed() {
        let mut physics = floor();
        let mut walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        walker.step(
            &mut physics,
            &Stride {
                toggle: true,
                ..Stride::default()
            },
            &Gaits::default(),
            0.1,
        );
        walker.request_turn(std::f64::consts::FRAC_PI_2);
        walker.step(
            &mut physics,
            &Stride {
                ..Stride::default()
            },
            &Gaits::default(),
            0.1,
        );
        assert!(walker.turning.is_some());
        let soles = [DVec3::new(-0.12, 0.0, -0.08), DVec3::new(0.12, 0.0, -0.08)];
        let mut ground = None;
        let mut previous: Option<[DVec3; 2]> = None;
        let mut slide: f64 = 0.0;
        for tick in 1..=60 {
            ground = walker.probe_ground(&mut physics, ground, soles, [1.0; 2], 1.0, None);
            let contact = ground.unwrap();
            let rotation = glam::DQuat::from_rotation_y(walker.facing);
            let world = contact
                .feet
                .map(|f| walker.body.feet + rotation * DVec3::from_array(f.sole));
            if let Some(previous) = previous {
                let planted = if tick <= 30 { 1 } else { 0 };
                slide += (world[planted] - previous[planted]).with_y(0.0).length();
            }
            previous = Some(world);
            if tick < 60 {
                walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
            }
        }
        assert!(slide < 0.05, "planted targets slid {slide} m");
        assert!((walker.facing - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    }

    fn floor() -> Physics {
        let mut p = Physics::new();
        p.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            glam::DQuat::IDENTITY,
            DVec3::new(20.0, 0.1, 20.0),
        );
        p
    }

    const BODY: Capsule = Capsule {
        radius: 0.3,
        height: 1.8,
    };

    #[test]
    fn retired_walker_fields_are_ignored_without_resetting_transition() {
        use oxel_core::anim_state::{GroundSupportMode, GroundingTransition};
        for (numeric, mode) in [
            (0, GroundSupportMode::Inactive),
            (1, GroundSupportMode::Ordinary),
            (2, GroundSupportMode::ProceduralTurn),
        ] {
            let mut baseline = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
            baseline.ground_mode = Some(mode);
            baseline.ground_transition = Some(GroundingTransition {
                from: None,
                authored: [[0.1, 0.2, 0.3]; 2],
                elapsed: 4,
            });
            let saved = ron::to_string(&baseline).unwrap();
            assert!(saved.contains(&format!("ground_mode:Some({numeric})")));
            // Serialize with the preserved original declaration: unlike a
            // synthetic unknown-field payload, this is valid old-schema RON.
            let mut original: super::legacy_walker_save::Walker = ron::from_str(&saved).unwrap();
            let motion = [super::legacy_motion::GroundMotion::default(); 2];
            original.ground_lod = Some(super::legacy_history::GroundingLod {
                progress: 16,
                fallback: None,
                motion: Some(motion),
            });
            original.ground_plan = Some(super::legacy_history::GroundPlanHistory {
                tick: oxel_core::Tick(12),
                controls: [[0.125; 8]; 17],
                movement: [0.01, 0.0, -0.02],
                residual: 0.001,
                current_residual: 0.001,
                current_feasible: true,
                work: 17,
                motion,
            });
            let old = ron::to_string(&original).unwrap();
            let decoded: super::legacy_walker_save::Walker = ron::from_str(&old).unwrap();
            assert_eq!(original, decoded);
            let mut loaded: Walker = ron::from_str(&old).unwrap();
            assert_eq!(ron::to_string(&loaded).unwrap(), saved);
            let mut first = floor();
            let mut second = floor();
            for _ in 0..16 {
                baseline.step(&mut first, &Stride::default(), &RUN3, 0.1);
                loaded.step(&mut second, &Stride::default(), &RUN3, 0.1);
                assert_eq!(
                    ron::to_string(&loaded).unwrap(),
                    ron::to_string(&baseline).unwrap()
                );
            }
            let again: Walker = ron::from_str(&ron::to_string(&loaded).unwrap()).unwrap();
            assert_eq!(
                ron::to_string(&again).unwrap(),
                ron::to_string(&baseline).unwrap()
            );
        }
    }

    /// Runs at 3 m/s, which the movement tests measure against.
    const RUN3: Gaits = Gaits {
        walk: 1.6,
        run: 3.0,
        sprint: 6.0,
        stamina: 100.0,
        drain: 12.5,
        regen: 8.33,
        restart: 70.0,
        tap: 15,
    };

    /// A floor wide enough to sprint across for minutes.
    fn wide_floor() -> Physics {
        let mut p = Physics::new();
        p.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            glam::DQuat::IDENTITY,
            DVec3::new(5000.0, 0.1, 5000.0),
        );
        p
    }

    /// Forward, plus sprint pressed, sprint held and walk held as given.
    fn ahead(sprint_pressed: bool, sprint_held: bool, walk_held: bool) -> Stride {
        Stride {
            forward: true,
            sprint_pressed,
            sprint_held,
            walk_held,
            ..Stride::default()
        }
    }

    /// Steps `ticks` times with `stride` and returns each tick's gait.
    fn gaits(w: &mut Walker, p: &mut Physics, stride: &Stride, ticks: u32) -> Vec<Gait> {
        (0..ticks)
            .map(|_| {
                w.step(p, stride, &Gaits::default(), 0.1);
                w.gait
            })
            .collect()
    }

    fn fresh() -> Walker {
        Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, Gaits::default().stamina)
    }

    #[test]
    fn each_gait_moves_at_its_set_speed() {
        let run = ahead(false, false, false);
        let held = ahead(false, true, false);
        let cases = [
            (
                "idle",
                Stride::default(),
                Stride::default(),
                Gait::Idle,
                0.0,
            ),
            ("run", run, run, Gait::Run, 3.5),
            (
                "walk",
                ahead(false, false, true),
                ahead(false, false, true),
                Gait::Walk,
                1.6,
            ),
            (
                "sprint held",
                ahead(true, true, false),
                held,
                Gait::Sprint,
                6.0,
            ),
            (
                "walk over sprint",
                ahead(true, true, true),
                ahead(false, true, true),
                Gait::Walk,
                1.6,
            ),
            // Pressed and released within the first tick.
            ("tapped", ahead(true, false, false), run, Gait::Sprint, 6.0),
        ];
        for (name, first, rest, gait, speed) in cases {
            let mut p = wide_floor();
            let mut w = fresh();
            let seen = gaits(&mut w, &mut p, &first, 1);
            let seen = [seen, gaits(&mut w, &mut p, &rest, 59)].concat();
            assert!(seen.iter().all(|&g| g == gait), "{name}: {seen:?}");
            let flat = DVec3::new(w.body.feet.x, 0.0, w.body.feet.z);
            assert!(
                (flat.length() - speed).abs() < 0.05,
                "{name}: {}",
                w.body.feet
            );
        }
        // Other settings move at their own speeds.
        let mut p = wide_floor();
        let mut w = fresh();
        let slow = Gaits {
            sprint: 2.0,
            ..Gaits::default()
        };
        for _ in 0..60 {
            w.step(&mut p, &ahead(false, true, false), &slow, 0.1);
        }
        assert!((-w.body.feet.z - 2.0).abs() < 0.05, "{}", w.body.feet);
    }

    #[test]
    fn holding_sprint_sprints_and_releasing_runs() {
        let tap = Gaits::default().tap;
        // Held for one tick past a tap, the press is a hold: releasing runs.
        // Held for exactly a tap, it keeps sprinting after the release.
        for (held_for, after) in [(tap + 1, Gait::Run), (tap, Gait::Sprint), (1, Gait::Sprint)] {
            let mut p = wide_floor();
            let mut w = fresh();
            let held = gaits(&mut w, &mut p, &ahead(true, true, false), 1);
            let rest = gaits(&mut w, &mut p, &ahead(false, true, false), held_for - 1);
            let held = [held, rest].concat();
            assert!(
                u32::try_from(held.len()) == Ok(held_for)
                    && held.iter().all(|&g| g == Gait::Sprint),
                "{held_for}: {held:?}"
            );
            assert_eq!(
                gaits(&mut w, &mut p, &ahead(false, false, false), 5),
                vec![after; 5],
                "held {held_for} ticks"
            );
        }
    }

    #[test]
    fn a_tap_sprints_until_movement_stops() {
        let mut p = wide_floor();
        let mut w = fresh();
        assert_eq!(
            gaits(&mut w, &mut p, &ahead(true, true, false), 1),
            [Gait::Sprint]
        );
        assert_eq!(
            gaits(&mut w, &mut p, &ahead(false, false, false), 120),
            vec![Gait::Sprint; 120]
        );
        // Walking holds the sprint back without turning it off.
        assert_eq!(
            gaits(&mut w, &mut p, &ahead(false, false, true), 10),
            vec![Gait::Walk; 10]
        );
        assert_eq!(
            gaits(&mut w, &mut p, &ahead(false, false, false), 10),
            vec![Gait::Sprint; 10]
        );
        // One tick without walk input turns it off.
        assert_eq!(gaits(&mut w, &mut p, &Stride::default(), 1), [Gait::Idle]);
        assert!(!w.sprint_on);
        assert_eq!(
            gaits(&mut w, &mut p, &ahead(false, false, false), 10),
            vec![Gait::Run; 10]
        );
        // Opposite keys that cancel are no movement either.
        gaits(&mut w, &mut p, &ahead(true, true, false), 1);
        let cancel = Stride {
            back: true,
            ..ahead(false, false, false)
        };
        assert_eq!(gaits(&mut w, &mut p, &cancel, 1), [Gait::Idle]);
        assert!(!w.sprint_on);
    }

    #[test]
    fn stamina_drains_while_sprinting_and_regenerates_otherwise() {
        let set = Gaits::default();
        let tick = |rate: f64| rate / 60.0;
        let cases = [
            ("sprint", ahead(false, true, false), -tick(set.drain)),
            ("run", ahead(false, false, false), tick(set.regen)),
            ("walk", ahead(false, true, true), tick(set.regen)),
            ("idle", Stride::default(), tick(set.regen)),
        ];
        for (name, stride, per_tick) in cases {
            let mut p = wide_floor();
            let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 50.0);
            for n in 1..=120 {
                w.step(&mut p, &stride, &set, 0.1);
                let want = 50.0 + per_tick * f64::from(n);
                assert!(
                    (w.stamina - want).abs() < 1e-9,
                    "{name} tick {n}: {}",
                    w.stamina
                );
            }
        }
        // Regeneration stops at full.
        let mut p = wide_floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 99.9);
        gaits(&mut w, &mut p, &Stride::default(), 60);
        assert_eq!(w.stamina, set.stamina);
    }

    /// Ticks until the gait first differs from the last tick's, at most `limit`.
    fn ticks_until_change(w: &mut Walker, p: &mut Physics, stride: &Stride, limit: u32) -> u32 {
        let from = w.gait;
        for n in 1..=limit {
            w.step(p, stride, &Gaits::default(), 0.1);
            if w.gait != from {
                return n;
            }
        }
        panic!("still {from:?} after {limit} ticks");
    }

    #[test]
    fn running_out_stops_sprinting_until_seventy_then_a_kept_sprint_resumes() {
        // A tap held on, and Shift held throughout: both resume by themselves.
        for (name, press, keep) in [
            (
                "tapped",
                ahead(true, false, false),
                ahead(false, false, false),
            ),
            ("held", ahead(true, true, false), ahead(false, true, false)),
        ] {
            let mut p = wide_floor();
            let mut w = fresh();
            gaits(&mut w, &mut p, &press, 1);
            // 100 at 12.5 a second is 8 s: 480 ticks, the press's included.
            let sprinted = ticks_until_change(&mut w, &mut p, &keep, 600);
            assert!((479..=481).contains(&sprinted), "{name}: {sprinted}");
            assert_eq!(w.gait, Gait::Run, "{name}");
            assert!(w.exhausted, "{name}");
            // The exhausting tick spent the last of it; this one regained a tick's worth.
            assert!(
                (w.stamina - 8.33 / 60.0).abs() < 1e-9,
                "{name}: {}",
                w.stamina
            );
            // 70 at 8.33 a second takes about 8.4 s.
            let ran = ticks_until_change(&mut w, &mut p, &keep, 1000);
            assert!((504..=506).contains(&ran), "{name}: {ran}");
            assert_eq!(w.gait, Gait::Sprint, "{name}");
            assert!(!w.exhausted, "{name}");
        }
    }

    #[test]
    fn sprint_cannot_restart_below_seventy() {
        let mut p = wide_floor();
        let mut w = fresh();
        gaits(&mut w, &mut p, &ahead(true, false, false), 1);
        ticks_until_change(&mut w, &mut p, &ahead(false, false, false), 600);
        assert!(w.exhausted);
        // Stopping turns sprint off; pressing and holding it again below 70 runs.
        gaits(&mut w, &mut p, &Stride::default(), 1);
        while w.stamina < 69.0 {
            let seen = gaits(&mut w, &mut p, &ahead(true, true, false), 1);
            assert_eq!(seen, [Gait::Run], "at {}", w.stamina);
        }
        // Once back at 70 the held sprint starts.
        let seen = gaits(&mut w, &mut p, &ahead(false, true, false), 120);
        let first = seen
            .iter()
            .position(|&g| g == Gait::Sprint)
            .expect("sprints again");
        assert!(seen[first..].iter().all(|&g| g == Gait::Sprint), "{seen:?}");
        assert!(w.stamina < 70.0 && !w.exhausted);
    }

    /// A mixed walk over a ledge in both camera modes, as `{:?}` of the
    /// walker's state every 50 ticks.
    fn mixed_walk() -> Vec<String> {
        let mut p = floor();
        p.add_box(
            DVec3::new(0.0, 0.1, -4.0),
            glam::DQuat::IDENTITY,
            DVec3::new(3.0, 0.1, 1.0),
        );
        let mut w = Walker::new(BODY, DVec3::new(0.2, 0.5, 0.1), 0.3, -0.1, 80.0);
        let mut out = Vec::new();
        for n in 0u32..400 {
            let stride = Stride {
                look: [0.004 * f64::from(n % 7) - 0.01, 0.002],
                toggle: n == 120 || n == 300,
                forward: n % 90 < 70,
                back: false,
                left: n % 130 > 100,
                right: n % 170 < 20,
                sprint_pressed: n == 30 || n == 200,
                sprint_held: (200..260).contains(&n),
                walk_held: (330..360).contains(&n),
                ..Stride::default()
            };
            w.step(&mut p, &stride, &Gaits::default(), 0.1);
            if n % 50 == 49 {
                out.push(format!(
                    "{:?} {:?} {:?} {:?}",
                    w.body, w.facing, w.gait, w.stamina
                ));
            }
        }
        out
    }

    /// Recorded from `Walker::step` before swimming was added: games that
    /// never enter water must keep moving exactly as they did. The floating
    /// origin (`Physics::with_floating_origin`) is off here, as in every
    /// world made with `Physics::new`, so these stay as they were too.
    #[test]
    fn walking_matches_the_recorded_walk_exactly() {
        let body = |x: &str, y: &str, z: &str| {
            format!(
                "Character {{ capsule: Capsule {{ radius: 0.3, height: 1.8 }}, \
                 feet: DVec3({x}, {y}, {z}), fall: 0.0, grounded: true }}"
            )
        };
        let want = [
            (
                body(
                    "-0.16690830123011513",
                    "0.2199999999999996",
                    "-3.301707754471775",
                ),
                "0.38800000000000007 Sprint 79.99833333333356",
            ),
            (
                body(
                    "-1.222080351216781",
                    "0.019999999999996864",
                    "-5.658150110227038",
                ),
                "0.48000000000000015 Run 79.99666666666712",
            ),
            (
                body(
                    "-3.504161803433618",
                    "0.019999999999999584",
                    "-7.145575165681091",
                ),
                "0.5760000000000002 Run 86.93833333333401",
            ),
            (
                body(
                    "-3.649565997848541",
                    "0.020099999999997516",
                    "-9.008621193076937",
                ),
                "0.6760000000000003 Run 93.8800000000009",
            ),
            (
                body(
                    "-7.584575305033749",
                    "0.019999999999984634",
                    "-11.384722196849312",
                ),
                "1.5653981633974485 Sprint 83.46333333333448",
            ),
            (
                body(
                    "-9.603390093181822",
                    "0.019999999999104862",
                    "-11.817408432541944",
                ),
                "0.8880000000000005 Run 86.9333333333347",
            ),
            (
                body(
                    "-11.058907491680888",
                    "0.01999999999999774",
                    "-13.258821880035493",
                ),
                "1.0000000000000004 Walk 93.87500000000159",
            ),
            (
                body(
                    "-13.11492378377313",
                    "0.01999999702962032",
                    "-13.371022705007876",
                ),
                "1.0880000000000005 Run 100.0",
            ),
        ]
        .map(|(b, rest)| format!("{b} {rest}"));
        assert_eq!(mixed_walk(), want);
    }

    #[test]
    fn walks_relative_to_the_look_and_faces_it_in_first_person() {
        let mut p = floor();
        // Looking a quarter turn left: forward is -X.
        let mut w = Walker::new(BODY, DVec3::ZERO, std::f64::consts::FRAC_PI_2, 0.0, 100.0);
        let walk = Stride {
            forward: true,
            ..Stride::default()
        };
        for _ in 0..60 {
            w.step(&mut p, &walk, &RUN3, 0.1);
        }
        assert!((w.body.feet.x + 3.0).abs() < 0.05, "{}", w.body.feet);
        assert!(w.body.feet.z.abs() < 0.01, "{}", w.body.feet);
        assert_eq!(w.facing, w.rig.yaw());
    }

    #[test]
    fn third_person_turns_the_body_toward_the_walk_at_a_capped_rate() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        let toggle = Stride {
            toggle: true,
            ..Stride::default()
        };
        w.step(&mut p, &toggle, &RUN3, 0.1);
        // Step right: the body should turn toward -pi/2, 0.1 rad a tick.
        let right = Stride {
            right: true,
            ..Stride::default()
        };
        w.step(&mut p, &right, &RUN3, 0.1);
        assert!((w.facing + 0.1).abs() < 1e-12, "{}", w.facing);
        for _ in 0..30 {
            w.step(&mut p, &right, &RUN3, 0.1);
        }
        assert!(
            (w.facing + std::f64::consts::FRAC_PI_2).abs() < 1e-9,
            "{}",
            w.facing
        );
        // Standing still keeps the heading.
        w.step(&mut p, &Stride::default(), &RUN3, 0.1);
        assert!((w.facing + std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        assert_eq!(w.rig.yaw(), 0.0, "the look stays where it was");
    }

    #[test]
    fn opposite_keys_cancel() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.3, 0.0, 100.0);
        let both = Stride {
            forward: true,
            back: true,
            left: true,
            right: true,
            ..Stride::default()
        };
        for _ in 0..30 {
            w.step(&mut p, &both, &RUN3, 0.1);
        }
        assert!(
            w.body.feet.x.abs() < 1e-9 && w.body.feet.z.abs() < 1e-9,
            "{}",
            w.body.feet
        );
    }

    #[test]
    fn diagonal_walking_keeps_the_speed() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        let diagonal = Stride {
            forward: true,
            right: true,
            ..Stride::default()
        };
        for _ in 0..60 {
            w.step(&mut p, &diagonal, &RUN3, 0.1);
        }
        let flat = DVec3::new(w.body.feet.x, 0.0, w.body.feet.z);
        assert!((flat.length() - 3.0).abs() < 0.05, "{}", w.body.feet);
        assert!((w.body.feet.x - flat.length() * FRAC_1_SQRT_2).abs() < 1e-9);
        assert!((w.body.feet.z + flat.length() * FRAC_1_SQRT_2).abs() < 1e-9);
    }

    #[test]
    fn first_person_puts_the_camera_at_the_eyes() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::new(1.0, 0.0, 2.0), 0.4, -0.2, 100.0);
        let camera = w.step(&mut p, &Stride::default(), &RUN3, 0.1);
        assert_eq!(camera.pos, w.body.feet + DVec3::Y * w.rig.first.eye_height);
        assert_eq!((camera.yaw, camera.pitch), (0.4, -0.2));
    }

    #[test]
    fn the_boom_stops_short_of_a_wall_behind() {
        // Looking along -Z, the third-person camera swings out behind, to +Z.
        let toggle = Stride {
            toggle: true,
            ..Stride::default()
        };
        let mut ends = Vec::new();
        for wall in [false, true] {
            let mut p = floor();
            if wall {
                // Its near face is 1 m behind the feet.
                p.add_box(
                    DVec3::new(0.0, 1.5, 1.2),
                    glam::DQuat::IDENTITY,
                    DVec3::new(5.0, 1.5, 0.2),
                );
            }
            let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
            let mut camera = w.step(&mut p, &toggle, &RUN3, 0.1);
            for _ in 0..15 {
                camera = w.step(&mut p, &Stride::default(), &RUN3, 0.1);
            }
            ends.push(camera.pos.z);
        }
        let radius = PlayerRig::default().third.radius;
        assert!(
            ends[0] > 2.5,
            "an open floor gives the full boom: {}",
            ends[0]
        );
        assert!(
            ends[1] > 0.0 && ends[1] <= 1.0 - radius + 1e-6,
            "the wall stops the boom: {}",
            ends[1]
        );
    }

    #[test]
    fn the_body_follows_the_mode_the_camera_shows() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        let step_right = |toggle| Stride {
            toggle,
            right: true,
            ..Stride::default()
        };
        // The toggle tick still faces the look: the mode changes inside the
        // camera update, after the body has turned.
        w.step(&mut p, &step_right(true), &RUN3, 0.1);
        assert_eq!(w.facing, 0.0);
        w.step(&mut p, &step_right(false), &RUN3, 0.1);
        assert!(
            (w.facing + 0.1).abs() < 1e-12,
            "third person turns: {}",
            w.facing
        );
        for _ in 0..BLEND_TICKS {
            w.step(&mut p, &step_right(false), &RUN3, 0.1);
        }
        // Back to first person: while the boom shrinks over the blend the
        // camera still shows third person, so the body keeps turning toward
        // the walk; once the camera is at the eyes, it faces the look.
        let before = w.facing;
        // The toggle tick is the first of the blend's ticks.
        w.step(&mut p, &step_right(true), &RUN3, 0.1);
        for tick in 1..BLEND_TICKS {
            assert_eq!(w.rig.mode(), CameraMode::ThirdPerson, "blend tick {tick}");
            w.step(&mut p, &step_right(false), &RUN3, 0.1);
        }
        assert!(
            w.facing < before,
            "kept turning toward the walk: {before} -> {}",
            w.facing
        );
        assert_eq!(w.rig.mode(), CameraMode::FirstPerson);
        w.step(&mut p, &step_right(false), &RUN3, 0.1);
        assert_eq!(w.facing, w.rig.yaw());
    }
}
