//! Snapshots: the plain data the simulation hands to the renderer each tick.

use glam::{DQuat, DVec3};
use oxel_asset::{AnimId, BodyId, ModelId, SceneData, SkyData};

use crate::anim_state::{AnimState, Clip};
use crate::audio::SoundEvent;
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
    /// A viewmodel body drawn as its arms only.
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

/// A skinned body to draw and how it moves: the renderer samples
/// `anim` into a pose, so the simulation never computes bones.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Skinned {
    /// The body.
    pub body: BodyId,
    /// Its animation state.
    pub anim: AnimState,
    /// The garments it wears, or `None` for the outfit its body
    /// file names.
    pub garments: Option<Garments>,
    /// Optional terrain correction, computed and eased in the simulation.
    pub ground: Option<crate::anim_state::GroundPose>,
}

impl Skinned {
    /// Draw a body with its animation state, its own outfit and no terrain correction.
    ///
    /// ```
    /// use oxel_asset::{AnimId, BodyId};
    /// use oxel_core::anim_state::{FootContact, GroundPose};
    /// use oxel_core::{AnimState, Clip, Skinned, Tick};
    /// let anim = AnimState::new(Clip::new(AnimId(0), Tick(0)));
    /// let foot = FootContact {
    ///     yaw: 0.0,
    ///     authored_height: 0.0,
    ///     height_offset: 0.02,
    ///     sole: [0.0, 0.02, 0.0],
    ///     normal: [0.0, 1.0, 0.0],
    ///     weight: 1.0,
    /// };
    /// let ground = GroundPose {
    ///     shape: None,
    ///     flat_ticks: 0,
    ///     origin: [0.0; 3],
    ///     facing: 0.0,
    ///     elevation: 0.0,
    ///     feet: [foot; 2],
    ///     lowering: 0.02,
    /// };
    /// let skinned = Skinned::new(BodyId(0), anim).with_ground(Some(ground));
    /// assert_eq!(skinned.ground, Some(ground));
    /// assert_eq!(Skinned::new(BodyId(0), anim).ground, None);
    /// ```
    pub fn new(body: BodyId, anim: AnimState) -> Self {
        Self {
            body,
            anim,
            garments: None,
            ground: None,
        }
    }

    /// Set the garments, or use the body's own outfit with `None`.
    #[must_use]
    pub fn with_garments(mut self, garments: Option<Garments>) -> Self {
        self.garments = garments;
        self
    }

    /// Set terrain correction, or leave the authored pose unchanged with `None`.
    #[must_use]
    pub fn with_ground(mut self, ground: Option<crate::anim_state::GroundPose>) -> Self {
        self.ground = ground;
        self
    }
}

/// A set of a body's garments: bit `g` stands for garment
/// `g` of the body's garment list, the garments its outfits wear, sorted by
/// name (at most 64). A worn garment draws, and hides the body's faces it
/// covers; the others don't draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Garments(pub u64);

impl Garments {
    /// No garments.
    pub const NONE: Self = Self(0);

    /// This set with garment `g` added; `g` from 64 on is ignored.
    pub fn with(self, g: usize) -> Self {
        match u32::try_from(g).ok().and_then(|g| 1u64.checked_shl(g)) {
            Some(bit) => Self(self.0 | bit),
            None => self,
        }
    }

    /// Whether garment `g` is in the set.
    pub fn contains(self, g: usize) -> bool {
        u32::try_from(g)
            .ok()
            .and_then(|g| 1u64.checked_shl(g))
            .is_some_and(|bit| self.0 & bit != 0)
    }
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

/// A model attached to a bone of a skinned instance in the same snapshot.
/// The renderer uses the body's current pose so a held item follows the hand.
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
/// computing bones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeldOffsets {
    /// The clip's animation.
    pub anim: AnimId,
    /// One offset per tick of the clip's loop, from its time 0; between
    /// ticks they lerp, and the last lerps back to the first. A single
    /// offset holds for the whole clip.
    pub offsets: &'static [DVec3],
}

/// Where a light carried in the right hand sits. The simulation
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

/// Distance fog, blended in full colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    /// Linear RGB colour.
    pub color: [f32; 3],
    /// Distance where fog starts, in metres.
    pub start: f32,
    /// Distance where fog is complete.
    pub end: f32,
}

/// An open sky at one moment: where the sun and moon are.
///
/// The simulation owns the clock; the renderer turns this into sky colour,
/// sun light, sky light and exposure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    /// Local solar time, in hours (0 to 24).
    pub hour: f64,
    /// Unit vector toward the sun, world space (+Y up).
    pub sun: DVec3,
    /// Unit vector toward the moon (a full moon, opposite the sun).
    pub moon: DVec3,
    /// Unit vector toward the celestial north pole, which the stars turn about.
    pub pole: DVec3,
    /// The sun's light above the atmosphere, in linear units.
    pub illuminance: f32,
    /// Aerosol amount: 1 is a clear day.
    pub haze: f32,
    /// The share of the sky's light that reaches the view, 0 to 1: 1 under
    /// the open sky, fading toward 0 through a doorway into an interior.
    /// The renderer scales the sky, sun, moon and stars by it
    /// and blends its exposure from the sky's toward the look's.
    pub daylight: f32,
}

