//! High-level dynamic outdoor garments (`Outfit`) for articulated characters:
//! jacket hem (`Sheet::skirt`), resting hood (`Sheet::hood`), pack straps and boot
//! laces (`Strands`), with swim-to-sun wetness, rigid relocation, motion-vector
//! vertex buffers, and LOD tiers budgeted for `< 0.5 ms/tick` on the player and
//! `< 0.15 ms/tick` on nearby characters.
use crate::cloth::cloth::{Cloth, Pin};
use crate::cloth::mesh::Net;
use crate::cloth::params::{OutfitSpec, Physics, WetParams};
use crate::cloth::rig::{Frame, Rig};
use crate::cloth::sheet::{Fabric, Sheet};
use crate::cloth::strand::{StrandPin, StrandSpec, Strands};
use crate::cloth::weave::Weave;
use crate::cloth::wet::sun_evap_factor;
use glam::{DQuat, DVec3, Vec3A, Vec4};

/// Standard bone slot indices expected by [`Outfit::person`].
pub const BONE_PELVIS: usize = 0;
pub const BONE_SPINE: usize = 1;
pub const BONE_CHEST: usize = 2;
pub const BONE_NECK: usize = 3;
pub const BONE_HEAD: usize = 4;
pub const BONE_THIGH_L: usize = 5;
pub const BONE_THIGH_R: usize = 6;
pub const BONE_SHIN_L: usize = 7;
pub const BONE_SHIN_R: usize = 8;
pub const BONE_FOOT_L: usize = 9;
pub const BONE_FOOT_R: usize = 10;
pub const PERSON_BONES: usize = 11;

/// Simulation level of detail for a character's dynamic garments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutfitLod {
    /// Active player character: 240 Hz hem + hood and 120 Hz pack straps & boot laces (`< 0.5 ms/tick`).
    Player,
    /// Nearby character: 120 Hz hem + hood, straps and laces skipped (`< 0.15 ms/tick`).
    Nearby,
    /// Distant character past `COARSE_M`: frozen zero-cost simulation (`0.0 ms/tick`).
    Far,
}

/// Ambient environment sampled around one character for a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutfitEnv {
    /// Local wind velocity in world axes, m/s.
    pub wind: Vec3A,
    /// Local gravitational acceleration, m/s².
    pub gravity: Vec3A,
    /// Local air density, kg/m³.
    pub air_density: f32,
    /// Standing water or wave surface elevation in world Y, m (`None` on dry land).
    pub water_level: Option<f64>,
    /// Water current velocity in world axes, m/s.
    pub water_flow: Vec3A,
    /// Local rainfall rate, mm/s.
    pub rain_mm_s: f32,
    /// Ambient air specific humidity, kg/kg.
    pub humidity: f32,
    /// Ambient air temperature, K.
    pub temp_k: f32,
    /// Direct solar irradiance, W/m² (`0` in shade, `~900–1000` in bright noon sun).
    pub sun_wm2: f32,
}

impl Default for OutfitEnv {
    fn default() -> Self {
        let wp = WetParams::default();
        Self {
            wind: Vec3A::ZERO,
            gravity: Vec3A::new(0., -(oxel_systems::STANDARD_GRAVITY as f32), 0.),
            air_density: Physics::default().air_density,
            water_level: None,
            water_flow: Vec3A::ZERO,
            rain_mm_s: 0.,
            humidity: wp.ambient_humidity,
            temp_k: wp.ambient_temp_k,
            sun_wm2: 0.,
        }
    }
}

impl OutfitEnv {
    fn is_valid(&self) -> bool {
        self.wind.is_finite()
            && self.gravity.is_finite()
            && self.air_density.is_finite()
            && self.air_density >= 0.
            && self.water_level.is_none_or(f64::is_finite)
            && self.water_flow.is_finite()
            && self.rain_mm_s.is_finite()
            && self.rain_mm_s >= 0.
            && self.humidity.is_finite()
            && self.temp_k.is_finite()
            && self.sun_wm2.is_finite()
    }
}

fn frame_valid(f: &Frame) -> bool {
    f.at.is_finite() && f.turn.is_finite() && f.turn.length_squared() > 0.
}

/// Reusable per-garment render buffers matching `oxel-walker/src/draw/figure.wgsl`
/// (positions, previous-frame positions for motion vectors, normals, tangents, wetness).
#[derive(Clone, Debug, Default)]
pub struct OutfitMesh {
    /// World origin from which `places` and `prev_places` are measured, m.
    pub origin: DVec3,
    /// Current-frame vertex offsets from `origin`, m.
    pub places: Vec<Vec3A>,
    /// Previous-frame vertex offsets relative to `origin` (rebased cleanly on origin shifts).
    pub prev_places: Vec<Vec3A>,
    /// Smooth unit normals.
    pub normals: Vec<Vec3A>,
    /// Unit tangent vectors (`xyz`) and bitangent handedness (`w = ±1`).
    pub tangents: Vec<Vec4>,
    /// Per-vertex wetness saturation `[0, 1]` for wet darkening and specular roughness.
    pub wet: Vec<f32>,
    /// Last `Cloth::revision()` laid into `places`.
    pub revision: u64,
    /// Last `Cloth::topology_revision()` synced into the garment's [`Net`].
    pub topology_revision: u64,
    /// Set after teleports/snaps so the next layout seeds `prev_places = places`.
    prev_invalid: bool,
}

