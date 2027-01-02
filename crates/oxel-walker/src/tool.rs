//! Tools in the hands: shovels, chainsaws and winch hooks. Hands stay locked to the handles, and a
//! digging blade bites where its edge actually is.
use crate::{
    person::{Person, STAND, Touch, mixes},
    pose::{arm, shoulders},
    skeleton::{Joint, PERSON, Placed},
};
use glam::Vec3 as V;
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
        pub saw_pace_max: f64 = 0.45, "saw approach pace" [0.2..=1.0, "", 0.05];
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
    /// Grips and key poses of the shovel. Places of a stroke are from its target, turns are
    /// pitch, yaw and roll.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct ShovelRig {
        /// Wear marks of the front and the rear hand up the shaft from the cutting edge.
        grips: [f64; 2] = [0.62, 1.02], "shovel grips" [0.3..=1.2, "m", 0.02];
        /// Carried there from the hips.
        carry_at: Vec3 = [0.24, -0.56, 0.62], "shovel carry" [-0.9..=0.9, "m", 0.02];
        /// And so turned.
        carry_turn: Vec3 = [-0.36, 0.15, 0.34], "shovel carry turn" [-1.2..=0.8, "rad", 0.02];
        /// Gentle idle breathing while holding the shovel.
        sway: f64 = 0.015, "idle sway" [0.0..=0.05, "m", 0.005];
        /// Target from the hips when no world spot is aimed at.
        fallback: Vec3 = [0.05, -0.95, 0.82], "fallback target" [-1.2..=1.2, "m", 0.01];
        /// Farthest dig target to the side.
        side_max: f64 = 0.26, "dig side clamp" [0.1..=0.6, "m", 0.02];
        /// Nearest dig target ahead of the hips.
        near_z: f64 = 0.62, "nearest dig" [0.3..=0.8, "m", 0.02];
        /// Lowest dig target from the hips.
        low_y: f64 = -0.98, "lowest dig" [-1.2..=-0.5, "m", 0.02];
        /// Shares of a stroke at which wind-up, entry, scoop and lift end.
        ends: [f64; 4] = [0.24, 0.36, 0.56, 0.78], "stroke phases" [0.1..=0.9, "", 0.02];
        /// From this share of the smoothed entry to the end of the scoop the blade bites.
        bite_start: f64 = 0.65, "bite threshold" [0.3..=0.95, "", 0.05];
        /// Place at the end of the wind-up.
        wind_at: Vec3 = [-0.06, 0.22, -0.14], "wind" [-0.4..=0.5, "m", 0.02];
        /// Turn at the end of the wind-up.
        wind_turn: Vec3 = [-0.32, -0.14, -0.08], "wind turn" [-1.0..=0.6, "rad", 0.02];
        /// Place at the end of the entry, over half the depth of the scoop.
        entry_at: Vec3 = [0., 0., -0.05], "entry" [-0.2..=0.1, "m", 0.01];
        /// Turn at the end of the entry.
        entry_turn: Vec3 = [-0.36, 0.04, 0.06], "entry turn" [-1.0..=0.5, "rad", 0.02];
        /// Place at the end of the scoop.
        scoop_at: Vec3 = [0., 0., 0.04], "scoop" [0.0..=0.2, "m", 0.01];
        /// Turn at the end of the scoop.
        scoop_turn: Vec3 = [-0.5, 0.06, 0.04], "scoop turn" [-0.5..=0.5, "rad", 0.02];
        /// Place at the end of the lift.
        lift_at: Vec3 = [0.08, 0.34, -0.06], "lift" [-0.3..=0.6, "m", 0.02];
        /// Turn at the end of the lift.
        lift_turn: Vec3 = [-0.74, 0.22, -0.14], "lift turn" [-1.2..=0.6, "rad", 0.02];
        /// Place at the end of the toss.
        toss_at: Vec3 = [0.22, 0.42, -0.12], "toss" [-0.4..=0.7, "m", 0.02];
        /// Turn at the end of the toss.
        toss_turn: Vec3 = [-0.68, 0.42, -0.68], "toss turn" [-1.2..=0.8, "rad", 0.02];
        /// Nearest to the hips at the end of entry, lift and toss.
        nearest: Vec3 = [0.56, 0.52, 0.48], "nearest stroke" [0.3..=0.7, "m", 0.02];
    }
}

