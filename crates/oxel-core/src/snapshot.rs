//! Snapshots: the plain data the simulation hands to the renderer each tick.

use glam::{DQuat, DVec3};
use oxel_asset::{AnimId, BodyId, ModelId, PaletteId, SceneData};

use crate::anim_state::{AnimState, Clip};
use crate::sim::{EntityKey, Tick};

/// Where the camera is and where it looks. Angles are radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraState {
    /// Eye position in the realm.
    pub pos: DVec3,
    /// Rotation about +Y; 0 looks down -Z.
    pub yaw: f64,
    /// Rotation about the camera's right axis; positive looks up.
    pub pitch: f64,
    /// Rotation about the camera's forward axis; positive tilts the head to the right.
    pub roll: f64,
    /// Vertical field of view.
    pub vfov: f64,
}

impl Default for CameraState {
    fn default() -> Self {
        Self {
            pos: DVec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            vfov: 60f64.to_radians(),
        }
    }
}

impl CameraState {
    /// The camera's orientation: yaw, then pitch, then roll.
    pub fn rotation(&self) -> DQuat {
        DQuat::from_rotation_y(self.yaw)
            * DQuat::from_rotation_x(self.pitch)
            * DQuat::from_rotation_z(-self.roll)
    }
}

/// Bit flags on an [`Instance`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InstanceFlags(pub u32);

impl InstanceFlags {
    /// Never moves; part of the static world (used by the crawl metric).
    pub const STATIC: Self = Self(1);
    /// Casts shadows.
    pub const CASTS_SHADOW: Self = Self(1 << 1);
    /// Drawn only into shadow maps (the first-person body).
    pub const SHADOW_ONLY: Self = Self(1 << 2);
    /// Moved discontinuously this tick: don't interpolate from the previous one.
    pub const TELEPORTED: Self = Self(1 << 3);
    /// A viewmodel body drawn as its arms only (SPEC 7.7).
    pub const ARMS: Self = Self(1 << 4);
    /// A body whose right hand holds a carried light up in front of the
    /// chest: the renderer's hold pose replaces the right arm's animation
    /// from the shoulder down (`clavicle_r` at rest), and the rest of the
    /// body plays its clip, so the held hand moves with the torso.
    pub const HOLD: Self = Self(1 << 5);
    /// With [`InstanceFlags::HOLD`], the held arm's ancestors (pelvis,
    /// spine, root) rest too, so the hand stays at a fixed place in the
    /// body's frame: the viewmodel's arms, which must not bob, and the
    /// first-person body, whose shadow matches them.
    pub const STEADY: Self = Self(1 << 6);

    /// Whether every flag in `other` is set.
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl std::ops::BitOr for InstanceFlags {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// A skinned body to draw and how it moves (SPEC 5.15): the renderer samples
/// `anim` into a pose, so the simulation never computes bones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skinned {
    /// The body.
    pub body: BodyId,
    /// Its animation state.
    pub anim: AnimState,
}

/// One drawn model or skinned body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    /// Identity, used to match instances between snapshots.
    pub key: EntityKey,
    /// What to draw, for static and rigid instances; ignored when `skinned` is set.
    pub model: ModelId,
    /// Position in the realm.
    pub pos: DVec3,
    /// Orientation.
    pub rot: DQuat,
    /// Uniform scale.
    pub scale: f32,
    /// Flags.
    pub flags: InstanceFlags,
    /// Dithered fade: 0 is opaque, 16 is invisible.
    pub fade: u8,
    /// A skinned body drawn instead of `model`, if any.
    pub skinned: Option<Skinned>,
}

/// A model drawn at a bone of a skinned world instance in the same snapshot
/// (SPEC 5.15): the renderer places it with the pose it draws that body
/// with, so a held item follows the hand it is in.
#[derive(Clone, Debug, PartialEq)]
pub struct Attached {
    /// What to draw. `pos`, `rot` and `scale` are in the bone's frame
    /// (scaled with the body's own scale); `skinned` is ignored.
    pub instance: Instance,
    /// The key of the skinned world instance it hangs from. If that body
    /// isn't posed this frame (culled, faded out, or missing), neither is
    /// this drawn.
    pub parent: EntityKey,
    /// The name of the parent's bone it hangs from.
    pub bone: String,
}