impl OutfitMesh {
    fn invalidate_prev(&mut self) {
        self.prev_invalid = true;
    }

    fn rebase(&mut self, by: DVec3) {
        if !self.places.is_empty() {
            self.origin += by;
        }
    }

    fn update(&mut self, net: &mut Net, cloth: &Cloth, ahead: f32) {
        let topo_changed = net.sync(cloth);
        let prev_origin = self.origin;
        let had_prev = !self.places.is_empty() && !topo_changed && !self.prev_invalid;
        if had_prev {
            self.prev_places.clear();
            self.prev_places.extend_from_slice(&self.places);
        }
        let origin = net.lay_with_tangents(
            cloth,
            ahead,
            &mut self.places,
            &mut self.normals,
            &mut self.tangents,
        );
        net.lay_wet(cloth, &mut self.wet);
        if had_prev && self.prev_places.len() == self.places.len() {
            let shift = (prev_origin - origin).as_vec3a();
            if shift.length_squared() > 0. {
                for p in &mut self.prev_places {
                    *p += shift;
                }
            }
        } else {
            self.prev_places.clear();
            self.prev_places.extend_from_slice(&self.places);
        }
        self.origin = origin;
        self.revision = cloth.revision();
        self.topology_revision = cloth.topology_revision();
        self.prev_invalid = false;
    }
}

/// Resolved solid indices inside [`Outfit::rig`] for garment pinning and snapping.
#[derive(Clone, Copy, Debug)]
struct OutfitBones {
    pelvis: usize,
    chest: usize,
    head: Option<usize>,
    foot_l: usize,
    foot_r: usize,
}

impl OutfitBones {
    fn resolve(rig: &Rig) -> Self {
        let bones = rig.bones();
        assert!(
            !bones.is_empty(),
            "Outfit requires a rig with at least one bone"
        );
        let find = |frame: usize| bones.iter().position(|b| b.frame == frame);
        let pelvis = find(BONE_PELVIS).unwrap_or(0);
        let chest = find(BONE_CHEST)
            .or_else(|| find(BONE_SPINE))
            .unwrap_or(pelvis);
        let head = find(BONE_HEAD).or_else(|| find(BONE_NECK));
        let foot_l = find(BONE_FOOT_L)
            .or_else(|| find(BONE_SHIN_L))
            .unwrap_or(pelvis);
        let foot_r = find(BONE_FOOT_R)
            .or_else(|| find(BONE_SHIN_R))
            .unwrap_or(foot_l);
        Self {
            pelvis,
            chest,
            head,
            foot_l,
            foot_r,
        }
    }
}

/// Dynamic outdoor clothing suite for one character: jacket hem, resting hood, pack straps
/// and boot laces driven by an articulated [`Rig`].
#[derive(Clone, Debug)]
pub struct Outfit {
    pub rig: Rig,
    pub hem: Cloth,
    pub hem_net: Net,
    pub hood: Cloth,
    pub hood_net: Net,
    pub strands: Strands,
    pub spec: OutfitSpec,
    hem_mesh: OutfitMesh,
    hood_mesh: OutfitMesh,
    /// Rest-pose jacket hem local positions relative to pelvis bone, for rigid snap resets.
    hem_rest_local: Vec<DVec3>,
    /// Rest-pose hood local positions relative to chest bone, for rigid snap resets.
    hood_rest_local: Vec<DVec3>,
    /// Rest-pose strand positions relative to their pinned anchor bone.
    strand_rest_local: Vec<(usize, Vec<DVec3>)>,
    /// Scratch buffer for in-place strand snaps.
    strand_scratch: Vec<DVec3>,
    /// Previous pelvis world pose for rigid relocation transforms.
    last_root: Frame,
    /// Pelvis pose at the last tick where strands were simulated.
    last_strand_root: Frame,
    /// True after ticking at Nearby/Far so returning to Player rigidly syncs strands first.
    strands_stale: bool,
    /// True when `rig` was created by [`Outfit::person`] in standard sliced capsule order
    /// `[pelvis, thigh_l, thigh_r, chest, head, shin_l, shin_r, foot_l, foot_r]`.
    sliced_rig: bool,
}

