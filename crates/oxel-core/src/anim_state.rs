//! Animation state: which clips a character plays, not its pose.
//!
//! The simulation owns one [`AnimState`] per character and hands it to the
//! renderer in snapshots; the renderer samples it with `oxel-anim`. Nothing
//! here computes bones, so the simulation never depends on `oxel-anim`.

use oxel_asset::AnimId;
use serde::{Deserialize, Serialize};

use crate::sim::Tick;

/// Conventional contact support mode, retaining the original save encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum GroundSupportMode {
    /// Terrain correction is fading to neutral.
    Inactive,
    /// Ordinary authored gait contacts.
    Ordinary,
    /// Procedural turning contacts.
    ProceduralTurn,
}

impl TryFrom<u8> for GroundSupportMode {
    type Error = &'static str;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Inactive),
            1 => Ok(Self::Ordinary),
            2 => Ok(Self::ProceduralTurn),
            _ => Err("invalid ground support mode; expected 0, 1 or 2"),
        }
    }
}

impl From<GroundSupportMode> for u8 {
    fn from(value: GroundSupportMode) -> Self {
        match value {
            GroundSupportMode::Inactive => 0,
            GroundSupportMode::Ordinary => 1,
            GroundSupportMode::ProceduralTurn => 2,
        }
    }
}

/// A foot contact in body axes, in metres before instance scaling.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootContact {
    /// Foot yaw relative to the body, preserving orientation during a turn.
    pub yaw: f64,
    /// Authored marker height before terrain or procedural turn correction.
    pub authored_height: f64,
    /// Eased terrain height relative to the authored marker height.
    pub height_offset: f64,
    /// Sole target relative to the character's feet, x right and -z forward.
    pub sole: [f64; 3],
    /// Unit surface normal in body axes.
    pub normal: [f64; 3],
    /// Correction weight, eased by the simulation; zero during swing.
    pub weight: f64,
}

/// Snapshot-only inputs to terrain pose correction, never sampled bones.
/// Games omit this record on flat terrain to retain their original dumps.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundPose {
    /// Authored-relative leg adjustments, absent for procedural turn targets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<GroundShape>,
    /// Consecutive flat-support ticks before releasing terrain correction.
    pub flat_ticks: u8,
    /// Body origin when targets were computed, for world-space stance anchors.
    pub origin: [f64; 3],
    /// Body heading when targets were computed.
    pub facing: f64,
    /// Body elevation when contacts were computed, for easing in world space.
    pub elevation: f64,
    /// Left and right foot contacts, in that order.
    pub feet: [FootContact; 2],
    /// Downward pelvis displacement in metres, between zero and 0.6.
    pub lowering: f64,
}

/// Compact contact controls and their previous scalar response for smoothing.
/// These contain no sampled pose or bone transforms.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundShape {
    /// Fore/aft pelvis displacement in body metres for stair contacts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pelvis_z: Option<f64>,
    /// Use the baked forward leg plane even for zero angular correction.
    /// Stair motion certificates include this plane's neutral residual.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub canonical: bool,
    /// Per-leg changes to reach pitch, lateral angle and signed flex, in radians.
    pub angles: [[f64; 3]; 2],
    /// Per-leg sole displacement (xyz), thigh pitch change and lateral change.
    /// Stored with the contacts so save/load preserves the motion constraint.
    pub response: [[f64; 5]; 2],
}

/// Support-probe inputs for one character and animation tick.
#[derive(Clone, Copy, Debug)]
pub struct GroundingRequest {
    /// Animation clocks to sample from baked geometry.
    pub state: AnimState,
    /// Simulation tick, never a render interpolation time.
    pub tick: Tick,
    /// Body-to-world scale.
    pub scale: f64,
    /// Deferred planner selection; conventional probes ignore this field.
    pub planned: bool,
    /// Whether the character is walking or wading; other modes fade to neutral.
    pub active: bool,
    /// Deferred planner work limit; conventional probes require no solver work.
    pub work_limit: u32,
}

/// Current contact result and the deterministic work charged to its policy.
#[derive(Clone, Copy, Debug)]
pub struct GroundingResult {
    /// Compact renderer input, omitted when neutral.
    pub pose: Option<GroundPose>,
    /// Solver work performed; always zero for conventional probes.
    pub work: u32,
    /// Whether the probe returned a finite current correction.
    pub feasible: bool,
    /// Deferred planner forecast status; false for conventional probes.
    pub forecast_feasible: bool,
}