/// Where the lamp held in a body's right hand is while it plays one clip, in
/// body axes from the feet (x right, y up, -z forward): measured once from
/// the renderer's posed clip (`oxel_render::held_offsets`) and written into
/// the game as constants, so the simulation can follow the hand without
/// computing bones (SPEC 7.7).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeldOffsets {
    /// The clip's animation.
    pub anim: AnimId,
    /// One offset per tick of the clip's loop, from its time 0; between
    /// ticks they lerp, and the last lerps back to the first. A single
    /// offset holds for the whole clip.
    pub offsets: &'static [DVec3],
}

/// Where a light carried in the right hand sits (SPEC 7.7). The simulation
/// owns lights and the hand's pose exists only in the renderer, so the light
/// is placed at offsets measured from it. In first person its lamp model is
/// drawn at the light; in third person it is attached to the hand
/// ([`Attached`]), at [`Carry::in_hand`], and the light follows the clip the
/// body plays through [`Carry::clips`]. Every value depends on the game's
/// body, lamp and clips, so the game gives them all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carry {
    /// In first person: the light's offset from the eye in camera axes (x
    /// right, y up, -z forward), [`Carry::LAMP_HANDLE`] below the grip of
    /// the viewmodel's hold pose.
    pub eye: DVec3,
    /// In first person: where the viewmodel body's feet stand in camera
    /// axes, so its held right hand lands on the lamp's handle.
    pub arms: DVec3,
    /// In third person: the light's offset from the feet in body axes (x
    /// right, y up, -z forward), [`Carry::LAMP_HANDLE`] below the grip of
    /// the hold pose at rest: used for a clip [`Carry::clips`] has no table
    /// for.
    pub body: DVec3,
    /// In third person: the light's offset from the feet, in the same axes,
    /// for each clip the body plays, at each tick of its phase. The torso
    /// sways the held hand with the gait, and the light follows it.
    pub clips: &'static [HeldOffsets],
    /// In third person: where the lamp model is drawn in the frame of the
    /// holding bone, and how it is turned there: at rest, at
    /// [`Carry::body`] and upright.
    pub in_hand: DVec3,
    /// The lamp's rotation in the holding bone's frame.
    pub in_hand_rot: DQuat,
}

impl Carry {
    /// How far a carried lamp's handle sits above its light, in metres.
    pub const LAMP_HANDLE: f64 = 0.1;

    /// The light's position in first person, for `camera`.
    pub fn first_person(&self, camera: &CameraState) -> DVec3 {
        camera.pos + camera.rotation() * self.eye
    }

    /// The light's position in third person, for a body standing at `feet`,
    /// facing `facing` (radians about +Y; 0 faces -Z) and playing `anim`,
    /// in the snapshot of `tick`.
    pub fn third_person(&self, feet: DVec3, facing: f64, anim: &AnimState, tick: Tick) -> DVec3 {
        feet + DQuat::from_rotation_y(facing) * self.body_offset(anim, tick)
    }

    /// The light's offset from the feet in body axes for a body playing
    /// `anim`, in the snapshot of `tick`: each clip's table at its phase,
    /// the previous clip's blended in by [`Carry::fade_weight`].
    pub fn body_offset(&self, anim: &AnimState, tick: Tick) -> DVec3 {
        let now = self.clip_offset(&anim.current, tick);
        let Some(previous) = &anim.previous else {
            return now;
        };
        let weight = Self::fade_weight(anim, tick);
        if weight >= 1.0 {
            return now;
        }
        self.clip_offset(previous, tick).lerp(now, weight)
    }

    /// How much of `anim`'s current clip shows at `tick`, from 0 (only the
    /// previous clip) to 1: the weight the renderer crossfades poses with
    /// (`oxel_anim::fade_weight`).
    pub fn fade_weight(anim: &AnimState, tick: Tick) -> f64 {
        if anim.previous.is_none() || anim.fade == 0 {
            return 1.0;
        }
        // Ticks stay far below 2^52, where u64 to f64 is exact.
        let since = tick.0 as f64 - anim.fade_start.0 as f64;
        (since / f64::from(anim.fade)).clamp(0.0, 1.0)
    }