impl Outfit {
    /// Builds an outdoor garment suite (`Fabric::shell()` or caller-chosen fabric) fitted
    /// to 11 standard person rig frames (`BONE_PELVIS..=BONE_FOOT_R`) using [`OutfitSpec`].
    pub fn person(rest_frames: &[Frame; PERSON_BONES], fabric: Fabric, spec: OutfitSpec) -> Self {
        let local = |bone: usize, world_pt: DVec3| -> DVec3 {
            let f = rest_frames[bone];
            f.turn.inverse() * (world_pt - f.at)
        };
        let pelvis_f = rest_frames[BONE_PELVIS];
        let chest_f = rest_frames[BONE_CHEST];
        let head_f = rest_frames[BONE_HEAD];
        let foot_l_f = rest_frames[BONE_FOOT_L];
        let foot_r_f = rest_frames[BONE_FOOT_R];

        let pelvis = pelvis_f.at;
        let spine = rest_frames[BONE_SPINE].at;
        let neck = rest_frames[BONE_NECK].at;
        let head = head_f.at;
        let thigh_l = rest_frames[BONE_THIGH_L].at;
        let thigh_r = rest_frames[BONE_THIGH_R].at;
        let shin_l = rest_frames[BONE_SHIN_L].at;
        let shin_r = rest_frames[BONE_SHIN_R].at;
        let foot_l = foot_l_f.at;
        let foot_r = foot_r_f.at;

        // Ordered so `hem` slices `&solids[0..4]` (pelvis, thighs, chest) and
        // `hood` slices `&solids[3..5]` (chest, head) without touching distant limbs.
        let capsules = [
            (
                BONE_PELVIS,
                local(
                    BONE_PELVIS,
                    pelvis - pelvis_f.turn * (DVec3::Y * spec.torso_cap_pad),
                ),
                local(BONE_PELVIS, spine),
                spec.pelvis_radius,
            ),
            (
                BONE_THIGH_L,
                local(BONE_THIGH_L, thigh_l),
                local(BONE_THIGH_L, shin_l),
                spec.thigh_radius,
            ),
            (
                BONE_THIGH_R,
                local(BONE_THIGH_R, thigh_r),
                local(BONE_THIGH_R, shin_r),
                spec.thigh_radius,
            ),
            (
                BONE_CHEST,
                local(BONE_CHEST, spine),
                local(
                    BONE_CHEST,
                    neck - chest_f.turn * (DVec3::Y * spec.torso_cap_pad),
                ),
                spec.chest_radius,
            ),
            (
                BONE_HEAD,
                local(BONE_HEAD, neck),
                local(
                    BONE_HEAD,
                    head + head_f.turn * (DVec3::Y * spec.limb_cap_pad),
                ),
                spec.head_radius,
            ),
            (
                BONE_SHIN_L,
                local(BONE_SHIN_L, shin_l),
                local(BONE_SHIN_L, foot_l),
                spec.shin_radius,
            ),
            (
                BONE_SHIN_R,
                local(BONE_SHIN_R, shin_r),
                local(BONE_SHIN_R, foot_r),
                spec.shin_radius,
            ),
            (
                BONE_FOOT_L,
                local(BONE_FOOT_L, foot_l),
                local(
                    BONE_FOOT_L,
                    foot_l + foot_l_f.turn * (DVec3::Z * spec.limb_cap_pad),
                ),
                spec.foot_radius,
            ),
            (
                BONE_FOOT_R,
                local(BONE_FOOT_R, foot_r),
                local(
                    BONE_FOOT_R,
                    foot_r + foot_r_f.turn * (DVec3::Z * spec.limb_cap_pad),
                ),
                spec.foot_radius,
            ),
        ];
        let rig = Rig::from_capsules(capsules, spec.body_grip);
        Self::build(rig, rest_frames, fabric, spec, true)
    }

    /// Builds an outdoor garment suite around a caller-supplied [`Rig`] and rest frames.
    ///
    /// # Panics
    /// If `rest_frames.len() < PERSON_BONES` or `rig` has no bones.
    pub fn with_rig(rig: Rig, rest_frames: &[Frame], fabric: Fabric, spec: OutfitSpec) -> Self {
        Self::build(rig, rest_frames, fabric, spec, false)
    }