/// Exact integer-tick geometry for one idle/walk stair gait and its fades.
/// Build this with `oxel_anim::bake_stair_geometry`; playback only indexes it.
#[derive(Clone, Copy, Debug)]
pub struct StairTracks {
    /// Stationary clip, whose leg geometry must be constant.
    pub idle: AnimId,
    /// Looping walking clip with unit playback speed.
    pub walk: AnimId,
    /// Fixed transition duration in ticks.
    pub fade: u32,
    /// Unchanging idle reach geometry.
    pub rest: [LegReach; 2],
    /// Walking geometry, excluding the repeated endpoint.
    pub frames: &'static [[LegReach; 2]],
    /// Idle-to-walk geometry indexed by walk phase, then fade elapsed.
    pub start: &'static [[LegReach; 2]],
    /// Walk-to-idle geometry indexed by walk phase, then fade elapsed.
    pub stop: &'static [[LegReach; 2]],
    /// Existing sole-weight tracks, indexed by animation ID.
    pub soles: &'static [SoleTrack],
    /// Correction differential field baked alongside these tracks.
    pub motion: &'static StairMotionMetric,
}

impl StairTracks {
    /// Looks up exact composed geometry. Unsupported clocks return `None`.
    pub fn sample(&self, state: &AnimState, tick: Tick) -> Option<[LegReach; 2]> {
        let phase = |clip: Clip| {
            (clip.speed == 1.0 && !self.frames.is_empty())
                .then(|| usize::try_from(tick.0.saturating_sub(clip.start.0)).ok())
                .flatten()
                .map(|n| n % self.frames.len())
        };
        if state.current.anim != self.idle && state.current.anim != self.walk {
            return None;
        }
        if let Some(previous) = state.previous
            && tick.0.saturating_sub(state.fade_start.0) < u64::from(state.fade)
        {
            if state.fade != self.fade || previous.speed != 1.0 || state.current.speed != 1.0 {
                return None;
            }
            let elapsed = usize::try_from(tick.0.saturating_sub(state.fade_start.0)).ok()?;
            let width = usize::try_from(self.fade).ok()?.checked_add(1)?;
            if state.current.anim == self.walk && previous.anim == self.idle {
                self.start
                    .get(
                        phase(state.current)?
                            .checked_mul(width)?
                            .checked_add(elapsed)?,
                    )
                    .copied()
            } else if state.current.anim == self.idle && previous.anim == self.walk {
                self.stop
                    .get(phase(previous)?.checked_mul(width)?.checked_add(elapsed)?)
                    .copied()
            } else {
                None
            }
        } else if state.current.anim == self.walk {
            self.frames.get(phase(state.current)?).copied()
        } else if state.current.speed == 1.0 {
            Some(self.rest)
        } else {
            None
        }
    }
}

/// A probed support patch in world coordinates, retained for one stance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StairSupport {
    /// Height at the world origin.
    pub height: f64,
    /// Plane derivatives along world X and Z.
    pub gradient: [f64; 2],
    /// Conservative world X/Z bounds of the probed patch.
    pub axes: [[f64; 2]; 2],
}

/// Capsule forecast state; contains no animation pose or bone data.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StairBody {
    /// Feet position in world metres.
    pub feet: [f64; 3],
    /// Vertical velocity in metres per second.
    pub fall: f64,
    /// Whether the controller has support.
    pub grounded: bool,
}

/// Saved causal stair preparation. Snapshots carry only the current contacts.
/// A game saves this alongside its walker and increments its collision epoch
/// whenever geometry changes, invalidating the speculative controller suffix.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StairHistory {
    /// Unoccupied support choices keyed by foot and absolute landing tick.
    pub supports: std::collections::BTreeMap<(usize, u64), StairSupport>,
    /// Fixed support of each currently planted foot.
    pub occupied: [Option<StairSupport>; 2],
    /// Occupied stances using the measured interior instead of an extra inset
    /// after an interrupted input invalidated their preparation. Cleared at lift.
    #[serde(default)]
    pub recovery: [bool; 2],
    /// Tick of the last correction actually returned as feasible. Speculative
    /// controls and rejected candidates never advance this publication clock.
    #[serde(default)]
    pub applied_tick: Option<Tick>,
    /// Clip identity and clock of the previous preparation.
    pub clip: Option<Clip>,
    /// Warm controls: lowering, pelvis Z, and three angles per leg.
    pub controls: Vec<[f64; 8]>,
    /// Previously applied root and sole displacements in body axes.
    pub response: Option<[[f64; 3]; 3]>,
    /// Previously applied differential states, including neutral-plane bias.
    pub motion: Option<[StairMotion; 2]>,
    /// Tick of the cached controller suffix.
    pub tick: Option<Tick>,
    /// Collision-geometry revision of the cached suffix.
    pub epoch: u64,
    /// Requested travel used by the cached suffix.
    pub movement: [f64; 3],
    /// Capsule radius and height used by the cached suffix.
    pub capsule: [f64; 2],
    /// Exact continued-current-input controller states.
    pub bodies: Vec<StairBody>,
    /// Last requested walking travel, used to prepare a possible return during
    /// an interrupted idle fade without reading later input.
    #[serde(default)]
    pub walk_movement: [f64; 3],
    /// Last complete-forecast violation in world metres.
    pub residual: f64,
    /// Combined alternate-input preparation violation, kept separate from the
    /// physical forecast under the current input.
    #[serde(default)]
    pub viability_residual: f64,
}

