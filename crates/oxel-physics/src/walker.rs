//! A walking player (SPEC 5.13): movement relative to the camera, the body's
//! heading in each mode, and the camera rig placed against the physics world.

use oxel_core::glam::{self, DVec3};
use oxel_core::{CameraMode, CameraState, PlayerRig, TICK_DT, libm, turn_toward};
use serde::{Deserialize, Serialize};

use crate::{Capsule, Character, Physics};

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
    /// Gameplay heading requested by the game, independent of camera orbit.
    pub target: f64,
    /// Elapsed ticks of a 60-tick step pair.
    pub tick: u32,
    /// Initial left and right marker positions, captured at first probe.
    pub soles: Option<[[f64; 3]; 2]>,
    /// Sole clearance above support when starting from planned terrain contacts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearance: Option<[f64; 2]>,
}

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
    pub ground_plan: Option<oxel_core::anim_state::GroundPlanHistory>,
    /// Legacy planner-detail transition; conventional probes clear it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_lod: Option<oxel_core::anim_state::GroundingLod>,
}

impl Walker {
    /// Requests a stepping turn to a gameplay heading in radians.
    /// Camera look alone never requests a turn. Movement, lost support or
    /// first-person mode cancels the request on the next step.
    pub fn request_turn(&mut self, target: f64) {
        if !target.is_finite() {
            return;
        }
        if let Some(turn) = &mut self.turning {
            turn.target = target;
            return;
        }
        let delta = libm::atan2(
            libm::sin(target - self.facing),
            libm::cos(target - self.facing),
        );
        if delta.abs() >= std::f64::consts::FRAC_PI_4 {
            self.turning = Some(TurnState {
                from: self.facing,
                angle: delta.clamp(-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2),
                target,
                tick: 0,
                soles: None,
                clearance: None,
            });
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
        self.ground_plan = None;
        self.ground_lod = None;
        let mode = if !request.active {
            0
        } else if self.turning.is_some() {
            2
        } else {
            1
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
        let turn_preparation = if mode == 2 {
            if self.ground_mode != Some(2) {
                1
            } else {
                self.ground_transition
                    .map_or(8, |t| t.elapsed.saturating_add(1).min(8))
            }
        } else {
            0
        };
        let mut candidate = if request.active {
            self.probe_ground(physics, previous, soles, weights, request.scale, Some(legs))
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
            for (i, foot) in to.feet.iter_mut().enumerate() {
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
            pose = if mode == 0 && transition.elapsed == 8 {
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
        self.ground_plan = None;
        self.ground_lod = None;
        self.ground_transition = None;
        self.ground_mode = None;
        self.ground_clip = None;
        self.ground_authored = None;
    }

    /// Records requested movement for the deferred planner's saved history.
    /// Conventional grounding does not consume this history.
    pub fn record_grounding_movement(&mut self, movement: DVec3) {
        if let Some(plan) = &mut self.ground_plan {
            if movement.is_finite() {
                plan.movement = movement.with_y(0.0).to_array();
            } else {
                self.clear_grounding();
            }
        }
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
        use oxel_core::anim_state::{FootContact, GroundPose};
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let rotation = glam::DQuat::from_rotation_y(self.facing);
        let reference = self.support_reference(physics, scale);
        let authored = soles;
        let mut soles = soles;
        let mut yaws = [0.0; 2];
        if let Some(turn) = &mut self.turning {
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
                let first = if turn.angle > 0.0 { 0 } else { 1 };
                let start = if i == first { 0.0 } else { 0.5 };
                let phase = ((f64::from(turn.tick) / 60.0 - start) * 2.0).clamp(0.0, 1.0);
                let smooth = phase * phase * (3.0 - 2.0 * phase);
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
                    if self.turning.is_some_and(|t| t.clearance.is_some()) {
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
            turning: None,
            ground_plan: None,
            ground_lod: None,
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
        self.record_grounding_movement(movement);
        self.move_walker(physics, stride, movement);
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
            if let Some(completed) = self.turning.filter(|t| t.tick >= 60) {
                self.turning = None;
                let delta = libm::atan2(
                    libm::sin(completed.target - self.facing),
                    libm::cos(completed.target - self.facing),
                );
                if delta.abs() > 1e-10 {
                    self.turning = Some(TurnState {
                        from: self.facing,
                        angle: delta
                            .clamp(-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2),
                        target: completed.target,
                        tick: 0,
                        soles: None,
                        clearance: None,
                    });
                } else {
                    self.facing = completed.target;
                }
            }
            if let Some(step) = &mut self.turning {
                step.tick += 1;
                self.facing = step.from + step.angle * f64::from(step.tick) / 60.0;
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
        self.rig.update(self.body.feet, |from, to, r| {
            physics.sphere_cast(from, to, r)
        })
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
        for degrees in [-170.0_f64, -130.0, -120.0, 120.0, 130.0, 170.0] {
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
            for _ in 0..125 {
                walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
            }
            assert!(
                (walker.facing - target).abs() < 1e-10,
                "remainder {degrees}"
            );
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