params! {
    /// Grips and carry pose of the winch hook, and the bow for which the reach of both arms counts.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct HookRig {
        /// Left hand on the rope collar behind the hook, and right hand on the clevis.
        grips: [Vec3; 2] = [[0.02, -0.01, -0.16], [-0.01, 0., 0.02]], "hook grips" [-0.3..=0.1, "m", 0.01];
        /// Hook throat ahead of its origin.
        tip: f64 = 0.14, "hook tip" [0.05..=0.25, "m", 0.01];
        /// Carried there from the hips.
        carry: Vec3 = [-0.06, -0.04, 0.46], "hook carry" [-0.3..=0.7, "m", 0.02];
        /// Farthest turn towards an anchored line.
        anchor_yaw: f64 = 0.9, "anchor yaw clamp" [0.2..=1.5, "rad", 0.05];
        /// How far a taut line pulls it back.
        anchor_pull: f64 = 0.04, "anchor pullback" [0.0..=0.15, "m", 0.01];
        /// Nearest to the hips that it does.
        anchor_min_z: f64 = 0.32, "anchor min z" [0.15..=0.5, "m", 0.02];
        /// What the collarbone gives on top of the arm.
        reach_pad: f64 = 0.02, "reach allowance" [0.0..=0.1, "m", 0.005];
        /// Hands lower than this over the hips bow the trunk, as in `pose.rs`.
        low_start: f64 = 0.12, "clamp bow onset" [-0.2..=0.4, "m", 0.02];
        /// Depth from which on the pelvis drops too.
        drop_onset: f64 = 0.15, "clamp drop onset" [0.0..=0.4, "m", 0.02];
        /// Drop of the pelvis per metre of depth.
        drop_gain: f64 = 0.38, "clamp drop gain" [0.1..=0.8, "", 0.02];
        /// Deepest drop of the pelvis.
        drop_max: f64 = 0.24, "clamp drop max" [0.05..=0.4, "m", 0.02];
        /// Share of the bow that the shoulders take.
        bow_share: f64 = 0.85, "clamp bow share" [0.3..=1.0, "", 0.05];
        /// Bow of the trunk per metre of depth.
        bow_gain: f64 = 1.15, "clamp bow gain" [0.5..=2.0, "rad/m", 0.05];
        /// Deepest bow of the trunk.
        bow_max: f64 = 0.75, "clamp bow max" [0.2..=1.0, "rad", 0.05];
    }
}

/// Linear red, green and blue, roughness and metalness.
type Paint = [f32; 5];

params! {
    /// Dimensions and finishes of the tool meshes. Sizes are halves from the middle.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct MeshDims {
        /// Housing of the saw, and the lever and the wedge.
        orange: Paint = [0.76, 0.22, 0.03, 0.42, 0.], "saw housing" [0.0..=1.0, "", 0.01];
        /// Handles and covers.
        polymer: Paint = [0.06, 0.06, 0.07, 0.65, 0.], "saw polymer" [0.0..=1.0, "", 0.01];
        /// Guide bar.
        steel: Paint = [0.58, 0.59, 0.61, 0.32, 0.95], "saw steel" [0.0..=1.0, "", 0.01];
        /// Chain of the saw.
        chain: Paint = [0.16, 0.16, 0.18, 0.45, 0.85], "saw chain" [0.0..=1.0, "", 0.01];
        /// Forged hook.
        forged: Paint = [0.22, 0.23, 0.25, 0.42, 0.92], "hook steel" [0.0..=1.0, "", 0.01];
        /// Safety latch of the hook.
        latch: Paint = [0.72, 0.08, 0.05, 0.40, 0.20], "hook latch" [0.0..=1.0, "", 0.01];
        /// Tow rope.
        rope: Paint = [0.48, 0.39, 0.25, 0.88, 0.], "rope finish" [0.0..=1.0, "", 0.01];
        /// Half the size of the motor housing.
        body: [f32; 3] = [0.085, 0.08, 0.13], "housing size" [0.04..=0.22, "m", 0.005];
        /// Half height of the shroud on it.
        shroud: f32 = 0.025, "shroud half height" [0.01..=0.05, "m", 0.005];
        /// Half thickness of the covers beside it.
        cover: f32 = 0.012, "cover thickness" [0.005..=0.03, "m", 0.002];
        /// Half length of the rear grip.
        rear: f32 = 0.075, "rear grip half length" [0.04..=0.12, "m", 0.005];
        /// Radius of the handles.
        tube: f32 = 0.013, "handle tube radius" [0.008..=0.025, "m", 0.001];
        /// Left and right rail of the wrap handle.
        wrap: [f32; 2] = [0.11, -0.07], "wrap handle rails" [-0.14..=0.16, "m", 0.005];
        /// On the clutch side just inside the cover, which leaves room for the throttle hand.
        bar_x: f64 = -0.075, "bar lateral offset" [-0.08..=0.0, "m", 0.005];
        /// Centre of the guide bar ahead of the housing.
        bar_cz: f64 = 0.34, "bar centre z" [0.2..=0.5, "m", 0.01];
        /// Half the length of the guide bar.
        bar_hl: f64 = 0.22, "bar half length" [0.12..=0.35, "m", 0.01];
        /// Half the height of the guide bar.
        bar_hh: f64 = 0.038, "bar half height" [0.02..=0.06, "m", 0.002];
        /// Half the thickness of the guide bar.
        bar_ht: f32 = 0.003, "bar half thickness" [0.002..=0.01, "m", 0.001];
        /// How far the teeth of the chain stand out from it.
        teeth: f64 = 0.0045, "chain half thickness" [0.003..=0.012, "m", 0.001];
        /// Half the size of the clevis.
        clevis: [f32; 3] = [0.018, 0.024, 0.042], "clevis size" [0.01..=0.08, "m", 0.002];
        /// Radius of the shank.
        shank: f32 = 0.011, "hook shank radius" [0.006..=0.025, "m", 0.001];
        /// How far the hook reaches ahead.
        reach: f32 = 0.15, "hook reach" [0.08..=0.25, "m", 0.01];
        /// How far it reaches down.
        belly: f32 = 0.085, "hook belly depth" [0.04..=0.14, "m", 0.005];
        /// Height and place ahead of the returning tip.
        tip: [f32; 2] = [-0.065, 0.065], "hook tip" [-0.12..=0.12, "m", 0.005];
        /// Radius of the rope.
        line: f32 = 0.011, "rope radius" [0.005..=0.025, "m", 0.001];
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
        m.bar_hh + m.teeth
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    Shovel,
    Chainsaw,
    FellingLever,
    Hook,
}

