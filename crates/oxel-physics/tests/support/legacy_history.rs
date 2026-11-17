//! Preserved planner history; runtime stairs own their separate certificate.
use super::legacy_motion::GroundMotion;
use oxel_core::Tick;
use oxel_core::anim_state::GroundPose;
use serde::{Deserialize, Serialize};

/// Simulation-only preparation for the next contact solve. Save this with the
/// walker; snapshots carry only [`GroundPose`], never the forecast.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundPlanHistory {
    /// Tick at which the forecast was prepared.
    pub tick: Tick,
    /// Pelvis and leg controls for the current tick and sixteen forecast ticks.
    pub controls: [[f64; 8]; 17],
    /// Current requested horizontal travel in world metres per tick.
    pub movement: [f64; 3],
    /// Maximum nonlinear forecast constraint violation after the solve.
    pub residual: f64,
    /// Current-tick prefix violation. A failed speculative suffix is retained
    /// only as a seed; only an independently admissible prefix may be applied.
    pub current_residual: f64,
    /// Whether the current prefix has legal controls and meets 28 mm support
    /// and response guards, retaining 2 mm for baked-geometry uncertainty.
    pub current_feasible: bool,
    /// Deterministic work: forecast, factorization, splitting sweeps and trials.
    pub work: u32,
    /// Baked differential-metric state of the applied correction.
    pub motion: [GroundMotion; 2],
}

/// Saved planner/fallback transition. Both modes use authored-relative
/// controls, so switches can be bounded in the same response space.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundingLod {
    /// Full-planner weight, in thirty-two equal tick steps.
    pub progress: u8,
    /// Independent history for the cheap terrain probes.
    pub fallback: Option<GroundPose>,
    /// Previous applied differential state, including neutral IK bias.
    pub motion: Option<[GroundMotion; 2]>,
}