    fn build(
        mut rig: Rig,
        rest_frames: &[Frame],
        fabric: Fabric,
        spec: OutfitSpec,
        sliced_rig: bool,
    ) -> Self {
        assert!(
            rest_frames.len() >= PERSON_BONES,
            "Outfit requires at least {PERSON_BONES} person rig frames"
        );
        let bones = OutfitBones::resolve(&rig);
        rig.snap(rest_frames);

        let pelvis_f = rest_frames[BONE_PELVIS];
        let chest_f = rest_frames[BONE_CHEST];
        let foot_l_f = rest_frames[BONE_FOOT_L];
        let foot_r_f = rest_frames[BONE_FOOT_R];

        // 1. Flared elliptical jacket hem (`8 × 4` = 32 cloth vertices = 1 SIMD strip,
        //    subdivided by bicubic `fine = 2` to 16 smooth quads around the waist).
        let (around, along) = (8usize, 4usize);
        let top_r = [spec.hem_top_rx, spec.hem_top_rz];
        let bot_r = [spec.hem_bot_rx, spec.hem_bot_rz];
        let skirt = Sheet::skirt(around, along, top_r, bot_r, spec.hem_height, &fabric);
        let hem_local_origin = DVec3::new(0., spec.hem_top_y - spec.pelvis_y, spec.hem_center_z);
        let hem_origin = pelvis_f.at + pelvis_f.turn * hem_local_origin;
        let mut hem = Cloth::new(Weave::new(skirt, fabric), |_| hem_origin);
        for j in 0..along {
            for i in 0..around {
                let k = hem.weave.at(i, j);
                let p = Sheet::skirt_point(around, along, top_r, bot_r, spec.hem_height, i, j);
                hem.x[k] = hem_origin + pelvis_f.turn * p;
            }
        }
        hem.set_self_collide(false);
        hem.solver.max_substeps = 2;
        hem.solver.thread_turns = 4;
        let (p_s0, q_s0) = rig.bone_world_pose(rest_frames, bones.pelvis);
        let (p_sb, q_sb) = rig.bone_world_pose(rest_frames, bones.chest);
        for i in 0..around {
            let k = hem.weave.at(i, 0);
            let x = hem.x[k];
            let arm_a = (q_s0.inverse() * (x - p_s0)).as_vec3a();
            if bones.chest != bones.pelvis {
                let arm_b = (q_sb.inverse() * (x - p_sb)).as_vec3a();
                hem.pins.push(Pin::fixed_blended(
                    k,
                    bones.pelvis,
                    arm_a,
                    bones.chest,
                    arm_b,
                    0.5,
                ));
            } else {
                hem.pins.push(Pin::fixed(k, bones.pelvis, arm_a));
            }
        }
        let hem_net = Net::new(&hem, 2);
        let hem_rest_local: Vec<DVec3> = hem
            .x
            .iter()
            .map(|&p| pelvis_f.turn.inverse() * (p - pelvis_f.at))
            .collect();

        // 2. Curved open-rim resting hood (`8 × 4` = 32 cloth vertices = 1 SIMD strip).
        let (h_around, h_deep) = (8usize, 4usize);
        let hood_sheet = Sheet::hood(h_around, h_deep, spec.hood_width, spec.hood_depth, &fabric);
        let collar_local = DVec3::new(0., spec.hood_collar_y - spec.chest_y, spec.hood_collar_z);
        let collar_origin = chest_f.at + chest_f.turn * collar_local;
        let mut hood = Cloth::new(Weave::new(hood_sheet, fabric), |flat| {
            let local_pt = DVec3::new(
                flat.x,
                -spec.hood_drape_y * flat.y,
                -spec.hood_drape_z * flat.y,
            );
            collar_origin + chest_f.turn * local_pt
        });
        hood.set_self_collide(false);
        hood.solver.max_substeps = 2;
        hood.solver.thread_turns = 4;
        let (p_ch, q_ch) = rig.bone_world_pose(rest_frames, bones.chest);
        let head_pose = bones.head.map(|s| rig.bone_world_pose(rest_frames, s));
        // When `sliced_rig` is active, `hood` receives `&solids[3..5]`, so local indices are 0 and 1.
        let hood_chest_pin = if sliced_rig { 0usize } else { bones.chest };
        let hood_head_pin = if sliced_rig {
            Some(1usize)
        } else {
            bones.head.filter(|&h| h != bones.chest)
        };
        for i in 0..h_around {
            let k = hood.weave.at(i, 0);
            let arm_chest = (q_ch.inverse() * (hood.x[k] - p_ch)).as_vec3a();
            if let (Some(hs), Some((p_hd, q_hd))) = (hood_head_pin, head_pose) {
                let arm_head = (q_hd.inverse() * (hood.x[k] - p_hd)).as_vec3a();
                hood.pins.push(Pin::fixed_blended(
                    k,
                    hood_chest_pin,
                    arm_chest,
                    hs,
                    arm_head,
                    0.25,
                ));
            } else {
                hood.pins.push(Pin::fixed(k, hood_chest_pin, arm_chest));
            }
        }
        let hood_net = Net::new(&hood, 2);
        let hood_rest_local: Vec<DVec3> = hood
            .x
            .iter()
            .map(|&p| chest_f.turn.inverse() * (p - chest_f.at))
            .collect();

        // 3. Two pack webbing straps (chest) + two boot lace loops (feet), 6 nodes each.
        let strand_specs = [
            StrandSpec::strap(6, spec.strap_len),
            StrandSpec::strap(6, spec.strap_len),
            StrandSpec::lace(6, spec.lace_len, true),
            StrandSpec::lace(6, spec.lace_len, true),
        ];
        let mut strands = Strands::new(&strand_specs, |s_idx, node| match s_idx {
            0 | 1 => {
                let sign = if s_idx == 0 { 1. } else { -1. };
                let step = f64::from(spec.strap_len) / f64::from(5u32);
                let local = DVec3::new(
                    sign * spec.strap_x,
                    spec.strap_y - spec.chest_y - step * node as f64,
                    spec.strap_z,
                );
                chest_f.at + chest_f.turn * local
            }
            2 | 3 => {
                let foot_f = if s_idx == 2 { foot_l_f } else { foot_r_f };
                // Regular 6-gon with exact segment length `lace_len / 6` resting cleanly above
                // the boot capsule (no initial strain or capsule overlap).
                let side = f64::from(spec.lace_len) / f64::from(6u32);
                let ang = std::f64::consts::TAU * node as f64 / f64::from(6u32);
                let lift = f64::from(spec.foot_radius) + (spec.lace_y - spec.foot_y).max(0.);
                let local = DVec3::new(
                    side * ang.cos(),
                    lift + side * (1. + ang.sin()),
                    spec.lace_z,
                );
                foot_f.at + foot_f.turn * local
            }
            _ => DVec3::ZERO,
        });
        for s_idx in 0..2 {
            let p0 = strands.positions(s_idx)[0];
            let arm = (q_ch.inverse() * (p0 - p_ch)).as_vec3a();
            strands.pin(StrandPin {
                strand: s_idx,
                node: 0,
                solid: bones.chest,
                arm,
            });
        }
        for (s_idx, solid_i) in [(2usize, bones.foot_l), (3usize, bones.foot_r)] {
            let (pf, qf) = rig.bone_world_pose(rest_frames, solid_i);
            let p0 = strands.positions(s_idx)[0];
            let arm = (qf.inverse() * (p0 - pf)).as_vec3a();
            strands.pin(StrandPin {
                strand: s_idx,
                node: 0,
                solid: solid_i,
                arm,
            });
        }
        let strand_rest_local = vec![
            (
                BONE_CHEST,
                strands
                    .positions(0)
                    .iter()
                    .map(|&p| chest_f.turn.inverse() * (p - chest_f.at))
                    .collect(),
            ),
            (
                BONE_CHEST,
                strands
                    .positions(1)
                    .iter()
                    .map(|&p| chest_f.turn.inverse() * (p - chest_f.at))
                    .collect(),
            ),
            (
                BONE_FOOT_L,
                strands
                    .positions(2)
                    .iter()
                    .map(|&p| foot_l_f.turn.inverse() * (p - foot_l_f.at))
                    .collect(),
            ),
            (
                BONE_FOOT_R,
                strands
                    .positions(3)
                    .iter()
                    .map(|&p| foot_r_f.turn.inverse() * (p - foot_r_f.at))
                    .collect(),
            ),
        ];

        Self {
            rig,
            hem,
            hem_net,
            hood,
            hood_net,
            strands,
            spec,
            hem_mesh: OutfitMesh::default(),
            hood_mesh: OutfitMesh::default(),
            hem_rest_local,
            hood_rest_local,
            strand_rest_local,
            strand_scratch: Vec::with_capacity(8),
            last_root: pelvis_f,
            last_strand_root: pelvis_f,
            strands_stale: false,
            sliced_rig,
        }
    }