/// A grip in the tool's axes: middle of the palm, its way into the handle and the thumb's.
#[derive(Clone, Copy, Debug, PartialEq)]
struct HandleGrip {
    at: Vec3,
    palm: Vec3,
    thumb: Vec3,
}
const fn grip(at: Vec3, palm: Vec3, thumb: Vec3) -> HandleGrip {
    HandleGrip { at, palm, thumb }
}

/// Everything a person needs to hold and swing a tool.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolSpec {
    kind: ToolKind,
    /// Of the left and the right hand.
    grips: [HandleGrip; 2],
    /// Working point in the axes of the tool: cutting edge, end of the bar, hook throat.
    tip: Vec3,
    /// At rest from the hips in the person's yaw frame, and [pitch, yaw, roll] there.
    carry_at: Vec3,
    carry_euler: Vec3,
}

impl ToolSpec {
    fn hands(self, pose: Placed) -> [Touch; 2] {
        [0, 1].map(|i| {
            let g = self.grips[i];
            let palm = unit_or(rotate(pose.turn, g.palm), Z);
            let thumb = unit_or(rotate(pose.turn, g.thumb), Y);
            let [a, b] = [[thumb, palm], [palm, thumb]][i];
            Touch {
                at: add(pose.at, rotate(pose.turn, g.at)),
                palm,
                along: unit_or(cross(a, b), Y),
                curl: 1.,
            }
        })
    }

    /// Compare both actual hands with the handles now, before the arm solver's next step.
    pub fn grip_gap(&self, who: &Person, target: Placed) -> f64 {
        who.shown().handle_gap(self.hands(target))
    }

    /// The housing moves only as far as both arms reach: a ball of shifts for each shoulder.
    fn hold(&self, who: &Person, pose: Placed, guiding: bool) -> Vec3 {
        let body = who.shown().pose();
        // Leave room for the shoulders to swing on the next step while walking.
        let reach = arm(who.stature.scale()) * if guiding { 0.98 } else { 0.80 };
        let at = [0.; 3];
        let handles = self.hands(Placed { at, ..pose });
        let wrists = handles.map(|t| t.wrist(who.reach, t.along));
        let shoulders = [Joint::UpperArmL, Joint::UpperArmR].map(|j| body.joints[j as usize].at);
        let mut at = pose.at;
        for _ in 0..3 {
            for (shoulder, wrist) in shoulders.into_iter().zip(wrists) {
                let centre = sub(shoulder, wrist);
                let out = sub(at, centre);
                let span = norm(out);
                if span > reach {
                    at = add(centre, scale(out, reach / span));
                }
            }
        }
        at
    }

