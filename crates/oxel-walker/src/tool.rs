//! Tools held and swung in the hands: shovels, chainsaws, winch hooks, ropes,
//! or whatever a game gives a person. Hands stay locked to the tool's handles,
//! the upper body swings with the stroke, and a digging blade bites where its
//! edge actually is.
use crate::{
    person::{Person, Touch},
    skeleton::Placed,
};
use oxel_ground::Location;
use oxel_systems::{math::*, params, params::unit};
use std::f64::consts::TAU;

params! {
    /// How a person swings and reaches with tools in their hands.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct ToolTuning {
        /// Share of each arm available for a low cut, leaving the elbow bent.
        pub stoop_reach: f64 = 0.93, "low grip reach" [0.7..=0.98, unit::PERCENT, 0.01];
        /// Least forward inclination of the trunk when bending to low work.
        pub stoop_min: f64 = 0.3, "working lean" [0.0..=0.6, unit::DEGREE, 0.01];
        /// Greatest inclination from upright while keeping the back straight.
        pub stoop_max: f64 = 1.7, "deepest working lean" [1.0..=1.85, unit::DEGREE, 0.01];
        /// Lower the hips by at least this much for a stable working stance.
        pub stoop_drop: f64 = 0.08, "working knee bend" [0.0..=0.2, unit::CENTIMETRE, 0.01];
        /// Effort of bowing the trunk versus bending the legs at the same reach.
        pub stoop_weight: f64 = 0.12, "cost of a bent back" [0.01..=0.5, "m²/rad²", 0.01];
        /// One full shovel stroke: wind-up, thrust, scoop and toss.
        pub shovel_cycle: f64 = 1.15, "shovel stroke" [0.4..=3.0, "s", 0.05];
        /// Farthest ground spot a person reaches with the shovel blade from their hips.
        pub shovel_reach: f64 = 0.90, "shovel reach" [0.6..=1.4, "m", 0.05];
        /// How deep below the surface the shovel blade dips during the bite.
        pub shovel_dip: f64 = 0.06, "shovel bite depth" [0.02..=0.2, unit::CENTIMETRE, 0.01];
        /// Shovelful strength multiplier while the blade bites the ground.
        pub shovel_rate: f64 = 2.5, "shovel bite rate" [0.5..=6.0, "", 0.1];
        /// Walk-up deceleration distance while stepping to a tree trunk.
        pub saw_pace_span: f64 = 0.35, "saw step brake span" [0.1..=1.0, "m", 0.05];
        /// Maximum walk-up speed share when approaching a tree to saw.
        pub saw_pace_max: f64 = 0.65, "saw approach pace" [0.2..=1.0, "", 0.05];
        /// Upper bound on the sawyer's hand speed placing or withdrawing the saw.
        pub saw_speed: f64 = 1.2, "saw hand speed" [0.5..=2.0, "m/s", 0.05];
        /// How long it takes to raise a tool into the hands or put it away.
        pub draw_time: f64 = 0.22, "tool draw time" [0.05..=1.0, "s", 0.02];
        /// Downward drop when visibly putting a tool away beside the hip.
        pub stow_drop: f64 = 0.28, "tool stow drop" [0.05..=0.5, "m", 0.02];
        /// Backward tuck when visibly putting a tool away beside the hip.
        pub stow_back: f64 = 0.14, "tool stow pullback" [0.0..=0.35, "m", 0.02];
        /// Downward nose tilt when visibly putting a tool away.
        pub stow_pitch: f64 = 0.45, "tool stow tilt" [0.0..=1.0, "rad", 0.05];
        /// Exponential smoothing time constant for tool pose tracking.
        pub pose_tau: f64 = 0.045, "tool response" [0.01..=0.2, "s", 0.005];
        /// Minimum duration clamp for any tool stroke.
        pub min_cycle: f64 = 0.2, "minimum cycle" [0.05..=0.5, "s", 0.05];
        /// Maximum torso twist contributed by a tool stroke.
        pub body_swing: f64 = 0.42, "body swing" [0.0..=1.0, unit::DEGREE, 0.02];
        /// Standing position deadband when stepping up to a bench.
        pub bench_close: f64 = 0.03, "bench step deadband" [0.01..=0.1, "m", 0.01];
        /// Minimum horizontal distance to turn and face a dig target.
        pub face_min: f64 = 0.2, "face target distance" [0.05..=0.5, "m", 0.05];
        /// Rope thimble offset behind the carried winch hook origin.
        pub rope_thimble: f64 = 0.20, "hook thimble offset" [0.05..=0.4, "m", 0.01];
        /// Shortest span drawn as a taut rope segment from the winch hook.
        pub rope_min: f64 = 0.15, "minimum rope span" [0.05..=0.5, "m", 0.05];
    }
}

params! {
    /// Physical handle offsets and stroke key poses of the long-handled shovel.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct ShovelRig {
        /// Front hand wear mark up the shaft from the cutting edge.
        front_grip: f64 = 0.62, "front grip" [0.3..=0.9, "m", 0.02];
        /// Rear hand wear mark up the shaft from the cutting edge.
        rear_grip: f64 = 1.02, "rear grip" [0.7..=1.2, "m", 0.02];
        /// Mass of a steel-blade trenching shovel.
        mass: f64 = 2.2, "shovel mass" [0.8..=5.0, "kg", 0.1];
        /// Carry lateral offset from hips.
        carry_x: f64 = 0.24, "carry x" [-0.5..=0.5, "m", 0.02];
        /// Carry vertical offset from hips.
        carry_y: f64 = -0.56, "carry y" [-0.9..=0.2, "m", 0.02];
        /// Carry forward offset from hips.
        carry_z: f64 = 0.62, "carry z" [0.2..=0.9, "m", 0.02];
        /// Carry pitch angle.
        carry_rx: f64 = -0.36, "carry pitch" [-1.2..=0.5, "rad", 0.02];
        /// Carry yaw angle.
        carry_ry: f64 = 0.15, "carry yaw" [-0.8..=0.8, "rad", 0.02];
        /// Carry roll angle.
        carry_rz: f64 = 0.34, "carry roll" [-0.8..=0.8, "rad", 0.02];
        /// Gentle idle breathing amplitude while holding the shovel.
        sway: f64 = 0.015, "idle sway" [0.0..=0.05, "m", 0.005];
        /// Fallback target lateral offset when no world spot is aimed.
        fallback_x: f64 = 0.05, "fallback x" [-0.3..=0.3, "m", 0.01];
        /// Fallback target vertical offset from hips.
        fallback_y: f64 = -0.95, "fallback y" [-1.2..=-0.4, "m", 0.05];
        /// Fallback target forward offset from hips.
        fallback_z: f64 = 0.82, "fallback z" [0.4..=1.2, "m", 0.02];
        /// Sideways clamp for dig target relative to facing direction.
        side_max: f64 = 0.26, "dig side clamp" [0.1..=0.6, "m", 0.02];
        /// Nearest forward dig target from hips.
        near_z: f64 = 0.62, "nearest dig" [0.3..=0.8, "m", 0.02];
        /// Lowest vertical dig target relative to hips.
        low_y: f64 = -0.98, "lowest dig" [-1.2..=-0.5, "m", 0.02];
        /// Wind-up phase end fraction.
        p_wind: f64 = 0.24, "wind phase" [0.1..=0.4, "", 0.02];
        /// Entry phase end fraction.
        p_entry: f64 = 0.36, "entry phase" [0.2..=0.5, "", 0.02];
        /// Scoop phase end fraction.
        p_scoop: f64 = 0.56, "scoop phase" [0.4..=0.75, "", 0.02];
        /// Lift phase end fraction.
        p_lift: f64 = 0.78, "lift phase" [0.6..=0.9, "", 0.02];
        /// Entry smoothstep threshold at which the blade starts biting.
        bite_start: f64 = 0.65, "bite threshold" [0.3..=0.95, "", 0.05];
        /// Wind-up offsets and angles.
        wind_x: f64 = -0.06, "wind x" [-0.3..=0.3, "m", 0.02];
        /// Wind-up lift above target.
        wind_y: f64 = 0.22, "wind y" [0.05..=0.5, "m", 0.02];
        /// Wind-up pullback from target.
        wind_z: f64 = -0.14, "wind z" [-0.4..=0.1, "m", 0.02];
        /// Wind-up pitch.
        wind_rx: f64 = -0.32, "wind pitch" [-1.0..=0.2, "rad", 0.02];
        /// Wind-up yaw.
        wind_ry: f64 = -0.14, "wind yaw" [-0.6..=0.6, "rad", 0.02];
        /// Wind-up roll.
        wind_rz: f64 = -0.08, "wind roll" [-0.6..=0.6, "rad", 0.02];
        /// Entry pullback.
        entry_z: f64 = -0.05, "entry z" [-0.2..=0.1, "m", 0.01];
        /// Entry min forward distance.
        entry_min_z: f64 = 0.56, "entry min z" [0.3..=0.7, "m", 0.02];
        /// Entry pitch.
        entry_rx: f64 = -0.36, "entry pitch" [-1.0..=0.2, "rad", 0.02];
        /// Entry yaw.
        entry_ry: f64 = 0.04, "entry yaw" [-0.5..=0.5, "rad", 0.02];
        /// Entry roll.
        entry_rz: f64 = 0.06, "entry roll" [-0.5..=0.5, "rad", 0.02];
        /// Scoop forward push.
        scoop_z: f64 = 0.04, "scoop z" [0.0..=0.2, "m", 0.01];
        /// Scoop yaw.
        scoop_ry: f64 = 0.06, "scoop yaw" [-0.5..=0.5, "rad", 0.02];
        /// Scoop roll.
        scoop_rz: f64 = 0.04, "scoop roll" [-0.5..=0.5, "rad", 0.02];
        /// Lift sideways offset.
        lift_x: f64 = 0.08, "lift x" [-0.3..=0.3, "m", 0.02];
        /// Lift height above target.
        lift_y: f64 = 0.34, "lift y" [0.1..=0.6, "m", 0.02];
        /// Lift pullback.
        lift_z: f64 = -0.06, "lift z" [-0.3..=0.1, "m", 0.02];
        /// Lift min forward distance.
        lift_min_z: f64 = 0.52, "lift min z" [0.3..=0.7, "m", 0.02];
        /// Lift pitch.
        lift_rx: f64 = -0.74, "lift pitch" [-1.2..=0.0, "rad", 0.02];
        /// Lift yaw.
        lift_ry: f64 = 0.22, "lift yaw" [-0.6..=0.6, "rad", 0.02];
        /// Lift roll.
        lift_rz: f64 = -0.14, "lift roll" [-0.6..=0.6, "rad", 0.02];
        /// Toss sideways offset.
        toss_x: f64 = 0.22, "toss x" [-0.4..=0.5, "m", 0.02];
        /// Toss height above target.
        toss_y: f64 = 0.42, "toss y" [0.1..=0.7, "m", 0.02];
        /// Toss pullback.
        toss_z: f64 = -0.12, "toss z" [-0.4..=0.1, "m", 0.02];
        /// Toss min forward distance.
        toss_min_z: f64 = 0.48, "toss min z" [0.3..=0.7, "m", 0.02];
        /// Toss pitch.
        toss_rx: f64 = -0.68, "toss pitch" [-1.2..=0.0, "rad", 0.02];
        /// Toss yaw.
        toss_ry: f64 = 0.42, "toss yaw" [-0.8..=0.8, "rad", 0.02];
        /// Toss roll.
        toss_rz: f64 = -0.68, "toss roll" [-1.2..=0.2, "rad", 0.02];
    }
}