    fn frames_valid(&self, frames: &[Frame]) -> bool {
        frames.len() >= PERSON_BONES
            && frames[..PERSON_BONES].iter().all(frame_valid)
            && self
                .rig
                .bones()
                .iter()
                .all(|b| frames.get(b.frame).is_some_and(frame_valid))
    }

    /// Snaps all garments rigidly to `frames` in place (preserving wetness, pins and
    /// monotonically bumping revisions), used on spawn or explicit relocation.
    pub fn snap(&mut self, frames: &[Frame]) {
        if !self.frames_valid(frames) {
            return;
        }
        self.rig.snap(frames);
        let pelvis = frames[BONE_PELVIS];
        let chest = frames[BONE_CHEST];
        for (dst, &loc) in self.hem.x.iter_mut().zip(&self.hem_rest_local) {
            *dst = pelvis.at + pelvis.turn * loc;
        }
        self.hem.reset_motion();
        for (dst, &loc) in self.hood.x.iter_mut().zip(&self.hood_rest_local) {
            *dst = chest.at + chest.turn * loc;
        }
        self.hood.reset_motion();
        for (s_idx, (bone, locals)) in self.strand_rest_local.iter().enumerate() {
            let f = frames[*bone];
            self.strand_scratch.clear();
            self.strand_scratch
                .extend(locals.iter().map(|&l| f.at + f.turn * l));
            self.strands.set_positions(s_idx, &self.strand_scratch);
        }
        self.hem_mesh.invalidate_prev();
        self.hood_mesh.invalidate_prev();
        self.last_root = pelvis;
        self.last_strand_root = pelvis;
        self.strands_stale = false;
    }

    /// Shifts floating-origin coordinates across rig history, garments, strands and mesh
    /// origins without waking sleeping cloth or injecting false velocity / motion vectors.
    pub fn rebase(&mut self, by: DVec3) {
        if !by.is_finite() {
            return;
        }
        self.rig.rebase(by);
        self.hem.rebase(by);
        self.hood.rebase(by);
        self.strands.rebase(by);
        self.hem_mesh.rebase(by);
        self.hood_mesh.rebase(by);
        self.last_root.at += by;
        self.last_strand_root.at += by;
    }