    /// Squat and bow until *both* wrists are within reach of their arms.
    pub fn stoop(&self, who: &Person, target: Placed, floor: f64, tuning: &ToolTuning) -> [f64; 2] {
        let size = who.stature.scale();
        let relative = who.shown().place.local[1] - floor - STAND;
        let wrists = self.hands(target).map(|touch| {
            let [x, y, z] = touch.wrist(who.reach, touch.along);
            [x, y + relative, z]
        });
        // Leave the elbow slightly bent for changes of level as the soles settle.
        let arm = tuning.stoop_reach * arm(size);
        let mut best = (f64::INFINITY, [0.; 2]);
        const ANGLES: u32 = 56;
        let step = (tuning.stoop_max - tuning.stoop_min) / f64::from(ANGLES);
        for i in 0..=ANGLES {
            let bow = tuning.stoop_min + step * f64::from(i);
            let shoulder = shoulders(who.yaw(), bow, size);
            let gap = [0, 1].map(|i| sub(shoulder[i], wrists[i]));
            let down = gap
                .map(|[x, y, z]| y - (arm * arm - x * x - z * z).max(0.).sqrt())
                .into_iter()
                .fold(tuning.stoop_drop, f64::max)
                .min(STAND - who.habit.squat);
            let short = gap.map(|[x, y, z]| norm([x, y - down, z]) - arm);
            let short = short.into_iter().fold(0., f64::max);
            // Prefer a straight back to deep knee flexion with the same reach.
            let cost = 100. * short + down.powi(2) + tuning.stoop_weight * bow.powi(2);
            if cost < best.0 {
                best = (cost, [down, bow]);
            }
        }
        best.1
    }

    /// The `"shovel"` mesh of `person.glb`: edge at the origin, shaft up +Y to 1.20 m, dish to +Z.
    pub fn shovel() -> Self {
        let r = ShovelRig::default();
        Self {
            kind: ToolKind::Shovel,
            grips: [(0, [0., 0., -1.]), (1, Z)]
                .map(|(i, palm)| grip([0., r.grips[i], 0.], palm, Y)),
            tip: [0.; 3],
            carry_at: r.carry_at,
            carry_euler: r.carry_turn,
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
            grips: [
                grip([r.front_x, r.front_y, r.front_z], DOWN, [-1., 0., 0.]),
                grip([0., r.rear_y, r.rear_z], DOWN, Z),
            ],
            tip: r.bar()[1],
            carry_at: [r.carry_x, r.carry_y, r.carry_z],
            carry_euler: [r.carry_rx, r.carry_ry, r.carry_rz],
        }
    }
    /// Cross handle of a felling lever or a mechanical wedge.
    pub fn felling_lever() -> Self {
        Self {
            kind: ToolKind::FellingLever,
            grips: [1., -1.].map(|s| grip([s * 0.10, 0.12, -0.12], DOWN, [-s, 0., 0.])),
            tip: [0., 0., 0.26],
            carry_at: [-0.12, -0.1, 0.42],
            carry_euler: [0.; 3],
        }
    }
    /// Forged steel winch clevis hook with rope attached behind it.
    pub fn hook() -> Self {
        let r = HookRig::default();
        Self {
            kind: ToolKind::Hook,
            grips: [grip(r.grips[0], [-1., 0., 0.], Z), grip(r.grips[1], X, Z)],
            tip: [0., 0., r.tip],
            carry_at: r.carry,
            carry_euler: [0.1, 0., 0.],
        }
    }
}

/// Where the working end of the tool is now, and whether it bites this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bite {
    /// World location of the blade, saw bar, or hook throat.
    pub at: Location,
    /// Rate-independent active bite duration (s) integrated across this tick.
    pub bite_dt: f64,
    /// True once hands have closed enough to show the tool without floating.
    pub visible: bool,
    /// True on the single tick a discrete shovel stroke completes.
    pub finished: bool,
    /// World pose of the tool relative to the person's hips.
    pub pose: Placed,
}

/// Holds and swings one tool in a person's hands.
#[derive(Clone, Debug, Default)]
pub struct Wield {
    pub tuning: ToolTuning,
    pub saw_rig: SawRig,
    spec: Option<ToolSpec>,
    /// Progress of a shovel stroke, 0 to 1, and whether one is running.
    phase: f64,
    swinging: bool,
    /// From 0, stowed, to 1, in the hands, and whether it is being put away.
    drawn: f64,
    stowing: bool,
    /// Smoothed tool pose in the person's yaw frame, from the hips.
    at: Vec3,
    rot: Quat,
    /// World target for the current stroke.
    target: Option<Location>,
    /// World anchor of the winch line back to a vehicle.
    anchor: Option<Location>,
    /// Running clock for sway in the carry pose.
    clock: f64,
}