params! {
    /// Physical handle offsets and carry posture of the forestry chainsaw.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct SawRig {
        /// Front wrap handle lateral offset.
        pub front_x: f64 = 0.07, "front x" [0.0..=0.15, "m", 0.01];
        /// Front wrap handle height.
        pub front_y: f64 = 0.13, "front y" [0.05..=0.22, "m", 0.01];
        /// Front wrap handle forward offset.
        pub front_z: f64 = 0.05, "front z" [-0.05..=0.15, "m", 0.01];
        /// Rear throttle grip height.
        pub rear_y: f64 = 0.03, "rear y" [-0.05..=0.1, "m", 0.01];
        /// Rear throttle grip offset behind housing.
        pub rear_z: f64 = -0.16, "rear z" [-0.3..=-0.05, "m", 0.01];
        /// Carry lateral offset from hips.
        pub carry_x: f64 = -0.14, "carry x" [-0.4..=0.4, "m", 0.02];
        /// Carry vertical offset from hips.
        pub carry_y: f64 = -0.02, "carry y" [-0.3..=0.3, "m", 0.02];
        /// Carry forward offset from hips.
        pub carry_z: f64 = 0.42, "carry z" [0.2..=0.7, "m", 0.02];
        /// Carry pitch.
        pub carry_rx: f64 = 0.18, "carry pitch" [-0.5..=0.5, "rad", 0.02];
        /// Carry yaw.
        pub carry_ry: f64 = 0.22, "carry yaw" [-0.6..=0.6, "rad", 0.02];
        /// Carry roll.
        pub carry_rz: f64 = 0.08, "carry roll" [-0.5..=0.5, "rad", 0.02];
        /// Chainsaw wet mass.
        pub mass: f64 = 5.6, "chainsaw mass" [2.0..=10.0, "kg", 0.2];
    }
}

params! {
    /// Physical grip offsets and carry posture for winch hooks, ropes and reach clamp.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct HookRig {
        /// Left hand offset on rope collar behind hook.
        hook_left_x: f64 = 0.02, "hook left x" [-0.1..=0.1, "m", 0.01];
        /// Left hand offset back along rope.
        hook_left_z: f64 = -0.16, "hook left z" [-0.3..=0.0, "m", 0.01];
        /// Right hand offset on clevis body.
        hook_right_z: f64 = 0.02, "hook right z" [-0.1..=0.1, "m", 0.01];
        /// Hook throat tip forward offset.
        hook_tip_z: f64 = 0.14, "hook tip z" [0.05..=0.25, "m", 0.01];
        /// Hook carry lateral offset.
        hook_carry_x: f64 = -0.06, "hook carry x" [-0.3..=0.3, "m", 0.02];
        /// Hook carry vertical offset.
        hook_carry_y: f64 = -0.04, "hook carry y" [-0.3..=0.3, "m", 0.02];
        /// Hook carry forward offset.
        hook_carry_z: f64 = 0.46, "hook carry z" [0.2..=0.7, "m", 0.02];
        /// Forged hook mass.
        hook_mass: f64 = 1.8, "hook mass" [0.5..=5.0, "kg", 0.1];
        /// Rope front grip offset.
        rope_front_z: f64 = 0.14, "rope front z" [0.05..=0.3, "m", 0.01];
        /// Rope tip forward offset.
        rope_tip_z: f64 = 0.2, "rope tip z" [0.1..=0.4, "m", 0.02];
        /// Rope carry forward offset.
        rope_carry_z: f64 = 0.44, "rope carry z" [0.2..=0.7, "m", 0.02];
        /// Maximum yaw turning toward an anchored winch line.
        anchor_yaw: f64 = 0.9, "anchor yaw clamp" [0.2..=1.5, "rad", 0.05];
        /// Slight pullback when tensioned by a winch line.
        anchor_pull: f64 = 0.04, "anchor pullback" [0.0..=0.15, "m", 0.01];
        /// Minimum forward carry distance when pulled by a winch line.
        anchor_min_z: f64 = 0.32, "anchor min z" [0.15..=0.5, "m", 0.02];
        /// Extra arm reach allowance for clavicle protraction in clamp.
        reach_pad: f64 = 0.02, "reach allowance" [0.0..=0.1, "m", 0.005];
        /// Hand height above hips below which reach clamp expects trunk bow (matches `pose.rs`).
        low_start: f64 = 0.12, "clamp bow onset" [-0.2..=0.4, "m", 0.02];
        /// Pelvis drop onset depth for reach clamp (matches `pose.rs`).
        drop_onset: f64 = 0.15, "clamp drop onset" [0.0..=0.4, "m", 0.02];
        /// Pelvis drop gain per metre of low reach (matches `pose.rs`).
        drop_gain: f64 = 0.38, "clamp drop gain" [0.1..=0.8, "", 0.02];
        /// Maximum pelvis drop in reach clamp.
        drop_max: f64 = 0.24, "clamp drop max" [0.05..=0.4, "m", 0.02];
        /// Shoulder bow fraction for reach clamp.
        bow_share: f64 = 0.85, "clamp bow share" [0.3..=1.0, "", 0.05];
        /// Trunk bow gain per metre of low reach (matches `pose.rs`).
        bow_gain: f64 = 1.15, "clamp bow gain" [0.5..=2.0, "rad/m", 0.05];
        /// Maximum trunk bow in reach clamp.
        bow_max: f64 = 0.75, "clamp bow max" [0.2..=1.0, "rad", 0.05];
        /// Up-axis threshold for choosing cylinder orthogonal basis.
        up_limit: f64 = 0.9, "axis threshold" [0.5..=0.99, "", 0.05];
    }
}

