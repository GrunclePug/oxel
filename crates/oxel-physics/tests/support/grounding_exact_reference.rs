// WP-0057 round-10 candidate from docs/grounding-planner-round10.json.
// Adapted composed-reach lookup, metric factor name and GroundShape defaults.
// Diagnostic cfg blocks disabled to measure the production path.
//! A walking player (SPEC 5.13): movement relative to the camera, the body's
//! heading in each mode, and the camera rig placed against the physics world.

use oxel_core::glam::{self, DVec3};
use oxel_core::{CameraMode, CameraState, PlayerRig, TICK_DT, libm, turn_toward};
use serde::{Deserialize, Serialize};

use crate::{Capsule, Character, Physics};

#[path = "legacy_history.rs"]
mod legacy_history;
#[path = "legacy_motion.rs"]
pub mod legacy_motion;
#[path = "legacy_motion_bake.rs"]
mod legacy_motion_bake;

/// One tick of walking input, as a game reads it from its actions.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stride {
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
    /// Differential recovery remains active after a terrain turn to preserve history.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ground_recovery: bool,
    /// Deadline of a terrain-turn return, saved with its prepared continuation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_deadline: Option<oxel_core::Tick>,
    /// Last published ankle corrections, independent of speculative controls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_ankles: Option<[DVec3; 2]>,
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
    /// Saved contact preparation, absent when no terrain planner is active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_plan: Option<legacy_history::GroundPlanHistory>,
    /// Saved progress and cheap contacts while changing grounding detail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_lod: Option<legacy_history::GroundingLod>,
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
    /// Computes contacts from baked animation geometry, current movement and
    /// physics support. Signed-flex controls avoid straight-leg target pops.
    /// The short forecast repeats current requested travel; it never reads future input.
    /// Procedural turns retain world-space foot targets. Missing tracks return
    /// no correction. Store the result and pass it back next tick, including
    /// across saves, to preserve deterministic contact history.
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

    /// Probes selected walkers with a deterministic work limit, and everyone
    /// else with cheap ground rays. Transitions and inactive-mode fades retain
    /// bounded authored-relative response; saves retain both contact histories.
    pub fn probe_animation_ground_lod(
        &mut self,
        physics: &mut Physics,
        previous: Option<oxel_core::anim_state::GroundPose>,
        tracks: &[oxel_core::anim_state::SoleTrack],
        request: oxel_core::anim_state::GroundingRequest,
    ) -> oxel_core::anim_state::GroundingResult {
        use self::legacy_history::GroundingLod;
        use oxel_core::anim_state::{GroundingResult, sample_reach, sample_soles};
        let empty = GroundingResult {
            pose: None,
            work: 0,
            feasible: false,
            forecast_feasible: false,
        };
        if !request.scale.is_finite()
            || request.scale <= 0.0
            || !self.facing.is_finite()
            || !self.body.feet.is_finite()
        {
            self.clear_grounding();
            return empty;
        }
        let Some((soles, weights)) = sample_soles(tracks, &request.state, request.tick) else {
            self.clear_grounding();
            return empty;
        };
        if self.turning.is_some() && previous.is_some_and(|p| p.shape.is_some()) {
            self.ground_recovery = true;
        }
        let sample = if self.ground_recovery {
            crate::composed_reach
        } else {
            sample_reach
        };
        let Some(legs) = sample(tracks, &request.state, request.tick) else {
            self.clear_grounding();
            return empty;
        };
        if !soles.iter().all(|s| s.is_finite())
            || !weights.iter().all(|w| w.is_finite())
            || !contact_planner::valid_legs(legs)
        {
            self.clear_grounding();
            return empty;
        }
        let turning = self.turning.is_some() && request.active;
        let turn_fallback = if turning {
            Some(self.probe_ground(
                physics,
                if self.turning.is_some_and(|t| t.soles.is_none()) {
                    previous
                } else {
                    self.ground_lod.and_then(|l| l.fallback).or(previous)
                },
                soles,
                weights,
                request.scale,
                Some(legs),
            ))
        } else {
            None
        };
        // Preserve the established flat-turn footprints and palette bits.
        // Terrain turns keep their authored-relative history through both
        // entry and completion, using the same bounded filter as LOD changes.
        if let Some(pose) = turn_fallback
            && previous.and_then(|p| p.shape).is_none()
            && self.ground_lod.is_none()
            && pose.is_some_and(|p| {
                p.feet
                    .iter()
                    .all(|f| (DVec3::from_array(f.normal) - DVec3::Y).length() < 1e-6)
            })
        {
            self.clear_grounding();
            return GroundingResult { pose, ..empty };
        }
        let mut work = 0;
        let old_motion = self
            .ground_lod
            .and_then(|l| l.motion)
            .or(self.ground_plan.map(|p| p.motion))
            .or_else(|| {
                let past = sample_reach(
                    tracks,
                    &request.state,
                    oxel_core::Tick(request.tick.0.saturating_sub(1)),
                )
                .unwrap_or(legs);
                Some(contact_planner::neutral_motion(past))
            });
        if self.ground_recovery
            && request.planned
            && request.active
            && !turning
            && request.work_limit > 0
        {
            let mut lod = self.ground_lod.unwrap_or(GroundingLod {
                progress: 32,
                fallback: None,
                motion: old_motion,
            });
            if self
                .ground_plan
                .is_some_and(|p| p.tick.0.saturating_add(1) < request.tick.0)
            {
                // A completed or cancelled procedural turn ends a demotion;
                // its old weight is not progress through the return to planning.
                lod.progress = 0;
                self.recovery_deadline
                    .get_or_insert(oxel_core::Tick(request.tick.0.saturating_add(60)));
            }
            lod.progress = lod.progress.saturating_add(1).min(32);
            self.ground_lod = Some(lod);
            let candidate = contact_planner::recovery_forecast(
                self, physics, previous, tracks, &request, &mut work,
            );
            if candidate.is_none() {
                self.clear_grounding();
                return GroundingResult { work, ..empty };
            }
            if let Some(plan) = self.ground_plan {
                lod.motion = Some(plan.motion);
                self.ground_lod = if lod.progress == 32 && plan.current_feasible {
                    None
                } else {
                    Some(lod)
                };
            }
            self.recovery_ankles = Some(contact_planner::published_ankles(
                candidate,
                tracks,
                &request.state,
                request.tick,
            ));
            if self.ground_lod.is_none() {
                self.recovery_deadline = None;
            }
            let feasible = self.ground_plan.is_some_and(|p| p.current_feasible);
            let forecast_feasible =
                feasible && self.ground_plan.is_some_and(|p| p.residual <= 1e-7);
            return GroundingResult {
                pose: candidate,
                work,
                feasible,
                forecast_feasible,
            };
        }
        let candidate = if request.planned && request.active && !turning && request.work_limit > 0 {
            contact_planner::probe(self, physics, previous, tracks, &request, &mut work)
        } else {
            None
        };
        let feasible = candidate.is_some() && self.ground_plan.is_some_and(|p| p.current_feasible);
        let forecast_feasible = feasible
            && self
                .ground_plan
                .is_some_and(|p| p.residual.is_finite() && p.residual <= 1e-7);
        if feasible && self.ground_lod.is_none() {
            self.recovery_ankles = Some(contact_planner::published_ankles(
                candidate,
                tracks,
                &request.state,
                request.tick,
            ));
            return GroundingResult {
                pose: candidate,
                work,
                feasible,
                forecast_feasible,
            };
        }
        let was_planned = previous.is_some_and(|p| p.shape.is_some()) && self.ground_plan.is_some();
        let mut lod = self.ground_lod.unwrap_or(GroundingLod {
            progress: if was_planned { 32 } else { 0 },
            fallback: None,
            motion: old_motion,
        });
        let preparing = request.planned
            && request.active
            && candidate.is_some_and(|p| {
                p.lowering.is_finite()
                    && p.shape
                        .is_some_and(|s| s.angles.iter().flatten().all(|v| v.is_finite()))
            });
        lod.progress = if preparing {
            lod.progress.saturating_add(1).min(32)
        } else {
            lod.progress.saturating_sub(1)
        };
        let fallback = if let Some(pose) = turn_fallback {
            pose
        } else if request.active {
            self.probe_ground(
                physics,
                lod.fallback,
                soles,
                weights,
                request.scale,
                Some(legs),
            )
        } else {
            None
        };
        lod.fallback = fallback;
        let metric = usize::try_from(request.state.current.anim.0)
            .ok()
            .and_then(|i| tracks.get(i))
            .and_then(legacy_motion::track_metric);
        let transition = contact_planner::Transition {
            previous,
            planned: candidate.filter(|_| preparing),
            legs,
            metric,
        };
        let pose = if self.ground_recovery {
            contact_planner::project_transition(
                self, physics, transition, &request, &mut lod, &mut work,
            )
        } else {
            contact_planner::blend_fallback(self, transition, &request, &mut lod, &mut work)
        };
        self.recovery_ankles = Some(contact_planner::published_ankles(
            pose,
            tracks,
            &request.state,
            request.tick,
        ));
        if let Some(plan) = &mut self.ground_plan
            && let Some(motion) = lod.motion
        {
            plan.motion = motion;
        }
        if lod.progress == 0 && !(turning && self.ground_recovery) {
            self.ground_plan = None;
        }
        let reached = pose.zip(candidate).is_some_and(|(p, c)| {
            (p.lowering - c.lowering).abs() < 1e-9
                && p.shape.zip(c.shape).is_some_and(|(p, c)| {
                    p.angles
                        .iter()
                        .flatten()
                        .zip(c.angles.iter().flatten())
                        .all(|(a, b)| (a - b).abs() < 1e-9)
                })
                && p.feet.iter().zip(c.feet).all(|(a, b)| {
                    DVec3::from_array(a.normal).distance(DVec3::from_array(b.normal)) < 1e-9
                })
        });
        self.ground_lod = if pose.is_none() || (feasible && lod.progress == 32 && reached) {
            None
        } else {
            Some(lod)
        };
        if pose.is_none() {
            self.clear_grounding();
        }
        GroundingResult {
            pose,
            work,
            feasible: feasible && self.ground_lod.is_none(),
            forecast_feasible: forecast_feasible && self.ground_lod.is_none(),
        }
    }

    /// Clears contact preparation when the body is not drawn, such as first
    /// person. Visible mode changes use the inactive request to fade instead.
    pub fn clear_grounding(&mut self) {
        self.ground_plan = None;
        self.ground_lod = None;
        self.ground_recovery = false;
        self.recovery_deadline = None;
        self.recovery_ankles = None;
    }

    /// Records the horizontal movement requested by an external character
    /// controller, such as a swimmer's walking branch. Call before probing
    /// contacts. This is current input, never future input or rendered motion.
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
    /// planner can prepare leg flex before landing and clip transitions.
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
        // Preserve the controller's existing skin clearance. Only differences
        // from the support beneath the body require terrain correction.
        let reference = physics
            .ray_cast(
                self.body.feet + DVec3::Y * (0.5 * scale),
                -DVec3::Y,
                scale,
                crate::HitFilter::WORLD,
            )
            .filter(|hit| hit.normal.y > 0.99999)
            .map(|hit| ((hit.point.y - self.body.feet.y) / scale).clamp(-0.025 / scale, 0.0))
            .unwrap_or(0.0);
        let authored = soles;
        let mut soles = soles;
        let mut yaws = [0.0; 2];
        if let Some(turn) = &mut self.turning {
            if turn.soles.is_none()
                && let Some(previous) = previous.filter(|p| p.shape.is_some())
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
                let lift = if self.ground_recovery && turn.clearance.is_some() {
                    lift.min(0.01 / scale)
                } else {
                    lift
                };
                soles[i] = rotation.inverse() * (from.lerp(to, smooth) + DVec3::Y * lift);
                if let Some(clearance) = turn.clearance {
                    soles[i].y = if self.ground_recovery {
                        authored[i].y
                    } else {
                        clearance[i]
                    } + lift;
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
                weights[i].clamp(0.0, 1.0)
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
                    .map(|legs| GroundPose::required_reach(&feet, legs))
                    .unwrap_or(0.0),
            )
        } else {
            0.0
        };
        let old = previous
            .map(|p| p.lowering + (self.body.feet.y - p.elevation) / scale)
            .unwrap_or(0.0);
        let lowering =
            (old + (desired - old).clamp(-0.015, 0.015)).clamp(0.0, GroundPose::MAX_LOWERING);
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
            ground_recovery: false,
            recovery_deadline: None,
            recovery_ankles: None,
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
        let wish = self.turn_look(stride);
        let speed = self.pace(stride, wish != DVec3::ZERO, gaits);
        let movement = wish.normalize_or_zero() * speed * TICK_DT;
        self.record_grounding_movement(movement);
        self.body.step(physics, movement);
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