impl Wield {
    pub fn equip(&mut self, spec: Option<ToolSpec>) {
        self.stowing &= spec.is_none();
        if self.kind() != spec.map(|s| s.kind) {
            let pose = spec.map(|s| (s.carry_at, euler(s.carry_euler)));
            (self.at, self.rot) = pose.unwrap_or((self.at, self.rot));
            (self.spec, self.drawn, self.stowing) = (spec, 0., false);
            self.stop_stroke();
        }
    }
    /// Begin visibly lowering and stowing the current tool before emptying the hands.
    pub fn stow(&mut self) {
        if self.spec.is_some() {
            self.stowing = true;
            self.stop_stroke();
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
    pub fn clear(&mut self) {
        self.equip(None);
        (self.target, self.anchor) = (None, None);
    }
    /// Start a single shovel stroke toward `target`.
    pub fn trigger(&mut self, target: Location) {
        self.target = Some(target);
        if !self.swinging && self.kind() == Some(ToolKind::Shovel) {
            (self.swinging, self.phase) = (true, 0.);
        }
    }
    /// End the stroke, so that the tool goes back to its carry pose without another swing.
    pub fn stop_stroke(&mut self) {
        (self.swinging, self.phase) = (false, 0.);
    }

    /// Advance the tool by `dt` and lock `person.hands` and `person.shovel` to it. `target` is
    /// where the player aims in the world, `active` whether the button is held.
    pub fn step(
        &mut self,
        person: &mut Person,
        target: Option<Location>,
        active: bool,
        dt: f64,
    ) -> Option<Bite> {
        self.position(person, target, active, None, dt)
    }

    /// Place the chain on a plane set by the wood, relative to the hips as drawn.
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
        person.shovel = None;
        let mut spec = self.spec?;
        if person.lies() || person.swims() {
            self.stop_stroke();
            return None;
        }
        if spec.kind == ToolKind::Chainsaw {
            spec = ToolSpec::chainsaw_with(self.saw_rig);
        }
        self.clock += dt;
        let draws = dt / self.tuning.draw_time.max(0.01);
        self.drawn = (self.drawn + if self.stowing { -draws } else { draws }).clamp(0., 1.);
        if self.stowing && self.drawn <= 0. {
            self.clear();
            person.hands = [None; 2];
            return None;
        }
        self.target = target.or(self.target);

        let cycle = self.tuning.shovel_cycle.max(self.tuning.min_cycle);
        let active = active && spec.kind == ToolKind::Shovel;
        if active && !self.swinging {
            (self.swinging, self.phase) = (true, 0.);
        }
        let (mut finished, mut bite_dt) = (false, 0.);
        if self.swinging {
            let end = self.phase + dt / cycle;
            let r = ShovelRig::default();
            let [wind, entry, scoop, _] = r.ends;
            let first = wind + (entry - wind) * r.bite_start;
            let bites = |from: f64, to: f64| (to.min(scoop) - from.max(first)).max(0.);
            // A stroke that goes on into the next one can bite in both.
            let next = if active { bites(0., end - 1.) } else { 0. };
            bite_dt = (bites(self.phase, end) + next) * cycle;
            finished = end >= 1. && !active;
            self.phase = end % 1.;
            if finished {
                self.stop_stroke();
            }
        }

        let saws = matches!(spec.kind, ToolKind::Chainsaw | ToolKind::FellingLever);
        let hips = if saws {
            person.shown().place
        } else {
            person.hips()
        };
        let (yaw, back) = (turn(Y, person.yaw()), turn(Y, -person.yaw()));
        let [x, y, z] = spec.carry_at;
        let held = (spec.carry_at, euler(spec.carry_euler));
        let (goal_at, goal_rot) = if self.stowing {
            let t = &self.tuning;
            let s = 1. - self.drawn;
            let tilt = turn(X, t.stow_pitch * s);
            (
                [x, y - t.stow_drop * s, z - t.stow_back * s],
                normalized(compose(held.1, tilt)),
            )
        } else {
            match (spec.kind, guide) {
                (ToolKind::Shovel, _) => self.shovel_pose(held, hips, back),
                (ToolKind::Hook, _) => self.hook_pose(held, hips, back),
                (_, Some(p)) => (rotate(back, p.at), compose(back, p.turn)),
                (_, None) => held,
            }
        };
        let (goal_at, alpha) = if guide.is_some() {
            // Limit the motion by what a hand can travel. A feeding chain has no lag.
            let cosine = self.rot.iter().zip(goal_rot).map(|(a, b)| a * b);
            let angle = 2. * cosine.sum::<f64>().abs().min(1.).acos();
            let [left, right] = spec.grips.map(|g| norm(g.at));
            let way = norm(sub(goal_at, self.at)) + angle * left.max(right);
            let travel = self.tuning.saw_speed * dt;
            (goal_at, (travel / way.max(1e-9)).min(1.))
        } else {
            let alpha = 1. - (-dt / self.tuning.pose_tau.max(0.001)).exp();
            (clamp_to_reach(spec, goal_at, goal_rot), alpha)
        };
        self.at = mixes(self.at, goal_at, alpha);
        self.rot = blend(self.rot, goal_rot, alpha);

        let mut pose = Placed {
            at: rotate(yaw, self.at),
            turn: normalized(compose(yaw, self.rot)),
        };
        if saws {
            pose.at = spec.hold(person, pose, guide.is_some() || self.stowing);
            self.at = rotate(back, pose.at);
        }
        person.hands = spec.hands(pose).map(Some);
        let visible = (self.stowing || self.drawn >= 0.5)
            && !(saws && person.grasps.iter().any(|(share, _)| *share < 1.));
        person.shovel = (spec.kind == ToolKind::Shovel && visible).then_some(pose);
        Some(Bite {
            at: hips.translated(add(pose.at, rotate(pose.turn, spec.tip))),
            bite_dt,
            visible,
            finished,
            pose,
        })
    }

    fn shovel_pose(&self, held: (Vec3, Quat), hips: Location, back: Quat) -> (Vec3, Quat) {
        let r = ShovelRig::default();
        if !self.swinging {
            let ([x, y, z], rot) = held;
            return ([x, y + r.sway * (self.clock * 2.).sin(), z], rot);
        }
        let aimed = self.target.map(|t| rotate(back, t.relative_to(hips)));
        let [x, y, z] = aimed.unwrap_or(r.fallback);
        let most = self.tuning.shovel_reach;
        let far = x.hypot(z).max(1e-4);
        let share = if far > most { most / far } else { 1. };
        let x = (x * share).clamp(-r.side_max, r.side_max);
        let y = y.clamp(r.low_y, -0.5);
        let z = (z * share).clamp(r.near_z.min(most), most);

        let dip = self.tuning.shovel_dip;
        let swing = self.tuning.body_swing / ToolTuning::default().body_swing;
        // From the target and `deep` below it, no nearer to the hips than `near`.
        let key = |[dx, dy, dz]: Vec3, deep: f64, near: f64, [pitch, yaw, roll]: Vec3| {
            let z = (z + dz).max(near.min(most)).min(most);
            let at = [x + dx, y + dy - deep, z];
            (at, euler([pitch, yaw * swing, roll]))
        };
        let [entry, lift, toss] = r.nearest;
        let wind = key(r.wind_at, 0., 0.5, r.wind_turn);
        let keys = [
            held,
            wind,
            key(r.entry_at, 0.5 * dip, entry, r.entry_turn),
            key(r.scoop_at, dip, r.near_z, r.scoop_turn),
            key(r.lift_at, 0., lift, r.lift_turn),
            key(r.toss_at, 0., toss, r.toss_turn),
            wind,
        ];
        let p = self.phase;
        let mut i = r.ends.iter().take_while(|end| p >= **end).count();
        let from = if i == 0 { 0. } else { r.ends[i - 1] };
        let t = (p - from) / (r.ends.get(i).unwrap_or(&1.) - from);
        let mut s = t * t * (1. + 2. * (1. - t));
        if i == 4 {
            // The toss and the way back share the last part.
            s *= 2.;
            if s >= 1. {
                (i, s) = (5, s - 1.);
            }
        }
        let ((at, rot), (to, turned)) = (keys[i], keys[i + 1]);
        (mixes(at, to, s), blend(rot, turned, s))
    }

    fn hook_pose(&self, held: (Vec3, Quat), hips: Location, back: Quat) -> (Vec3, Quat) {
        let r = HookRig::default();
        let (mut at, mut rot) = held;
        if let Some(anchor) = self.anchor {
            let [x, _, z] = sub(at, rotate(back, anchor.relative_to(hips)));
            if norm([x, 0., z]) > 0.1 {
                rot = compose(turn(Y, x.atan2(z).clamp(-r.anchor_yaw, r.anchor_yaw)), rot);
                at[2] = (at[2] - r.anchor_pull).max(r.anchor_min_z);
            }
        }
        (at, rot)
    }
}

/// Keep both handles where the arms reach, with the bow of [`crate::pose::ReachPose`].
fn clamp_to_reach(spec: ToolSpec, mut at: Vec3, rot: Quat) -> Vec3 {
    let [shoulder, hip] = [Joint::UpperArmL, Joint::ThighL].map(|j| PERSON.heads[j as usize]);
    let r = HookRig::default();
    let most = arm(1.) + r.reach_pad;
    let grips = spec.grips.map(|g| rotate(rot, g.at));
    let lowest = grips.map(|g| (at[1] + g[1]).min(0.));
    let low = (r.low_start - lowest[0].min(lowest[1])).max(0.);
    let drop = (r.drop_gain * (low - r.drop_onset).max(0.)).min(r.drop_max);
    let (sin, cos) = (r.bow_share * (r.bow_gain * low).min(r.bow_max)).sin_cos();
    let spine = shoulder[1] - hip[1];
    for _ in 0..4 {
        for (grip, side) in grips.into_iter().zip([1., -1.]) {
            let shoulder = [side * shoulder[0], spine * cos - drop, spine * sin];
            let delta = sub(add(at, grip), shoulder);
            let far = norm(delta);
            if far > most {
                at = sub(at, scale(delta, (far - most) / far));
            }
        }
    }
    at
}

fn euler([rx, ry, rz]: Vec3) -> Quat {
    compose(turn(Y, ry), compose(turn(X, rx), turn(Z, rz)))
}
fn blend(a: Quat, b: Quat, s: f64) -> Quat {
    let near = a.iter().zip(b).map(|(p, q)| p * q).sum::<f64>();
    let sign = if near < 0. { -1. } else { 1. };
    normalized([0, 1, 2, 3].map(|k| a[k] + (sign * b[k] - a[k]) * s))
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

/// Tool meshes: `0`: chainsaw, `1`: winch hook, `2`: unit rope along `+Z`, `3`: lever, `4`: wedge.
pub fn shapes() -> Vec<ToolMesh> {
    let m = MeshDims::default();
    let mut all: [ToolMesh; 5] = Default::default();
    let [saw, hook, rope, lever, wedge] = &mut all;
    saw.chainsaw();
    hook.hook();
    rope.tube([[0.; 3], [0., 0., 1.]], m.line, 10, m.rope);

    lever.cuboid([0., 0., 0.23], [0.027, 0.0035, 0.03], m.steel);
    lever.tube([[0., 0., 0.20], [0., 0.12, -0.12]], 0.015, 10, m.orange);
    let bar = |from: f32, to: f32| [[from, 0.12, -0.12], [to, 0.12, -0.12]];
    lever.tube(bar(-0.16, 0.16), 0.014, 12, m.steel);
    for side in [-1., 1.] {
        lever.tube(bar(side * 0.045, side * 0.16), 0.017, 12, m.polymer);
    }

    // Narrow leading lip in the kerf and a taller striking end.
    wedge.cuboid([0.; 3], [0.032, 0.004, 0.085], m.orange);
    for corner in &mut wedge.corners {
        if corner.at[1] > 0. {
            corner.at[1] += 0.023 * ((0.085 - corner.at[2]) / 0.17);
        }
        if corner.normal[1] > 0. {
            let normal = V::new(0., 1., 0.023 / 0.17);
            corner.normal = (normal / normal.length()).into();
        }
    }
    all.into()
}

impl ToolMesh {
    fn push(&mut self, at: V, normal: V, [r, g, b, rough, metal]: Paint) {
        let colour = [r, g, b];
        self.corners.push(Corner {
            at: at.into(),
            normal: normal.into(),
            colour,
            rough,
            metal,
        });
    }
    fn cuboid(&mut self, mid: [f32; 3], half: [f32; 3], paint: Paint) {
        for axis in 0..3 {
            for side in [-1., 1.] {
                let first = self.corners.len() as u32;
                let mut normal = V::ZERO;
                normal[axis] = side;
                for (a, b) in [(-1., -1.), (side, -side), (1., 1.), (-side, side)] {
                    let mut c = normal;
                    (c[(axis + 1) % 3], c[(axis + 2) % 3]) = (a, b);
                    self.push(V::from(mid) + c * V::from(half), normal, paint);
                }
                self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
            }
        }
    }
    fn tube(&mut self, ends: [[f32; 3]; 2], radius: f32, sides: u32, paint: Paint) {
        let ends = ends.map(V::from);
        let way = ends[1] - ends[0];
        let way = way / way.length();
        let across = way.cross(if way.y.abs() < 0.9 { V::Y } else { V::X });
        let u = across / across.length();
        let v = way.cross(u);
        let first = self.corners.len() as u32;
        for k in 0..=sides {
            let angle = f64::from(k) / f64::from(sides) * TAU;
            let normal = u * angle.cos() as f32 + v * angle.sin() as f32;
            for end in ends {
                self.push(end + normal * radius, normal, paint);
            }
        }
        for i in (0..sides).map(|k| first + 2 * k) {
            self.indices.extend([i, i + 1, i + 3, i, i + 3, i + 2]);
        }
    }

    fn chainsaw(&mut self) {
        let (r, m) = (SawRig::default(), MeshDims::default());
        let (high, rear) = (r.rear_y as f32, r.rear_z as f32);
        let ([x, y, z], shroud, cover) = (m.body, m.shroud, m.cover);
        self.cuboid([0., high, -0.01], [x, y, z], m.orange);
        let lid = [x - cover, shroud, z - shroud];
        self.cuboid([0., high + y, -0.01], lid, m.orange);
        for (x, z0) in [(x, -0.01), (-x, 0.01)] {
            self.cuboid([x, high, z0], [cover, y - shroud, z - shroud], m.polymer);
        }
        // The handles go through the grips of `ToolSpec::chainsaw`.
        let (tube, long) = (m.tube, m.rear);
        for y in [high, high - y] {
            self.cuboid([0., y, rear], [tube, tube, long], m.polymer);
        }
        let end = [0., high - 0.5 * y, rear - long];
        self.cuboid(end, [tube, 0.5 * y, tube], m.polymer);
        let (top, front) = (r.front_y as f32, r.front_z as f32);
        let [left, right] = m.wrap;
        let wrap = [[left, 0.01], [left, top], [right, top], [right, high]];
        for ends in wrap.map(|[x, y]| [x, y, front]).windows(2) {
            self.tube([ends[0], ends[1]], tube, 10, m.polymer);
        }
        self.cuboid([0., top, z], [x - cover, shroud, cover], m.polymer);
        // Guide bar, nose sprocket and chain.
        let (x, thick, chain) = (m.bar_x as f32, m.bar_ht, m.teeth as f32);
        let [mid, half, rail] = [m.bar_cz, m.bar_hl, m.bar_hh].map(|v| v as f32);
        self.cuboid([x, high, mid], [thick, rail, half], m.steel);
        let nose = [x - thick, x + thick].map(|x| [x, high, mid + half]);
        self.tube(nose, rail, 12, m.steel);
        for y in [high + rail, high - rail] {
            self.cuboid([x, y, mid], [chain, chain, half], m.chain);
        }
    }

    fn hook(&mut self) {
        let thimble = ToolTuning::default().rope_thimble as f32;
        let m = MeshDims::default();
        let (clevis, shank, reach, belly) = (m.clevis, m.shank, m.reach, m.belly);
        let [y, z] = m.tip;
        let bend = [
            [0., 0., clevis[2]],
            [0., 0., reach - clevis[2]],
            [0., -0.5 * belly, reach],
            [0., -belly, reach - clevis[1]],
            [0., y, z],
        ];
        let rope = [[0., 0., -thimble], [0., 0., -clevis[2]]];
        self.tube(rope, shank, 10, m.rope);
        self.cuboid([0., 0., 0.01], clevis, m.forged);
        for ends in bend.windows(2) {
            self.tube([ends[0], ends[1]], shank, 10, m.forged);
        }
        let latch = [0.5 * shank, -0.5 * y, 0.5 * shank];
        self.cuboid([0., 0.5 * y, z], latch, m.latch);
    }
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
                    let handle = add(bite.pose.at, rotate(bite.pose.turn, grip.at));
                    let hand_j = if i == 0 { Joint::HandL } else { Joint::HandR };
                    let hand_at = pose.joints[hand_j as usize].at;
                    let err = norm(sub(hand_at, handle));
                    worst_hand_err = worst_hand_err.max(err);
                }
            }
            if bite.bite_dt > 0. {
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
                let [a, b] = wield.saw_rig.bar();
                assert!(bite.visible && rotate(bite.pose.turn, sub(b, a))[1].abs() < 1e-6);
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