params! {
    /// Material colour and roughness for one procedural tool part.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Paint {
        /// Linear red channel.
        r: f64 = 0.5, "red" [0.0..=1.0, "", 0.01];
        /// Linear green channel.
        g: f64 = 0.5, "green" [0.0..=1.0, "", 0.01];
        /// Linear blue channel.
        b: f64 = 0.5, "blue" [0.0..=1.0, "", 0.01];
        /// Surface roughness.
        rough: f64 = 0.5, "roughness" [0.0..=1.0, "", 0.05];
        /// Metalness factor.
        metal: f64 = 0.0, "metalness" [0.0..=1.0, "", 0.05];
    }
}

impl Paint {
    fn pack(self) -> ([f32; 3], f32, f32) {
        (
            [self.r as f32, self.g as f32, self.b as f32],
            self.rough as f32,
            self.metal as f32,
        )
    }
}

params! {
    /// Physical dimensions and finishes of the procedural chainsaw, winch hook and rope meshes.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct MeshDims {
        /// Chainsaw housing finish (safety orange).
        saw_orange: Paint = Paint { r: 0.76, g: 0.22, b: 0.03, rough: 0.42, metal: 0.0 }, "saw housing";
        /// Chainsaw polymer handle and guard finish.
        saw_dark: Paint = Paint { r: 0.06, g: 0.06, b: 0.07, rough: 0.65, metal: 0.0 }, "saw polymer";
        /// Chainsaw brushed steel guide bar finish.
        saw_steel: Paint = Paint { r: 0.58, g: 0.59, b: 0.61, rough: 0.32, metal: 0.95 }, "saw steel";
        /// Chainsaw cutting chain finish.
        saw_chain: Paint = Paint { r: 0.16, g: 0.16, b: 0.18, rough: 0.45, metal: 0.85 }, "saw chain";
        /// Forged hook steel finish.
        hook_steel: Paint = Paint { r: 0.22, g: 0.23, b: 0.25, rough: 0.42, metal: 0.92 }, "hook steel";
        /// Spring safety latch red paint.
        hook_latch: Paint = Paint { r: 0.72, g: 0.08, b: 0.05, rough: 0.40, metal: 0.20 }, "hook latch";
        /// Braided hemp/synthetic tow rope finish.
        rope_paint: Paint = Paint { r: 0.48, g: 0.39, b: 0.25, rough: 0.88, metal: 0.0 }, "rope finish";
        /// Chainsaw motor housing half-width.
        body_hx: f64 = 0.085, "body half width" [0.04..=0.15, "m", 0.005];
        /// Chainsaw motor housing half-height.
        body_hy: f64 = 0.08, "body half height" [0.04..=0.15, "m", 0.005];
        /// Chainsaw motor housing half-length.
        body_hz: f64 = 0.13, "body half length" [0.06..=0.22, "m", 0.005];
        /// Chainsaw shroud thickness.
        shroud_h: f64 = 0.025, "shroud half height" [0.01..=0.05, "m", 0.005];
        /// Chainsaw cover thickness.
        cover_t: f64 = 0.012, "cover thickness" [0.005..=0.03, "m", 0.002];
        /// Chainsaw rear grip bar half-length.
        rear_hl: f64 = 0.075, "rear grip half length" [0.04..=0.12, "m", 0.005];
        /// Chainsaw grip tube radius.
        tube_r: f64 = 0.013, "handle tube radius" [0.008..=0.025, "m", 0.001];
        /// Chainsaw wrap handle left rail x.
        wrap_l: f64 = 0.11, "wrap left x" [0.06..=0.16, "m", 0.005];
        /// Chainsaw wrap handle right rail x.
        wrap_r: f64 = -0.07, "wrap right x" [-0.14..=-0.03, "m", 0.005];
        /// Place the bar on the clutch side just inside the cover, leaving room for the throttle hand on a bank.
        bar_x: f64 = -0.075, "bar lateral offset" [-0.08..=0.0, "m", 0.005];
        /// Chainsaw guide bar centre z.
        bar_cz: f64 = 0.34, "bar centre z" [0.2..=0.5, "m", 0.01];
        /// Chainsaw guide bar half-length.
        bar_hl: f64 = 0.22, "bar half length" [0.12..=0.35, "m", 0.01];
        /// Chainsaw guide bar half-height.
        bar_hh: f64 = 0.038, "bar half height" [0.02..=0.06, "m", 0.002];
        /// Chainsaw guide bar half-thickness.
        bar_ht: f64 = 0.003, "bar half thickness" [0.002..=0.01, "m", 0.001];
        /// Chainsaw chain rail half-thickness.
        chain_ht: f64 = 0.0045, "chain half thickness" [0.003..=0.012, "m", 0.001];
        /// Hook clevis half-width.
        clevis_hx: f64 = 0.018, "clevis half width" [0.01..=0.04, "m", 0.002];
        /// Hook clevis half-height.
        clevis_hy: f64 = 0.024, "clevis half height" [0.01..=0.05, "m", 0.002];
        /// Hook clevis half-length.
        clevis_hz: f64 = 0.042, "clevis half length" [0.02..=0.08, "m", 0.002];
        /// Hook shank radius.
        hook_r: f64 = 0.011, "hook shank radius" [0.006..=0.025, "m", 0.001];
        /// Hook throat forward reach.
        hook_reach: f64 = 0.15, "hook reach" [0.08..=0.25, "m", 0.01];
        /// Hook belly depth.
        hook_drop: f64 = 0.085, "hook belly depth" [0.04..=0.14, "m", 0.005];
        /// Hook throat tip return height.
        hook_tip_y: f64 = -0.065, "hook tip y" [-0.12..=-0.02, "m", 0.005];
        /// Hook throat tip return z.
        hook_tip_z: f64 = 0.065, "hook tip z" [0.03..=0.12, "m", 0.005];
        /// Rope cylinder radius.
        rope_r: f64 = 0.011, "rope radius" [0.005..=0.025, "m", 0.001];
    }
}

impl SawRig {
    /// Centreline of the exposed guide bar, in the axes of the housing.
    pub fn bar(self) -> [Vec3; 2] {
        let m = MeshDims::default();
        [-1., 1.].map(|end| [m.bar_x, self.rear_y, m.bar_cz + end * m.bar_hl])
    }
    /// The rounded sprocket projects past the end of the straight rails.
    pub fn nose(self) -> f64 {
        self.bar()[1][2] + MeshDims::default().bar_hh
    }
    /// Distance from the centreline to the tips of the teeth.
    pub fn edge(self) -> f64 {
        let m = MeshDims::default();
        m.bar_hh + m.chain_ht
    }
}

/// Which built-in tool shape this is. Custom tools use [`ToolKind::Custom`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    Shovel,
    Chainsaw,
    FellingLever,
    Hook,
    Rope,
    Custom(u32),
}

/// How the tool moves while the player activates it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionStyle {
    /// Four-phase dig cycle: wind-up, thrust and bite, scoop, toss.
    Dig,
    /// Two-handed placement on a cut, with either a saw or a lever.
    Saw,
    /// Carried taut in both hands toward an anchor or load.
    Carry,
}

/// Where one hand grips a tool, in the tool's own axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandleGrip {
    /// Centre of the palm on the handle, m.
    pub at: Vec3,
    /// Direction the palm pushes into the handle (unit vector).
    pub palm: Vec3,
    /// Direction the thumb points along the handle (unit vector).
    pub thumb: Vec3,
    /// 0 for flat palm, 1 for a closed fist around a handle.
    pub curl: f64,
}

/// Everything a person needs to hold and swing a tool.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolSpec {
    pub kind: ToolKind,
    pub style: ActionStyle,
    /// Left and right hand grips in tool-local axes.
    pub grips: [Option<HandleGrip>; 2],
    /// Working point in tool-local axes (shovel cutting edge, saw bar, hook throat).
    pub tip: Vec3,
    /// Rest/carry pose relative to the hips in the person's yaw frame (+Z ahead, +X left, +Y up).
    pub carry_at: Vec3,
    /// Euler [pitch_x, yaw_y, roll_z] in the person's yaw frame for carry pose.
    pub carry_euler: Vec3,
    /// Mass in kg, for body effort and feel.
    pub mass: f64,
}

impl ToolSpec {
    fn hands(self, pose: Placed) -> [Option<Touch>; 2] {
        let mut hands = [None; 2];
        for (i, grip) in self.grips.iter().enumerate() {
            if let Some(g) = grip {
                let hand_at = add(pose.at, rotate(pose.turn, g.at));
                let palm = unit_or(rotate(pose.turn, g.palm), Z);
                let thumb = unit_or(rotate(pose.turn, g.thumb), Y);
                let along = if i == 0 {
                    unit_or(cross(thumb, palm), Y)
                } else {
                    unit_or(cross(palm, thumb), Y)
                };
                hands[i] = Some(Touch {
                    at: hand_at,
                    palm,
                    along,
                    curl: g.curl,
                });
            }
        }
        hands
    }