#[cfg(any())]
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

// Baked reach geometry and contact angles only. Bone sampling, composition and
// IK stay in oxel-anim; forecasts repeat current travel, never future input.
#[cfg(any())]
pub(crate) use contact_planner::diagnostics;

mod contact_planner {
    use super::legacy_motion::{GroundMotion, GroundMotionMetric};
    use super::*;
    use glam::DQuat;
    use oxel_core::Tick;
    use oxel_core::anim_state::{
        FootContact, GroundPose, GroundShape, LegReach, SoleTrack, sample_reach, sample_soles,
    };
    const DOF: usize = 8;
    const HORIZON: u32 = 16;
    // Capsule forecasts are speculative. Four coarse controller queries span
    // the same horizon; contact geometry and support still sample every tick.
    const FORECAST_STRIDE: u32 = 4;

    pub(super) fn valid_legs(legs: [LegReach; 2]) -> bool {
        legs.iter().all(|leg| {
            leg.upper.is_finite()
                && leg.length.is_finite()
                && leg.upper > 1e-6
                && leg.length > leg.upper + 1e-6
                && leg.flex.is_finite()
                && leg
                    .hip
                    .iter()
                    .chain(&leg.ankle)
                    .chain(&leg.sole)
                    .chain(&leg.axis)
                    .chain(&leg.inactive_bias)
                    .all(|v| v.is_finite())
        })
    }

    pub(super) fn neutral_motion(legs: [LegReach; 2]) -> [GroundMotion; 2] {
        legs.map(|leg| {
            let geometry = LegGeometry::new(leg, DQuat::IDENTITY);
            GroundMotion {
                root: [0.0; 3],
                angles: [geometry.pitch, geometry.lateral, geometry.beta],
                authored_axis: leg.axis,
                inactive_bias: leg.inactive_bias,
                upper: leg.upper,
            }
        })
    }

    fn motion(p: [f64; DOF], f: &Input) -> [GroundMotion; 2] {
        std::array::from_fn(|i| {
            let leg = f.legs[i];
            let geometry = f.geometry[i];
            let inactive = f.weights[i] == 0.0
                || (p[2 + 3 * i..5 + 3 * i].iter().all(|v| v.abs() < 1e-14)
                    && f.tilt[i] == DQuat::IDENTITY);
            GroundMotion {
                root: [0.0, -p[0], 0.0],
                angles: [
                    geometry.pitch + p[2 + 3 * i],
                    geometry.lateral + p[3 + 3 * i],
                    beta(leg, leg.flex + p[4 + 3 * i]),
                ],
                authored_axis: leg.axis,
                inactive_bias: if inactive {
                    leg.inactive_bias
                } else {
                    [0.0; 3]
                },
                upper: leg.upper,
            }
        })
    }

    fn controls(ground: Option<GroundPose>, legs: [LegReach; 2]) -> [f64; DOF] {
        let Some(ground) = ground else {
            return [0.0; DOF];
        };
        let mut p = [0.0; DOF];
        p[0] = ground.lowering;
        for i in 0..2 {
            if let Some(shape) = ground.shape {
                p[2 + 3 * i..5 + 3 * i].copy_from_slice(&shape.angles[i]);
                continue;
            }
            let leg = legs[i];
            let geometry = LegGeometry::new(leg, DQuat::IDENTITY);
            let contact = ground.feet[i];
            let tilt = DQuat::from_rotation_arc(
                DVec3::Y,
                DVec3::from_array(contact.normal).normalize_or_zero(),
            );
            let tilt = DQuat::IDENTITY.slerp(
                tilt,
                (35f64.to_radians() / tilt.to_axis_angle().1.max(1e-12)).min(1.0),
            ) * DQuat::from_rotation_y(contact.yaw);
            let target = DVec3::from_array(contact.sole)
                - tilt * (DVec3::from_array(leg.sole) - DVec3::from_array(leg.ankle));
            let delta = target - DVec3::from_array(leg.hip) + DVec3::Y * p[0];
            let length = delta.length().max(1e-12);
            let lower = leg.length - leg.upper;
            let flex = libm::acos(
                ((length * length - leg.upper * leg.upper - lower * lower)
                    / (2.0 * leg.upper * lower))
                    .clamp(-1.0, 1.0),
            );
            let weight = contact.weight.clamp(0.0, 1.0);
            p[2 + 3 * i] = (libm::atan2(delta.z, -delta.y) - geometry.pitch) * weight;
            p[3 + 3 * i] =
                (libm::asin((delta.x / length).clamp(-1.0, 1.0)) - geometry.lateral) * weight;
            p[4 + 3 * i] = (flex - leg.flex) * weight;
        }
        p
    }

    pub(super) struct Transition {
        pub(super) previous: Option<GroundPose>,
        pub(super) planned: Option<GroundPose>,
        pub(super) legs: [LegReach; 2],
        pub(super) metric: Option<&'static GroundMotionMetric>,
    }

    pub(super) fn blend_fallback(
        walker: &Walker,
        transition: Transition,
        request: &oxel_core::anim_state::GroundingRequest,
        lod: &mut super::legacy_history::GroundingLod,
        work: &mut u32,
    ) -> Option<GroundPose> {
        let Transition {
            previous,
            planned,
            legs,
            metric,
        } = transition;
        let fallback = lod.fallback;
        *work = work.saturating_add(u32::from(*work < request.work_limit));
        let progress = lod.progress;
        let cheap = controls(fallback, legs);
        let full = controls(planned.or(previous), legs);
        let turning = walker.turning.is_some() && request.active;
        let mix = if request.active && !turning {
            f64::from(progress) / 32.0
        } else {
            0.0
        };
        let target = std::array::from_fn(|a| cheap[a] + (full[a] - cheap[a]) * mix);
        let baseline = controls(previous, legs);
        let yaws: [f64; 2] = std::array::from_fn(|i| {
            let yaw = |p: Option<GroundPose>| p.map_or(0.0, |p| p.feet[i].yaw);
            let target = if request.active {
                yaw(fallback) + (yaw(planned.or(previous)) - yaw(fallback)) * mix
            } else {
                0.0
            };
            if turning || (progress == 32 && planned.is_some()) {
                target
            } else {
                yaw(previous) + (target - yaw(previous)) * 0.125
            }
        });
        let tilt: [DQuat; 2] = std::array::from_fn(|i| {
            let normal =
                |p: Option<GroundPose>| p.map_or(DVec3::Y, |p| DVec3::from_array(p.feet[i].normal));
            let target = normal(fallback)
                .lerp(normal(planned.or(previous)), mix)
                .normalize_or_zero();
            let target = if request.active { target } else { DVec3::Y };
            let eased = if turning || (progress == 32 && planned.is_some()) {
                target
            } else {
                normal(previous)
                    .lerp(target, 0.125)
                    .try_normalize()
                    .unwrap_or(DVec3::Y)
            };
            let tilt = DQuat::from_rotation_arc(DVec3::Y, eased);
            DQuat::IDENTITY.slerp(
                tilt,
                (35f64.to_radians() / tilt.to_axis_angle().1.max(1e-12)).min(1.0),
            ) * DQuat::from_rotation_y(yaws[i])
        });
        let f = Input {
            origin: walker.body.feet,
            rotation: DQuat::from_rotation_y(walker.facing),
            scale: request.scale,
            legs,
            weights: [1.0; 2],
            heights: [0.0; 2],
            normals: [DVec3::Y; 2],
            tilt,
            contacts: false,
            motion_bound: 0.024,
            metric: metric.zip(lod.motion),
            old_ankles: None,
            geometry: std::array::from_fn(|i| LegGeometry::new(legs[i], tilt[i])),
        };
        let old = previous
            .and_then(|p| {
                p.shape.map(|s| Response {
                    root: -DVec3::Y * p.lowering,
                    endpoints: s.response.map(|r| DVec3::new(r[0], r[1], r[2])),
                    pitch: s.response.map(|r| r[3]),
                    lateral: s.response.map(|r| r[4]),
                })
            })
            .unwrap_or_default();
        let admissible = |p| {
            edge(response(p, &f), &f, old)
                .iter()
                .all(|r| r.is_finite() && *r <= 1e-8)
                && local(p, &f, response(p, &f))[26..]
                    .iter()
                    .all(|r| r.is_finite() && *r <= 1e-8)
        };
        let mut p = target;
        if !admissible(p) {
            p = baseline;
            let (mut low, mut high) = (0.0, 1.0);
            for _ in 0..12 {
                let rate = (low + high) * 0.5;
                let candidate =
                    std::array::from_fn(|a| baseline[a] + (target[a] - baseline[a]) * rate);
                if admissible(candidate) {
                    low = rate;
                    p = candidate;
                } else {
                    high = rate;
                }
            }
        }
        if !admissible(p) {
            // The old angles need not preserve the old response after the
            // authored clip moves. Project this single tick in response space
            // rather than returning that inadmissible interpolation endpoint.
            // This has no forecast, support solve or bone evaluation.
            let mut projected = target;
            for _ in 0..6 {
                let (step, _) = conic_step(
                    &[projected],
                    &[f],
                    old,
                    0.000001,
                    work,
                    request.work_limit.min(work.saturating_add(64)),
                );
                if step.iter().flatten().any(|v| !v.is_finite()) {
                    break;
                }
                for a in 0..DOF {
                    projected[a] += step[0][a];
                }
                if admissible(projected) {
                    p = projected;
                    break;
                }
            }
        }
        if !admissible(p) {
            // The previous controls are invalid under the current geometry too.
            // Clear failed preparation instead of freezing stale contacts.
            return None;
        }
        p[0] = p[0].clamp(0.0, GroundPose::MAX_LOWERING);
        lod.motion = Some(motion(p, &f));
        if p.iter().all(|v| v.abs() < 1e-6)
            && tilt.iter().all(|t| t.angle_between(DQuat::IDENTITY) < 1e-6)
        {
            return None;
        }
        if !p.iter().all(|v| v.is_finite()) {
            return None;
        }
        let g = response(p, &f);
        Some(GroundPose {
            shape: Some(GroundShape {
                pelvis_z: None,
                canonical: false,
                angles: std::array::from_fn(|i| [p[2 + 3 * i], p[3 + 3 * i], p[4 + 3 * i]]),
                response: std::array::from_fn(|i| {
                    let e = g.endpoints[i];
                    [e.x, e.y, e.z, g.pitch[i], g.lateral[i]]
                }),
            }),
            flat_ticks: 0,
            origin: walker.body.feet.to_array(),
            facing: walker.facing,
            elevation: walker.body.feet.y,
            lowering: p[0],
            feet: std::array::from_fn(|i| FootContact {
                yaw: yaws[i],
                authored_height: legs[i].sole[1],
                height_offset: g.endpoints[i].y,
                sole: (DVec3::from_array(legs[i].sole) + g.endpoints[i]).to_array(),
                normal: (tilt[i] * DVec3::Y).to_array(),
                weight: 1.0,
            }),
        })
    }

