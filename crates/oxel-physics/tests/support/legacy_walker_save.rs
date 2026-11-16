//! Original pre-retirement Walker save declaration, retained for compatibility fixtures.
use crate::{
    Character,
    walker::{Gait, TurnState},
};
use oxel_core::PlayerRig;
use serde::{Deserialize, Serialize};
/// A capsule character, camera rig, heading and gait.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Walker {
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
    pub ground_mode: Option<u8>,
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
    /// An idle turn, absent from unchanged saves and dumps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turning: Option<TurnState>,
    /// Legacy planner history; conventional probes clear it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_plan: Option<super::legacy_history::GroundPlanHistory>,
    /// Legacy planner-detail transition; conventional probes clear it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_lod: Option<super::legacy_history::GroundingLod>,
}