    /// Compare the two actual hands with the current moving handles, even
    /// before the next step of the arm solver picks up the new targets.
    pub fn grip_gap(&self, who: &Person, target: Placed) -> f64 {
        who.shown().handle_gap(self.hands(target))
    }

    /// While changing level, the housing can move only as far as the
    /// shorter reach of the two arms. In the frame of the housing, each
    /// shoulder bounds a ball of feasible translations of the whole saw.
    fn hold(&self, who: &Person, pose: Placed, guiding: bool) -> Vec3 {
        use crate::skeleton::{Joint, PERSON};
        let body = who.shown().pose();
        let [u, f, h] = [Joint::UpperArmL, Joint::ForearmL, Joint::HandL]
            .map(|j| PERSON.fitted(j as usize, who.stature.scale()));
        // While walking or straightening up, leave room for the shoulders
        // to swing on the next step before the saw is placed again.
        let reach = (norm(sub(f, u)) + norm(sub(h, f))) * if guiding { 0.98 } else { 0.80 };
        let handles = self.hands(Placed {
            at: [0.; 3],
            ..pose
        });
        let shoulders = [Joint::UpperArmL, Joint::UpperArmR];
        let mut at = pose.at;
        for _ in 0..3 {
            for (handle, joint) in handles.into_iter().zip(shoulders) {
                let Some(t) = handle else {
                    continue;
                };
                let centre = sub(body.joints[joint as usize].at, t.wrist(who.reach, t.along));
                let out = sub(at, centre);
                let span = norm(out);
                if span > reach {
                    at = add(centre, scale(out, reach / span));
                }
            }
        }
        at
    }

    /// Squat and bow until *both* wrists are within reach. The shoulders
    /// travel on arcs about the hips. At each angle the horizontal distance
    /// leaves a known length for the vertical reach of each arm.
    pub fn stoop(&self, who: &Person, target: Placed, floor: f64, tuning: &ToolTuning) -> [f64; 2] {
        use crate::{
            person::STAND,
            pose::shoulders,
            skeleton::{Joint, PERSON},
        };
        let size = who.stature.scale();
        let relative = who.shown().place.local[1] - floor - STAND;
        let wrists = self.hands(target).map(|touch| {
            touch.map(|touch| {
                let mut at = touch.wrist(who.reach, touch.along);
                at[1] += relative;
                at
            })
        });
        let [upper, lower, hand] = [Joint::UpperArmL, Joint::ForearmL, Joint::HandL]
            .map(|j| PERSON.fitted(j as usize, size));
        // Leave the elbow slightly bent, reserving clavicle extension for
        // changes of level as the soles settle into the ground.
        let arm = tuning.stoop_reach * (norm(sub(upper, lower)) + norm(sub(lower, hand)));
        let mut best = (f64::INFINITY, [0.; 2]);
        const ANGLES: u32 = 56;
        let step = (tuning.stoop_max - tuning.stoop_min) / f64::from(ANGLES);
        for i in 0..=ANGLES {
            let bow = tuning.stoop_min + step * f64::from(i);
            let shoulder = shoulders(who.yaw(), bow, size);
            let gap: [Vec3; 2] =
                std::array::from_fn(|i| wrists[i].map_or([0.; 3], |wrist| sub(shoulder[i], wrist)));
            let down = gap
                .map(|[x, y, z]| y - (arm * arm - x * x - z * z).max(0.).sqrt())
                .into_iter()
                .fold(tuning.stoop_drop, f64::max)
                .min(STAND - who.habit.squat);
            let short = gap
                .map(|[x, y, z]| norm([x, y - down, z]) - arm)
                .into_iter()
                .fold(0., f64::max);
            // Prefer a straight back to deep knee flexion with the same reach.
            let cost = 100. * short + down.powi(2) + tuning.stoop_weight * bow.powi(2);
            if cost < best.0 {
                best = (cost, [down, bow]);
            }
        }
        best.1
    }

    /// Long-handled garden/trenching shovel matching `person.glb`'s `"shovel"` mesh:
    /// cutting edge at `[0, 0, 0]`, shaft up `+Y` to `1.20 m`, dish facing `+Z`.
    /// Wear marks on the shaft sit at `y = 0.62 m` (front) and `y = 1.02 m` (rear).
    pub fn shovel() -> Self {
        let r = ShovelRig::default();
        Self {
            kind: ToolKind::Shovel,
            style: ActionStyle::Dig,
            grips: [
                Some(HandleGrip {
                    at: [0., r.front_grip, 0.],
                    palm: [0., 0., -1.],
                    thumb: [0., 1., 0.],
                    curl: 1.,
                }),
                Some(HandleGrip {
                    at: [0., r.rear_grip, 0.],
                    palm: [0., 0., 1.],
                    thumb: [0., 1., 0.],
                    curl: 1.,
                }),
            ],
            tip: [0., 0., 0.],
            carry_at: [r.carry_x, r.carry_y, r.carry_z],
            carry_euler: [r.carry_rx, r.carry_ry, r.carry_rz],
            mass: r.mass,
        }
    }

    /// Petrol forestry chainsaw using default geometry.
    pub fn chainsaw() -> Self {
        Self::chainsaw_with(SawRig::default())
    }

    /// Petrol forestry chainsaw built from live [`SawRig`] parameters.
    pub fn chainsaw_with(r: SawRig) -> Self {
        Self {
            kind: ToolKind::Chainsaw,
            style: ActionStyle::Saw,
            grips: [
                Some(HandleGrip {
                    at: [r.front_x, r.front_y, r.front_z],
                    palm: [0., -1., 0.],
                    thumb: [-1., 0., 0.],
                    curl: 1.,
                }),
                Some(HandleGrip {
                    at: [0., r.rear_y, r.rear_z],
                    palm: [0., -1., 0.],
                    thumb: [0., 0., 1.],
                    curl: 1.,
                }),
            ],
            tip: r.bar()[1],
            carry_at: [r.carry_x, r.carry_y, r.carry_z],
            carry_euler: [r.carry_rx, r.carry_ry, r.carry_rz],
            mass: r.mass,
        }
    }

    /// Cross handle of a felling lever or a mechanical wedge.
    pub fn felling_lever() -> Self {
        Self {
            kind: ToolKind::FellingLever,
            style: ActionStyle::Saw,
            grips: [1., -1.].map(|side| {
                Some(HandleGrip {
                    at: [side * 0.10, 0.12, -0.12],
                    palm: [0., -1., 0.],
                    thumb: [-side, 0., 0.],
                    curl: 1.,
                })
            }),
            tip: [0., 0., 0.26],
            carry_at: [-0.12, -0.1, 0.42],
            carry_euler: [0.; 3],
            mass: 3.2,
        }
    }

    /// Forged steel winch clevis hook with rope attached behind it.
    pub fn hook() -> Self {
        let r = HookRig::default();
        Self {
            kind: ToolKind::Hook,
            style: ActionStyle::Carry,
            grips: [
                Some(HandleGrip {
                    at: [r.hook_left_x, -0.01, r.hook_left_z],
                    palm: [-1., 0., 0.],
                    thumb: [0., 0., 1.],
                    curl: 1.,
                }),
                Some(HandleGrip {
                    at: [-0.01, 0., r.hook_right_z],
                    palm: [1., 0., 0.],
                    thumb: [0., 0., 1.],
                    curl: 1.,
                }),
            ],
            tip: [0., 0., r.hook_tip_z],
            carry_at: [r.hook_carry_x, r.hook_carry_y, r.hook_carry_z],
            carry_euler: [0.1, 0., 0.],
            mass: r.hook_mass,
        }
    }

    /// Heavy braided rope held with both hands.
    pub fn rope() -> Self {
        let r = HookRig::default();
        Self {
            kind: ToolKind::Rope,
            style: ActionStyle::Carry,
            grips: [
                Some(HandleGrip {
                    at: [0., 0., r.rope_front_z],
                    palm: [-1., 0., 0.],
                    thumb: [0., 0., 1.],
                    curl: 1.,
                }),
                Some(HandleGrip {
                    at: [0., 0., -0.1],
                    palm: [1., 0., 0.],
                    thumb: [0., 0., 1.],
                    curl: 1.,
                }),
            ],
            tip: [0., 0., r.rope_tip_z],
            carry_at: [0., r.hook_carry_y, r.rope_carry_z],
            carry_euler: [0., 0., 0.],
            mass: 1.,
        }
    }
}

