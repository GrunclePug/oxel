//! Melee swings (SPEC 5.16): start-up, active and recovery ticks, and a blade
//! swept along an arc during the active ticks, hitting each character at most
//! once per swing.
//!
//! The blade is a segment from the swing's pivot out to its reach, thickened
//! by its radius. Each active tick it sweeps from where it was at the end of
//! the last tick to where it is now, so a swing too fast to touch a target at
//! any tick's end still hits what it passes through. A hit counts only when no
//! world geometry stands between the pivot and the point hit.

use glam::{DQuat, DVec3};
use oxel_core::{EntityKey, libm};
use rapier3d_f64::parry::query;
use rapier3d_f64::parry::shape::{RoundShape, Triangle};
use rapier3d_f64::prelude::*;
use serde::{Deserialize, Serialize};

use crate::hit::{CHARACTERS, sees};
use crate::{HitFilter, Physics};

/// The largest turn, in degrees, one piece of a tick's sweep covers. A
/// tick's sweep is split into pieces no wider than this, each a flat slice
/// whose edge (a chord) stays within a few millimetres of the arc.
pub const MAX_PIECE_DEGREES: f64 = 10.0;

/// A world hit nearer than the point hit by more than this, in metres, blocks it.
const BLOCK_SLACK: f64 = 0.01;

/// How long each part of a swing lasts, in ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwingTiming {
    /// Wind-up before the blade can hit.
    pub startup: u32,
    /// Ticks the blade sweeps its arc and can hit.
    pub active: u32,
    /// Follow-through after it can no longer hit.
    pub recovery: u32,
}

impl SwingTiming {
    /// The whole swing's length in ticks.
    pub fn total(self) -> u32 {
        self.startup
            .saturating_add(self.active)
            .saturating_add(self.recovery)
    }
}

/// The blade's path, in the attacker's frame: feet at the origin, facing -Z,
/// +Y up, turned with the attacker's heading.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SwingArc {
    /// The pivot the blade turns about (a shoulder), from the feet.
    pub pivot: DVec3,
    /// The blade's direction when the active ticks begin.
    pub start: DVec3,
    /// Its direction when they end. It turns from `start` to `end` the short
    /// way round, at an even rate; directions exactly opposite turn about an
    /// arbitrary but fixed perpendicular axis.
    pub end: DVec3,
    /// How far the blade reaches from the pivot, in metres.
    pub reach: f64,
    /// The blade's thickness: the radius around its segment, in metres.
    pub radius: f64,
}

impl SwingArc {
    /// The blade's unit direction `t` of the way through the arc (0 to 1).
    pub fn direction(&self, t: f64) -> DVec3 {
        let s = self.start.normalize_or_zero();
        let e = self.end.normalize_or_zero();
        let cross = s.cross(e);
        let sin = cross.length();
        let cos = s.dot(e);
        let angle = libm::atan2(sin, cos);
        let axis = if sin > 1e-12 {
            cross / sin
        } else if cos > 0.0 {
            return s;
        } else {
            s.any_orthonormal_vector()
        };
        DQuat::from_axis_angle(axis, angle * t) * s
    }

    /// The angle the blade turns through, in radians.
    pub fn angle(&self) -> f64 {
        let s = self.start.normalize_or_zero();
        let e = self.end.normalize_or_zero();
        libm::atan2(s.cross(e).length(), s.dot(e))
    }
}

/// Where a swing is: the part its last stepped tick was in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum SwingPhase {
    /// Winding up (also before the first step).
    Startup,
    /// The blade can hit.
    Active,
    /// Following through.
    Recovery,
    /// Over: stepped past its last tick.
    Done,
}

/// A character the blade hit.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct MeleeHit {
    /// Who was hit.
    pub target: EntityKey,
    /// Where: on the target's capsule.
    pub point: DVec3,
    /// The capsule's outward normal there.
    pub normal: DVec3,
}

/// One swing in progress. Games keep it in the attacker's components and
/// step it once a tick until [`Swing::finished`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Swing {
    /// Its timing.
    pub timing: SwingTiming,
    /// Its blade's path.
    pub arc: SwingArc,
    /// Ticks stepped so far.
    pub elapsed: u32,
    /// The characters it has hit, in the order it hit them.
    pub hit: Vec<EntityKey>,
}

impl Swing {
    /// A swing about to start.
    pub fn new(timing: SwingTiming, arc: SwingArc) -> Self {
        Self {
            timing,
            arc,
            elapsed: 0,
            hit: Vec::new(),
        }
    }

