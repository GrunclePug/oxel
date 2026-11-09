//! `oxel anims`: a skinned body's idle, walk, run and sprint cycles as text
//! animations on its rig (SPEC 9.6, 10).
//!
//! Keys are offsets from rest about the body's axes (X right, Y up, Z back). A
//! positive pitch swings a down-pointing bone forward (-Z).
//!
//! Legs are planar (y, z) two-bone IK: the ball of a planted foot moves back at
//! the gait's speed, so it holds still on the ground while the body moves at
//! that speed; the heel lifts before toe-off and the swing foot arcs forward.
//! The hips bob, lowered where a planted leg needs the reach. The legs' and
//! arms' rest positions come from the body's skeleton, so a shorter or longer
//! body gets cycles fitted to its legs. Bones are MPFB's game-engine names.

use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::Args;
use oxel_asset::{AssetSet, SkeletonData};
use oxel_core::glam::{DMat4, DVec3};
use oxel_core::libm;

/// Arguments of `oxel anims`.
#[derive(Args, Debug)]
pub struct AnimsArgs {
    /// The game's asset directory.
    #[arg(long)]
    pub assets: PathBuf,
    /// The body: `body/<name>`. The cycles animate `skeleton/<name>`.
    pub body: String,
    /// Walk, run and sprint speeds in m/s, comma-separated, such as 1.6,3.5,6.0.
    #[arg(long, value_delimiter = ',', required = true)]
    pub speeds: Vec<f64>,
    /// The directory to write idle.ron, walk.ron, run.ron and sprint.ron to.
    #[arg(long)]
    pub out: PathBuf,
}

/// The bones the cycles key or measure.
pub const BONES: [&str; 20] = [
    "pelvis",
    "spine_01",
    "spine_02",
    "spine_03",
    "head",
    "thigh_r",
    "calf_r",
    "foot_r",
    "ball_r",
    "thigh_l",
    "calf_l",
    "foot_l",
    "ball_l",
    "clavicle_r",
    "upperarm_r",
    "lowerarm_r",
    "clavicle_l",
    "upperarm_l",
    "lowerarm_l",
    "hand_l",
];

/// The leg length (hip to ankle at rest, m) the gaits' lengths were tuned on;
/// a body's swing height, stance placement and hip bob scale by its own leg
/// length over this.
pub const REFERENCE_LEG: f64 = 0.8528;

/// Runs `oxel anims`.
///
/// # Errors
///
/// Returns argument, asset, rig and file errors.
pub fn run(args: &AnimsArgs) -> anyhow::Result<()> {
    let Some(name) = args.body.strip_prefix("body/") else {
        bail!("name the body as body/<name>, such as body/woman");
    };
    let speeds = check_speeds(&args.speeds)?;
    let (sources, binaries) =
        oxel_asset::build::read_assets(&args.assets).map_err(anyhow::Error::msg)?;
    // The cycles being replaced needn't build.
    let refs: Vec<(&str, &str)> = sources
        .iter()
        .filter(|(p, _)| !p.starts_with("anim/"))
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let bins: Vec<(&str, &[u8])> = binaries
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let set = AssetSet::build_with(&refs, &bins).map_err(|e| anyhow::anyhow!("{e}"))?;
    let body = set
        .bodies
        .iter()
        .find(|b| b.name == name)
        .with_context(|| format!("{} has no body/{name}.ron", args.assets.display()))?;
    let skeleton = &set.skeletons[usize::try_from(body.skeleton.0).context("skeleton index")?];
    let files = cycles(name, skeleton, speeds).with_context(|| format!("body/{name}"))?;
    std::fs::create_dir_all(&args.out).with_context(|| format!("create {}", args.out.display()))?;
    for (file, text) in &files {
        let path = args.out.join(format!("{file}.ron"));
        std::fs::write(&path, text).with_context(|| format!("write {}", path.display()))?;
        println!("{}", path.display());
    }
    Ok(())
}

/// Checks the speeds: walk, run and sprint, positive and rising.
fn check_speeds(speeds: &[f64]) -> anyhow::Result<[f64; 3]> {
    let &[walk, run, sprint] = speeds else {
        bail!(
            "--speeds takes three speeds in m/s (walk, run, sprint), not {}",
            speeds.len()
        );
    };
    if !(walk.is_finite() && sprint.is_finite() && 0.0 < walk && walk < run && run < sprint) {
        bail!("--speeds must be positive and rising: walk < run < sprint");
    }
    Ok([walk, run, sprint])
}