    #[derive(Clone, Copy, Debug)]
    struct Input {
        origin: DVec3,
        rotation: DQuat,
        scale: f64,
        legs: [LegReach; 2],
        weights: [f64; 2],
        heights: [f64; 2],
        normals: [DVec3; 2],
        tilt: [DQuat; 2],
        geometry: [LegGeometry; 2],
        contacts: bool,
        motion_bound: f64,
        metric: Option<(&'static GroundMotionMetric, [GroundMotion; 2])>,
        old_ankles: Option<[DVec3; 2]>,
    }

    #[derive(Clone, Copy, Debug)]
    struct LegGeometry {
        base: DVec3,
        length: f64,
        pitch: f64,
        lateral: f64,
        radius: f64,
        beta: f64,
        tilt_offset: DVec3,
    }

    impl LegGeometry {
        fn new(leg: LegReach, tilt: DQuat) -> Self {
            let base = DVec3::from_array(leg.ankle) - DVec3::from_array(leg.hip);
            let length = base.length();
            let lower = leg.length - leg.upper;
            let offset = DVec3::from_array(leg.sole) - DVec3::from_array(leg.ankle);
            Self {
                base,
                length,
                pitch: libm::atan2(base.z, -base.y),
                lateral: libm::asin((base.x / length.max(1e-12)).clamp(-1.0, 1.0)),
                radius: libm::sqrt(
                    (leg.upper * leg.upper
                        + lower * lower
                        + 2.0 * leg.upper * lower * libm::cos(leg.flex))
                    .max(0.0),
                ),
                beta: beta(leg, leg.flex),
                tilt_offset: tilt * offset - offset,
            }
        }
    }

    #[derive(Clone, Copy, Debug, Default)]
    struct Response {
        root: DVec3,
        endpoints: [DVec3; 2],
        pitch: [f64; 2],
        lateral: [f64; 2],
    }

    fn beta(leg: LegReach, angle: f64) -> f64 {
        let lower = leg.length - leg.upper;
        libm::atan2(
            lower * libm::sin(angle),
            leg.upper + lower * libm::cos(angle),
        )
    }

    fn direction(pitch: f64, lateral: f64) -> DVec3 {
        DVec3::new(
            libm::sin(lateral),
            -libm::cos(lateral) * libm::cos(pitch),
            libm::cos(lateral) * libm::sin(pitch),
        )
    }

    fn response(p: [f64; DOF], f: &Input) -> Response {
        let root = -DVec3::Y * p[0];
        let endpoints = std::array::from_fn(|i| {
            let leg = f.legs[i];
            let geometry = f.geometry[i];
            let lower = leg.length - leg.upper;
            let radius = |a| {
                libm::sqrt(
                    (leg.upper * leg.upper
                        + lower * lower
                        + 2.0 * leg.upper * lower * libm::cos(a))
                    .max(0.0),
                )
            };
            let alpha =
                (leg.flex + p[4 + 3 * i]).clamp(-std::f64::consts::PI, std::f64::consts::PI);
            root + direction(
                geometry.pitch + p[2 + 3 * i],
                geometry.lateral + p[3 + 3 * i],
            ) * (geometry.length + radius(alpha) - geometry.radius)
                - geometry.base
                + geometry.tilt_offset
        });
        Response {
            root,
            endpoints,
            pitch: std::array::from_fn(|i| {
                p[2 + 3 * i] - beta(f.legs[i], f.legs[i].flex + p[4 + 3 * i]) + f.geometry[i].beta
            }),
            lateral: std::array::from_fn(|i| p[3 + 3 * i]),
        }
    }

    fn knee_bound(f: &Input) -> f64 {
        if f.old_ankles.is_some() {
            0.029
        } else {
            f.motion_bound
        }
    }
    fn support_bound(f: &Input) -> f64 {
        if f.old_ankles.is_some() { 0.029 } else { 0.026 }
    }

    fn local(p: [f64; DOF], f: &Input, g: Response) -> [f64; 30] {
        let mut out = [-1.0; 30];
        out[..4].copy_from_slice(&[-p[0], p[0] - GroundPose::MAX_LOWERING, p[1], -p[1]]);
        for i in 0..2 {
            let at = 4 + 11 * i;
            let alpha = f.legs[i].flex + p[4 + 3 * i];
            out[at] = -alpha - std::f64::consts::PI;
            out[at + 1] = alpha - std::f64::consts::PI;
            if f.contacts && f.weights[i] >= 0.7 {
                out[at + 2] = -alpha;
            }
            for a in 0..3 {
                out[at + 3 + 2 * a] = p[2 + 3 * i + a] - f.weights[i] * 2.0;
                out[at + 4 + 2 * a] = -p[2 + 3 * i + a] - f.weights[i] * 2.0;
            }
            if f.contacts && f.weights[i] >= 0.7 {
                let sole = DVec3::from_array(f.legs[i].sole);
                let at = f.origin + f.rotation * (sole + g.endpoints[i]) * f.scale;
                let normal = f.normals[i];
                let support =
                    f.heights[i] - normal.x / normal.y * at.x - normal.z / normal.y * at.z;
                let error = at.y - sole.y * f.scale - support;
                out[4 + 11 * i + 9] = error - support_bound(f);
                out[4 + 11 * i + 10] = -error - support_bound(f);
            }
        }
        if let Some((metric, old)) = f.metric {
            let current = motion(p, f);
            for i in 0..2 {
                out[26 + i] =
                    metric.distance(old[i], current[i]).unwrap_or(1.0) * f.scale - knee_bound(f);
            }
        }
        if let Some(old) = f.old_ankles {
            for i in 0..2 {
                out[28 + i] = (g.endpoints[i] - f.geometry[i].tilt_offset).distance(old[i])
                    * f.scale
                    - f.motion_bound;
            }
        }
        out
    }

    fn edge(g: Response, f: &Input, old: Response) -> [f64; 5] {
        let bound = f.motion_bound;
        let mut out = [0.0; 5];
        out[0] = g.root.distance(old.root) * f.scale - bound;
        for i in 0..2 {
            out[1 + 2 * i] = g.endpoints[i].distance(old.endpoints[i]) * f.scale - bound;
            let angular = libm::hypot(g.pitch[i] - old.pitch[i], g.lateral[i] - old.lateral[i]);
            out[2 + 2 * i] =
                (g.root.distance(old.root) + f.legs[i].upper * angular) * f.scale - bound;
            if f.old_ankles.is_some() && f.metric.is_some() {
                out[2 + 2 * i] = -1.0;
            }
        }
        out
    }

    // Differentiate the baked reach geometry, never sampled bone transforms.
    // Each control affects only the pelvis or one leg. Two signed inequalities
    // express each absolute bound, including a zero-width swing bound. A
    // symmetric derivative of abs(0) would hide that bound from the QP.
    fn response_derivative(p: [f64; DOF], f: &Input) -> [Response; DOF] {
        let mut out = [Response::default(); DOF];
        out[0].root = -DVec3::Y;
        out[0].endpoints = [-DVec3::Y; 2];
        for i in 0..2 {
            let leg = f.legs[i];
            let geometry = f.geometry[i];
            let theta = geometry.pitch + p[2 + 3 * i];
            let phi = geometry.lateral + p[3 + 3 * i];
            let lower = leg.length - leg.upper;
            let radius = |a| {
                libm::sqrt(
                    (leg.upper * leg.upper
                        + lower * lower
                        + 2.0 * leg.upper * lower * libm::cos(a))
                    .max(0.0),
                )
            };
            let raw = leg.flex + p[4 + 3 * i];
            let alpha = raw.clamp(-std::f64::consts::PI, std::f64::consts::PI);
            let r = radius(alpha);
            let length = geometry.length + r - geometry.radius;
            out[2 + 3 * i].endpoints[i] = DVec3::new(
                0.0,
                libm::cos(phi) * libm::sin(theta),
                libm::cos(phi) * libm::cos(theta),
            ) * length;
            out[3 + 3 * i].endpoints[i] = DVec3::new(
                libm::cos(phi),
                libm::sin(phi) * libm::cos(theta),
                -libm::sin(phi) * libm::sin(theta),
            ) * length;
            if raw.abs() < std::f64::consts::PI && r > 1e-12 {
                out[4 + 3 * i].endpoints[i] =
                    direction(theta, phi) * (-leg.upper * lower * libm::sin(alpha) / r);
            }
            out[2 + 3 * i].pitch[i] = 1.0;
            out[3 + 3 * i].lateral[i] = 1.0;
            let raw_radius = radius(raw);
            out[4 + 3 * i].pitch[i] = -lower * (leg.upper * libm::cos(raw) + lower)
                / (raw_radius * raw_radius).max(1e-24);
        }
        out
    }

    fn local_derivative(p: [f64; DOF], f: &Input, d: &[Response; DOF]) -> [[f64; DOF]; 30] {
        let mut out = [[0.0; DOF]; 30];
        out[0][0] = -1.0;
        out[1][0] = 1.0;
        out[2][1] = 1.0;
        out[3][1] = -1.0;
        for i in 0..2 {
            let at = 4 + 11 * i;
            out[at][4 + 3 * i] = -1.0;
            out[at + 1][4 + 3 * i] = 1.0;
            if f.contacts && f.weights[i] >= 0.7 {
                out[at + 2][4 + 3 * i] = -1.0;
            }
            for a in 0..3 {
                out[at + 3 + 2 * a][2 + 3 * i + a] = 1.0;
                out[at + 4 + 2 * a][2 + 3 * i + a] = -1.0;
            }
            if f.contacts && f.weights[i] >= 0.7 {
                let n = f.normals[i] / f.normals[i].y;
                out[at + 9] =
                    std::array::from_fn(|a| (f.rotation * d[a].endpoints[i]).dot(n) * f.scale);
                out[at + 10] = out[at + 9].map(|v| -v);
            }
        }
        if f.metric.is_some() {
            for a in 0..DOF {
                let mut plus = p;
                let mut minus = p;
                plus[a] += 1e-6;
                minus[a] -= 1e-6;
                let lp = local(plus, f, response(plus, f));
                let lm = local(minus, f, response(minus, f));
                for i in 26..28 {
                    out[i][a] = (lp[i] - lm[i]) / 2e-6;
                }
            }
        }
        out
    }

    #[cfg(any())]
    fn edge_derivative(
        g: Response,
        f: &Input,
        old: Response,
        d: &[Response; DOF],
        previous: &[Response; DOF],
    ) -> [[f64; 2 * DOF]; 5] {
        let root = (g.root - old.root).normalize_or_zero();
        let mut out = [[0.0; 2 * DOF]; 5];
        for a in 0..2 * DOF {
            let (d, sign) = if a < DOF {
                (d[a], 1.0)
            } else {
                (previous[a - DOF], -1.0)
            };
            out[0][a] = sign * root.dot(d.root) * f.scale;
            for i in 0..2 {
                let endpoint = (g.endpoints[i] - old.endpoints[i]).normalize_or_zero();
                let pitch = g.pitch[i] - old.pitch[i];
                let lateral = g.lateral[i] - old.lateral[i];
                let length = libm::hypot(pitch, lateral);
                let angular = if length > 0.0 {
                    (pitch * d.pitch[i] + lateral * d.lateral[i]) / length
                } else {
                    0.0
                };
                out[1 + 2 * i][a] = sign * endpoint.dot(d.endpoints[i]) * f.scale;
                out[2 + 2 * i][a] = sign * (root.dot(d.root) + f.legs[i].upper * angular) * f.scale;
            }
        }
        out
    }