/// Saved start and elapsed ticks of a conventional grounding transition.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundingTransition {
    /// Published contacts at the transition start, absent for neutral pose.
    pub from: Option<GroundPose>,
    /// Authored sole markers when the published start contacts were sampled.
    pub authored: [[f64; 3]; 2],
    /// Ticks already blended, from zero through eight.
    pub elapsed: u8,
}

/// Scalar state used to measure correction motion with a baked differential
/// field. It contains no evaluated bone transforms or posed joint positions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StairMotion {
    /// Pelvis translation in body metres.
    pub root: [f64; 3],
    /// Absolute reach pitch, lateral direction and thigh bend angle.
    pub angles: [f64; 3],
    /// Authored upper-leg unit axis, sampled from the build-time table.
    pub authored_axis: [f64; 3],
    /// Baked neutral-plane residual when IK is inactive.
    pub inactive_bias: [f64; 3],
    /// Upper-leg length in body metres.
    pub upper: f64,
}

/// Build-time differential field for correction-motion validation. Games
/// obtain its basis with `oxel_anim::bake_stair_motion` alongside sole tracks.
#[derive(Clone, Copy, Debug)]
pub struct StairMotionMetric {
    basis: &'static [[f64; 18]],
}

impl StairMotionMetric {
    /// Pitch samples across the reachable humanoid-leg domain.
    pub const PITCH_COUNT: usize = 125;
    /// Lateral samples across the reachable humanoid-leg domain.
    pub const LATERAL_COUNT: usize = 49;
    /// First pitch sample, in radians.
    pub const PITCH_MIN: f64 = -1.55;
    /// First lateral sample, in radians.
    pub const LATERAL_MIN: f64 = -0.6;
    /// Sample spacing in radians.
    pub const STEP: f64 = 0.025;

    /// Wraps baked basis data. Invalid dimensions are rejected by `distance`.
    pub const fn new(basis: &'static [[f64; 18]]) -> Self {
        Self { basis }
    }