impl Sky {
    /// The sky of `sky` at local solar time `hour`.
    ///
    /// The sun stands at hour angle `(hour - 12) * 15` degrees on a circle of
    /// the given declination, seen from the given latitude; north is -Z
    /// turned by `north` degrees about +Y.
    ///
    /// The hour is rounded to the nearest whole minute first, so the sky (and
    /// the sun's shadows) step once a game minute rather than creep, and the
    /// sky drawn depends on the snapshot alone.
    pub fn at(hour: f64, sky: &SkyData) -> Self {
        let hour = libm::round(hour * 60.0) / 60.0;
        let rad = core::f64::consts::PI / 180.0;
        let h = (hour - 12.0) * 15.0 * rad;
        let d = sky.declination * rad;
        let phi = sky.latitude * rad;
        let (sd, cd) = (libm::sin(d), libm::cos(d));
        let (sh, ch) = (libm::sin(h), libm::cos(h));
        let (sp, cp) = (libm::sin(phi), libm::cos(phi));
        let east = -cd * sh;
        let north = sd * cp - cd * ch * sp;
        let up = sd * sp + cd * ch * cp;
        // North is -Z, east +X, before the scene's turn.
        let local = DVec3::new(east, up, -north);
        let turn = DQuat::from_rotation_y(sky.north * rad);
        let sun = (turn * local).normalize();
        // Due north, raised by the latitude.
        let pole = turn * DVec3::new(0.0, sp, -cp);
        Self {
            hour,
            sun,
            moon: -sun,
            pole,
            illuminance: sky.illuminance,
            haze: sky.haze,
            daylight: 1.0,
        }
    }
}

/// Scene-wide lighting settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Environment {
    #[cfg(feature = "weather")]
    /// Seeded conditions at the snapshot tick; interiors may attenuate them.
    pub weather: crate::weather::WeatherConditions,
    /// Linear RGB ambient light.
    pub ambient: [f32; 3],
    /// Distance fog, if any.
    pub fog: Option<Fog>,
    /// An open sky with a sun, if the place is outdoors.
    pub sky: Option<Sky>,
}

impl From<&SceneData> for Environment {
    /// The scene's ambient light, fog, and its sky at the hour it opens.
    fn from(s: &SceneData) -> Self {
        Self {
            ambient: s.ambient,
            #[cfg(feature = "weather")]
            weather: Default::default(),
            fog: s.fog.map(|f| Fog {
                color: f.color,
                start: f.start,
                end: f.end,
            }),
            sky: s.sky.as_ref().map(|k| Sky::at(k.hour, k)),
        }
    }
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            ambient: [0.25, 0.25, 0.25],
            #[cfg(feature = "weather")]
            weather: Default::default(),
            fog: None,
            sky: None,
        }
    }
}

/// A straight world-space line drawn with overlapping, pixel-sized copies
/// of a model. An optional full-size model follows the end of the line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// Owner, used together with the serial to match successive snapshots.
    pub key: EntityKey,
    /// Change this when replacing a line to prevent interpolation across a cut.
    pub serial: u64,
    /// World-space start.
    pub from: DVec3,
    /// World-space end.
    pub to: DVec3,
    /// A unit-sized model for the line segments.
    pub model: ModelId,
    /// Optional unscaled model at `to`.
    pub end_model: Option<ModelId>,
    /// Instance flags shared by the segments and optional endpoint.
    pub flags: InstanceFlags,
}

/// Everything the renderer needs for one tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// World lines, in stable order with unique (key, serial) pairs.
    pub lines: Vec<Line>,
    #[cfg(feature = "water")]
    /// Exact resident water, shared until it changes. `None` uses the
    /// renderer terrain fallback; `Some` with no bodies explicitly clears it.
    pub water: Option<std::sync::Arc<oxel_water::WaterScene>>,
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
    /// Ambient light and distance fog.
    pub environment: Environment,
    /// One-shot sounds started this tick. Not in dumps.
    pub sounds: Vec<SoundEvent>,
    /// Loops that play while they are listed, at most one per sound: the
    /// runner starts a loop when its sound appears and stops it when it goes.
    pub ambience: Vec<SoundEvent>,
}

