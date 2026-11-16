//! Skinned-body animation for the Oxel engine (SPEC 5.15, 9.6): sample clips
//! into local poses, crossfade them, compose the bone hierarchy and build the
//! joint palette a skinned mesh is drawn with.
//!
//! The renderer calls this; the simulation never does. It only carries an
//! [`AnimState`]. All math runs in f64 through glam with its `libm` feature,
//! so equal inputs give equal bits on every run and machine.
//!
//! Keys are offsets from the rest pose in the body's own axes (SPEC 9.6).
//! With `W` a bone's rest rotation in body space and `K` a key's rotation, the
//! posed local rotation is `rest_local * (W^-1 * K * W)`; a position key is
//! turned into the parent's rest frame and added to the rest position.

use glam::{DMat3, DMat4, DQuat, DVec3};
use oxel_asset::format::{Interp, Transform};
use oxel_asset::{AnimData, AnimId, Key, SkeletonData, SkeletonId};
use oxel_core::{AnimState, Clip};

mod grounding;
mod sole;
mod stairs;
pub use grounding::{apply_ground, bake_ground_motion, signed_leg_flex, solve_two_bone};
pub use sole::bake_sole_tracks;
pub use stairs::{StairGeometry, bake_stair_geometry};

/// One joint palette entry: a column-major matrix ready for upload.
pub type Joint = [[f32; 4]; 4];

/// Something an animation can't be sampled or applied with.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum AnimError {
    /// Clips cannot be represented by the exact idle/walk stair table.
    #[error("invalid stair geometry: {0}")]
    StairGeometry(String),
    /// Terrain correction requires an MPFB game-engine bone.
    #[error("ground correction requires bone {0}")]
    MissingBone(String),
    /// An [`AnimState`] names an animation the set doesn't have.
    #[error("animation {0:?} doesn't exist")]
    UnknownAnim(AnimId),
    /// An animation keys a different skeleton than the rig's.
    #[error("animation {anim:?} animates skeleton {anim_skeleton:?}, not {rig:?}")]
    WrongSkeleton {
        /// The animation's name.
        anim: String,
        /// The skeleton it animates.
        anim_skeleton: SkeletonId,
        /// The rig's skeleton.
        rig: SkeletonId,
    },
    /// A pose or a list of inverse binds doesn't have one entry per bone.
    #[error("{what} has {got} entries, but the rig has {bones} bones")]
    BoneCount {
        /// What was passed.
        what: &'static str,
        /// Its length.
        got: usize,
        /// The rig's bone count.
        bones: usize,
    },
}

/// A bone's transform relative to its parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BonePose {
    /// Position in the parent's space.
    pub pos: DVec3,
    /// Rotation relative to the parent.
    pub rot: DQuat,
    /// Scale per axis.
    pub scale: DVec3,
}

impl BonePose {
    /// The pose of a rest transform.
    pub fn from_transform(t: &Transform) -> Self {
        Self {
            pos: t.position(),
            rot: t.rotation(),
            scale: DVec3::from_array(t.scale.map(f64::from)),
        }
    }

    /// The matrix taking the bone's space into its parent's.
    pub fn matrix(&self) -> DMat4 {
        DMat4::from_scale_rotation_translation(self.scale, self.rot, self.pos)
    }
}

/// A local pose: one [`BonePose`] per skeleton bone, in skeleton order.
pub type Pose = Vec<BonePose>;

/// A skeleton prepared for sampling: rest poses plus each bone's rest frame
/// in body space, which keys are measured in.
#[derive(Clone, Debug, PartialEq)]
pub struct Rig {
    skeleton: SkeletonId,
    bones: Vec<RigBone>,
}

#[derive(Clone, Debug, PartialEq)]
struct RigBone {
    name: String,
    parent: Option<usize>,
    rest: BonePose,
    /// `W`: the bone's rest rotation in body space.
    body_rot: DQuat,
    /// Takes a body-space offset into the parent's rest frame.
    parent_inv: DMat3,
}

impl Rig {
    /// Prepares skeleton `id`, whose built data is `skeleton`.
    pub fn new(id: SkeletonId, skeleton: &SkeletonData) -> Self {
        let mut bones: Vec<RigBone> = Vec::with_capacity(skeleton.bones.len());
        let mut rest_body: Vec<DMat4> = Vec::with_capacity(skeleton.bones.len());
        for bone in &skeleton.bones {
            let rest = BonePose::from_transform(&bone.rest);
            // Validation puts parents before their children.
            let (parent_rot, parent_mat) = match bone.parent {
                Some(p) => (bones[p].body_rot, rest_body[p]),
                None => (DQuat::IDENTITY, DMat4::IDENTITY),
            };
            bones.push(RigBone {
                name: bone.name.clone(),
                parent: bone.parent,
                rest,
                body_rot: (parent_rot * rest.rot).normalize(),
                parent_inv: DMat3::from_mat4(parent_mat).inverse(),
            });
            rest_body.push(parent_mat * rest.matrix());
        }
        Self {
            skeleton: id,
            bones,
        }
    }