    // Let the character solver compile the metric with its own optimization level.
    #[inline]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "Coordinates are checked inside the finite table before indexing"
    )]
    fn jacobian(&self, q: [f64; 3]) -> Option<[crate::glam::DVec3; 3]> {
        use crate::glam::DVec3;
        let x = (q[0] - Self::PITCH_MIN) / Self::STEP;
        let y = (q[1] - Self::LATERAL_MIN) / Self::STEP;
        if !(0.0..=124.0).contains(&x) || !(0.0..=48.0).contains(&y) {
            return None;
        }
        let i = (x as usize).min(Self::PITCH_COUNT - 2);
        let j = (y as usize).min(Self::LATERAL_COUNT - 2);
        let a = x - f64::from(u32::try_from(i).ok()?);
        let b = y - f64::from(u32::try_from(j).ok()?);
        let lookup = |i: usize, j: usize| self.basis.get(i * Self::LATERAL_COUNT + j);
        let corners = [
            lookup(i, j)?,
            lookup(i + 1, j)?,
            lookup(i, j + 1)?,
            lookup(i + 1, j + 1)?,
        ];
        let basis: [DVec3; 6] = std::array::from_fn(|k| {
            let v = |c: usize| {
                DVec3::new(
                    corners[c][k * 3],
                    corners[c][k * 3 + 1],
                    corners[c][k * 3 + 2],
                )
            };
            v(0).lerp(v(1), a).lerp(v(2).lerp(v(3), a), b)
        });
        let cosine = crate::libm::cos(q[2]);
        let sine = crate::libm::sin(q[2]);
        Some([
            basis[2] * cosine + basis[3] * sine,
            basis[4] * cosine + basis[5] * sine,
            -basis[0] * sine + basis[1] * cosine,
        ])
    }

    /// Integrates a scalar motion metric with two Gauss points. Returns no
    /// estimate outside the baked domain or for non-finite data.
    #[inline]
    pub fn distance(&self, old: StairMotion, new: StairMotion) -> Option<f64> {
        use crate::glam::DVec3;
        if self.basis.len() != Self::PITCH_COUNT * Self::LATERAL_COUNT {
            return None;
        }
        let delta: [f64; 3] = std::array::from_fn(|i| new.angles[i] - old.angles[i]);
        let middle: [f64; 3] = std::array::from_fn(|i| (new.angles[i] + old.angles[i]) * 0.5);
        let offset = 0.5 / crate::libm::sqrt(3.0);
        let first = self.jacobian(std::array::from_fn(|i| middle[i] - delta[i] * offset))?;
        let second = self.jacobian(std::array::from_fn(|i| middle[i] + delta[i] * offset))?;
        let j: [DVec3; 3] = std::array::from_fn(|i| (first[i] + second[i]) * 0.5);
        let a = new.upper;
        let base = DVec3::from_array(new.root)
            - DVec3::from_array(old.root)
            - a * (DVec3::from_array(new.authored_axis) - DVec3::from_array(old.authored_axis))
            + a * (DVec3::from_array(new.inactive_bias) - DVec3::from_array(old.inactive_bias));
        let mut squared = base.length_squared();
        for i in 0..3 {
            squared += 2.0 * a * base.dot(j[i]) * delta[i];
            for k in 0..3 {
                squared += a * a * j[i].dot(j[k]) * delta[i] * delta[k];
            }
        }
        let distance = crate::libm::sqrt(squared.max(0.0)) + (new.upper - old.upper).abs();
        (squared.is_finite() && distance.is_finite()).then_some(distance)
    }

    /// Vector factor of the differential metric, preserving its norm ball
    /// when linearizing contact constraints. This is not a posed joint.
    /// Returns `None` outside the baked domain or for non-finite data.
    #[inline]
    pub fn factor(&self, old: StairMotion, new: StairMotion) -> Option<crate::glam::DVec3> {
        use crate::glam::DVec3;
        if self.basis.len() != Self::PITCH_COUNT * Self::LATERAL_COUNT {
            return None;
        }
        let delta: [f64; 3] = std::array::from_fn(|i| new.angles[i] - old.angles[i]);
        let middle: [f64; 3] = std::array::from_fn(|i| (new.angles[i] + old.angles[i]) * 0.5);
        let offset = 0.5 / crate::libm::sqrt(3.0);
        let first = self.jacobian(std::array::from_fn(|i| middle[i] - delta[i] * offset))?;
        let second = self.jacobian(std::array::from_fn(|i| middle[i] + delta[i] * offset))?;
        let mut value = DVec3::from_array(new.root)
            - DVec3::from_array(old.root)
            - new.upper
                * (DVec3::from_array(new.authored_axis) - DVec3::from_array(old.authored_axis))
            + new.upper
                * (DVec3::from_array(new.inactive_bias) - DVec3::from_array(old.inactive_bias));
        for i in 0..3 {
            value += new.upper * (first[i] + second[i]) * 0.5 * delta[i];
        }
        value.is_finite().then_some(value)
    }
}

impl GroundPose {
    /// Maximum downward pelvis correction, in body metres.
    pub const MAX_LOWERING: f64 = 0.6;

    /// The body lowering required by the lower sole, capped at 60 cm.
    pub fn required_lowering(heights: [f64; 2]) -> f64 {
        (-heights[0].min(heights[1])).clamp(0.0, Self::MAX_LOWERING)
    }