    /// The light's offset for `clip` at `tick`: its table at the clip's
    /// time, which `oxel_anim::clip_elapsed` gives the renderer, looped.
    fn clip_offset(&self, clip: &Clip, tick: Tick) -> DVec3 {
        let Some(table) = self.clips.iter().find(|c| c.anim == clip.anim) else {
            return self.body;
        };
        let n = table.offsets.len();
        if n <= 1 {
            return table.offsets.first().copied().unwrap_or(self.body);
        }
        // Ticks stay far below 2^52, where u64 to f64 is exact.
        let since = (tick.0 as f64 - clip.start.0 as f64).max(0.0) * f64::from(clip.speed);
        let time = since.rem_euclid(n as f64);
        let at = time.floor();
        // `at` is a whole number in 0..n, so the cast is exact.
        let i = (at as usize).min(n - 1);
        table.offsets[i].lerp(table.offsets[(i + 1) % n], time - at)
    }
}

/// A point light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointLight {
    /// Identity, used to match lights between snapshots.
    pub key: EntityKey,
    /// Position in the realm.
    pub pos: DVec3,
    /// Linear RGB colour times intensity.
    pub color: [f32; 3],
    /// Distance at which the light falls to zero, in metres.
    pub radius: f32,
    /// Casts shadows (at most four lights do; the rest light without them).
    pub shadows: bool,
}

/// Distance fog, blended after the palette in full colour (SPEC 7.8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    /// Linear RGB colour.
    pub color: [f32; 3],
    /// Distance where fog starts, in metres.
    pub start: f32,
    /// Distance where fog is complete.
    pub end: f32,
    /// Fog levels between clear and full, dithered per texel between levels.
    pub steps: u32,
}

/// Scene-wide lighting settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Environment {
    /// Linear RGB ambient light.
    pub ambient: [f32; 3],
    /// Toon bands for light falloff; 0 means smooth.
    pub bands: u32,
    /// Dither between adjacent bands per texel, instead of hard band edges.
    pub band_dither: bool,
    /// The palette every surface colour is mapped to, if any.
    pub palette: Option<PaletteId>,
    /// Distance fog, if any.
    pub fog: Option<Fog>,
}

impl From<&SceneData> for Environment {
    /// The scene's ambient light, bands, palette and fog.
    fn from(s: &SceneData) -> Self {
        Self {
            ambient: s.ambient,
            bands: s.bands,
            band_dither: s.band_dither,
            palette: Some(s.palette),
            fog: s.fog.map(|f| Fog {
                color: f.color,
                start: f.start,
                end: f.end,
                steps: f.steps,
            }),
        }
    }
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            ambient: [0.25, 0.25, 0.25],
            bands: 4,
            band_dither: false,
            palette: None,
            fog: None,
        }
    }
}

/// Everything the renderer needs for one tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// The tick this snapshot was taken after.
    pub tick: Tick,
    /// The camera.
    pub camera: CameraState,
    /// The camera jumped this tick (a mode switch or a teleport): don't interpolate it.
    pub camera_cut: bool,
    /// World instances, sorted by key.
    pub instances: Vec<Instance>,
    /// Camera-attached instances (viewmodel), positioned in camera space.
    pub viewmodel: Vec<Instance>,
    /// World instances drawn at a bone of a skinned world instance.
    pub attached: Vec<Attached>,
    /// Point lights, sorted by key.
    pub lights: Vec<PointLight>,
    /// Ambient light and falloff bands.
    pub environment: Environment,
}

impl Snapshot {
    /// Empties the snapshot for reuse, keeping its allocations.
    pub fn clear(&mut self) {
        self.tick = Tick(0);
        self.camera = CameraState::default();
        self.camera_cut = false;
        self.instances.clear();
        self.viewmodel.clear();
        self.attached.clear();
        self.lights.clear();
        self.environment = Environment::default();
    }
}