/// Where the working end of the tool is now, and whether it bites this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bite {
    /// World location of the blade, saw bar, or hook throat.
    pub at: Location,
    /// True during the active cutting/digging portion of the stroke.
    pub active: bool,
    /// Rate-independent active bite duration (s) integrated across this tick.
    pub bite_dt: f64,
    /// True once hands have closed enough to show the tool without floating.
    pub visible: bool,
    /// True on the single tick a discrete shovel stroke completes.
    pub finished: bool,
    /// World pose of the tool relative to the person's hips.
    pub pose: Placed,
    /// Progress along the current stroke, 0 to 1.
    pub phase: f64,
    /// World endpoints `[base, tip]` of the chainsaw guide bar when held.
    pub bar: Option<[Location; 2]>,
}

/// Holds and swings one tool in a person's hands.
#[derive(Clone, Debug, Default)]
pub struct Wield {
    pub tuning: ToolTuning,
    pub saw_rig: SawRig,
    spec: Option<ToolSpec>,
    /// Current stroke progress, 0 to 1, while active or finishing a stroke.
    phase: f64,
    /// Whether a stroke is currently running.
    swinging: bool,
    /// Smoothly blends from 0 (stowed) to 1 (in hands).
    drawn: f64,
    /// Whether the equipped tool is visibly being lowered and put away.
    stowing: bool,
    /// Current smoothed tool pose in person-local yaw frame (relative to hips).
    at: Vec3,
    rot: Quat,
    /// World target for the current stroke.
    target: Option<Location>,
    /// Optional world anchor (for rope/winch line back to a vehicle).
    anchor: Option<Location>,
    /// Running clock for sway in the carry pose.
    clock: f64,
    /// Ensures a discrete cut triggers once per stroke.
    cut_done: bool,
}

impl Wield {
    pub fn equip(&mut self, spec: Option<ToolSpec>) {
        if spec.is_some() {
            self.stowing = false;
        }
        if self.spec.map(|s| s.kind) != spec.map(|s| s.kind) {
            self.spec = spec;
            self.phase = 0.;
            self.swinging = false;
            self.cut_done = false;
            self.drawn = 0.;
            self.stowing = false;
            if let Some(s) = spec {
                self.at = s.carry_at;
                self.rot = euler(s.carry_euler);
            }
        }
    }

    /// Begin visibly lowering and stowing the current tool before emptying the hands.
    pub fn stow(&mut self) {
        if self.spec.is_some() {
            self.stowing = true;
            self.swinging = false;
            self.phase = 0.;
            self.cut_done = true;
        }
    }

    pub fn is_stowing(&self) -> bool {
        self.stowing && self.spec.is_some()
    }

    pub fn kind(&self) -> Option<ToolKind> {
        self.spec.map(|s| s.kind)
    }

    pub fn set_anchor(&mut self, anchor: Option<Location>) {
        self.anchor = anchor;
    }

    pub fn anchor(&self) -> Option<Location> {
        self.anchor
    }

    pub fn target(&self) -> Option<Location> {
        self.target
    }

    pub fn clear(&mut self) {
        self.spec = None;
        self.phase = 0.;
        self.swinging = false;
        self.drawn = 0.;
        self.stowing = false;
        self.target = None;
        self.anchor = None;
        self.cut_done = false;
    }

    /// Start a single shovel stroke toward `target`.
    pub fn trigger(&mut self, target: Location) {
        self.target = Some(target);
        if !self.swinging && self.spec.is_some_and(|s| s.style == ActionStyle::Dig) {
            self.swinging = true;
            self.phase = 0.;
            self.cut_done = false;
        }
    }

    /// End the active tool stroke cleanly so linger returns to carry pose without replaying a swing.
    pub fn stop_stroke(&mut self) {
        self.swinging = false;
        self.phase = 0.;
        self.cut_done = true;
    }

    /// Advance the tool by `dt`, locking `person.hands` and `person.shovel` to it.
    /// `target` is where the player aims in the world; `active` means the action button is held.
    pub fn step(
        &mut self,
        person: &mut Person,
        target: Option<Location>,
        active: bool,
        dt: f64,
    ) -> Option<Bite> {
        self.position(person, target, active, None, dt)
    }

    /// Place the chain on a plane set by the wood. The target is relative to
    /// the hips as drawn. The caller checks the bar and both hands before feed.
    pub fn guide(&mut self, person: &mut Person, goal: Placed, dt: f64) -> Option<Bite> {
        self.position(person, None, false, Some(goal), dt)
    }

    fn position(
        &mut self,
        person: &mut Person,
        target: Option<Location>,
        active: bool,
        guide: Option<Placed>,
        dt: f64,
    ) -> Option<Bite> {
        let Some(spec) = self.spec else {
            person.shovel = None;
            return None;
        };
        let spec = if spec.kind == ToolKind::Chainsaw {
            ToolSpec::chainsaw_with(self.saw_rig)
        } else {
            spec
        };
        if person.lies() || person.swims() {
            person.shovel = None;
            self.swinging = false;
            self.phase = 0.;
            return None;
        }
        self.clock += dt;
        if self.stowing {
            self.drawn = (self.drawn - dt / self.tuning.draw_time.max(0.01)).max(0.);
            if self.drawn <= 0. {
                self.clear();
                person.hands = [None; 2];
                person.shovel = None;
                return None;
            }
        } else {
            self.drawn = (self.drawn + dt / self.tuning.draw_time.max(0.01)).min(1.);
        }
        if target.is_some() {
            self.target = target;
        }

        let cycle = self.tuning.shovel_cycle.max(self.tuning.min_cycle);
        if active && !self.swinging && spec.style == ActionStyle::Dig {
            self.swinging = true;
            self.phase = 0.;
            self.cut_done = false;
        }

        let mut finished = false;
        let phase_before = self.phase;
        let mut bite_dt = 0.;
        if self.swinging {
            let phase_end = self.phase + dt / cycle;
            if spec.style == ActionStyle::Dig {
                let r = ShovelRig::default();
                let lo = r.p_wind + (r.p_entry - r.p_wind) * r.bite_start;
                let hi = r.p_scoop;
                let overlap = |a: f64, b: f64| (b.min(hi) - a.max(lo)).max(0.);
                let span = if phase_end >= 1. {
                    let first = overlap(phase_before, 1.);
                    let wrapped = if active {
                        overlap(0., (phase_end - 1.).min(1.))
                    } else {
                        0.
                    };
                    first + wrapped
                } else {
                    overlap(phase_before, phase_end)
                };
                bite_dt = span * cycle;
            }
            self.phase = phase_end;
            if self.phase >= 1. {
                if active && spec.style == ActionStyle::Dig {
                    self.phase %= 1.;
                    self.cut_done = false;
                } else {
                    self.phase = 0.;
                    self.swinging = false;
                    if !self.cut_done {
                        finished = true;
                        self.cut_done = true;
                    }
                }
            }
        }

        let hips = if spec.style == ActionStyle::Saw {
            person.shown().place
        } else {
            person.hips()
        };
        let yaw_q = turn(Y, person.yaw());
        let inv_yaw = turn(Y, -person.yaw());

        let (goal_at, goal_rot, biting) = if self.stowing {
            let s = 1. - self.drawn;
            let at = [
                spec.carry_at[0],
                spec.carry_at[1] - self.tuning.stow_drop * s,
                spec.carry_at[2] - self.tuning.stow_back * s,
            ];
            let rot = normalized(compose(
                euler(spec.carry_euler),
                turn(X, self.tuning.stow_pitch * s),
            ));
            (at, rot, false)
        } else {
            match spec.style {
                ActionStyle::Dig => self.shovel_pose(spec, hips, inv_yaw),
                ActionStyle::Saw => match guide {
                    None => (spec.carry_at, euler(spec.carry_euler), false),
                    Some(p) => (rotate(inv_yaw, p.at), compose(inv_yaw, p.turn), true),
                },
                ActionStyle::Carry => self.carry_pose(spec, hips, inv_yaw),
            }
        };

        if guide.is_some() {
            // Limit translation and rotation by the distance a hand can
            // travel. A feeding chain tracks slow motion without phase lag.
            let travel = self.tuning.saw_speed * dt;
            let span = norm(sub(goal_at, self.at));
            let cosine = self
                .rot
                .iter()
                .zip(goal_rot)
                .map(|(a, b)| a * b)
                .sum::<f64>()
                .abs();
            let angle = 2. * cosine.min(1.).acos();
            let far = spec
                .grips
                .into_iter()
                .flatten()
                .map(|g| norm(g.at))
                .fold(0., f64::max);
            let alpha = (travel / (span + angle * far).max(1e-9)).min(1.);
            self.at = lerp3(self.at, goal_at, alpha);
            self.rot = slerp(self.rot, goal_rot, alpha);
        } else {
            let goal_at = clamp_to_reach(spec, goal_at, goal_rot);
            let alpha = 1. - (-dt / self.tuning.pose_tau.max(0.001)).exp();
            self.at = lerp3(self.at, goal_at, alpha);
            self.rot = slerp(self.rot, goal_rot, alpha);
        }

        let mut world_at = rotate(yaw_q, self.at);
        let world_rot = normalized(compose(yaw_q, self.rot));
        if spec.style == ActionStyle::Saw {
            world_at = spec.hold(
                person,
                Placed {
                    at: world_at,
                    turn: world_rot,
                },
                guide.is_some() || self.stowing,
            );
            self.at = rotate(inv_yaw, world_at);
        }
        let pose = Placed {
            at: world_at,
            turn: world_rot,
        };

        person.hands = spec.hands(pose);
        let visible = if spec.style == ActionStyle::Saw
            && person.grasps.iter().any(|(share, _)| *share < 1.)
        {
            false
        } else if self.stowing {
            self.drawn > 0.
        } else {
            self.drawn >= 0.5
        };
        person.shovel = (spec.kind == ToolKind::Shovel && visible).then_some(pose);

        let tip_world = hips.translated(add(world_at, rotate(world_rot, spec.tip)));
        let bar = (spec.kind == ToolKind::Chainsaw && visible).then(|| {
            self.saw_rig
                .bar()
                .map(|p| hips.translated(add(world_at, rotate(world_rot, p))))
        });
        Some(Bite {
            at: tip_world,
            active: biting || bite_dt > 0.,
            bite_dt,
            visible,
            finished,
            pose,
            phase: self.phase,
            bar,
        })
    }