    pub(super) fn probe(
        walker: &mut Walker,
        physics: &mut Physics,
        previous: Option<GroundPose>,
        tracks: &[SoleTrack],
        request: &oxel_core::anim_state::GroundingRequest,
        work: &mut u32,
    ) -> Option<GroundPose> {
        let (state, tick, scale) = (&request.state, request.tick, request.scale);
        #[cfg(any())]
        let forecast_start = diagnostics::now();
        if !walker.body.grounded || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let rotation = DQuat::from_rotation_y(walker.facing);
        let travel = previous.map_or(DVec3::ZERO, |p| {
            (walker.body.feet - DVec3::from_array(p.origin)).with_y(0.0)
        });
        let travel = walker
            .ground_plan
            .map_or(travel, |p| DVec3::from_array(p.movement));
        let mut body = walker.body;
        let mut segment_origin = body.feet;
        let mut inputs = Vec::new();
        for dt in 0..=HORIZON {
            let at_tick = Tick(tick.0.saturating_add(u64::from(dt)));
            let legs = sample_reach(tracks, state, at_tick)?;
            if !valid_legs(legs) {
                return None;
            }
            let (_, weights) = sample_soles(tracks, state, at_tick)?;
            let origin = if dt == 0 {
                body.feet
            } else {
                let phase = (dt - 1) % FORECAST_STRIDE;
                if phase == 0 {
                    segment_origin = body.feet;
                    body.step(physics, travel * f64::from(FORECAST_STRIDE));
                }
                segment_origin.lerp(body.feet, f64::from(phase + 1) / f64::from(FORECAST_STRIDE))
            };
            let mut heights = [0.0; 2];
            let mut normals = [DVec3::Y; 2];
            let mut tilt = [DQuat::IDENTITY; 2];
            for i in 0..2 {
                let at = origin + rotation * DVec3::from_array(legs[i].sole) * scale;
                let hit =
                    physics.ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, crate::HitFilter::WORLD)?;
                if hit.normal.y < 0.5 {
                    return None;
                }
                normals[i] = hit.normal;
                heights[i] = hit.point.y
                    + hit.normal.x / hit.normal.y * hit.point.x
                    + hit.normal.z / hit.normal.y * hit.point.z;
                let full = DQuat::from_rotation_arc(DVec3::Y, rotation.inverse() * hit.normal);
                let angle = full.to_axis_angle().1;
                tilt[i] = DQuat::IDENTITY.slerp(
                    full,
                    weights[i] * (35f64.to_radians() / angle.max(1e-12)).min(1.0),
                );
            }
            inputs.push(Input {
                origin,
                rotation,
                scale,
                legs,
                weights,
                heights,
                normals,
                tilt,
                geometry: std::array::from_fn(|i| LegGeometry::new(legs[i], tilt[i])),
                contacts: true,
                motion_bound: 0.026,
                old_ankles: None,
                metric: None,
            });
            if dt == 0
                && previous.and_then(|p| p.shape).is_none()
                && normals.iter().all(|n| (*n - DVec3::Y).length() < 0.001)
            {
                return None;
            }
        }
        let f = inputs.first()?;
        let mut seed = [0.0; DOF];
        let mut old = Response {
            root: DVec3::ZERO,
            endpoints: [DVec3::ZERO; 2],
            pitch: [0.0; 2],
            lateral: [0.0; 2],
        };
        if let Some(p) = previous
            && let Some(shape) = p.shape
        {
            seed[0] = p.lowering;
            old.root = -DVec3::Y * p.lowering;
            for i in 0..2 {
                seed[2 + 3 * i..5 + 3 * i].copy_from_slice(&shape.angles[i]);
                let r = shape.response[i];
                old.endpoints[i] = DVec3::new(r[0], r[1], r[2]);
                old.pitch[i] = r[3];
                old.lateral[i] = r[4];
            }
        }
        let warm = vec![seed.map(|v| v * 0.9); inputs.len()];
        let warm = if conic_weight().is_some() {
            walker
                .ground_plan
                .filter(|h| h.tick.0.saturating_add(1) == tick.0)
                .map_or(warm, |h| {
                    let release = inputs.last().is_some_and(|f| {
                        f.normals.iter().all(|n| (*n - DVec3::Y).length() < 0.001)
                            && (f.heights[0] - f.heights[1]).abs() < 0.001
                    });
                    (0..inputs.len())
                        .map(|t| {
                            let p = h.controls[(t + 1).min(h.controls.len() - 1)];
                            if release && t + 1 == inputs.len() {
                                p.map(|v| v * 0.9)
                            } else {
                                p
                            }
                        })
                        .collect()
                })
        } else {
            warm
        };
        *work = work.saturating_add(1);
        #[cfg(any())]
        diagnostics::forecast(forecast_start, &warm, &inputs, old);
        let (mut p, residual) = plan(warm, &inputs, old, work, request.work_limit);
        p[0][0] = p[0][0].clamp(0.0, GroundPose::MAX_LOWERING);
        p[0][1] = 0.0;
        for i in 0..2 {
            let width = 2.0 * f.weights[i];
            for angle in &mut p[0][2 + 3 * i..5 + 3 * i] {
                *angle = angle.clamp(-width, width);
            }
            let low = if f.weights[i] >= 0.7 {
                0.0
            } else {
                -std::f64::consts::PI
            };
            let angle = (f.legs[i].flex + p[0][4 + 3 * i]).clamp(low, std::f64::consts::PI);
            p[0][4 + 3 * i] = angle - f.legs[i].flex;
        }
        let current_residual = residual_sequence(&p[..1], &inputs[..1], old);
        let current = response(p[0], f);
        // A speculative suffix can fail while the current prefix remains
        // admissible. Check that prefix independently: retain legal controls
        // and 28 mm support/motion guards, reserving 2 mm of the physical bound
        // allowance for interpolation of baked geometry. Never apply an
        // unchecked iterate just because the solver returned it.
        let current_feasible = local(p[0], f, current).iter().enumerate().all(|(i, r)| {
            let support = i >= 4 && (i - 4) % 11 >= 9;
            r.is_finite() && *r <= if support { 0.002 } else { 1e-7 }
        }) && edge(current, f, old)
            .iter()
            .all(|r| r.is_finite() && *r <= 0.002);
        #[cfg(any())]
        diagnostics::prefix(&p[..1], &inputs[..1], old);
        if conic_weight().is_some() {
            walker.ground_plan = p.as_slice().try_into().ok().map(|controls| {
                super::legacy_history::GroundPlanHistory {
                    tick,
                    controls,
                    movement: travel.to_array(),
                    residual,
                    current_residual,
                    current_feasible,
                    work: *work,
                    motion: motion(p[0], f),
                }
            });
        }
        let mut p = p[0];
        // Match the renderer's exact stored displacement, including tiny
        // numerical residuals at the two lowering limits.
        p[0] = p[0].clamp(0.0, GroundPose::MAX_LOWERING);
        if p.iter().all(|v| v.abs() < 1e-6)
            && f.normals.iter().all(|n| (*n - DVec3::Y).length() < 0.001)
        {
            return None;
        }
        let g = response(p, f);
        Some(GroundPose {
            shape: Some(GroundShape {
                pelvis_z: None,
                canonical: false,
                angles: std::array::from_fn(|i| [p[2 + 3 * i], p[3 + 3 * i], p[4 + 3 * i]]),
                response: std::array::from_fn(|i| {
                    let e = g.endpoints[i];
                    [e.x, e.y, e.z, g.pitch[i], g.lateral[i]]
                }),
            }),
            flat_ticks: 0,
            origin: walker.body.feet.to_array(),
            facing: walker.facing,
            elevation: walker.body.feet.y,
            lowering: p[0],
            feet: std::array::from_fn(|i| FootContact {
                yaw: 0.0,
                authored_height: f.legs[i].sole[1],
                height_offset: g.endpoints[i].y,
                sole: (DVec3::from_array(f.legs[i].sole) + g.endpoints[i]).to_array(),
                normal: (f.tilt[i] * DVec3::Y).to_array(),
                weight: if f.weights[i] == 0.0 { 0.0 } else { 1.0 },
            }),
        })
    }
    pub(super) fn project_transition(
        walker: &Walker,
        physics: &mut Physics,
        transition: Transition,
        request: &oxel_core::anim_state::GroundingRequest,
        lod: &mut super::legacy_history::GroundingLod,
        work: &mut u32,
    ) -> Option<GroundPose> {
        let Transition {
            previous,
            planned,
            legs,
            metric,
        } = transition;
        *work = work.saturating_add(u32::from(*work < request.work_limit));
        let fallback = lod.fallback;
        let progress = lod.progress;
        let cheap = controls(fallback, legs);
        let full = controls(planned.or(previous), legs);
        let turning = walker.turning.is_some() && request.active;
        let mix = if request.active && !turning {
            f64::from(progress) / 32.0
        } else {
            0.0
        };
        let target = std::array::from_fn(|a| cheap[a] + (full[a] - cheap[a]) * mix);
        let yaws: [f64; 2] = std::array::from_fn(|i| {
            let yaw = |p: Option<GroundPose>| p.map_or(0.0, |p| p.feet[i].yaw);
            let target = if request.active {
                yaw(fallback) + (yaw(planned.or(previous)) - yaw(fallback)) * mix
            } else {
                0.0
            };
            if turning || (progress == 32 && planned.is_some()) {
                target
            } else {
                yaw(previous) + (target - yaw(previous)) * 0.125
            }
        });
        let tilt: [DQuat; 2] = std::array::from_fn(|i| {
            let normal =
                |p: Option<GroundPose>| p.map_or(DVec3::Y, |p| DVec3::from_array(p.feet[i].normal));
            let target = normal(fallback)
                .lerp(normal(planned.or(previous)), mix)
                .normalize_or_zero();
            let target = if request.active { target } else { DVec3::Y };
            let eased = if turning || (progress == 32 && planned.is_some()) {
                target
            } else {
                normal(previous)
                    .lerp(target, 0.125)
                    .try_normalize()
                    .unwrap_or(DVec3::Y)
            };
            let tilt = DQuat::from_rotation_arc(DVec3::Y, eased);
            DQuat::IDENTITY.slerp(
                tilt,
                (35f64.to_radians() / tilt.to_axis_angle().1.max(1e-12)).min(1.0),
            ) * DQuat::from_rotation_y(yaws[i])
        });
        let mut heights = [0.0; 2];
        let mut normals = [DVec3::Y; 2];
        for i in 0..2 {
            let at = walker.body.feet
                + DQuat::from_rotation_y(walker.facing)
                    * DVec3::from_array(legs[i].sole)
                    * request.scale;
            if let Some(hit) =
                physics.ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, crate::HitFilter::WORLD)
            {
                normals[i] = hit.normal;
                heights[i] = hit.point.y
                    + hit.normal.x / hit.normal.y * hit.point.x
                    + hit.normal.z / hit.normal.y * hit.point.z;
            }
        }
        let f = Input {
            origin: walker.body.feet,
            rotation: DQuat::from_rotation_y(walker.facing),
            scale: request.scale,
            legs,
            weights: [1.0; 2],
            heights,
            normals,
            tilt,
            contacts: request.active,
            motion_bound: 0.029,
            metric: metric.zip(lod.motion),
            old_ankles: walker.recovery_ankles,
            geometry: std::array::from_fn(|i| LegGeometry::new(legs[i], tilt[i])),
        };
        let old = previous
            .and_then(|p| {
                p.shape.map(|s| Response {
                    root: -DVec3::Y * p.lowering,
                    endpoints: s.response.map(|r| DVec3::new(r[0], r[1], r[2])),
                    pitch: s.response.map(|r| r[3]),
                    lateral: s.response.map(|r| r[4]),
                })
            })
            .unwrap_or_default();
        let (projected, residual) = plan(vec![target], &[f], old, work, request.work_limit);
        if !residual.is_finite() || residual > 1e-7 {
            return None;
        }
        let mut p = projected[0];