/// A body's rest positions, in body space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rest {
    /// The right leg's pivots as (y, z): thigh, calf, foot (ankle) and ball.
    /// The left leg mirrors x only.
    pub hip: [f64; 2],
    /// The calf's pivot (knee).
    pub knee: [f64; 2],
    /// The foot's pivot (ankle).
    pub ankle: [f64; 2],
    /// The ball of the foot.
    pub ball: [f64; 2],
    /// The left upper arm's rest direction, shoulder to elbow (the right mirrors x).
    pub upper: DVec3,
    /// The left forearm's rest direction, elbow to wrist.
    pub lower: DVec3,
}

/// Reads the rest positions the cycles need from `skeleton`, composing each
/// bone's rest transform to body space.
///
/// # Errors
///
/// Fails, naming them, if any of [`BONES`] is missing.
pub fn rest(skeleton: &SkeletonData) -> anyhow::Result<Rest> {
    let missing: Vec<&str> = BONES
        .iter()
        .copied()
        .filter(|b| !skeleton.bones.iter().any(|bone| bone.name == *b))
        .collect();
    if !missing.is_empty() {
        bail!(
            "the rig lacks {} of MPFB's game-engine bones the cycles need: {}",
            missing.len(),
            missing.join(", ")
        );
    }
    let mut world: Vec<DMat4> = Vec::with_capacity(skeleton.bones.len());
    for bone in &skeleton.bones {
        let r = &bone.rest;
        let local = DMat4::from_scale_rotation_translation(
            DVec3::from_array(r.scale.map(f64::from)),
            r.rotation(),
            r.position(),
        );
        let parent = bone.parent.map_or(DMat4::IDENTITY, |p| world[p]);
        world.push(parent * local);
    }
    let at = |name: &str| {
        let i = skeleton
            .bones
            .iter()
            .position(|b| b.name == name)
            .expect("every needed bone was checked above");
        world[i].w_axis.truncate()
    };
    let yz = |name: &str| {
        let p = at(name);
        [p.y, p.z]
    };
    Ok(Rest {
        hip: yz("thigh_r"),
        knee: yz("calf_r"),
        ankle: yz("foot_r"),
        ball: yz("ball_r"),
        upper: at("lowerarm_l") - at("upperarm_l"),
        lower: at("hand_l") - at("lowerarm_l"),
    })
}

/// The four cycles on `skeleton` (named `name`) at the walk, run and sprint
/// `speeds` (m/s): (file name, RON text) for idle, walk, run and sprint.
///
/// # Errors
///
/// Fails if the rig lacks a needed bone or its legs can't reach a gait's stride.
pub fn cycles(
    name: &str,
    skeleton: &SkeletonData,
    speeds: [f64; 3],
) -> anyhow::Result<Vec<(String, String)>> {
    let rest = rest(skeleton)?;
    let leg = Leg::new(&rest);
    let [walk, run, sprint] = speeds;
    let k = leg.max / REFERENCE_LEG;
    let mut out = vec![("idle".to_string(), idle(name, &rest))];
    let gaits = [
        (
            "walk",
            WALK,
            walk,
            2,
            vec![
                format!(
                    "A walk cycle at {}: 48 ticks, two steps. The ball of a planted foot",
                    ms(walk)
                ),
                format!(
                    "moves back at {}, so it holds still on the ground; the heel lifts",
                    ms(walk)
                ),
                "before toe-off and the arms swing against the legs. Written by".into(),
                "oxel anims.".into(),
            ],
        ),
        (
            "run",
            RUN,
            run,
            1,
            vec![
                format!(
                    "A run cycle at {}: 40 ticks, two strides with a flight phase between.",
                    ms(run)
                ),
                format!(
                    "The planted foot moves back at {}; elbows bent, arms swinging against",
                    ms(run)
                ),
                "the legs, a slight forward lean. Written by oxel anims.".into(),
            ],
        ),
        (
            "sprint",
            SPRINT,
            sprint,
            1,
            vec![
                format!(
                    "A sprint cycle at {}: 34 ticks, short ground contact, a high heel",
                    ms(sprint)
                ),
                format!(
                    "kick and a strong forward lean. The planted foot moves back at {}.",
                    ms(sprint)
                ),
                "Written by oxel anims.".into(),
            ],
        ),
    ];
    for (file, shape, v, step, comment) in gaits {
        let g = Gait {
            v,
            center: shape.center * k,
            lift: shape.lift * k,
            base: shape.base * k,
            bob: shape.bob * k,
            ..shape
        };
        let text = cycle(name, &comment, &g, &leg, &rest, step)
            .with_context(|| format!("{file} at {} m/s", ms(v)))?;
        out.push((file.to_string(), text));
    }
    Ok(out)
}