    fn shovel_pose(&self, spec: ToolSpec, hips: Location, inv_yaw: Quat) -> (Vec3, Quat, bool) {
        let r = ShovelRig::default();
        if !self.swinging {
            let sway = r.sway * (self.clock * 2.).sin();
            let at = [spec.carry_at[0], spec.carry_at[1] + sway, spec.carry_at[2]];
            return (at, euler(spec.carry_euler), false);
        }

        let local_target = self
            .target
            .map(|t| rotate(inv_yaw, t.relative_to(hips)))
            .unwrap_or([r.fallback_x, r.fallback_y, r.fallback_z]);
        let horiz = local_target[0].hypot(local_target[2]).max(1e-4);
        let max_r = self.tuning.shovel_reach;
        let clamp_s = if horiz > max_r { max_r / horiz } else { 1. };
        let tx = (local_target[0] * clamp_s).clamp(-r.side_max, r.side_max);
        let tz = (local_target[2] * clamp_s).clamp(r.near_z.min(max_r), max_r);
        let ty = local_target[1].clamp(r.low_y, -0.5);

        let p = self.phase;
        let dip = self.tuning.shovel_dip;
        let swing = self.tuning.body_swing / ToolTuning::default().body_swing.max(0.01);

        let wind_at = [
            tx + r.wind_x,
            ty + r.wind_y,
            (tz + r.wind_z).max(0.5_f64.min(max_r)),
        ];
        let wind_rot = euler([r.wind_rx, r.wind_ry * swing, r.wind_rz]);

        let entry_at = [
            tx,
            ty - 0.5 * dip,
            (tz + r.entry_z).max(r.entry_min_z.min(max_r)),
        ];
        let entry_rot = euler([r.entry_rx, r.entry_ry * swing, r.entry_rz]);

        let scoop_at = [tx, ty - dip, (tz + r.scoop_z).min(max_r)];
        let scoop_rot = euler([-0.5, r.scoop_ry * swing, r.scoop_rz]);

        let lift_at = [
            tx + r.lift_x,
            ty + r.lift_y,
            (tz + r.lift_z).max(r.lift_min_z.min(max_r)),
        ];
        let lift_rot = euler([r.lift_rx, r.lift_ry * swing, r.lift_rz]);

        let toss_at = [
            tx + r.toss_x,
            ty + r.toss_y,
            (tz + r.toss_z).max(r.toss_min_z.min(max_r)),
        ];
        let toss_rot = euler([r.toss_rx, r.toss_ry * swing, r.toss_rz]);

        if p < r.p_wind {
            let s = smooth(p / r.p_wind);
            (
                lerp3(spec.carry_at, wind_at, s),
                slerp(euler(spec.carry_euler), wind_rot, s),
                false,
            )
        } else if p < r.p_entry {
            let s = smooth((p - r.p_wind) / (r.p_entry - r.p_wind));
            (
                lerp3(wind_at, entry_at, s),
                slerp(wind_rot, entry_rot, s),
                s > r.bite_start,
            )
        } else if p < r.p_scoop {
            let s = smooth((p - r.p_entry) / (r.p_scoop - r.p_entry));
            (
                lerp3(entry_at, scoop_at, s),
                slerp(entry_rot, scoop_rot, s),
                true,
            )
        } else if p < r.p_lift {
            let s = smooth((p - r.p_scoop) / (r.p_lift - r.p_scoop));
            (
                lerp3(scoop_at, lift_at, s),
                slerp(scoop_rot, lift_rot, s),
                false,
            )
        } else {
            let s = smooth((p - r.p_lift) / (1. - r.p_lift));
            let mid_at = lerp3(lift_at, toss_at, (2. * s).min(1.));
            let mid_rot = slerp(lift_rot, toss_rot, (2. * s).min(1.));
            if s < 0.5 {
                (mid_at, mid_rot, false)
            } else {
                let back = (s - 0.5) * 2.;
                (
                    lerp3(toss_at, wind_at, back),
                    slerp(toss_rot, wind_rot, back),
                    false,
                )
            }
        }
    }

    fn carry_pose(&self, spec: ToolSpec, hips: Location, inv_yaw: Quat) -> (Vec3, Quat, bool) {
        let r = HookRig::default();
        let mut at = spec.carry_at;
        let mut rot = euler(spec.carry_euler);
        if let Some(anchor) = self.anchor {
            let anchor_local = rotate(inv_yaw, anchor.relative_to(hips));
            let from_anchor = sub(at, anchor_local);
            let flat = [from_anchor[0], 0., from_anchor[2]];
            if norm(flat) > 0.1 {
                let yaw = flat[0].atan2(flat[2]);
                rot = compose(turn(Y, yaw.clamp(-r.anchor_yaw, r.anchor_yaw)), rot);
                at[2] = (at[2] - r.anchor_pull).max(r.anchor_min_z);
            }
        }
        (at, rot, false)
    }
}

fn clamp_to_reach(spec: ToolSpec, mut at: Vec3, rot: Quat) -> Vec3 {
    use crate::skeleton::{Joint, PERSON};
    let r = HookRig::default();
    let h = &PERSON.heads;
    let arm_len = norm(sub(
        h[Joint::ForearmL as usize],
        h[Joint::UpperArmL as usize],
    )) + norm(sub(h[Joint::HandL as usize], h[Joint::ForearmL as usize]));
    let max_reach = arm_len + r.reach_pad;
    let lowest = spec
        .grips
        .iter()
        .flatten()
        .map(|g| add(at, rotate(rot, g.at))[1])
        .fold(0.0f64, f64::min);
    let low = (r.low_start - lowest).max(0.);
    let drop = (r.drop_gain * (low - r.drop_onset).max(0.)).min(r.drop_max);
    let bow = r.bow_share * (r.bow_gain * low).min(r.bow_max);
    let spine_h = h[Joint::UpperArmL as usize][1] - h[Joint::ThighL as usize][1];
    let sh_y = spine_h * bow.cos() - drop;
    let sh_z = spine_h * bow.sin();
    let sh_x = h[Joint::UpperArmL as usize][0].abs();

    for _ in 0..4 {
        for (i, grip) in spec.grips.iter().enumerate() {
            let Some(g) = grip else { continue };
            let shoulder = [if i == 0 { sh_x } else { -sh_x }, sh_y, sh_z];
            let hand = add(at, rotate(rot, g.at));
            let delta = sub(hand, shoulder);
            let dist = norm(delta);
            if dist > max_reach {
                let pull = scale(delta, (dist - max_reach) / dist);
                at = sub(at, pull);
            }
        }
    }
    at
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (1. + 2. * (1. - t))
}

fn lerp3(a: Vec3, b: Vec3, s: f64) -> Vec3 {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * s)
}

fn euler([rx, ry, rz]: Vec3) -> Quat {
    compose(turn(Y, ry), compose(turn(X, rx), turn(Z, rz)))
}