    /// The part of the swing the last stepped tick was in.
    pub fn phase(&self) -> SwingPhase {
        let t = self.timing;
        let n = self.elapsed;
        if n <= t.startup {
            SwingPhase::Startup
        } else if n <= t.startup.saturating_add(t.active) {
            SwingPhase::Active
        } else if n <= t.total() {
            SwingPhase::Recovery
        } else {
            SwingPhase::Done
        }
    }

    /// Whether every tick of the swing has been stepped.
    pub fn finished(&self) -> bool {
        self.elapsed >= self.timing.total()
    }

    /// Steps one tick for `attacker`, standing at `feet` and turned `facing`
    /// radians about +Y (0 faces -Z). On an active tick, sweeps the blade
    /// through this tick's share of the arc and returns the characters it hit
    /// for the first time this swing: in sweep order, and by key within a
    /// piece of the sweep. The attacker's own capsule is never hit.
    pub fn step(
        &mut self,
        physics: &mut Physics,
        attacker: EntityKey,
        feet: DVec3,
        facing: f64,
    ) -> Vec<MeleeHit> {
        self.elapsed = self.elapsed.saturating_add(1);
        if self.phase() != SwingPhase::Active {
            return Vec::new();
        }
        let k = self.elapsed - self.timing.startup;
        let active = f64::from(self.timing.active);
        let (t0, t1) = (f64::from(k - 1) / active, f64::from(k) / active);
        let max_piece = MAX_PIECE_DEGREES.to_radians();
        let turn = self.arc.angle() * (t1 - t0);
        let mut pieces = 1u32;
        while turn / f64::from(pieces) > max_piece {
            pieces += 1;
        }
        let rot = DQuat::from_rotation_y(facing);
        let pivot = feet + rot * self.arc.pivot;
        let tip = |t: f64| rot * self.arc.direction(t) * self.arc.reach;
        let mut hits = Vec::new();
        for i in 0..pieces {
            let a = t0 + (t1 - t0) * f64::from(i) / f64::from(pieces);
            let b = t0 + (t1 - t0) * f64::from(i + 1) / f64::from(pieces);
            for hit in sweep_piece(physics, attacker, pivot, tip(a), tip(b), self.arc.radius) {
                if !self.hit.contains(&hit.target) {
                    self.hit.push(hit.target);
                    hits.push(hit);
                }
            }
        }
        hits
    }
}