    /// Advances the character's dynamic garments by `dt` (s) at the requested `lod`.
    /// Automatically detects relocation snaps, applies water submersion/soaking/buoyancy,
    /// rain wetting, and wind + sun evaporation.
    pub fn tick(&mut self, frames: &[Frame], dt: f32, env: &OutfitEnv, lod: OutfitLod) {
        if !(dt > 0. && dt.is_finite()) || !self.frames_valid(frames) || !env.is_valid() {
            return;
        }
        if lod == OutfitLod::Far {
            self.strands_stale = true;
            return;
        }
        let _ = self.rig.advance(frames, dt);
        let root = frames[BONE_PELVIS];
        if self.rig.was_snapped() {
            let delta_rot = (root.turn * self.last_root.turn.inverse()).normalize();
            let delta_pos = root.at - self.last_root.at;
            let pivot = self.last_root.at;
            self.hem.transform(delta_pos, delta_rot, pivot);
            self.hood.transform(delta_pos, delta_rot, pivot);
            let s_rot = (root.turn * self.last_strand_root.turn.inverse()).normalize();
            let s_pos = root.at - self.last_strand_root.at;
            self.strands
                .transform(s_pos, s_rot, self.last_strand_root.at);
            self.strands.reset_motion();
            self.hem_mesh.invalidate_prev();
            self.hood_mesh.invalidate_prev();
            self.last_root = root;
            self.last_strand_root = root;
            self.strands_stale = false;
        } else {
            self.last_root = root;
        }
        let solids = self.rig.solids_mut();

        let (most, turns, max_sub) = match lod {
            OutfitLod::Player => (self.spec.player_max_step, 4usize, 2usize),
            OutfitLod::Nearby => (self.spec.nearby_max_step, 3usize, 1usize),
            OutfitLod::Far => return,
        };
        self.hem.solver.thread_turns = turns;
        self.hood.solver.thread_turns = turns;
        self.hem.solver.max_substeps = max_sub;
        self.hood.solver.max_substeps = max_sub;

        apply_cloth_env(&mut self.hem, env, dt);
        apply_cloth_env(&mut self.hood, env, dt);

        if self.sliced_rig && solids.len() >= 5 {
            self.hem.tick(dt, most, env.gravity, &mut solids[0..4]);
            self.hood.tick(dt, most, env.gravity, &mut solids[3..5]);
        } else {
            self.hem.tick(dt, most, env.gravity, solids);
            self.hood.tick(dt, most, env.gravity, solids);
        }

        if lod == OutfitLod::Player {
            if self.strands_stale {
                let s_rot = (root.turn * self.last_strand_root.turn.inverse()).normalize();
                let s_pos = root.at - self.last_strand_root.at;
                self.strands
                    .transform(s_pos, s_rot, self.last_strand_root.at);
                self.strands.reset_motion();
                self.strands_stale = false;
            }
            update_strand_wetness(&mut self.strands, env, dt);
            let strand_step = self.spec.nearby_max_step.max(most);
            self.strands.tick(
                dt,
                strand_step,
                env.gravity,
                env.wind,
                env.air_density,
                solids,
            );
            self.last_strand_root = root;
        } else {
            self.strands_stale = true;
        }
    }

    /// Mean wetness saturation `[0, 1]` across the jacket hem.
    pub fn hem_wetness(&self) -> f32 {
        mean_wetness(&self.hem)
    }

    /// Mean wetness saturation `[0, 1]` across the hood.
    pub fn hood_wetness(&self) -> f32 {
        mean_wetness(&self.hood)
    }

    /// Updates and returns reusable render buffers for the jacket hem (including
    /// previous-frame positions, normals, tangents and per-vertex wetness).
    pub fn lay_hem(&mut self, ahead: f32) -> &OutfitMesh {
        self.hem_mesh.update(&mut self.hem_net, &self.hem, ahead);
        &self.hem_mesh
    }

    /// Updates and returns reusable render buffers for the hood (including
    /// previous-frame positions, normals, tangents and per-vertex wetness).
    pub fn lay_hood(&mut self, ahead: f32) -> &OutfitMesh {
        self.hood_mesh.update(&mut self.hood_net, &self.hood, ahead);
        &self.hood_mesh
    }
}

fn mean_wetness(cloth: &Cloth) -> f32 {
    let mut sum = 0.0f32;
    let mut cnt = 0usize;
    for k in 0..cloth.x.len() {
        if cloth.weave.area[k] > 0. {
            sum += cloth.wetness()[k];
            cnt += 1;
        }
    }
    if cnt > 0 { sum / cnt as f32 } else { 0. }
}

fn apply_cloth_env(cloth: &mut Cloth, env: &OutfitEnv, dt: f32) {
    cloth.air.density = env.air_density;
    cloth.air.wind.x.fill(env.wind.x);
    cloth.air.wind.y.fill(env.wind.y);
    cloth.air.wind.z.fill(env.wind.z);
    cloth.set_environment(env.humidity, env.temp_k, env.sun_wm2);
    cloth.clear_submersion();
    if let Some(water_y) = env.water_level {
        let band = cloth.weave.fabric.thick.max(cloth.wet_params.submerge_band);
        for k in 0..cloth.x.len() {
            if cloth.weave.area[k] <= 0. {
                continue;
            }
            let deep = water_y - (cloth.x[k].y - 0.5 * band);
            if deep > 0. {
                let frac = (deep / band).clamp(0., 1.) as f32;
                cloth.set_submerged(k, frac, env.water_flow);
            }
        }
    }
    if env.rain_mm_s > 0. {
        cloth.rain(env.rain_mm_s, dt);
    }
}