    /// Additional pelvis reach required by the baked leg geometry and contacts.
    pub fn required_reach(feet: &[FootContact; 2], legs: [LegReach; 2]) -> f64 {
        use crate::glam::{DQuat, DVec3};
        feet.iter()
            .zip(legs)
            .fold(0.0_f64, |lowering, (contact, leg)| {
                let normal = DVec3::from_array(contact.normal)
                    .try_normalize()
                    .unwrap_or(DVec3::Y);
                let tilt = DQuat::from_rotation_arc(DVec3::Y, normal);
                let angle = tilt.to_axis_angle().1;
                let tilt =
                    DQuat::IDENTITY.slerp(tilt, (35f64.to_radians() / angle.max(1e-12)).min(1.0));
                let tilt = tilt * DQuat::from_rotation_y(contact.yaw);
                let target = DVec3::from_array(contact.sole)
                    - tilt * (DVec3::from_array(leg.sole) - DVec3::from_array(leg.ankle));
                let hip = DVec3::from_array(leg.hip);
                let horizontal = (target - hip).with_y(0.0).length_squared();
                let vertical = crate::libm::sqrt((leg.length * leg.length - horizontal).max(0.0));
                lowering.max((hip.y - target.y - vertical).max(0.0) * contact.weight)
            })
            .min(Self::MAX_LOWERING)
    }

    /// Minimum pelvis lowering for end effectors blended before two-bone IK.
    /// Evaluates only baked geometry, including the swing-weighted foot tilt.
    pub fn required_blended_reach(feet: &[FootContact; 2], legs: [LegReach; 2]) -> f64 {
        use crate::glam::{DQuat, DVec3};
        feet.iter()
            .zip(legs)
            .fold(0.0_f64, |lowering, (foot, leg)| {
                let weight = foot.weight.clamp(0.0, 1.0);
                let normal = DVec3::from_array(foot.normal)
                    .try_normalize()
                    .unwrap_or(DVec3::Y);
                let full = DQuat::from_rotation_arc(DVec3::Y, normal);
                let tilt = DQuat::IDENTITY.slerp(
                    full,
                    (35f64.to_radians() / full.to_axis_angle().1.max(1e-12)).min(1.0),
                ) * DQuat::from_rotation_y(foot.yaw);
                let tilt = DQuat::IDENTITY.slerp(tilt, weight);
                let ankle = DVec3::from_array(leg.ankle);
                let offset = DVec3::from_array(leg.sole) - ankle;
                let target = ankle.lerp(DVec3::from_array(foot.sole) - tilt * offset, weight);
                let hip = DVec3::from_array(leg.hip);
                let horizontal = (target - hip).with_y(0.0).length_squared();
                let vertical = crate::libm::sqrt((leg.length * leg.length - horizontal).max(0.0));
                lowering.max((hip.y - target.y - vertical).max(0.0))
            })
            .min(Self::MAX_LOWERING)
    }
}

/// Build-time leg geometry; interpolated as markers without sampling bones.
#[derive(Clone, Copy, Debug)]
pub struct LegReach {
    /// Authored upper-leg unit axis, measured at build time.
    pub axis: [f64; 3],
    /// Difference between the authored axis and its neutral IK plane.
    pub inactive_bias: [f64; 3],
    /// Thigh length in body metres; calf length is `length - upper`.
    pub upper: f64,
    /// Signed authored knee flex, baked before interpolation to avoid a
    /// square-root singularity when blended endpoint markers nearly straighten.
    pub flex: f64,
    /// Hip position in body metres.
    pub hip: [f64; 3],
    /// Ankle position in body metres.
    pub ankle: [f64; 3],
    /// Ball position in body metres.
    pub sole: [f64; 3],
    /// Combined thigh and calf length in body metres.
    pub length: f64,
}

impl LegReach {
    fn lerp(self, other: Self, weight: f64) -> Self {
        use crate::glam::DVec3;
        let blend = |a, b| {
            DVec3::from_array(a)
                .lerp(DVec3::from_array(b), weight)
                .to_array()
        };
        Self {
            axis: blend(self.axis, other.axis),
            inactive_bias: blend(self.inactive_bias, other.inactive_bias),
            upper: self.upper + (other.upper - self.upper) * weight,
            flex: self.flex + (other.flex - self.flex) * weight,
            hip: blend(self.hip, other.hip),
            ankle: blend(self.ankle, other.ankle),
            sole: blend(self.sole, other.sole),
            length: self.length + (other.length - self.length) * weight,
        }
    }
}

/// Sole marker positions baked from a clip at build time. The simulation
/// interpolates these small position tables without evaluating any bones.
#[derive(Clone, Copy, Debug)]
pub struct SoleTrack {
    /// Reach geometry at the same ticks as the sole markers.
    pub legs: &'static [[LegReach; 2]],
    /// One pair of left/right sole markers per authored tick, including end.
    pub frames: &'static [[[f64; 3]; 2]],
    /// Whether the corresponding clip loops.
    pub looped: bool,
    /// Marker height at rest; used to fade correction during swing.
    pub rest_height: [f64; 2],
}