impl Snapshot {
    /// Empties the snapshot for reuse, keeping its allocations.
    pub fn clear(&mut self) {
        self.lines.clear();
        #[cfg(feature = "water")]
        {
            self.water = None;
        }
        self.tick = Tick(0);
        self.camera = CameraState::default();
        self.camera_cut = false;
        self.instances.clear();
        self.viewmodel.clear();
        self.attached.clear();
        self.lights.clear();
        self.environment = Environment::default();
        self.sounds.clear();
        self.ambience.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skinned_builders_preserve_literal_values() {
        use crate::anim_state::{FootContact, GroundPose};
        use crate::{Clip, Tick};
        use oxel_asset::AnimId;

        let body = BodyId(7);
        let anim = AnimState::new(Clip::new(AnimId(3), Tick(42)));
        let foot = FootContact {
            yaw: 0.2,
            authored_height: 0.1,
            height_offset: 0.03,
            sole: [0.1, 0.2, 0.3],
            normal: [0.0, 1.0, 0.0],
            weight: 0.75,
        };
        let ground = GroundPose {
            shape: None,
            flat_ticks: 2,
            origin: [1.0, 2.0, 3.0],
            facing: 0.5,
            elevation: 2.0,
            feet: [foot; 2],
            lowering: 0.1,
        };
        // Keep the pre-constructor literal as the independent snapshot reference.
        for garments in [None, Some(Garments::NONE), Some(Garments(5))] {
            for ground in [None, Some(ground)] {
                let before = Skinned {
                    body,
                    anim,
                    garments,
                    ground,
                };
                let after = Skinned::new(body, anim)
                    .with_garments(garments)
                    .with_ground(ground);
                assert_eq!(after, before);
                assert_eq!(format!("{after:?}"), format!("{before:?}"));
                let reset = after.with_garments(None).with_ground(None);
                assert_eq!(
                    reset,
                    Skinned {
                        body,
                        anim,
                        garments: None,
                        ground: None
                    }
                );
                assert_eq!(Skinned::new(body, anim), reset);
            }
        }
    }

    fn data(latitude: f64, declination: f64, north: f64) -> SkyData {
        SkyData {
            hour: 12.0,
            day_minutes: 0.0,
            latitude,
            declination,
            north,
            haze: 1.0,
            illuminance: 8.0,
        }
    }

    #[test]
    fn sun_follows_the_clock() {
        let eq = data(0.0, 0.0, 0.0);
        let cases: &[(f64, DVec3)] = &[
            // At the equinox on the equator: rises east, overhead at noon, sets west.
            (6.0, DVec3::X),
            (12.0, DVec3::Y),
            (18.0, DVec3::NEG_X),
            (0.0, DVec3::NEG_Y),
        ];
        for &(hour, want) in cases {
            let sky = Sky::at(hour, &eq);
            assert!((sky.sun - want).length() < 1e-9, "{hour}: {:?}", sky.sun);
            assert_eq!(sky.moon, -sky.sun);
            assert_eq!(sky.hour, hour);
        }
        // At 45 north the noon sun stands 45 degrees up, due south (+Z).
        let noon = Sky::at(12.0, &data(45.0, 0.0, 0.0)).sun;
        let h = core::f64::consts::FRAC_1_SQRT_2;
        assert!((noon - DVec3::new(0.0, h, h)).length() < 1e-9, "{noon:?}");
        // North turned 90 degrees toward -X puts the noon sun at +X.
        let turned = Sky::at(12.0, &data(45.0, 0.0, 90.0)).sun;
        assert!(
            (turned - DVec3::new(h, h, 0.0)).length() < 1e-9,
            "{turned:?}"
        );
        // Summer noons are higher.
        let summer = Sky::at(12.0, &data(45.0, 23.44, 0.0)).sun;
        assert!(summer.y > noon.y);
        // The sun keeps its angle to the pole (90 degrees less its declination) all day.
        let d = data(45.0, 15.0, 30.0);
        for hour in [0.0, 5.0, 9.5, 12.0, 17.25] {
            let sky = Sky::at(hour, &d);
            let angle = libm::acos(sky.sun.dot(sky.pole)).to_degrees();
            assert!((angle - 75.0).abs() < 1e-9, "{hour}: {angle}");
        }
    }

    #[test]
    fn clear_drops_the_ticks_sounds() {
        use crate::audio::SoundId;
        let mut s = Snapshot::default();
        s.sounds.push(SoundEvent::at(SoundId(1), DVec3::X));
        s.ambience.push(SoundEvent::at(SoundId(2), DVec3::Y));
        s.clear();
        assert_eq!(s, Snapshot::default());
    }

    #[test]
    fn sky_steps_by_whole_minutes() {
        let d = data(45.0, 15.0, 30.0);
        let minute = 1.0 / 60.0;
        let base = Sky::at(9.5, &d);
        assert_eq!(base.hour, 9.5);
        // Anything within half a minute draws the same sky, bit for bit.
        for off in [0.0, 0.2, 0.49, -0.2, -0.49] {
            assert_eq!(Sky::at(9.5 + off * minute, &d), base, "{off}");
        }
        // A whole minute on, the sky moves.
        let next = Sky::at(9.5 + minute, &d);
        assert_ne!(next, base);
        assert_eq!(next.hour, libm::round((9.5 + minute) * 60.0) / 60.0);
    }
}