fn update_strand_wetness(strands: &mut Strands, env: &OutfitEnv, dt: f32) {
    let wp = WetParams::default();
    let sun_scale = sun_evap_factor(env.sun_wm2, &wp);
    let evap = wp.dry_rate * sun_scale * dt;
    let soak = wp.soak_rate * dt;
    for s_idx in 0..strands.count() {
        let len = strands.positions(s_idx).len();
        for node in 0..len {
            let y = strands.positions(s_idx)[node].y;
            let cur = strands.wetness(s_idx)[node];
            let sub = env.water_level.is_some_and(|wy| y < wy);
            let next = if sub {
                (cur + (1. - cur) * (1. - (-soak).exp())).min(1.)
            } else if cur > 0. {
                (cur - evap).max(0.)
            } else {
                0.
            };
            if next != cur {
                strands.set_wet(s_idx, node, next);
            }
        }
    }
}

/// Rest-pose upright person frames matching `PERSON` in `oxel-walker/src/skeleton.rs`,
/// useful for tests, benchmarks and standalone garment previews.
pub fn standing_person_frames(origin: DVec3, yaw: f64) -> [Frame; PERSON_BONES] {
    let q = DQuat::from_rotation_y(yaw);
    let spec = OutfitSpec::default();
    let hip_x = spec.foot_x;
    let base = [
        DVec3::new(0., spec.pelvis_y, 0.),
        DVec3::new(0., spec.spine_y, 0.),
        DVec3::new(0., spec.chest_y, 0.),
        DVec3::new(0., spec.neck_y, 0.),
        DVec3::new(0., spec.head_y, 0.),
        DVec3::new(hip_x, spec.pelvis_y, 0.),
        DVec3::new(-hip_x, spec.pelvis_y, 0.),
        DVec3::new(hip_x, spec.shin_y, 0.),
        DVec3::new(-hip_x, spec.shin_y, 0.),
        DVec3::new(spec.foot_x, spec.foot_y, 0.),
        DVec3::new(-spec.foot_x, spec.foot_y, 0.),
    ];
    base.map(|p| Frame {
        at: origin + q * p,
        turn: q,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_outfit_swims_dries_in_sun_and_relocates_cleanly() {
        let rest = standing_person_frames(DVec3::ZERO, 0.);
        let mut outfit = Outfit::person(&rest, Fabric::cotton(), OutfitSpec::default());
        let dt = 1. / 60.;
        // 1. Swim in water (`water_level = 1.55 m` submerges hem, hood and straps).
        let swim_env = OutfitEnv {
            wind: Vec3A::new(2.0, 0., 0.),
            water_level: Some(1.55),
            water_flow: Vec3A::new(0.3, 0., 0.),
            ..OutfitEnv::default()
        };
        for _ in 0..90 {
            outfit.tick(&rest, dt, &swim_env, OutfitLod::Player);
        }
        assert!(
            outfit.hem_wetness() > 0.7 && outfit.hood_wetness() > 0.5,
            "swim should soak hem ({}) and hood ({})",
            outfit.hem_wetness(),
            outfit.hood_wetness()
        );
        let mesh_wet = outfit.lay_hem(0.);
        assert!(mesh_wet.places.iter().all(|p| p.is_finite()));
        assert!(mesh_wet.wet.iter().any(|&w| w > 0.7));

        // 2. Step out onto dry sunny shore and verify sun dries the soaked clothes cleanly.
        outfit.hem.wet_params.dry_rate = 0.25;
        outfit.hood.wet_params.dry_rate = 0.25;
        let sun_env = OutfitEnv {
            wind: Vec3A::new(4.0, 0., 0.),
            water_level: None,
            humidity: 0.003,
            temp_k: 298.15,
            sun_wm2: 950.0,
            ..OutfitEnv::default()
        };
        let wet_before = outfit.hem_wetness();
        for _ in 0..180 {
            outfit.tick(&rest, dt, &sun_env, OutfitLod::Player);
        }
        assert!(
            outfit.hem_wetness() < wet_before * 0.25,
            "bright sun + breeze should dry hem rapidly ({} -> {})",
            wet_before,
            outfit.hem_wetness()
        );

        // 3. Relocate 500 m away + rotated and verify zero NaNs, clean strands, no smear.
        let far = standing_person_frames(DVec3::new(500., 0., -200.), 1.2);
        outfit.tick(&far, dt, &sun_env, OutfitLod::Player);
        assert!(outfit.hem.x.iter().all(|p| p.is_finite()));
        assert!(outfit.hood.x.iter().all(|p| p.is_finite()));
        assert!(outfit.hem.middle().distance(far[BONE_PELVIS].at) < 0.5);
        for s in 0..outfit.strands.count() {
            assert!(
                outfit.strands.positions(s)[0].distance(far[BONE_PELVIS].at) < 1.5,
                "strand {s} failed to relocate cleanly"
            );
        }
        let mesh_after = outfit.lay_hem(0.);
        assert_eq!(mesh_after.prev_places, mesh_after.places);
    }

    #[test]
    fn nearby_and_far_lods_work_cleanly() {
        let rest = standing_person_frames(DVec3::ZERO, 0.);
        let mut outfit = Outfit::person(&rest, Fabric::shell(), OutfitSpec::default());
        let env = OutfitEnv {
            wind: Vec3A::new(6.0, 0., 0.),
            ..OutfitEnv::default()
        };
        let rev0 = outfit.hem.revision();
        outfit.tick(&rest, 1. / 60., &env, OutfitLod::Far);
        assert_eq!(outfit.hem.revision(), rev0, "Far LOD must do zero work");

        let strand_rev0 = outfit.strands.revision();
        outfit.tick(&rest, 1. / 60., &env, OutfitLod::Nearby);
        assert!(outfit.hem.revision() > rev0);
        assert_eq!(
            outfit.strands.revision(),
            strand_rev0,
            "Nearby LOD skips strands"
        );
    }

    #[test]
    fn translated_rotated_spawn_rebase_snap_and_lod_return_stay_clean() {
        let origin = DVec3::new(500., 20., -300.);
        let rest = standing_person_frames(origin, 1.7);
        let mut outfit = Outfit::person(&rest, Fabric::shell(), OutfitSpec::default());
        // Boot laces & garments must sit locally near the person even when spawned 500 m away.
        assert!(outfit.hem.middle().distance(rest[BONE_PELVIS].at) < 0.4);
        assert!(outfit.hood.middle().distance(rest[BONE_CHEST].at) < 0.6);
        for s in 0..outfit.strands.count() {
            let p0 = outfit.strands.positions(s)[0];
            assert!(
                p0.distance(rest[BONE_PELVIS].at) < 1.3,
                "strand {s} spawned far from person: {p0}"
            );
        }
        // `with_rig` on the exact same rig resolves bones via `Bone::frame`, not positional guess.
        let custom = Outfit::with_rig(outfit.rig.clone(), &rest, Fabric::shell(), outfit.spec);
        assert_eq!(custom.hem.pins[0].solid, outfit.hem.pins[0].solid);

        // Lay initial mesh, rebase by 1000 m, step gently: no teleport snap and no 1000 m motion jump.
        let _ = outfit.lay_hem(0.);
        let shift = DVec3::new(-1000., 0., 500.);
        outfit.rebase(shift);
        let shifted = standing_person_frames(origin + shift, 1.7);
        let env = OutfitEnv::default();
        outfit.tick(&shifted, 1. / 60., &env, OutfitLod::Player);
        assert!(
            !outfit.rig.was_snapped(),
            "rebase must not trigger rig snap"
        );
        let mesh = outfit.lay_hem(0.);
        let max_motion = mesh
            .places
            .iter()
            .zip(&mesh.prev_places)
            .map(|(a, b)| (*a - *b).length())
            .fold(0.0f32, f32::max);
        assert!(
            max_motion < 0.1,
            "rebase injected false motion vector: {max_motion}"
        );

        // Walk 3 m at Nearby LOD, then return to Player: strands sync cleanly with low strain.
        for step in 1..=180 {
            let f = standing_person_frames(
                origin + shift + DVec3::new(step as f64 * (3. / 180.), 0., 0.),
                1.7,
            );
            outfit.tick(&f, 1. / 60., &env, OutfitLod::Nearby);
        }
        let after_walk = standing_person_frames(origin + shift + DVec3::new(3., 0., 0.), 1.7);
        outfit.tick(&after_walk, 1. / 60., &env, OutfitLod::Player);
        for s in 0..outfit.strands.count() {
            assert!(
                outfit.strands.strain(s) < 0.08,
                "strand {s} stretched on Nearby->Player return: {}",
                outfit.strands.strain(s)
            );
        }

        // `snap` preserves per-node wetness and bumps revisions.
        outfit.strands.set_wet(0, 0, 0.2);
        outfit.strands.set_wet(0, 3, 0.9);
        let h_rev = outfit.hem.revision();
        let s_rev = outfit.strands.revision();
        outfit.snap(&after_walk);
        assert!(outfit.hem.revision() > h_rev);
        assert!(outfit.strands.revision() > s_rev);
        assert!((outfit.strands.wetness(0)[0] - 0.2).abs() < 1e-6);
        assert!((outfit.strands.wetness(0)[3] - 0.9).abs() < 1e-6);

        // 240 Hz shade drying still dries strands cleanly (no 1e-4 truncation stall).
        let w0 = outfit.strands.wetness(0)[3];
        for _ in 0..120 {
            outfit.tick(&after_walk, 1. / 240., &env, OutfitLod::Player);
        }
        assert!(
            outfit.strands.wetness(0)[3] < w0,
            "strands must keep drying at 240 Hz in shade"
        );

        // Non-finite env is ignored cleanly without poisoning state.
        let bad = OutfitEnv {
            wind: Vec3A::new(f32::NAN, 0., 0.),
            ..env
        };
        outfit.tick(&after_walk, 1. / 60., &bad, OutfitLod::Player);
        assert!(outfit.hem.x.iter().all(|p| p.is_finite()));
        assert!(outfit.strands.positions(0).iter().all(|p| p.is_finite()));
    }
}