        p[0] = p[0].clamp(0.0, GroundPose::MAX_LOWERING);
        lod.motion = Some(motion(p, &f));
        if p.iter().all(|v| v.abs() < 1e-6)
            && tilt.iter().all(|t| t.angle_between(DQuat::IDENTITY) < 1e-6)
        {
            return None;
        }
        if !p.iter().all(|v| v.is_finite()) {
            return None;
        }
        let g = response(p, &f);
        Some(GroundPose {
            shape: Some(GroundShape {
                pelvis_z: None,
                canonical: false,
                angles: std::array::from_fn(|i| [p[2 + 3 * i], p[3 + 3 * i], p[4 + 3 * i]]),
                response: std::array::from_fn(|i| {
                    let e = g.endpoints[i];
                    [e.x, e.y, e.z, g.pitch[i], g.lateral[i]]
                }),
            }),
            flat_ticks: 0,
            origin: walker.body.feet.to_array(),
            facing: walker.facing,
            elevation: walker.body.feet.y,
            lowering: p[0],
            feet: std::array::from_fn(|i| FootContact {
                yaw: yaws[i],
                authored_height: legs[i].sole[1],
                height_offset: g.endpoints[i].y,
                sole: (DVec3::from_array(legs[i].sole) + g.endpoints[i]).to_array(),
                normal: (tilt[i] * DVec3::Y).to_array(),
                weight: 1.0,
            }),
        })
    }

    pub(super) fn recovery_forecast(
        walker: &mut Walker,
        physics: &mut Physics,
        previous: Option<GroundPose>,
        tracks: &[SoleTrack],
        request: &oxel_core::anim_state::GroundingRequest,
        work: &mut u32,
    ) -> Option<GroundPose> {
        let (state, tick, scale) = (&request.state, request.tick, request.scale);
        #[cfg(any())]
        let forecast_start = diagnostics::now();
        if !walker.body.grounded || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let travel = previous.map_or(DVec3::ZERO, |p| {
            (walker.body.feet - DVec3::from_array(p.origin)).with_y(0.0)
        });
        let travel = walker
            .ground_plan
            .map_or(travel, |p| DVec3::from_array(p.movement));
        let heading_rate = previous.map_or(0.0, |p| {
            libm::atan2(
                libm::sin(walker.facing - p.facing),
                libm::cos(walker.facing - p.facing),
            )
            .abs()
        });
        let heading_target = if travel.length_squared() > 1e-12 {
            libm::atan2(-travel.x, -travel.z)
        } else {
            walker.facing
        };
        let mut body = walker.body;
        let mut segment_origin = body.feet;
        let mut inputs = Vec::new();
        for dt in 0..=HORIZON {
            let at_tick = Tick(tick.0.saturating_add(u64::from(dt)));
            let rotation = DQuat::from_rotation_y(turn_toward(
                walker.facing,
                heading_target,
                heading_rate * f64::from(dt),
            ));
            let legs = crate::composed_reach(tracks, state, at_tick)?;
            if !valid_legs(legs) {
                return None;
            }
            let (_, weights) = sample_soles(tracks, state, at_tick)?;
            let progress = walker.ground_lod.map_or(32, |l| u32::from(l.progress));
            let release = (f64::from(progress + dt) / 32.0).min(1.0);
            let weights = weights.map(|w| w + (1.0 - w) * (1.0 - release));
            let origin = if dt == 0 {
                body.feet
            } else {
                let phase = (dt - 1) % FORECAST_STRIDE;
                if phase == 0 {
                    segment_origin = body.feet;
                    body.step(physics, travel * f64::from(FORECAST_STRIDE));
                }
                segment_origin.lerp(body.feet, f64::from(phase + 1) / f64::from(FORECAST_STRIDE))
            };
            let mut heights = [0.0; 2];
            let mut normals = [DVec3::Y; 2];
            let mut tilt = [DQuat::IDENTITY; 2];
            for i in 0..2 {
                let at = origin + rotation * DVec3::from_array(legs[i].sole) * scale;
                let hit =
                    physics.ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, crate::HitFilter::WORLD)?;
                if hit.normal.y < 0.5 {
                    return None;
                }
                normals[i] = hit.normal;
                heights[i] = hit.point.y
                    + hit.normal.x / hit.normal.y * hit.point.x
                    + hit.normal.z / hit.normal.y * hit.point.z;
                let full = DQuat::from_rotation_arc(DVec3::Y, rotation.inverse() * hit.normal);
                let angle = full.to_axis_angle().1;
                tilt[i] = DQuat::IDENTITY.slerp(
                    full,
                    weights[i] * (35f64.to_radians() / angle.max(1e-12)).min(1.0),
                );
            }
            for (i, tilt) in tilt.iter_mut().enumerate() {
                let yaw = previous.map_or(0.0, |p| p.feet[i].yaw)
                    * f64::from(32_u32.saturating_sub(progress + dt))
                    / f64::from(33 - progress.min(32));
                *tilt *= DQuat::from_rotation_y(yaw);
            }
            let metric = usize::try_from(state.current.anim.0)
                .ok()
                .and_then(|i| tracks.get(i))
                .and_then(legacy_motion::track_metric);
            inputs.push(Input {
                origin,
                rotation,
                scale,
                legs,
                weights,
                heights,
                normals,
                tilt,
                geometry: std::array::from_fn(|i| LegGeometry::new(legs[i], tilt[i])),
                contacts: true,
                motion_bound: 0.029,
                metric: metric.zip(walker.ground_lod.and_then(|l| l.motion)),
                old_ankles: walker.recovery_ankles,
            });
            if dt == 0
                && previous.and_then(|p| p.shape).is_none()
                && normals.iter().all(|n| (*n - DVec3::Y).length() < 0.001)
            {
                return None;
            }
        }
        let f = inputs.first()?;
        let mut seed = [0.0; DOF];
        let mut old = Response {
            root: DVec3::ZERO,
            endpoints: [DVec3::ZERO; 2],
            pitch: [0.0; 2],
            lateral: [0.0; 2],
        };
        if let Some(p) = previous
            && let Some(shape) = p.shape
        {
            seed[0] = p.lowering;
            old.root = -DVec3::Y * p.lowering;
            for i in 0..2 {
                seed[2 + 3 * i..5 + 3 * i].copy_from_slice(&shape.angles[i]);
                let r = shape.response[i];
                old.endpoints[i] = DVec3::new(r[0], r[1], r[2]);
                old.pitch[i] = r[3];
                old.lateral[i] = r[4];
            }
        }
        let warm = vec![seed.map(|v| v * 0.9); inputs.len()];
        let warm = if conic_weight().is_some() {
            walker
                .ground_plan
                .filter(|h| h.tick.0.saturating_add(1) == tick.0)
                .map_or(warm, |h| {
                    let release = inputs.last().is_some_and(|f| {
                        f.normals.iter().all(|n| (*n - DVec3::Y).length() < 0.001)
                            && (f.heights[0] - f.heights[1]).abs() < 0.001
                    });
                    (0..inputs.len())
                        .map(|t| {
                            let p = h.controls[(t + 1).min(h.controls.len() - 1)];
                            if release && t + 1 == inputs.len() {
                                p.map(|v| v * 0.9)
                            } else {
                                p
                            }
                        })
                        .collect()
                })
        } else {
            warm
        };

        *work = work.saturating_add(1);
        #[cfg(any())]
        diagnostics::forecast(forecast_start, &warm, &inputs, old);
        let (mut p, _initial_residual) = plan(warm, &inputs, old, work, request.work_limit);

        if residual_sequence(&p[..1], &inputs[..1], old) > 1e-7 {
            let (prefix, _prefix_residual) =
                plan(p[..1].to_vec(), &inputs[..1], old, work, request.work_limit);
            p[0] = prefix[0];
        }
        p[0][0] = p[0][0].clamp(0.0, GroundPose::MAX_LOWERING);
        p[0][1] = 0.0;
        for i in 0..2 {
            let width = 2.0 * f.weights[i];
            for angle in &mut p[0][2 + 3 * i..5 + 3 * i] {
                *angle = angle.clamp(-width, width);
            }
            let low = if f.weights[i] >= 0.7 {
                0.0
            } else {
                -std::f64::consts::PI
            };
            let angle = (f.legs[i].flex + p[0][4 + 3 * i]).clamp(low, std::f64::consts::PI);
            p[0][4 + 3 * i] = angle - f.legs[i].flex;
        }
        let current_residual = residual_sequence(&p[..1], &inputs[..1], old);
        let current = response(p[0], f);
        // A speculative suffix can fail while the current prefix remains
        // admissible. Check that prefix independently: retain legal controls
        // and 28 mm support/motion guards, reserving 2 mm of the physical bound
        // allowance for interpolation of baked geometry. Never apply an
        // unchecked iterate just because the solver returned it.
        let current_feasible = local(p[0], f, current).iter().enumerate().all(|(i, r)| {
            let support = i >= 4 && (i - 4) % 11 >= 9;
            let tolerance = if (26..28).contains(&i) {
                0.029 - knee_bound(f)
            } else if i >= 28 {
                0.029 - f.motion_bound
            } else if support {
                0.029 - support_bound(f)
            } else {
                1e-7
            };
            r.is_finite() && *r <= tolerance
        }) && edge(current, f, old)
            .iter()
            .all(|r| r.is_finite() && *r <= 0.029 - f.motion_bound);

        #[cfg(any())]
        diagnostics::prefix(&p[..1], &inputs[..1], old);
        let residual = residual_sequence(&p, &inputs, old);
        if conic_weight().is_some() {
            walker.ground_plan = p.as_slice().try_into().ok().map(|controls| {
                super::legacy_history::GroundPlanHistory {
                    tick,
                    controls,
                    movement: travel.to_array(),
                    residual,
                    current_residual,
                    current_feasible,
                    work: *work,
                    motion: motion(p[0], f),
                }
            });
        }
        let mut p = p[0];
        // Match the renderer's exact stored displacement, including tiny
        // numerical residuals at the two lowering limits.
        p[0] = p[0].clamp(0.0, GroundPose::MAX_LOWERING);
        if p.iter().all(|v| v.abs() < 1e-6)
            && f.normals.iter().all(|n| (*n - DVec3::Y).length() < 0.001)
        {
            return None;
        }
        let g = response(p, f);
        Some(GroundPose {
            shape: Some(GroundShape {
                pelvis_z: None,
                canonical: false,
                angles: std::array::from_fn(|i| [p[2 + 3 * i], p[3 + 3 * i], p[4 + 3 * i]]),
                response: std::array::from_fn(|i| {
                    let e = g.endpoints[i];
                    [e.x, e.y, e.z, g.pitch[i], g.lateral[i]]
                }),
            }),
            flat_ticks: 0,
            origin: walker.body.feet.to_array(),
            facing: walker.facing,
            elevation: walker.body.feet.y,
            lowering: p[0],
            feet: std::array::from_fn(|i| FootContact {
                yaw: previous.map_or(0.0, |p| p.feet[i].yaw)
                    * (1.0
                        - 1.0
                            / f64::from(
                                33 - walker
                                    .ground_lod
                                    .map_or(32, |l| u32::from(l.progress))
                                    .min(32),
                            )),
                authored_height: f.legs[i].sole[1],
                height_offset: g.endpoints[i].y,
                sole: (DVec3::from_array(f.legs[i].sole) + g.endpoints[i]).to_array(),
                normal: (f.tilt[i] * DVec3::Y).to_array(),
                weight: if f.weights[i] == 0.0 { 0.0 } else { 1.0 },
            }),
        })
    }

    fn frame_input(f: &Input, t: usize, p: &[[f64; DOF]], inputs: &[Input]) -> Input {
        let mut out = *f;
        if f.old_ankles.is_some() && t > 0 {
            if let Some((metric, _)) = f.metric {
                out.metric = Some((metric, motion(p[t - 1], &inputs[t - 1])));
            }
            let previous = response(p[t - 1], &inputs[t - 1]);
            out.old_ankles = Some(std::array::from_fn(|i| {
                previous.endpoints[i] - inputs[t - 1].geometry[i].tilt_offset
            }));
        }
        out
    }

    pub(super) fn published_ankles(
        ground: Option<GroundPose>,
        tracks: &[SoleTrack],
        state: &oxel_core::AnimState,
        tick: Tick,
    ) -> [DVec3; 2] {
        let Some(legs) = crate::composed_reach(tracks, state, tick) else {
            return [DVec3::ZERO; 2];
        };
        std::array::from_fn(|i| {
            let Some(g) = ground else { return DVec3::ZERO };
            let Some(shape) = g.shape else {
                return DVec3::ZERO;
            };
            let tilt = DQuat::from_rotation_arc(DVec3::Y, DVec3::from_array(g.feet[i].normal))
                * DQuat::from_rotation_y(g.feet[i].yaw);
            let offset = DVec3::from_array(legs[i].sole) - DVec3::from_array(legs[i].ankle);
            let r = shape.response[i];
            DVec3::new(r[0], r[1], r[2]) - (tilt * offset - offset)
        })
    }

    fn residual_sequence(p: &[[f64; DOF]], inputs: &[Input], old: Response) -> f64 {
        let mut previous = old;
        let mut residual = 0.0_f64;
        for (t, (&at, f)) in p.iter().zip(inputs).enumerate() {
            let evaluated = frame_input(f, t, p, inputs);
            let f = &evaluated;
            let g = response(at, f);
            for r in local(at, f, g).into_iter().chain(edge(g, f, previous)) {
                residual = residual.max(r);
            }
            previous = g;
        }
        residual
    }

    fn conic_weight() -> Option<f64> {
        #[cfg(any())]
        return diagnostics::conic_weight();
        Some(0.000001)
    }

    fn plan(
        mut p: Vec<[f64; DOF]>,
        inputs: &[Input],
        old: Response,
        work: &mut u32,
        limit: u32,
    ) -> (Vec<[f64; DOF]>, f64) {
        #[cfg(any())]
        diagnostics::initial(&p, inputs, old);
        for _ in 0..80 {
            if *work >= limit {
                break;
            }
            let before = residual_sequence(&p, inputs, old);
            #[cfg(any())]
            diagnostics::iteration(&p, inputs, old);
            if before < 1e-7 {
                #[cfg(any())]
                diagnostics::finish("feasible", &p, inputs, old);
                return (p, before);
            }
            #[cfg(any())]
            let rows = if conic_weight().is_none() {
                tangent_rows(&p, inputs, old)
            } else {
                Vec::new()
            };
            #[cfg(any())]
            let qp_start = diagnostics::begin_qp();
            let conic = conic_weight();
            let (step, qp_residual) = if let Some(weight) = conic {
                conic_step(&p, inputs, old, weight, work, limit.saturating_sub(1))
            } else {
                #[cfg(any())]
                {
                    hard_qp(&rows, p.len())
                }
                {
                    return (p, before);
                }
            };
            if !qp_residual.is_finite() || step.iter().flatten().any(|v| !v.is_finite()) {
                return (p, f64::INFINITY);
            }
            #[cfg(any())]
            diagnostics::qp(qp_start, qp_residual);
            let largest = step.iter().flatten().fold(0.0_f64, |m, x| m.max(x.abs()));
            let mut rate = (0.1 / largest.max(0.1)).min(1.0);
            if conic.is_some() {
                rate = 1.0;
            }
            let mut accepted = false;
            #[cfg(any())]
            let search_start = diagnostics::now();
            for _ in 0..16 {
                if *work >= limit {
                    break;
                }
                *work = work.saturating_add(1);
                #[cfg(any())]
                diagnostics::trial();
                let trial: Vec<_> = p
                    .iter()
                    .zip(&step)
                    .map(|(p, d)| std::array::from_fn(|a| p[a] + rate * d[a]))
                    .collect();
                let trial_residual = residual_sequence(&trial, inputs, old);
                #[cfg(any())]
                diagnostics::trial_residual(trial_residual);
                if trial_residual < before {
                    p = trial;
                    accepted = true;
                    break;
                }
                rate *= 0.5;
            }
            #[cfg(any())]
            diagnostics::searched(search_start, largest, rate, accepted, &p, inputs, old);
            if !accepted {
                #[cfg(any())]
                diagnostics::finish("line-search", &p, inputs, old);
                break;
            }
        }
        let r = residual_sequence(&p, inputs, old);
        #[cfg(any())]
        diagnostics::finish("iteration-limit", &p, inputs, old);
        (p, r)
    }

    #[cfg(any())]
    fn tangent_rows(p: &[[f64; DOF]], inputs: &[Input], old: Response) -> Vec<Inequality> {
        let start = diagnostics::now();
        let mut rows = Vec::with_capacity(p.len() * 31);
        let responses: Vec<_> = p.iter().zip(inputs).map(|(&p, f)| response(p, f)).collect();
        let derivatives: Vec<_> = p
            .iter()
            .zip(inputs)
            .map(|(&p, f)| response_derivative(p, f))
            .collect();
        for t in 0..p.len() {
            let previous = if t == 0 { old } else { responses[t - 1] };
            let r = local(p[t], &inputs[t], responses[t]);
            let derivative = local_derivative(p[t], &inputs[t], &derivatives[t]);
            for (i, &r) in r.iter().enumerate().filter(|(_, r)| **r > -0.1) {
                rows.push(Inequality {
                    tick: t,
                    previous: false,
                    residual: r,
                    gradient: std::array::from_fn(|a| if a < DOF { derivative[i][a] } else { 0.0 }),
                });
            }
            let r = edge(responses[t], &inputs[t], previous);
            let prior = if t == 0 {
                [Response::default(); DOF]
            } else {
                derivatives[t - 1]
            };
            let derivative =
                edge_derivative(responses[t], &inputs[t], previous, &derivatives[t], &prior);
            for (i, &r) in r.iter().enumerate().filter(|(_, r)| **r > -0.1) {
                rows.push(Inequality {
                    tick: t,
                    previous: t > 0,
                    residual: r,
                    gradient: derivative[i],
                });
            }
        }
        diagnostics::constructed(start, rows.len());
        rows
    }

    #[cfg(any())]
    struct Inequality {
        tick: usize,
        previous: bool,
        gradient: [f64; 2 * DOF],
        residual: f64,
    }

    // Keep the motion balls in the convex subproblem
    // instead of replacing each by a tangent half-space.
    fn conic_step(
        p: &[[f64; DOF]],
        inputs: &[Input],
        old: Response,
        weight: f64,
        work: &mut u32,
        limit: u32,
    ) -> (Vec<[f64; DOF]>, f64) {
        if *work >= limit {
            return (vec![[0.0; DOF]; p.len()], f64::INFINITY);
        }
        *work = work.saturating_add(1);
        #[cfg(any())]
        let construction_start = diagnostics::now();
        struct Row {
            terms: Vec<(usize, f64)>,
            offset: f64,
        }
        struct Group {
            at: usize,
            kind: u8,
            bound: f64,
        }
        let responses: Vec<_> = p.iter().zip(inputs).map(|(&p, f)| response(p, f)).collect();
        let derivatives: Vec<_> = p
            .iter()
            .zip(inputs)
            .map(|(&p, f)| response_derivative(p, f))
            .collect();
        let mut rows = Vec::new();
        let mut groups = Vec::new();
        for t in 0..p.len() {
            let f = &inputs[t];
            let evaluated = frame_input(f, t, p, inputs);
            let f = &evaluated;
            let g = responses[t];
            let previous = if t == 0 { old } else { responses[t - 1] };
            let d = &derivatives[t];
            let prior = if t == 0 {
                [Response::default(); DOF]
            } else {
                derivatives[t - 1]
            };
            let local_d = local_derivative(p[t], f, d);
            for (i, r) in local(p[t], f, g).into_iter().enumerate().filter(|(i, r)| {
                if f.old_ankles.is_some() && f.metric.is_some() && *i >= 26 {
                    return false;
                }
                let _ = i;
                *r > -0.1
            }) {
                groups.push(Group {
                    at: rows.len(),
                    kind: 0,
                    bound: 0.0,
                });
                let terms: Vec<_> = (0..DOF)
                    .filter_map(|a| (local_d[i][a] != 0.0).then_some((t * DOF + a, local_d[i][a])))
                    .collect();
                rows.push(Row { terms, offset: r });
            }
            if f.old_ankles.is_some()
                && let Some((metric, prior_motion)) = f.metric
            {
                for (foot, &old_motion) in prior_motion.iter().enumerate() {
                    let current = motion(p[t], f)[foot];
                    let Some(value) = metric.factor(old_motion, current) else {
                        return (vec![[0.0; DOF]; p.len()], f64::INFINITY);
                    };
                    groups.push(Group {
                        at: rows.len(),
                        kind: 2,
                        bound: knee_bound(f) - (current.upper - old_motion.upper).abs() * f.scale,
                    });
                    let mut current_d = [DVec3::ZERO; DOF];
                    let mut previous_d = current_d;
                    for a in 0..DOF {
                        let mut plus = p[t];
                        let mut minus = plus;
                        plus[a] += 1e-6;
                        minus[a] -= 1e-6;
                        let evaluate = |at| {
                            metric
                                .factor(old_motion, motion(at, f)[foot])
                                .unwrap_or(DVec3::splat(1.0))
                        };
                        current_d[a] = (evaluate(plus) - evaluate(minus)) * (f.scale / 2e-6);
                        if t > 0 {
                            let mut plus = p[t - 1];
                            let mut minus = plus;
                            plus[a] += 1e-6;
                            minus[a] -= 1e-6;
                            let evaluate = |at| {
                                metric
                                    .factor(motion(at, &inputs[t - 1])[foot], current)
                                    .unwrap_or(DVec3::splat(1.0))
                            };
                            previous_d[a] = (evaluate(plus) - evaluate(minus)) * (f.scale / 2e-6);
                        }
                    }
                    for axis in 0..3 {
                        let mut terms = Vec::new();
                        for a in 0..DOF {
                            if current_d[a][axis] != 0.0 {
                                terms.push((t * DOF + a, current_d[a][axis]));
                            }
                            if t > 0 && previous_d[a][axis] != 0.0 {
                                terms.push(((t - 1) * DOF + a, previous_d[a][axis]));
                            }
                        }
                        rows.push(Row {
                            terms,
                            offset: value[axis] * f.scale,
                        });
                    }
                }
            }
            if f.old_ankles.is_some()
                && let Some(old) = f.old_ankles
            {
                for (foot, old) in old.into_iter().enumerate() {
                    groups.push(Group {
                        at: rows.len(),
                        kind: 2,
                        bound: f.motion_bound,
                    });
                    for axis in 0..3 {
                        let mut terms = Vec::new();
                        for a in 0..DOF {
                            let v = d[a].endpoints[foot][axis] * f.scale;
                            if v != 0.0 {
                                terms.push((t * DOF + a, v));
                            }
                            let v = -prior[a].endpoints[foot][axis] * f.scale;
                            if t > 0 && v != 0.0 {
                                terms.push(((t - 1) * DOF + a, v));
                            }
                        }
                        rows.push(Row {
                            terms,
                            offset: (g.endpoints[foot] - f.geometry[foot].tilt_offset - old[foot])
                                [axis]
                                * f.scale,
                        });
                    }
                }
            }
            for group in 0..5 {
                if f.old_ankles.is_some() && f.metric.is_some() && (group == 2 || group == 4) {
                    continue;
                }
                groups.push(Group {
                    at: rows.len(),
                    kind: if group == 0 {
                        1
                    } else if group % 2 == 1 {
                        2
                    } else {
                        3
                    },
                    bound: f.motion_bound,
                });
                let component = |g: Response, axis: usize| match group {
                    0 => g.root.y,
                    1 | 3 => g.endpoints[(group - 1) / 2][axis],
                    _ => match axis {
                        0 => g.root.y,
                        1 => f.legs[(group - 2) / 2].upper * g.pitch[(group - 2) / 2],
                        _ => f.legs[(group - 2) / 2].upper * g.lateral[(group - 2) / 2],
                    },
                };
                for axis in 0..if group == 0 { 1 } else { 3 } {
                    let mut terms = Vec::new();
                    for a in 0..DOF {
                        let value = component(d[a], axis) * f.scale;
                        if value != 0.0 {
                            terms.push((t * DOF + a, value));
                        }
                        if t > 0 {
                            let value = -component(prior[a], axis) * f.scale;
                            if value != 0.0 {
                                terms.push(((t - 1) * DOF + a, value));
                            }
                        }
                    }
                    rows.push(Row {
                        terms,
                        offset: (component(g, axis) - component(previous, axis)) * f.scale,
                    });
                }
            }
        }

        let n = p.len() * DOF;
        let mut factor = vec![[0.0; 2 * DOF]; n];
        for row in &mut factor {
            row[0] = weight;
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
            for j in i.saturating_sub(2 * DOF - 1)..=i {
                let mut v = factor[i][i - j];
                for k in i.saturating_sub(2 * DOF - 1)..j {
                    v -= factor[i][i - k] * factor[j][j - k];
                }
                factor[i][i - j] = if i == j {
                    libm::sqrt(v)
                } else {
                    v / factor[j][0]
                };
            }
        }
        #[cfg(any())]
        diagnostics::constructed(construction_start, rows.len());
        let project = |values: &mut [f64]| {
            for group in &groups {
                let a = group.at;
                match group.kind {
                    0 => values[a] = values[a].min(0.0),
                    1 => values[a] = values[a].clamp(-group.bound, group.bound),
                    2 => {
                        let length = DVec3::from_slice(&values[a..a + 3]).length();
                        let scale = (group.bound / length.max(1e-24)).min(1.0);
                        for v in &mut values[a..a + 3] {
                            *v *= scale;
                        }
                    }
                    _ => {
                        let root = values[a].abs();
                        let length = libm::hypot(values[a + 1], values[a + 2]);
                        if root + length > group.bound {
                            let lambda = (root + length - group.bound) * 0.5;
                            let new_root = (root - lambda).clamp(0.0, group.bound);
                            let new_length = (length - lambda).clamp(0.0, group.bound);
                            values[a] = values[a].signum() * new_root;
                            let scale = new_length / length.max(1e-24);
                            values[a + 1] *= scale;
                            values[a + 2] *= scale;
                        }
                    }
                }
            }
        };
        let mut u = vec![0.0; rows.len()];
        let mut z: Vec<_> = rows.iter().zip(&u).map(|(r, u)| r.offset + u).collect();
        project(&mut z);
        let mut x = vec![0.0; n];
        let mut residual = f64::INFINITY;
        for iteration in 0..2048 {
            if *work >= limit {
                break;
            }
            *work = work.saturating_add(1);
            #[cfg(any())]
            diagnostics::sweep();
            x.fill(0.0);
            for (j, row) in rows.iter().enumerate() {
                let rhs = z[j] - row.offset - u[j];
                for &(a, value) in &row.terms {
                    x[a] += value * rhs;
                }
            }
            for i in 0..n {
                for j in i.saturating_sub(2 * DOF - 1)..i {
                    x[i] -= factor[i][i - j] * x[j];
                }
                x[i] /= factor[i][0];
            }
            for i in (0..n).rev() {
                for j in i + 1..(i + 2 * DOF).min(n) {
                    x[i] -= factor[j][j - i] * x[j];
                }
                x[i] /= factor[i][0];
            }
            let v: Vec<_> = rows
                .iter()
                .map(|r| r.offset + r.terms.iter().map(|&(a, v)| v * x[a]).sum::<f64>())
                .collect();
            let alpha = 1.0;
            let relaxed: Vec<_> = v
                .iter()
                .zip(&z)
                .map(|(v, z)| alpha * v + (1.0 - alpha) * z)
                .collect();
            z = relaxed.iter().zip(&u).map(|(v, u)| v + u).collect();
            project(&mut z);
            residual = 0.0_f64;
            for j in 0..z.len() {
                u[j] += relaxed[j] - z[j];
                residual = residual.max((v[j] - z[j]).abs());
            }
            if residual < 1e-8 {
                break;
            }
            if iteration % 8 == 7 {
                // A separating dual direction certifies that the current
                // affine response model has no feasible point in the legal
                // control box. More splitting cannot repair that model;
                // return its best step to the nonlinear feasibility check.
                let mut stationarity = vec![0.0; n];
                let mut gap = 0.0;
                for (row, &dual) in rows.iter().zip(&u) {
                    gap += row.offset * dual;
                    for &(a, value) in &row.terms {
                        stationarity[a] += value * dual;
                    }
                }
                for group in &groups {
                    let a = group.at;
                    let support = match group.kind {
                        0 => 0.0,
                        1 => u[a].abs(),
                        2 => DVec3::from_slice(&u[a..a + 3]).length(),
                        _ => u[a].abs().max(libm::hypot(u[a + 1], u[a + 2])),
                    };
                    gap -= group.bound * support;
                }
                let error = stationarity
                    .iter()
                    .enumerate()
                    .map(|(a, v)| {
                        let q = p[a / DOF][a % DOF];
                        let bound = match a % DOF {
                            0 => q.abs().max((GroundPose::MAX_LOWERING - q).abs()),
                            1 => q.abs(),
                            _ => 2.0 + q.abs(),
                        };
                        v.abs() * bound
                    })
                    .sum::<f64>();
                if gap > error + 1e-10 * u.iter().map(|v| v.abs()).sum::<f64>().max(1.0) {
                    #[cfg(any())]
                    diagnostics::convex_exit("infeasible-linearization");
                    break;
                }
            }
        }

        (x.as_chunks::<DOF>().0.to_vec(), residual)
    }

    #[cfg(any())]
    fn row_dot(row: &Inequality, values: &[[f64; DOF]]) -> f64 {
        let n = if row.previous { 2 * DOF } else { DOF };
        (0..n)
            .map(|a| row.gradient[a] * values[row.tick - usize::from(a >= DOF)][a % DOF])
            .sum()
    }

    // Dual coordinate descent for the minimum-norm constrained displacement.
    // A row touches at most two neighbouring forecast ticks. Updating its
    // multiplier therefore needs only a sparse dot and vector update, with
    // no dense factorization. The nonlinear line search still checks every
    // support and motion constraint after each proposed step.
    #[cfg(any())]
    fn hard_qp(rows: &[Inequality], n: usize) -> (Vec<[f64; DOF]>, f64) {
        #[cfg(any())]
        if diagnostics::reference_enabled() {
            return reference_qp(rows, n);
        }
        struct SparseRow {
            terms: [(usize, f64); 2 * DOF],
            len: usize,
            norm: f64,
            length: f64,
            residual: f64,
            dual: f64,
        }
        let mut sparse: Vec<_> = rows
            .iter()
            .map(|row| {
                let mut terms = [(0, 0.0); 2 * DOF];
                let mut len = 0;
                let mut norm = 0.0;
                for a in 0..if row.previous { 2 * DOF } else { DOF } {
                    let value = row.gradient[a];
                    if value != 0.0 {
                        terms[len] = ((row.tick - usize::from(a >= DOF)) * DOF + a % DOF, value);
                        len += 1;
                        norm += value * value;
                    }
                }
                SparseRow {
                    terms,
                    len,
                    norm,
                    length: libm::sqrt(norm),
                    residual: row.residual,
                    dual: 0.0,
                }
            })
            .collect();
        let mut delta = vec![0.0; n * DOF];
        for _ in 0..256 {
            #[cfg(any())]
            diagnostics::sweep();
            let mut largest = 0.0_f64;
            for row in &mut sparse {
                if row.norm < 1e-20 {
                    continue;
                }
                let terms = &row.terms[..row.len];
                let residual = terms
                    .iter()
                    .map(|&(a, value)| value * delta[a])
                    .sum::<f64>()
                    + row.residual;
                let next = (row.dual + residual / row.norm).max(0.0);
                let change = row.dual - next;
                if change == 0.0 {
                    continue;
                }
                row.dual = next;
                largest = largest.max(change.abs() * row.length);
                for &(a, value) in terms {
                    delta[a] += change * value;
                }
            }
            if largest < 1e-9 {
                break;
            }
        }
        let delta = delta.as_chunks::<DOF>().0.to_vec();
        let residual = rows
            .iter()
            .map(|r| row_dot(r, &delta) + r.residual)
            .fold(0.0_f64, f64::max);
        (delta, residual)
    }

    // Compiled only into CPU test harnesses. Timings and captured inputs never
    // enter simulation state or choose solver work.
    #[cfg(any())]
    pub(crate) mod diagnostics {
        include!("../tests/support/grounding_diagnostics.rs");
    }

    #[cfg(any())]
    fn reference_qp(rows: &[Inequality], n: usize) -> (Vec<[f64; DOF]>, f64) {
        let mut delta = vec![[0.0; DOF]; n];
        let mut slack: Vec<_> = rows.iter().map(|r| (-r.residual).max(0.001)).collect();
        let mut dual = vec![1.0; rows.len()];
        for _ in 0..45 {
            let mu = slack.iter().zip(&dual).map(|(s, l)| s * l).sum::<f64>()
                / f64::from(u32::try_from(rows.len()).expect("constraint count fits u32"));
            let primal: Vec<_> = rows
                .iter()
                .zip(&slack)
                .map(|(r, s)| row_dot(r, &delta) + r.residual + s)
                .collect();
            let cent: Vec<_> = slack
                .iter()
                .zip(&dual)
                .map(|(s, l)| s * l - 0.1 * mu)
                .collect();
            let mut diagonal = vec![[[0.0; DOF]; DOF]; n];
            let mut lower = vec![[[0.0; DOF]; DOF]; n];
            let mut rhs: Vec<_> = delta.iter().map(|p| p.map(|v| -v)).collect();
            for d in &mut diagonal {
                for (i, row) in d.iter_mut().enumerate() {
                    row[i] = 1.0;
                }
            }
            for (j, row) in rows.iter().enumerate() {
                let len = if row.previous { 2 * DOF } else { DOF };
                let ratio = (dual[j] / slack[j]).min(1e10);
                let factor = -dual[j] + cent[j] / slack[j] - ratio * primal[j];
                for a in 0..len {
                    if row.gradient[a] == 0.0 {
                        continue;
                    }
                    let at = row.tick - usize::from(a >= DOF);
                    rhs[at][a % DOF] += row.gradient[a] * factor;
                    for b in 0..len {
                        if row.gradient[b] == 0.0 {
                            continue;
                        }
                        let value = ratio * row.gradient[a] * row.gradient[b];
                        let bt = row.tick - usize::from(b >= DOF);
                        if at == bt {
                            diagonal[at][a % DOF][b % DOF] += value;
                        } else if at > bt {
                            lower[at][a % DOF][b % DOF] += value;
                        }
                    }
                }
            }
            let direction = block_solve(diagonal, &lower, rhs);
            if direction.iter().flatten().any(|d| !d.is_finite()) {
                break;
            }
            let ds: Vec<_> = rows
                .iter()
                .enumerate()
                .map(|(j, row)| -primal[j] - row_dot(row, &direction))
                .collect();
            let dl: Vec<_> = ds
                .iter()
                .enumerate()
                .map(|(j, ds)| (-cent[j] - dual[j] * ds) / slack[j])
                .collect();
            let mut rate = 1.0_f64;
            for j in 0..rows.len() {
                if ds[j] < 0.0 {
                    rate = rate.min(-0.99 * slack[j] / ds[j]);
                }
                if dl[j] < 0.0 {
                    rate = rate.min(-0.99 * dual[j] / dl[j]);
                }
            }
            for (p, d) in delta.iter_mut().zip(direction) {
                for a in 0..DOF {
                    p[a] += rate * d[a];
                }
            }
            for j in 0..rows.len() {
                slack[j] += rate * ds[j];
                dual[j] += rate * dl[j];
            }
            let residual = rows
                .iter()
                .map(|r| row_dot(r, &delta) + r.residual)
                .fold(0.0_f64, f64::max);
            if residual < 1e-8 && mu < 1e-9 {
                break;
            }
            if slack.iter().any(|s| *s < 1e-18) || dual.iter().any(|l| *l > 1e16) {
                break;
            }
        }
        let residual = rows
            .iter()
            .map(|r| row_dot(r, &delta) + r.residual)
            .fold(0.0_f64, f64::max);
        (delta, residual)
    }

    #[cfg(any())]
    type Matrix = [[f64; DOF]; DOF];

    #[cfg(any())]
    fn inverse(matrix: Matrix) -> Matrix {
        let mut rows = [[0.0; 2 * DOF]; DOF];
        for i in 0..DOF {
            for j in 0..DOF {
                rows[i][j] = matrix[i][j];
            }
            rows[i][DOF + i] = 1.0;
        }
        for col in 0..DOF {
            let pivot = (col..DOF)
                .max_by(|&a, &b| rows[a][col].abs().total_cmp(&rows[b][col].abs()))
                .expect("the pivot range contains its diagonal");
            rows.swap(col, pivot);
            let divisor = rows[col][col];
            assert!(divisor.abs() > 1e-14, "singular damped trajectory solve");
            for value in &mut rows[col] {
                *value /= divisor;
            }
            let pivot_row = rows[col];
            for (i, row) in rows.iter_mut().enumerate() {
                if i != col {
                    let factor = row[col];
                    for (value, pivot) in row.iter_mut().zip(pivot_row) {
                        *value -= factor * pivot;
                    }
                }
            }
        }
        std::array::from_fn(|i| std::array::from_fn(|j| rows[i][DOF + j]))
    }

    // The identity regularizer in hard_qp makes the diagonal blocks invertible.
    #[cfg(any())]
    fn block_solve(
        mut diagonal: Vec<Matrix>,
        lower: &[Matrix],
        mut rhs: Vec<[f64; DOF]>,
    ) -> Vec<[f64; DOF]> {
        let n = diagonal.len();
        let mut inverses = vec![[[0.0; DOF]; DOF]; n];
        for t in 0..n {
            if t > 0 {
                let e: Matrix = std::array::from_fn(|a| {
                    std::array::from_fn(|b| {
                        (0..DOF)
                            .map(|k| lower[t][a][k] * inverses[t - 1][k][b])
                            .sum()
                    })
                });
                for a in 0..DOF {
                    for b in 0..DOF {
                        diagonal[t][a][b] -=
                            (0..DOF).map(|k| e[a][k] * lower[t][b][k]).sum::<f64>();
                    }
                    rhs[t][a] -= (0..DOF).map(|k| e[a][k] * rhs[t - 1][k]).sum::<f64>();
                }
            }
            inverses[t] = inverse(diagonal[t]);
        }
        let mut out = vec![[0.0; DOF]; n];
        for t in (0..n).rev() {
            let mut b = rhs[t];
            if t + 1 < n {
                for a in 0..DOF {
                    b[a] -= (0..DOF)
                        .map(|k| lower[t + 1][k][a] * out[t + 1][k])
                        .sum::<f64>();
                }
            }
            out[t] = std::array::from_fn(|a| (0..DOF).map(|k| inverses[t][a][k] * b[k]).sum());
        }
        out
    }

    #[cfg(any())]
    mod tests {
        use super::*;
        #[test]
        fn analytic_constraints_match_central_differences() {
            let legs = [LegReach {
                axis: [0.0, -1.0, 0.0],
                inactive_bias: [0.0; 3],
                upper: 0.43,
                length: 0.85,
                flex: 0.3,
                hip: [0.1, 0.9, 0.0],
                ankle: [0.12, 0.06, -0.1],
                sole: [0.12, 0.0, -0.16],
            }; 2];
            let tilt = [DQuat::from_rotation_x(0.2); 2];
            let mut input = Input {
                origin: DVec3::new(2.0, 0.02, -3.0),
                rotation: DQuat::from_rotation_y(0.4),
                scale: 2.1 / 1.8,
                legs,
                weights: [1.0, 0.3],
                heights: [0.2, -0.1],
                normals: [DVec3::new(0.1, 1.0, -0.3).normalize(); 2],
                tilt,
                geometry: std::array::from_fn(|i| LegGeometry::new(legs[i], tilt[i])),
                contacts: true,
                motion_bound: 0.026,
                old_ankles: None,
                metric: None,
            };
            for flex in [-0.4, -0.0001, 0.0, 0.0001, 0.5] {
                input.legs[0].flex = flex;
                input.geometry[0] = LegGeometry::new(input.legs[0], input.tilt[0]);
                let p = [0.12, 0.0, 0.03, -0.02, 0.0, -0.05, 0.04, 0.06];
                let before = [0.11, 0.0, 0.02, -0.01, 0.01, -0.03, 0.03, 0.05];
                let g = response(p, &input);
                let old = response(before, &input);
                let d = response_derivative(p, &input);
                let local_d = local_derivative(p, &input, &d);
                for i in 0..2 {
                    for a in 0..3 {
                        assert_eq!(local_d[4 + 11 * i + 3 + 2 * a][2 + 3 * i + a], 1.0);
                        assert_eq!(local_d[4 + 11 * i + 4 + 2 * a][2 + 3 * i + a], -1.0);
                    }
                }
                let edge_d =
                    edge_derivative(g, &input, old, &d, &response_derivative(before, &input));
                for a in 0..2 * DOF {
                    let mut plus = if a < DOF { p } else { before };
                    let mut minus = plus;
                    plus[a % DOF] += 1e-6;
                    minus[a % DOF] -= 1e-6;
                    let gp = response(plus, &input);
                    let gm = response(minus, &input);
                    if a < DOF {
                        let lp = local(plus, &input, gp);
                        let lm = local(minus, &input, gm);
                        for i in 0..lp.len() {
                            let numerical = (lp[i] - lm[i]) / 2e-6;
                            assert!(
                                (local_d[i][a] - numerical).abs() < 1e-7,
                                "local flex {flex} row {i} control {a}: {} vs {numerical}",
                                local_d[i][a]
                            );
                        }
                    }
                    let ep = if a < DOF {
                        edge(gp, &input, old)
                    } else {
                        edge(g, &input, gp)
                    };
                    let em = if a < DOF {
                        edge(gm, &input, old)
                    } else {
                        edge(g, &input, gm)
                    };
                    for i in 0..ep.len() {
                        let numerical = (ep[i] - em[i]) / 2e-6;
                        assert!(
                            (edge_d[i][a] - numerical).abs() < 1e-7,
                            "edge flex {flex} row {i} control {a}: {} vs {numerical}",
                            edge_d[i][a]
                        );
                    }
                }
            }
        }

        #[test]
        fn hard_qp_keeps_local_and_coupled_limits() {
            diagnostics::use_reference(false);
            let local = Inequality {
                tick: 1,
                previous: false,
                gradient: std::array::from_fn(|a| if a == 0 { -1.0 } else { 0.0 }),
                residual: 0.25,
            };
            let edge = Inequality {
                tick: 1,
                previous: true,
                gradient: std::array::from_fn(|a| match a {
                    0 => -1.0,
                    DOF => 1.0,
                    _ => 0.0,
                }),
                residual: 0.4,
            };
            let rows = [local, edge];
            let (solution, residual) = hard_qp(&rows, 2);
            assert!(residual < 1e-7, "QP residual {residual}");
            assert!((solution[1][0] - 0.25).abs() < 1e-5);
            assert!((solution[0][0] + 0.15).abs() < 1e-5);
            let (reference, _) = reference_qp(&rows, 2);
            for (a, b) in solution.iter().flatten().zip(reference.iter().flatten()) {
                assert!((a - b).abs() < 1e-7);
            }
            diagnostics::use_reference(true);
            let (_, reference_residual) = hard_qp(&rows, 2);
            assert!(reference_residual < 1e-7);
            diagnostics::use_reference(false);
        }

        #[test]
        fn recorded_slow_window_preserves_full_nonlinear_feasibility() {
            diagnostics::use_conic(Some(0.000001));
            for block in include_str!("../tests/fixtures/grounding-window.txt")
                .split("tick ")
                .skip(1)
            {
                let (tick, capture) = block.split_once('\n').unwrap();
                super::super::diagnostics::reset();
                let (p, residual) = diagnostics::replay(capture);
                let stats = diagnostics::take();
                assert!(p.iter().flatten().all(|v| v.is_finite()));
                assert!(residual < 1e-7, "tick {tick}: {residual}");
                assert_eq!(stats.exit, "feasible");
            }
        }

        #[test]
        fn inconsistent_hard_constraints_are_not_reported_feasible() {
            let rows = [-1.0, 1.0].map(|sign| Inequality {
                tick: 0,
                previous: false,
                gradient: std::array::from_fn(|a| if a == 0 { sign } else { 0.0 }),
                residual: if sign < 0.0 { 0.2 } else { -0.1 },
            });
            let (solution, residual) = hard_qp(&rows, 1);
            assert!(solution.iter().flatten().all(|v| v.is_finite()));
            assert!(
                residual >= 0.049999,
                "inconsistent QP was accepted: {residual}"
            );
        }
    }
}