    /// The skeleton this rig was made from.
    pub fn skeleton(&self) -> SkeletonId {
        self.skeleton
    }

    /// The number of bones.
    pub fn len(&self) -> usize {
        self.bones.len()
    }

    /// Whether the rig has no bones (a built skeleton always has one).
    pub fn is_empty(&self) -> bool {
        self.bones.is_empty()
    }

    /// The rest pose.
    pub fn rest(&self) -> Pose {
        self.bones.iter().map(|b| b.rest).collect()
    }

    fn check(&self, what: &'static str, got: usize) -> Result<(), AnimError> {
        if got == self.bones.len() {
            Ok(())
        } else {
            Err(AnimError::BoneCount {
                what,
                got,
                bones: self.bones.len(),
            })
        }
    }
}

/// A key's rotation, in the yaw-pitch-roll convention of SPEC 9.4.
fn key_rotation(value: [f32; 3]) -> DQuat {
    Transform {
        rot: value,
        ..Transform::default()
    }
    .rotation()
}

fn key_offset(value: [f32; 3]) -> DVec3 {
    DVec3::from_array(value.map(f64::from))
}

/// The keys around `time` and how far between them it lies: `(a, b, f)`.
/// Holds the first key before it and the last key after it.
fn bracket(keys: &[Key], time: f64, interp: Interp) -> Option<([f32; 3], [f32; 3], f64)> {
    let first = keys.first()?;
    if time <= f64::from(first.tick) {
        return Some((first.value, first.value, 0.0));
    }
    // The last key at or before `time`; `first` is one.
    let i = keys
        .iter()
        .rposition(|k| f64::from(k.tick) <= time)
        .expect("time is past the first key");
    let a = keys[i];
    let Some(b) = keys.get(i + 1) else {
        return Some((a.value, a.value, 0.0));
    };
    let f = match interp {
        Interp::Step => 0.0,
        Interp::Linear => (time - f64::from(a.tick)) / f64::from(b.tick - a.tick),
    };
    Some((a.value, b.value, f))
}

/// Where clip time `time` (in ticks, any value) falls in `anim`: wrapped into
/// `0..length` when it loops, held within `0..=length` when it doesn't.
fn clip_time(anim: &AnimData, time: f64) -> f64 {
    let length = f64::from(anim.length);
    if anim.looped {
        time.rem_euclid(length)
    } else {
        time.clamp(0.0, length)
    }
}

/// Samples `anim` at clip time `time` (ticks since the clip's time 0, may be
/// fractional) into a local pose of `rig`. Bones without a track stay at rest.
///
/// # Errors
///
/// [`AnimError::WrongSkeleton`] if `anim` keys a different skeleton.
pub fn sample_clip(rig: &Rig, anim: &AnimData, time: f64) -> Result<Pose, AnimError> {
    if anim.skeleton != rig.skeleton {
        return Err(AnimError::WrongSkeleton {
            anim: anim.name.clone(),
            anim_skeleton: anim.skeleton,
            rig: rig.skeleton,
        });
    }
    let t = clip_time(anim, time);
    let mut pose = rig.rest();
    for track in &anim.tracks {
        // Validation keeps track bones inside their skeleton.
        let (Some(bone), Some(out)) = (rig.bones.get(track.bone), pose.get_mut(track.bone)) else {
            continue;
        };
        if let Some((a, b, f)) = bracket(&track.rot, t, anim.interp) {
            let k = if f == 0.0 {
                key_rotation(a)
            } else {
                key_rotation(a).slerp(key_rotation(b), f)
            };
            let w = bone.body_rot;
            out.rot = (bone.rest.rot * (w.inverse() * k * w)).normalize();
        }
        if let Some((a, b, f)) = bracket(&track.pos, t, anim.interp) {
            let offset = key_offset(a).lerp(key_offset(b), f);
            out.pos = bone.rest.pos + bone.parent_inv * offset;
        }
    }
    Ok(pose)
}