fn slerp(a: Quat, b: Quat, s: f64) -> Quat {
    let sign = if a.iter().zip(b).map(|(p, q)| p * q).sum::<f64>() < 0. {
        -1.
    } else {
        1.
    };
    let out = std::array::from_fn(|k| a[k] + (sign * b[k] - a[k]) * s);
    normalized(out)
}

/// Vertex of a procedural held-tool mesh (renderer-agnostic).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub at: [f32; 3],
    pub normal: [f32; 3],
    pub colour: [f32; 3],
    pub rough: f32,
    pub metal: f32,
}

/// Coloured triangle mesh for a held tool.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolMesh {
    pub corners: Vec<Corner>,
    pub indices: Vec<u32>,
}

/// Built-in procedural tool meshes in fixed order:
/// `0`: chainsaw, `1`: winch hook, `2`: unit rope along `+Z`, `3`: lever,
/// `4`: wedge.
pub fn shapes() -> Vec<ToolMesh> {
    vec![
        chainsaw_mesh(),
        hook_mesh(),
        rope_mesh(),
        lever_mesh(),
        wedge_mesh(),
    ]
}

impl ToolMesh {
    fn push_box(&mut self, mid: [f32; 3], half: [f32; 3], paint: ([f32; 3], f32, f32)) {
        let (colour, rough, metal) = paint;
        for axis in 0..3 {
            for side in [-1f32, 1.] {
                let mut normal = [0f32; 3];
                normal[axis] = side;
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let first = self.corners.len() as u32;
                for (a, b) in [(-1f32, -1f32), (side, -side), (1., 1.), (-side, side)] {
                    let mut c = normal;
                    (c[u], c[v]) = (a, b);
                    self.corners.push(Corner {
                        at: [
                            mid[0] + c[0] * half[0],
                            mid[1] + c[1] * half[1],
                            mid[2] + c[2] * half[2],
                        ],
                        normal,
                        colour,
                        rough,
                        metal,
                    });
                }
                self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
            }
        }
    }

    fn push_cylinder(
        &mut self,
        [a, b]: [[f32; 3]; 2],
        radius: f32,
        sides: usize,
        (colour, rough, metal): ([f32; 3], f32, f32),
    ) {
        let dir = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        if len < 1e-6 {
            return;
        }
        let ax = [dir[0] / len, dir[1] / len, dir[2] / len];
        let limit = HookRig::default().up_limit as f32;
        let ref_v = if ax[1].abs() < limit {
            [0f32, 1., 0.]
        } else {
            [1f32, 0., 0.]
        };
        let u = norm32(cross32(ax, ref_v));
        let v = cross32(ax, u);
        let base = self.corners.len() as u32;
        for k in 0..=sides {
            let ang = (k as f64 / sides as f64) * TAU;
            let (s, c) = (ang.sin() as f32, ang.cos() as f32);
            let n = [
                u[0] * c + v[0] * s,
                u[1] * c + v[1] * s,
                u[2] * c + v[2] * s,
            ];
            for p in [a, b] {
                self.corners.push(Corner {
                    at: [
                        p[0] + n[0] * radius,
                        p[1] + n[1] * radius,
                        p[2] + n[2] * radius,
                    ],
                    normal: n,
                    colour,
                    rough,
                    metal,
                });
            }
        }
        for k in 0..sides as u32 {
            let i = base + 2 * k;
            self.indices.extend([i, i + 1, i + 3, i, i + 3, i + 2]);
        }
    }
}

fn cross32(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm32(a: [f32; 3]) -> [f32; 3] {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-6);
    [a[0] / l, a[1] / l, a[2] / l]
}

fn lever_mesh() -> ToolMesh {
    let mut m = ToolMesh::default();
    let d = MeshDims::default();
    let orange = d.saw_orange.pack();
    let steel = d.saw_steel.pack();
    m.push_box([0., 0., 0.23], [0.027, 0.0035, 0.03], steel);
    m.push_cylinder([[0., 0., 0.20], [0., 0.12, -0.12]], 0.015, 10, orange);
    m.push_cylinder(
        [[-0.16, 0.12, -0.12], [0.16, 0.12, -0.12]],
        0.014,
        12,
        steel,
    );
    for side in [-1., 1.] {
        m.push_cylinder(
            [[side * 0.045, 0.12, -0.12], [side * 0.16, 0.12, -0.12]],
            0.017,
            12,
            d.saw_dark.pack(),
        );
    }
    m
}

fn wedge_mesh() -> ToolMesh {
    let mut m = ToolMesh::default();
    let paint = MeshDims::default().saw_orange.pack();
    // Narrow leading lip in the kerf and a taller striking end.
    m.push_box([0., 0., 0.], [0.032, 0.004, 0.085], paint);
    for corner in &mut m.corners {
        let depth = (0.085 - corner.at[2]) / 0.17;
        if corner.at[1] > 0. {
            corner.at[1] += 0.023 * depth;
        }
        if corner.normal[1] > 0. {
            corner.normal = norm32([0., 1., 0.023 / 0.17]);
        }
    }
    m
}

fn chainsaw_mesh() -> ToolMesh {
    let mut m = ToolMesh::default();
    let d = MeshDims::default();
    let r = SawRig::default();
    let orange = d.saw_orange.pack();
    let dark = d.saw_dark.pack();
    let steel = d.saw_steel.pack();
    let chain = d.saw_chain.pack();

    let (hx, hy, hz) = (d.body_hx as f32, d.body_hy as f32, d.body_hz as f32);
    let cy = r.rear_y as f32;
    let shroud = d.shroud_h as f32;
    let cov = d.cover_t as f32;
    let rear_z = r.rear_z as f32;
    let rear_hl = d.rear_hl as f32;
    let tube = d.tube_r as f32;
    let wrap_y = r.front_y as f32;
    let wrap_z = r.front_z as f32;
    let wl = d.wrap_l as f32;
    let wr = d.wrap_r as f32;
    let bx = d.bar_x as f32;
    let bcz = d.bar_cz as f32;
    let bhl = d.bar_hl as f32;
    let bhh = d.bar_hh as f32;
    let bht = d.bar_ht as f32;
    let cht = d.chain_ht as f32;

    // Motor housing, top shroud and side covers.
    m.push_box([0., cy, -0.01], [hx, hy, hz], orange);
    m.push_box(
        [0., cy + hy, -0.01],
        [hx - cov, shroud, hz - shroud],
        orange,
    );
    m.push_box([hx, cy, -0.01], [cov, hy - shroud, hz - shroud], dark);
    m.push_box([-hx, cy, 0.01], [cov, hy - shroud, hz - shroud], dark);
    // Rear throttle handle anchored directly on ToolSpec::chainsaw right grip.
    m.push_box([0., cy, rear_z], [tube, tube, rear_hl], dark);
    m.push_box([0., cy - hy, rear_z], [tube, tube, rear_hl], dark);
    m.push_box(
        [0., cy - 0.5 * hy, rear_z - rear_hl],
        [tube, 0.5 * hy, tube],
        dark,
    );
    // Front wrap-around bale handle anchored directly on ToolSpec::chainsaw left grip.
    m.push_cylinder([[wl, 0.01, wrap_z], [wl, wrap_y, wrap_z]], tube, 10, dark);
    m.push_cylinder([[wl, wrap_y, wrap_z], [wr, wrap_y, wrap_z]], tube, 10, dark);
    m.push_cylinder([[wr, wrap_y, wrap_z], [wr, cy, wrap_z]], tube, 10, dark);
    // Hand guard / chain brake paddle.
    m.push_box([0., wrap_y, hz], [hx - cov, shroud, cov], dark);
    // Brushed steel guide bar, nose sprocket and chain rails extending along +Z.
    m.push_box([bx, cy, bcz], [bht, bhh, bhl], steel);
    m.push_cylinder(
        [[bx - bht, cy, bcz + bhl], [bx + bht, cy, bcz + bhl]],
        bhh,
        12,
        steel,
    );
    m.push_box([bx, cy + bhh, bcz], [cht, cht, bhl], chain);
    m.push_box([bx, cy - bhh, bcz], [cht, cht, bhl], chain);
    m
}