/// A speed for a comment: `1.6 m/s`, `6.0 m/s`.
fn ms(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{v:.1} m/s")
    } else {
        format!("{v} m/s")
    }
}

/// A gait's shape. `length`: ticks per cycle; `v`: m/s; `duty`: share of the
/// cycle a foot is planted; `center`: where the stance sits along z, from the
/// hip; `roll`: share of the stance the heel spends lifting; `toe`: heel lift
/// at toe-off (degrees); `lift`: swing height (m); `peak`: < 1 lifts the swing
/// foot early; `base`, `bob`: hip height offset and its bob (m); `reach`: share
/// of the leg's length a planted leg may stretch; `arm`, `lower`: arm swing
/// and how far the arms come down from rest (degrees); `elbow`, `elbow_swing`:
/// extra elbow bend, and more of it as an arm swings forward; `lean`: forward
/// lean; `twist`: shoulder turn.
#[derive(Clone, Copy, Debug)]
struct Gait {
    length: u32,
    v: f64,
    duty: f64,
    center: f64,
    roll: f64,
    toe: f64,
    lift: f64,
    peak: f64,
    base: f64,
    bob: f64,
    reach: f64,
    arm: f64,
    lower: f64,
    elbow: f64,
    elbow_swing: f64,
    lean: f64,
    twist: f64,
}

const WALK: Gait = Gait {
    length: 48,
    v: 1.6,
    duty: 0.6,
    center: -0.06,
    roll: 0.35,
    toe: 28.0,
    lift: 0.10,
    peak: 1.0,
    base: -0.008,
    bob: 0.0,
    reach: 0.998,
    arm: 14.0,
    lower: 33.0,
    elbow: -8.0,
    elbow_swing: 12.0,
    lean: 2.0,
    twist: 4.0,
};
const RUN: Gait = Gait {
    length: 40,
    v: 3.5,
    duty: 0.28,
    center: -0.07,
    roll: 0.5,
    toe: 35.0,
    lift: 0.24,
    peak: 0.7,
    base: -0.045,
    bob: 0.02,
    reach: 0.997,
    arm: 32.0,
    lower: 28.0,
    elbow: 30.0,
    elbow_swing: 15.0,
    lean: 8.0,
    twist: 6.0,
};
const SPRINT: Gait = Gait {
    length: 34,
    v: 6.0,
    duty: 0.21,
    center: -0.08,
    roll: 0.55,
    toe: 40.0,
    lift: 0.34,
    peak: 0.6,
    base: -0.055,
    bob: 0.025,
    reach: 0.997,
    arm: 42.0,
    lower: 24.0,
    elbow: 50.0,
    elbow_swing: 10.0,
    lean: 15.0,
    twist: 7.0,
};

type V2 = [f64; 2];

fn sub(a: V2, b: V2) -> V2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn add(a: V2, b: V2) -> V2 {
    [a[0] + b[0], a[1] + b[1]]
}

fn length(a: V2) -> f64 {
    libm::hypot(a[0], a[1])
}

fn ang(a: V2) -> f64 {
    libm::atan2(a[1], a[0])
}

fn rot(v: V2, t: f64) -> V2 {
    let (c, s) = (libm::cos(t), libm::sin(t));
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c]
}