/// Blends local poses `from` and `to` by `weight`: 0 gives `from`, 1 gives
/// `to`, between them positions and scales lerp and rotations slerp. Weights
/// outside `0..=1` are clamped.
///
/// # Errors
///
/// [`AnimError::BoneCount`] if the poses differ in length.
pub fn crossfade(from: &[BonePose], to: &[BonePose], weight: f64) -> Result<Pose, AnimError> {
    if from.len() != to.len() {
        return Err(AnimError::BoneCount {
            what: "the pose faded to",
            got: to.len(),
            bones: from.len(),
        });
    }
    if weight <= 0.0 {
        return Ok(from.to_vec());
    }
    if weight >= 1.0 {
        return Ok(to.to_vec());
    }
    Ok(from
        .iter()
        .zip(to)
        .map(|(a, b)| BonePose {
            pos: a.pos.lerp(b.pos, weight),
            rot: a.rot.slerp(b.rot, weight).normalize(),
            scale: a.scale.lerp(b.scale, weight),
        })
        .collect())
}

/// Ticks of clip time a clip has played at sample tick `tick`: the time since
/// its start, scaled by its speed; 0 before it starts.
pub fn clip_elapsed(clip: &Clip, tick: f64) -> f64 {
    // Ticks stay far below 2^52, where u64 to f64 is exact.
    let since = (tick - clip.start.0 as f64).max(0.0);
    since * f64::from(clip.speed)
}

/// How much of `state`'s current clip shows at sample tick `tick`, from 0
/// (only the previous clip) to 1 (only the current one).
pub fn fade_weight(state: &AnimState, tick: f64) -> f64 {
    if state.previous.is_none() || state.fade == 0 {
        return 1.0;
    }
    let since = tick - state.fade_start.0 as f64;
    (since / f64::from(state.fade)).clamp(0.0, 1.0)
}

fn find(anims: &[AnimData], id: AnimId) -> Result<&AnimData, AnimError> {
    usize::try_from(id.0)
        .ok()
        .and_then(|i| anims.get(i))
        .ok_or(AnimError::UnknownAnim(id))
}

/// Samples `state` at sample tick `tick` (may be fractional) into a local
/// pose of `rig`: each clip at its elapsed time, the previous one faded out
/// by [`fade_weight`]. `anims` is the game's animation list, indexed by
/// [`AnimId`].
///
/// # Errors
///
/// [`AnimError::UnknownAnim`] or [`AnimError::WrongSkeleton`] if a clip's
/// animation is missing or keys another skeleton.
pub fn sample_state(
    rig: &Rig,
    anims: &[AnimData],
    state: &AnimState,
    tick: f64,
) -> Result<Pose, AnimError> {
    let current = &state.current;
    let now = sample_clip(rig, find(anims, current.anim)?, clip_elapsed(current, tick))?;
    let Some(previous) = &state.previous else {
        return Ok(now);
    };
    let weight = fade_weight(state, tick);
    if weight >= 1.0 {
        return Ok(now);
    }
    let before = sample_clip(
        rig,
        find(anims, previous.anim)?,
        clip_elapsed(previous, tick),
    )?;
    crossfade(&before, &now, weight)
}

/// Composes local pose `pose` through `rig`'s hierarchy into body-space bone
/// matrices, one per bone.
///
/// # Errors
///
/// [`AnimError::BoneCount`] if `pose` doesn't have one entry per bone.
pub fn compose(rig: &Rig, pose: &[BonePose]) -> Result<Vec<DMat4>, AnimError> {
    rig.check("the pose", pose.len())?;
    let mut out: Vec<DMat4> = Vec::with_capacity(pose.len());
    for (bone, local) in rig.bones.iter().zip(pose) {
        let m = local.matrix();
        out.push(match bone.parent {
            Some(p) => out[p] * m,
            None => m,
        });
    }
    Ok(out)
}

/// The joint palette for a skinned body: each body-space bone matrix times
/// the body's inverse bind of that bone, in f32 for upload. At rest this is
/// the identity for every bone.
///
/// # Errors
///
/// [`AnimError::BoneCount`] if `bones` and `inverse_bind` differ in length.
pub fn palette(bones: &[DMat4], inverse_bind: &[Joint]) -> Result<Vec<Joint>, AnimError> {
    if bones.len() != inverse_bind.len() {
        return Err(AnimError::BoneCount {
            what: "the inverse binds",
            got: inverse_bind.len(),
            bones: bones.len(),
        });
    }
    Ok(bones
        .iter()
        .zip(inverse_bind)
        .map(|(m, ib)| {
            let ib = DMat4::from_cols_array_2d(&ib.map(|c| c.map(f64::from)));
            // Body-space joint matrices are far inside f32's range.
            (*m * ib).to_cols_array_2d().map(|c| c.map(|v| v as f32))
        })
        .collect())
}

#[cfg(test)]
mod tests;