fn hook_mesh() -> ToolMesh {
    let mut m = ToolMesh::default();
    let d = MeshDims::default();
    let forged = d.hook_steel.pack();
    let latch = d.hook_latch.pack();
    let rope = d.rope_paint.pack();

    let thimble = ToolTuning::default().rope_thimble as f32;
    let hr = d.hook_r as f32;
    let reach = d.hook_reach as f32;
    let drop = d.hook_drop as f32;
    let ty = d.hook_tip_y as f32;
    let tz = d.hook_tip_z as f32;
    let clevis = [d.clevis_hx as f32, d.clevis_hy as f32, d.clevis_hz as f32];

    m.push_cylinder([[0., 0., -thimble], [0., 0., -clevis[2]]], hr, 10, rope);
    m.push_box([0., 0., 0.01], clevis, forged);
    let segs = [
        ([0., 0., clevis[2]], [0., 0., reach - clevis[2]]),
        ([0., 0., reach - clevis[2]], [0., -0.5 * drop, reach]),
        ([0., -0.5 * drop, reach], [0., -drop, reach - clevis[1]]),
        ([0., -drop, reach - clevis[1]], [0., ty, tz]),
    ];
    for (a, b) in segs {
        m.push_cylinder([a, b], hr, 10, forged);
    }
    m.push_box([0., 0.5 * ty, tz], [0.5 * hr, -0.5 * ty, 0.5 * hr], latch);
    m
}

fn rope_mesh() -> ToolMesh {
    let mut m = ToolMesh::default();
    let d = MeshDims::default();
    m.push_cylinder(
        [[0., 0., 0.], [0., 0., 1.]],
        d.rope_r as f32,
        10,
        d.rope_paint.pack(),
    );
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::Joint;

    #[test]
    fn shovel_hands_stay_on_shaft_and_blade_bites_target() {
        let mut who = Person::new(Location::ZERO, 0.);
        let mut wield = Wield::default();
        let spec = ToolSpec::shovel();
        wield.equip(Some(spec));
        let target = Location::new(0.08, 0., 0.78);
        let mut bites = 0;
        let mut closest_bite = f64::INFINITY;
        let mut worst_hand_err = 0.0f64;

        for step in 0..120 {
            let dt = 1. / 60.;
            let active = (10..100).contains(&step);
            let bite = wield.step(&mut who, Some(target), active, dt).unwrap();
            who.grasp(dt, 0.);
            if step > 20 {
                let pose = who.shown().pose();
                for (i, grip) in spec.grips.iter().enumerate() {
                    let g = grip.unwrap();
                    let handle = add(bite.pose.at, rotate(bite.pose.turn, g.at));
                    let hand_j = if i == 0 { Joint::HandL } else { Joint::HandR };
                    let hand_at = pose.joints[hand_j as usize].at;
                    let err = norm(sub(hand_at, handle));
                    worst_hand_err = worst_hand_err.max(err);
                }
            }
            if bite.active {
                bites += 1;
                let d = norm(bite.at.relative_to(target));
                closest_bite = closest_bite.min(d);
            }
        }

        assert!(bites >= 8, "expected active shovel bite ticks, got {bites}");
        assert!(
            closest_bite < 0.16,
            "shovel blade missed target by {closest_bite:.3} m"
        );
        assert!(
            worst_hand_err < 0.14,
            "hand drifted {worst_hand_err:.3} m from shovel shaft"
        );
        assert!(who.shovel.is_some());
    }

    #[test]
    fn chainsaw_follows_a_plane_with_both_hands_and_waits_for_feed() {
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            let mut who = Person::new(Location::ZERO, 0.);
            let mut wield = Wield::default();
            wield.equip(Some(ToolSpec::chainsaw()));
            let goal = Placed {
                at: [-0.04, 0.04, 0.38],
                turn: turn(Z, 0.5 * std::f64::consts::PI),
            };
            for step in 0..2 * hz {
                let goal = Placed {
                    at: add(goal.at, [0.06 * f64::from(step) * dt, 0., 0.]),
                    ..goal
                };
                let bite = wield.guide(&mut who, goal, dt).unwrap();
                who.grasp(dt, 0.);
                assert!(!bite.finished);
                if step < hz {
                    continue;
                }
                let [a, b] = bite.bar.unwrap();
                assert!(b.relative_to(a)[1].abs() < 1e-6);
                assert!(norm(sub(bite.pose.at, goal.at)) < 1e-6);
                assert!(dot(rotate(bite.pose.turn, X), Y) > 0.9999);
                assert!(who.shown().grip_gap() < 0.01);
            }
        }
    }

    #[test]
    fn shovel_handles_menu_endpoints_and_rate_invariant_bite() {
        for reach in [0.60, 1.40] {
            let mut who = Person::new(Location::ZERO, 0.);
            let mut wield = Wield::default();
            wield.tuning.shovel_reach = reach;
            wield.equip(Some(ToolSpec::shovel()));
            let target = Location::new(0., 0., 0.8);
            wield.trigger(target);
            for _ in 0..80 {
                let _ = wield.step(&mut who, Some(target), false, 1. / 60.);
            }
        }
        let mut totals = [0.; 3];
        for (idx, rate) in [15., 60., 240.].into_iter().enumerate() {
            let mut who = Person::new(Location::ZERO, 0.);
            let mut wield = Wield::default();
            wield.tuning.shovel_cycle = 0.4;
            wield.equip(Some(ToolSpec::shovel()));
            let target = Location::new(0., 0., 0.78);
            wield.trigger(target);
            let mut sum = 0.;
            for _ in 0..(rate as usize) {
                if let Some(b) = wield.step(&mut who, Some(target), false, 1. / rate) {
                    sum += b.bite_dt;
                }
            }
            totals[idx] = sum;
        }
        assert!(
            (totals[0] - totals[1]).abs() < 1e-6 && (totals[1] - totals[2]).abs() < 1e-6,
            "bite_dt should be rate-invariant: {totals:?}"
        );
    }

    #[test]
    fn procedural_tool_meshes_are_valid() {
        let all = shapes();
        assert_eq!(all.len(), 5);
        for mesh in &all {
            assert!(!mesh.corners.is_empty());
            assert!(!mesh.indices.is_empty());
            assert_eq!(mesh.indices.len() % 3, 0);
            for &idx in &mesh.indices {
                assert!((idx as usize) < mesh.corners.len());
            }
        }
    }

    #[test]
    fn wield_stow_visibly_lowers_and_params_wire_live() {
        use oxel_systems::params::{Board, Order, Tuned, Value};

        // Visible stow lowers the saw progressively over draw_time before clearing hands.
        let mut who = Person::new(Location::ZERO, 0.);
        let mut wield = Wield::default();
        wield.equip(Some(ToolSpec::chainsaw()));
        let mut carried_y = 0.;
        for _ in 0..30 {
            if let Some(b) = wield.step(&mut who, None, false, 1. / 60.) {
                carried_y = b.pose.at[1];
            }
            // The walker closes the hands during the movement step.
            who.grasp(1. / 60., 0.);
        }
        wield.stow();
        assert!(wield.is_stowing());
        let mut min_y = carried_y;
        let mut visible_steps = 0;
        for _ in 0..40 {
            if let Some(b) = wield.step(&mut who, None, false, 1. / 60.)
                && b.visible
            {
                visible_steps += 1;
                min_y = min_y.min(b.pose.at[1]);
            }
        }
        assert!(visible_steps >= 5, "stow should animate visibly");
        assert!(
            min_y < carried_y - 0.1,
            "stow should lower tool: {carried_y:.3} -> {min_y:.3}"
        );
        assert!(wield.kind().is_none() && who.hands.iter().all(Option::is_none));

        // ReachPose and SawRig register on a parameter board and accept live orders.
        let mut board = Board::default();
        board.read(&mut who);
        let faults = Order::Set("reach/max torque lean".into(), Value::Number(0.5)).obey(&mut who);
        assert!(faults.is_empty() && (who.reach.brace_lean_max - 0.5).abs() < 1e-9);

        let mut rig = Tuned::new(SawRig::default());
        board.read(&mut rig);
        let faults = Order::Set("front x".into(), Value::Number(0.12)).obey(&mut rig);
        assert!(faults.is_empty() && (rig.front_x - 0.12).abs() < 1e-9);

        // Live SawRig controls move the carried pose and the grips.
        let mut live = Wield::default();
        live.equip(Some(ToolSpec::chainsaw()));
        for _ in 0..40 {
            live.step(&mut who, None, false, 1. / 60.);
        }
        let base_at = live.step(&mut who, None, false, 1. / 60.).unwrap().pose.at;
        live.saw_rig.carry_x = 0.05;
        live.saw_rig.carry_y = 0.1;
        live.saw_rig.front_x = -0.18;
        for _ in 0..40 {
            live.step(&mut who, None, false, 1. / 60.);
        }
        let moved_at = live.step(&mut who, None, false, 1. / 60.).unwrap().pose.at;
        assert!(
            (moved_at[0] - base_at[0]).hypot(moved_at[1] - base_at[1]) > 0.05,
            "live SawRig carry controls must move carried pose: {base_at:?} -> {moved_at:?}"
        );
    }
}