fn wrap(mut a: f64) -> f64 {
    use std::f64::consts::PI;
    while a > PI {
        a -= 2.0 * PI;
    }
    while a < -PI {
        a += 2.0 * PI;
    }
    a
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The right leg at rest: pivots and segments as (y, z).
struct Leg {
    hip: V2,
    ball: V2,
    thigh: V2,
    shin: V2,
    foot: V2,
    lt: f64,
    ls: f64,
    max: f64,
}

impl Leg {
    fn new(rest: &Rest) -> Self {
        let thigh = sub(rest.knee, rest.hip);
        let shin = sub(rest.ankle, rest.knee);
        let foot = sub(rest.ball, rest.ankle);
        let (lt, ls) = (length(thigh), length(shin));
        Self {
            hip: rest.hip,
            ball: rest.ball,
            thigh,
            shin,
            foot,
            lt,
            ls,
            max: lt + ls,
        }
    }

    /// Thigh and calf world pitch offsets (radians) reaching `ankle`, knee forward.
    fn ik(&self, hip: V2, ankle: V2) -> (f64, f64) {
        let dv = sub(ankle, hip);
        let d = length(dv).min(self.max * 0.99995);
        let cd = ((self.lt * self.lt + d * d - self.ls * self.ls) / (2.0 * self.lt * d))
            .clamp(-1.0, 1.0);
        let psi_t = ang(dv) + libm::acos(cd);
        let knee = add(
            hip,
            [self.lt * libm::cos(psi_t), self.lt * libm::sin(psi_t)],
        );
        let psi_s = ang(sub(ankle, knee));
        (wrap(psi_t - ang(self.thigh)), wrap(psi_s - ang(self.shin)))
    }

    /// Ankle target (y, z), foot world pitch and whether planted, at leg phase `p`.
    fn foot(&self, g: &Gait, p: f64) -> (V2, f64, bool) {
        let period = f64::from(g.length) / 60.0;
        let stance = g.v * g.duty * period;
        let zf = self.hip[1] + g.center - stance / 2.0;
        let zb = zf + stance;
        let toe = g.toe.to_radians();
        let p = p.rem_euclid(1.0);
        if p < g.duty {
            let f = p / g.duty;
            let ball = [self.ball[0], zf + stance * f];
            let phi = -toe * smooth((f - (1.0 - g.roll)) / g.roll);
            return (sub(ball, rot(self.foot, phi)), phi, true);
        }
        let s = (p - g.duty) / (1.0 - g.duty);
        let off = sub([self.ball[0], zb], rot(self.foot, -toe));
        let land = sub([self.ball[0], zf], self.foot);
        let e = smooth(s);
        let y = off[0]
            + (land[0] - off[0]) * e
            + g.lift * libm::sin(std::f64::consts::PI * libm::pow(s, g.peak));
        let z = off[1] + (land[1] - off[1]) * e;
        let phi = -toe * (1.0 - smooth(s / 0.7));
        ([y, z], phi, false)
    }

    /// The hip's height at phase `p`.
    ///
    /// # Errors
    ///
    /// Fails if a planted foot is out of the leg's reach.
    fn hip_height(&self, g: &Gait, p: f64) -> anyhow::Result<f64> {
        let mut h = self.hip[0] + g.base
            - g.bob * libm::cos(4.0 * std::f64::consts::PI * (p - g.duty / 2.0));
        for q in [p, p + 0.5] {
            let (a, _, planted) = self.foot(g, q);
            if planted {
                let dz = a[1] - self.hip[1];
                let r = self.max * g.reach;
                if dz.abs() >= r {
                    bail!(
                        "the legs ({:.3} m) can't reach a planted foot {:.3} m from the hip",
                        self.max,
                        dz.abs()
                    );
                }
                h = h.min(a[0] + (r * r - dz * dz).sqrt());
            }
        }
        Ok(h)
    }
}

/// A rotation matrix (rows) turning `t` radians about the unit axis `ax`.
fn axis_angle(ax: DVec3, t: f64) -> [[f64; 3]; 3] {
    let (x, y, z) = (ax.x, ax.y, ax.z);
    let (c, s) = (libm::cos(t), libm::sin(t));
    let cc = 1.0 - c;
    [
        [c + x * x * cc, x * y * cc - z * s, x * z * cc + y * s],
        [y * x * cc + z * s, c + y * y * cc, y * z * cc - x * s],
        [z * x * cc - y * s, z * y * cc + x * s, c + z * z * cc],
    ]
}

/// (yaw, pitch, roll) in degrees of a rotation matrix, in the SPEC 9.4 convention.
fn euler_yxz(m: [[f64; 3]; 3]) -> [f64; 3] {
    let x = libm::asin((-m[1][2]).clamp(-1.0, 1.0));
    let y = libm::atan2(m[0][2], m[2][2]);
    let z = libm::atan2(m[1][0], m[1][1]);
    [y.to_degrees(), x.to_degrees(), -z.to_degrees()]
}

/// A forearm key bending the elbow `flex` degrees about its own hinge.
fn elbow(rest: &Rest, right: bool, flex: f64) -> [f64; 3] {
    let (mut up, mut lo) = (rest.upper, rest.lower);
    if right {
        up.x = -up.x;
        lo.x = -lo.x;
    }
    let ax = up.cross(lo);
    euler_yxz(axis_angle(ax / ax.length(), flex.to_radians()))
}

/// `x` to `d` decimals, without the sign of a zero.
fn num(x: f64, d: usize) -> String {
    let s = format!("{x:.d$}");
    let digits = s.trim_start_matches('-');
    if digits.chars().all(|c| c == '0' || c == '.') {
        digits.to_string()
    } else {
        s
    }
}

/// Tracks in the order first keyed: bone, whether it's a position track, keys.
type Tracks = Vec<(String, bool, Vec<(u32, [f64; 3])>)>;

fn put(tracks: &mut Tracks, bone: &str, pos: bool, t: u32, v: [f64; 3]) {
    if let Some(track) = tracks.iter_mut().find(|(b, p, _)| b == bone && *p == pos) {
        track.2.push((t, v));
    } else {
        tracks.push((bone.to_string(), pos, vec![(t, v)]));
    }
}

fn write(skeleton: &str, comment: &[String], length: u32, tracks: &Tracks) -> String {
    let mut out: String = comment.iter().map(|c| format!("// {c}\n")).collect();
    out += &format!(
        "Anim(\n    skeleton: {skeleton:?},\n    length: {length},\n    looped: true,\n    interp: Linear,\n    tracks: [\n"
    );
    for (bone, pos, keys) in tracks {
        let (kind, d) = if *pos { ("pos", 4) } else { ("rot", 2) };
        out += &format!("        (bone: {bone:?}, {kind}: [\n");
        for row in keys.chunks(4) {
            let cells: Vec<String> = row
                .iter()
                .map(|(t, v)| {
                    format!(
                        "({t}, ({}, {}, {}))",
                        num(v[0], d),
                        num(v[1], d),
                        num(v[2], d)
                    )
                })
                .collect();
            out += &format!("            {},\n", cells.join(", "));
        }
        out += "        ]),\n";
    }
    out += "    ],\n)\n";
    out
}

fn cycle(
    skeleton: &str,
    comment: &[String],
    g: &Gait,
    leg: &Leg,
    rest: &Rest,
    step: u32,
) -> anyhow::Result<String> {
    let mut tracks = Tracks::new();
    let mut ticks: Vec<u32> = (0..=g.length).step_by(step as usize).collect();
    if ticks.last() != Some(&g.length) {
        ticks.push(g.length);
    }
    for t in ticks {
        let p = f64::from(t % g.length) / f64::from(g.length);
        let hy = leg.hip_height(g, p)?;
        let hip = [hy, leg.hip[1]];
        put(&mut tracks, "pelvis", true, t, [0.0, hy - leg.hip[0], 0.0]);
        put(&mut tracks, "spine_01", false, t, [0.0, -g.lean, 0.0]);
        let c = libm::cos(2.0 * std::f64::consts::PI * p);
        put(&mut tracks, "spine_03", false, t, [g.twist * c, 0.0, 0.0]);
        put(
            &mut tracks,
            "head",
            false,
            t,
            [-g.twist * c, g.lean * 0.6, 0.0],
        );
        // The right foot lands at time 0.
        for (side, ph) in [("r", p), ("l", p + 0.5)] {
            let (a, phi, _) = leg.foot(g, ph);
            let (th, ca) = leg.ik(hip, a);
            let thigh = [0.0, th.to_degrees(), 0.0];
            put(&mut tracks, &format!("thigh_{side}"), false, t, thigh);
            let calf = [0.0, (ca - th).to_degrees(), 0.0];
            put(&mut tracks, &format!("calf_{side}"), false, t, calf);
            let foot = [0.0, (phi - ca).to_degrees(), 0.0];
            put(&mut tracks, &format!("foot_{side}"), false, t, foot);
        }
        // Arms swing against the legs: the right arm is back when the right foot lands.
        for (side, sgn) in [("r", -1.0), ("l", 1.0)] {
            let swing = g.arm * sgn * c;
            let roll = if side == "r" { g.lower } else { -g.lower };
            let upper = [0.0, swing, roll];
            put(&mut tracks, &format!("upperarm_{side}"), false, t, upper);
            let flex = g.elbow + g.elbow_swing * swing.max(0.0) / g.arm;
            let lower = elbow(rest, side == "r", flex);
            put(&mut tracks, &format!("lowerarm_{side}"), false, t, lower);
        }
    }
    Ok(write(skeleton, comment, g.length, &tracks))
}

fn idle(skeleton: &str, rest: &Rest) -> String {
    let length = 180;
    let mut tracks = Tracks::new();
    for t in (0..=length).step_by(15) {
        let ph = 2.0 * std::f64::consts::PI * f64::from(t) / f64::from(length);
        let b = 0.5 - 0.5 * libm::cos(ph); // breath: 0 out, 1 in
        let sway = libm::sin(ph);
        put(&mut tracks, "spine_02", false, t, [0.0, 1.2 * b, 0.0]);
        put(&mut tracks, "spine_03", false, t, [0.0, 0.8 * b, 0.0]);
        put(&mut tracks, "head", false, t, [sway, -1.5 * b, 0.0]);
        put(&mut tracks, "clavicle_r", false, t, [0.0, 0.0, 1.5 * b]);
        put(&mut tracks, "clavicle_l", false, t, [0.0, 0.0, -1.5 * b]);
        put(
            &mut tracks,
            "upperarm_r",
            false,
            t,
            [0.0, 1.5 * sway, 33.0 - b],
        );
        let elbow_r = elbow(rest, true, -12.0 + 2.0 * b);
        put(&mut tracks, "lowerarm_r", false, t, elbow_r);
        put(
            &mut tracks,
            "upperarm_l",
            false,
            t,
            [0.0, 1.5 * sway, -33.0 + b],
        );
        let elbow_l = elbow(rest, false, -12.0 + 2.0 * b);
        put(&mut tracks, "lowerarm_l", false, t, elbow_l);
    }
    let comment = [
        "Standing still: arms down at the sides and a slow breath (3 s) that lifts".to_string(),
        "the chest and shoulders, with a slight sway of the arms and head. The".to_string(),
        "hips and feet stay at rest. Written by oxel anims.".to_string(),
    ];
    write(skeleton, &comment, length, &tracks)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use oxel_anim::{Rig, compose, sample_clip};
    use oxel_asset::{AnimData, SkeletonId};

    use super::*;

    const DEMO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../games/demo/assets");
    /// The demo's walk, run and sprint speeds.
    const SPEEDS: [f64; 3] = [1.6, 3.5, 6.0];
    /// How far above its rest height the ball of a foot may be and still count as planted.
    const PLANTED: f64 = 0.003;
    /// Samples per tick.
    const SUB: u32 = 8;

    /// The demo's assets without their animations, built.
    fn demo() -> AssetSet {
        let (sources, binaries) =
            oxel_asset::build::read_assets(Path::new(DEMO)).expect("read the demo's assets");
        let refs: Vec<(&str, &str)> = sources
            .iter()
            .filter(|(p, _)| !p.starts_with("anim/"))
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect();
        let bins: Vec<(&str, &[u8])> = binaries
            .iter()
            .map(|(p, b)| (p.as_str(), b.as_slice()))
            .collect();
        AssetSet::build_with(&refs, &bins).expect("the demo's assets build")
    }

    /// The woman's rig and standing height.
    fn woman() -> (SkeletonData, f32) {
        let set = demo();
        let body = set
            .bodies
            .iter()
            .find(|b| b.name == "woman")
            .expect("the demo has body/woman");
        let i = usize::try_from(body.skeleton.0).expect("small");
        (set.skeletons[i].clone(), body.height)
    }

    /// `skeleton` as a hand-written skeleton file, every rest position scaled by `k`.
    fn skeleton_ron(skeleton: &SkeletonData, k: f32) -> String {
        let mut out = String::from("Skeleton(bones: [\n");
        for bone in &skeleton.bones {
            let r = &bone.rest;
            let parent = bone
                .parent
                .map(|p| format!(", parent: {:?}", skeleton.bones[p].name))
                .unwrap_or_default();
            let [x, y, z] = r.pos.map(|v| v * k);
            out += &format!(
                "    (name: {:?}{parent}, at: (pos: ({x:?}, {y:?}, {z:?}), rot: {:?}, scale: {:?})),\n",
                bone.name,
                (r.rot[0], r.rot[1], r.rot[2]),
                (r.scale[0], r.scale[1], r.scale[2]),
            );
        }
        out + "])\n"
    }

    /// The woman's rig scaled by `k`, as `skeleton/test`, with `files` as its animations.
    fn test_set(k: f32, files: &[(String, String)]) -> AssetSet {
        let (sk, _) = woman();
        let mut sources = vec![("skeleton/test.ron".to_string(), skeleton_ron(&sk, k))];
        for (name, text) in files {
            sources.push((format!("anim/{name}.ron"), text.clone()));
        }
        let refs: Vec<(&str, &str)> = sources
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect();
        AssetSet::build(&refs).unwrap_or_else(|e| panic!("{e}"))
    }

    fn anim<'s>(set: &'s AssetSet, name: &str) -> &'s AnimData {
        set.anims
            .iter()
            .find(|a| a.name == name)
            .unwrap_or_else(|| panic!("no anim {name}"))
    }

    fn bone(sk: &SkeletonData, name: &str) -> usize {
        sk.bones
            .iter()
            .position(|b| b.name == name)
            .unwrap_or_else(|| panic!("no bone {name}"))
    }

    /// Body-space positions of `bones` at clip time `t`.
    fn at(rig: &Rig, a: &AnimData, bones: &[usize], t: f64) -> Vec<DVec3> {
        let pose = sample_clip(rig, a, t).expect("sample");
        let m = compose(rig, &pose).expect("compose");
        bones.iter().map(|&b| m[b].w_axis.truncate()).collect()
    }

    /// The planted feet's backward speed over one cycle in m/s, and the share
    /// of the cycle a foot is planted, averaged over both feet.
    fn planted_speed(rig: &Rig, a: &AnimData, balls: &[usize], ground: f64) -> (f64, f64) {
        let n = a.length * SUB;
        let dt = 1.0 / f64::from(SUB);
        let (mut back, mut time, mut planted) = (0.0, 0.0, 0u32);
        for i in 0..n {
            let t = f64::from(i) * dt;
            let p0 = at(rig, a, balls, t);
            let p1 = at(rig, a, balls, t + dt);
            for (q0, q1) in p0.iter().zip(&p1) {
                if q0.y <= ground + PLANTED && q1.y <= ground + PLANTED {
                    back += q1.z - q0.z;
                    time += dt / 60.0;
                    planted += 1;
                }
            }
        }
        let share = f64::from(planted) / f64::from(n * 2);
        (back / time, share)
    }

    fn close2(a: [f64; 2], b: [f64; 2], tol: f64) -> bool {
        (a[0] - b[0]).abs() <= tol && (a[1] - b[1]).abs() <= tol
    }

    #[test]
    fn rest_positions_come_from_the_body() {
        let (sk, height) = woman();
        let r = rest(&sk).expect("the woman has every bone");
        // The rest positions gen_anims.py hard-coded for the woman, to 3 decimals.
        let tol = 0.0006;
        assert!(close2(r.hip, [0.925, 0.102], tol), "{:?}", r.hip);
        assert!(close2(r.knee, [0.508, 0.067], tol), "{:?}", r.knee);
        assert!(close2(r.ankle, [0.074, 0.083], tol), "{:?}", r.ankle);
        assert!(close2(r.ball, [0.010, -0.042], tol), "{:?}", r.ball);
        let up = DVec3::new(-0.172, -0.193, -0.001);
        let lo = DVec3::new(-0.130, -0.133, -0.174);
        assert!((r.upper - up).abs().max_element() <= tol, "{}", r.upper);
        assert!((r.lower - lo).abs().max_element() <= tol, "{}", r.lower);
        // A body scaled to 1.5 m has its pivots scaled with it.
        let k = 1.5 / height;
        let set = test_set(k, &[]);
        let small = rest(&set.skeletons[0]).expect("the scaled rig has every bone");
        let k = f64::from(k);
        for (a, b) in [
            (small.hip, r.hip),
            (small.knee, r.knee),
            (small.ankle, r.ankle),
            (small.ball, r.ball),
        ] {
            assert!(
                close2(a, [b[0] * k, b[1] * k], 1e-5),
                "{a:?} vs {b:?} * {k}"
            );
        }
        assert!((small.upper - r.upper * k).length() < 1e-5);
    }

    #[test]
    fn strides_match_the_speeds_and_cycles_loop_on_any_body() {
        let (_, height) = woman();
        // The woman's planted-foot speeds from gen_anims.py's cycles, measured
        // by the demo's anims test before the port.
        let python = [1.584, 3.460, 5.893];
        for (label, k) in [
            ("woman", 1.0),
            ("1.5 m", 1.5 / height),
            ("1.4 m", 1.4 / height),
            ("2.1 m", 2.1 / height),
        ] {
            // Generated on the scaled rig, not the woman's.
            let rig_only = test_set(k, &[]);
            let files = cycles("test", &rig_only.skeletons[0], SPEEDS).expect("cycles");
            let set = test_set(k, &files);
            let sk = &set.skeletons[0];
            let rig = Rig::new(SkeletonId(0), sk);
            let balls = [bone(sk, "ball_l"), bone(sk, "ball_r")];
            let rest_balls = at(&rig, anim(&set, "idle"), &balls, 0.0);
            let ground = rest_balls[0].y.min(rest_balls[1].y);
            for ((name, speed), before) in ["walk", "run", "sprint"].iter().zip(SPEEDS).zip(python)
            {
                let a = anim(&set, name);
                let (measured, share) = planted_speed(&rig, a, &balls, ground);
                println!(
                    "{label} {name}: planted {:.0}%, foot speed {measured:.3} m/s for {speed} m/s",
                    share * 100.0
                );
                assert!(share > 0.15, "{label} {name}: the feet are barely planted");
                assert!(
                    (measured - speed).abs() <= 0.15 * speed,
                    "{label} {name}: the planted foot moves back at {measured:.3} m/s, not {speed}"
                );
                if label == "woman" {
                    assert!(
                        (measured - before).abs() <= 0.02 * before,
                        "{name}: {measured:.3} m/s, but gen_anims.py's moved at {before}"
                    );
                }
            }
            let all: Vec<usize> = (0..rig.len()).collect();
            for name in ["idle", "walk", "run", "sprint"] {
                let a = anim(&set, name);
                assert!(a.looped, "{name}");
                for track in &a.tracks {
                    for keys in [&track.rot, &track.pos] {
                        let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
                            continue;
                        };
                        assert_eq!((first.tick, last.tick), (0, a.length), "{name}");
                        assert_eq!(
                            first.value, last.value,
                            "{label} {name}: bone {}",
                            track.bone
                        );
                    }
                }
                let end = at(&rig, a, &all, f64::from(a.length) - 1e-6);
                let start = at(&rig, a, &all, 0.0);
                for (e, s) in end.iter().zip(&start) {
                    assert!((*e - *s).length() < 1e-4, "{label} {name}: {e} vs {s}");
                }
            }
        }
    }

    #[test]
    fn a_rig_without_the_bones_fails_clearly() {
        let (mut sk, _) = woman();
        for b in &mut sk.bones {
            match b.name.as_str() {
                "calf_r" => b.name = "shin_r".into(),
                "ball_l" => b.name = "toe_l".into(),
                _ => {}
            }
        }
        let e = cycles("woman", &sk, SPEEDS).expect_err("two bones are missing");
        assert_eq!(
            e.to_string(),
            "the rig lacks 2 of MPFB's game-engine bones the cycles need: calf_r, ball_l"
        );
    }

    #[test]
    fn speeds_are_checked() {
        for (speeds, ok) in [
            (&[1.6, 3.5, 6.0][..], true),
            (&[1.6, 3.5][..], false),
            (&[1.6, 3.5, 6.0, 8.0][..], false),
            (&[0.0, 3.5, 6.0][..], false),
            (&[1.6, 1.6, 6.0][..], false),
            (&[1.6, 3.5, f64::INFINITY][..], false),
        ] {
            assert_eq!(check_speeds(speeds).is_ok(), ok, "{speeds:?}");
        }
    }

    #[test]
    fn numbers_drop_the_sign_of_zero() {
        for (x, d, want) in [
            (-0.00001, 4, "0.0000"),
            (-0.0, 2, "0.00"),
            (-0.5, 2, "-0.50"),
            (1.23456, 4, "1.2346"),
        ] {
            assert_eq!(num(x, d), want);
        }
    }

    #[test]
    fn the_command_writes_the_demo_cycles_byte_for_byte() {
        let dir = tempfile::tempdir().expect("temp dir");
        let args = |out: &Path| AnimsArgs {
            assets: DEMO.into(),
            body: "body/woman".into(),
            speeds: SPEEDS.to_vec(),
            out: out.to_path_buf(),
        };
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        run(&args(&a)).expect("first run");
        run(&args(&b)).expect("second run");
        for name in ["idle", "walk", "run", "sprint"] {
            let file = format!("{name}.ron");
            let first = std::fs::read(a.join(&file)).expect("written");
            assert_eq!(first, std::fs::read(b.join(&file)).expect("written"));
            // The committed cycles are the command's output (make anims).
            let committed = std::fs::read(Path::new(DEMO).join("anim").join(&file))
                .expect("the demo has the cycle");
            assert!(first == committed, "anim/{file} is stale: run make anims");
        }
        let e = run(&AnimsArgs {
            body: "body/nobody".into(),
            ..args(&a)
        })
        .expect_err("no such body");
        assert!(e.to_string().ends_with("has no body/nobody.ron"), "{e}");
    }
}