/// The characters the blade touches turning about `pivot` from `a` to `b`
/// (tips relative to the pivot), sorted by key, without those the world blocks.
fn sweep_piece(
    physics: &mut Physics,
    attacker: EntityKey,
    pivot: DVec3,
    a: DVec3,
    b: DVec3,
    radius: f64,
) -> Vec<MeleeHit> {
    physics.sync();
    let pose = Pose::from_translation(physics.local(pivot));
    let slice: Box<dyn Shape> = if (b - a).length() < 1e-9 {
        Box::new(rapier3d_f64::geometry::Capsule::new(DVec3::ZERO, b, radius))
    } else {
        Box::new(RoundShape {
            inner_shape: Triangle::new(DVec3::ZERO, a, b),
            border_radius: radius,
        })
    };
    let keep =
        |_: ColliderHandle, collider: &Collider| collider.user_data != u128::from(attacker.0);
    let filter = QueryFilter::default()
        .groups(sees(CHARACTERS))
        .predicate(&keep);
    let mut touched: Vec<MeleeHit> = physics
        .queries(filter)
        .intersect_shape(pose, &*slice)
        .filter_map(|(_, co)| {
            let key = EntityKey(u64::try_from(co.user_data).ok()?);
            let center = physics.realm(co.position().translation);
            let (point, normal) =
                match query::contact(&pose, &*slice, co.position(), co.shape(), 0.0) {
                    Ok(Some(c)) => (physics.realm(c.point2), c.normal2),
                    // Touching but without a contact (a degenerate overlap): the capsule's axis.
                    _ => (center, (pivot - center).normalize_or_zero()),
                };
            Some(MeleeHit {
                target: key,
                point,
                normal,
            })
        })
        .collect();
    touched.sort_by_key(|h| h.target);
    touched.retain(|h| {
        let to = h.point - pivot;
        let dist = to.length();
        physics
            .ray_cast(pivot, to, dist, HitFilter::WORLD)
            .is_none_or(|w| w.distance >= dist - BLOCK_SLACK)
    });
    touched
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_2;

    use super::*;
    use crate::Capsule;

    const BODY: Capsule = Capsule {
        radius: 0.3,
        height: 1.8,
    };
    const ME: EntityKey = EntityKey(1);

    #[test]
    fn multiple_shapes_are_excluded_and_damage_only_once() {
        let mut p = arena(&[]);
        let shapes = [
            (BODY, DVec3::new(0.0, 0.0, -1.0)),
            (BODY, DVec3::new(0.0, 0.0, -1.2)),
        ];
        p.set_hit_capsules(ME, &shapes);
        p.set_hit_capsules(EntityKey(2), &shapes);
        let mut swing = slash(TIMING);
        let hits = run(&mut swing, &mut p, 0.0);
        assert_eq!(
            hits.iter().map(|(_, key)| *key).collect::<Vec<_>>(),
            [EntityKey(2)]
        );
        assert_eq!(swing.hit, [EntityKey(2)]);
    }

    /// A floor, the attacker (key 1) at the origin facing -Z, and characters
    /// at the given (key, x, z).
    fn arena(targets: &[(u64, f64, f64)]) -> Physics {
        let mut p = Physics::new();
        p.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            DQuat::IDENTITY,
            DVec3::new(20.0, 0.1, 20.0),
        );
        p.set_hit_capsule(ME, BODY, DVec3::ZERO);
        for &(key, x, z) in targets {
            p.set_hit_capsule(EntityKey(key), BODY, DVec3::new(x, 0.0, z));
        }
        p
    }

    /// A level swing at chest height from right to left across the front:
    /// 45 degrees right of ahead to 45 degrees left, 1.5 m reach.
    fn slash(timing: SwingTiming) -> Swing {
        Swing::new(
            timing,
            SwingArc {
                pivot: DVec3::new(0.0, 1.3, 0.0),
                start: DVec3::new(1.0, 0.0, -1.0),
                end: DVec3::new(-1.0, 0.0, -1.0),
                reach: 1.5,
                radius: 0.05,
            },
        )
    }

    const TIMING: SwingTiming = SwingTiming {
        startup: 3,
        active: 4,
        recovery: 5,
    };

    /// Steps the swing to the end, returning (tick, target) of each hit.
    fn run(swing: &mut Swing, p: &mut Physics, facing: f64) -> Vec<(u32, EntityKey)> {
        let mut hits = Vec::new();
        while !swing.finished() {
            for h in swing.step(p, ME, DVec3::ZERO, facing) {
                hits.push((swing.elapsed, h.target));
            }
        }
        hits
    }

    #[test]
    fn phases_follow_the_timing() {
        let mut p = arena(&[]);
        let mut s = slash(TIMING);
        assert_eq!(s.phase(), SwingPhase::Startup);
        let mut seen = Vec::new();
        while !s.finished() {
            s.step(&mut p, ME, DVec3::ZERO, 0.0);
            seen.push(s.phase());
        }
        use SwingPhase::*;
        assert_eq!(
            seen,
            [
                Startup, Startup, Startup, Active, Active, Active, Active, Recovery, Recovery,
                Recovery, Recovery, Recovery
            ]
        );
        s.step(&mut p, ME, DVec3::ZERO, 0.0);
        assert_eq!(s.phase(), Done);
    }

    #[test]
    fn the_arc_turns_evenly_from_start_to_end() {
        let s = slash(TIMING);
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let cases = [
            (0.0, DVec3::new(h, 0.0, -h)),
            (0.5, DVec3::NEG_Z),
            (1.0, DVec3::new(-h, 0.0, -h)),
        ];
        for (t, want) in cases {
            let got = s.arc.direction(t);
            assert!((got - want).length() < 1e-12, "{t}: {got}");
        }
        assert!((s.arc.angle() - FRAC_PI_2).abs() < 1e-12);
    }

    #[test]
    fn a_target_in_the_arc_is_hit_once_during_the_active_ticks() {
        // Straight ahead, so the blade passes it on the middle active ticks
        // and stays in it across a tick boundary.
        let mut p = arena(&[(2, 0.0, -1.2)]);
        let mut s = slash(TIMING);
        let hits = run(&mut s, &mut p, 0.0);
        assert_eq!(hits.len(), 1, "{hits:?}");
        let (tick, target) = hits[0];
        assert_eq!(target, EntityKey(2));
        assert!((4..=7).contains(&tick), "hit on active tick {tick}");
        assert_eq!(s.hit, [EntityKey(2)]);
    }

    #[test]
    fn misses_a_target_behind_a_wall_and_one_outside_the_arc() {
        let cases = [
            // (name, targets, wall, want hit)
            ("open", vec![(2, 0.0, -1.2)], false, true),
            ("behind a wall", vec![(2, 0.0, -1.2)], true, false),
            ("behind the attacker", vec![(2, 0.0, 1.2)], false, false),
            ("out of reach", vec![(2, 0.0, -2.0)], false, false),
            ("off to the side", vec![(2, 1.4, 0.0)], false, false),
        ];
        for (name, targets, wall, want) in cases {
            let mut p = arena(&targets);
            if wall {
                // A thin wall 0.6 m ahead, between the attacker and the target.
                p.add_box(
                    DVec3::new(0.0, 1.5, -0.6),
                    DQuat::IDENTITY,
                    DVec3::new(3.0, 1.5, 0.05),
                );
            }
            let hits = run(&mut slash(TIMING), &mut p, 0.0);
            assert_eq!(!hits.is_empty(), want, "{name}: {hits:?}");
        }
    }

    #[test]
    fn hits_two_targets_in_one_swing_in_sweep_order() {
        // The swing goes right to left: 3 on the right is hit before 2 on the left.
        let mut p = arena(&[(2, -0.8, -0.8), (3, 0.8, -0.8)]);
        let hits = run(&mut slash(TIMING), &mut p, 0.0);
        let targets: Vec<_> = hits.iter().map(|h| h.1).collect();
        assert_eq!(targets, [EntityKey(3), EntityKey(2)], "{hits:?}");
        assert!(hits[0].0 < hits[1].0, "on different ticks: {hits:?}");
    }

    #[test]
    fn a_one_tick_swing_hits_what_it_passes_through() {
        // A quarter-turn sweep in a single active tick: the blade starts and
        // ends clear of the target and only the sweep between touches it.
        let timing = SwingTiming {
            startup: 0,
            active: 1,
            recovery: 0,
        };
        let mut p = arena(&[(2, 0.0, -1.2)]);
        let mut s = slash(timing);
        let arc = s.arc;
        let blade_end = |t: f64| DVec3::new(0.0, 1.3, 0.0) + arc.direction(t) * 1.5;
        assert!(!p.overlaps_sphere(blade_end(0.0), 0.05));
        let hits = s.step(&mut p, ME, DVec3::ZERO, 0.0);
        assert_eq!(
            hits.iter().map(|h| h.target).collect::<Vec<_>>(),
            [EntityKey(2)]
        );
        let h = hits[0];
        // On the capsule's surface, on the right, where the blade came in from.
        let off_axis = DVec3::new(h.point.x, 0.0, h.point.z + 1.2).length();
        assert!((off_axis - 0.3).abs() < 1e-3, "{h:?}");
        assert!(h.normal.x > 0.5 && h.point.x > 0.0, "{h:?}");
        assert!(s.finished());
        // Checking only where the blade is at each tick's end misses it.
        for t in [0.0, 1.0] {
            let tip = blade_end(t);
            let hits = p.ray_cast(
                DVec3::new(0.0, 1.3, 0.0),
                tip - DVec3::new(0.0, 1.3, 0.0),
                1.5,
                HitFilter::CHARACTERS.excluding(ME),
            );
            assert_eq!(hits, None, "the blade at t = {t} touches nothing");
        }
    }

    #[test]
    fn the_arc_turns_with_the_attacker() {
        // Facing a quarter turn left (toward -X), a target at -X is ahead.
        let mut p = arena(&[(2, -1.2, 0.0)]);
        assert_eq!(run(&mut slash(TIMING), &mut p, FRAC_PI_2).len(), 1);
        let mut p = arena(&[(2, -1.2, 0.0)]);
        assert!(run(&mut slash(TIMING), &mut p, 0.0).is_empty());
    }

    #[test]
    fn swings_repeat_exactly() {
        let go = || {
            let mut p = arena(&[(2, -0.8, -0.8), (3, 0.8, -0.8), (4, 0.0, -1.0)]);
            let mut s = slash(TIMING);
            let mut all = Vec::new();
            while !s.finished() {
                all.extend(s.step(&mut p, ME, DVec3::ZERO, 0.1));
            }
            (all, s)
        };
        assert_eq!(go(), go());
    }
}