/// Samples baked reach geometry with the same clocks and fades as sole markers.
#[expect(
    clippy::cast_possible_truncation,
    reason = "The frame time is clamped or wrapped to the existing table before indexing"
)]
pub fn sample_reach(tracks: &[SoleTrack], state: &AnimState, tick: Tick) -> Option<[LegReach; 2]> {
    let sample = |clip: Clip| {
        let track = tracks.get(usize::try_from(clip.anim.0).ok()?)?;
        let end = track.legs.len().checked_sub(1)?;
        let time = tick.0.saturating_sub(clip.start.0) as f64 * f64::from(clip.speed);
        let time = if track.looped && end > 0 {
            time.rem_euclid(end as f64)
        } else {
            time.clamp(0.0, end as f64)
        };
        let first = time as usize;
        Some(std::array::from_fn(|i| {
            track.legs[first][i].lerp(track.legs[(first + 1).min(end)][i], time - first as f64)
        }))
    };
    let mut legs = sample(state.current)?;
    if let Some(previous) = state.previous
        && state.fade > 0
    {
        let weight =
            (tick.0.saturating_sub(state.fade_start.0) as f64 / f64::from(state.fade)).min(1.0);
        if weight < 1.0 {
            let old = sample(previous)?;
            legs = std::array::from_fn(|i| old[i].lerp(legs[i], weight));
        }
    }
    Some(legs)
}

impl SoleTrack {
    /// Samples marker positions and stance weights at a clip tick.
    /// Empty tracks return zero positions and weights.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "The frame time is clamped or wrapped to the existing table before indexing"
    )]
    pub fn sample(&self, time: f64) -> ([crate::glam::DVec3; 2], [f64; 2]) {
        use crate::glam::DVec3;
        if self.frames.is_empty() {
            return ([DVec3::ZERO; 2], [0.0; 2]);
        }
        let end = self.frames.len() - 1;
        let length = end as f64;
        let t = if self.looped && end > 0 {
            time.rem_euclid(length)
        } else {
            time.clamp(0.0, length)
        };
        // Clamping above bounds the conversion to the table length.
        let first = t as usize;
        let second = (first + 1).min(end);
        let positions = std::array::from_fn(|i| {
            DVec3::from_array(self.frames[first][i])
                .lerp(DVec3::from_array(self.frames[second][i]), t - first as f64)
        });
        let weights = std::array::from_fn(|i| {
            (1.0 - (positions[i].y - self.rest_height[i] - 0.005).max(0.0) / 0.10).clamp(0.0, 1.0)
        });
        (positions, weights)
    }
}

/// Samples build-time sole markers with the same clip clocks and fade as
/// the renderer. Returns `None` if a required animation has no marker table.
pub fn sample_soles(
    tracks: &[SoleTrack],
    state: &AnimState,
    tick: Tick,
) -> Option<([crate::glam::DVec3; 2], [f64; 2])> {
    let sample = |clip: Clip| {
        let track = tracks.get(usize::try_from(clip.anim.0).ok()?)?;
        Some(track.sample(tick.0.saturating_sub(clip.start.0) as f64 * f64::from(clip.speed)))
    };
    let (mut points, mut weights) = sample(state.current)?;
    if let Some(previous) = state.previous
        && state.fade > 0
    {
        let weight =
            (tick.0.saturating_sub(state.fade_start.0) as f64 / f64::from(state.fade)).min(1.0);
        if weight < 1.0 {
            let (old_points, old_weights) = sample(previous)?;
            for i in 0..2 {
                points[i] = old_points[i].lerp(points[i], weight);
                weights[i] = old_weights[i] + (weights[i] - old_weights[i]) * weight;
            }
        }
    }
    Some((points, weights))
}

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
    fn support_modes_preserve_numeric_save_representation() {
        for (number, mode) in [
            (0u8, GroundSupportMode::Inactive),
            (1, GroundSupportMode::Ordinary),
            (2, GroundSupportMode::ProceduralTurn),
        ] {
            let old = ron::to_string(&Some(number)).unwrap();
            let restored: Option<GroundSupportMode> = ron::from_str(&old).unwrap();
            assert_eq!(restored, Some(mode));
            assert_eq!(ron::to_string(&restored).unwrap(), old);
        }
        assert_eq!(
            ron::from_str::<Option<GroundSupportMode>>("None").unwrap(),
            None
        );
        assert!(ron::from_str::<GroundSupportMode>("3").is_err());
    }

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
