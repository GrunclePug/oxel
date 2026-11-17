//! `oxel anims`: humanoid gait cycles and quadruped gaits and lunge as text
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
    /// Speeds in m/s: humanoid walk, run, sprint; quadruped walk, run.
    #[arg(long, value_delimiter = ',', required = true)]
    pub speeds: Vec<f64>,
    /// Output directory. Creature clip names are prefixed with the body name.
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
    let files = match body.rig {
        oxel_asset::format::RigKind::Humanoid => {
            cycles(name, skeleton, check_speeds(&args.speeds)?)
        }
        oxel_asset::format::RigKind::Quadruped => creature_cycles(name, skeleton, &args.speeds),
    }
    .with_context(|| format!("body/{name}"))?;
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

/// The clips on `skeleton` (named `name`) at the walk, run and sprint
/// `speeds` (m/s): (file name, RON text) for idle, walk, run and sprint, then
/// the jump takeoff, rising, falling and landing clips and the ledge climb.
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
    for (file, length, bend, reach) in [
        ("z_jump_takeoff", 8, -12.0, 12.0),
        ("z_jump_rising", 12, -24.0, 20.0),
        ("z_jump_falling", 12, -10.0, 30.0),
        ("z_jump_landing", 8, -18.0, 10.0),
        ("z_ledge_climb", 36, -45.0, 60.0),
    ] {
        let mut tracks = Tracks::new();
        for t in 0..=length {
            let phase = f64::from(t) / f64::from(length);
            let weight = if file == "z_ledge_climb" || file == "z_jump_landing" {
                libm::sin(std::f64::consts::PI * phase)
            } else {
                1.0
            };
            for side in ["l", "r"] {
                put(
                    &mut tracks,
                    &format!("thigh_{side}"),
                    false,
                    t,
                    [0.0, bend * weight, 0.0],
                );
                put(
                    &mut tracks,
                    &format!("calf_{side}"),
                    false,
                    t,
                    [0.0, -bend * weight, 0.0],
                );
                let sign = if side == "r" { 1.0 } else { -1.0 };
                put(
                    &mut tracks,
                    &format!("upperarm_{side}"),
                    false,
                    t,
                    [0.0, reach * weight, sign * 25.0],
                );
                put(
                    &mut tracks,
                    &format!("lowerarm_{side}"),
                    false,
                    t,
                    elbow(&rest, side == "r", -25.0 * weight),
                );
            }
        }
        out.push((
            file.to_string(),
            write(
                name,
                &["Jump and ledge movement, written by oxel anims.".to_string()],
                length,
                &tracks,
            )
            .replacen("looped: true", "looped: false", 1),
        ));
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

/// Strike tick in the generated non-looping creature lunge (60 Hz).
/// Written as the `strike` asset event; consumers read the built clip events.
pub const CREATURE_STRIKE_TICK: u32 = 18;

const FEET: [&str; 4] = ["fl", "fr", "hl", "hr"];

/// Generates idle, lateral walk, diagonal trot and lunge on a quadruped rig.
/// Names are body-prefixed. Speeds are walk and run in m/s.
///
/// # Errors
/// Returns an error for invalid speeds, missing rig bones or unreachable strides.
pub fn creature_cycles(
    name: &str,
    skeleton: &SkeletonData,
    speeds: &[f64],
) -> anyhow::Result<Vec<(String, String)>> {
    let &[walk, run] = speeds else {
        bail!("quadruped --speeds takes two speeds in m/s (walk, run)");
    };
    if !(walk.is_finite() && run.is_finite() && walk > 0.0 && run > walk) {
        bail!("quadruped --speeds must be finite, positive and rising: walk < run");
    }
    let mut world: Vec<DMat4> = Vec::new();
    for bone in &skeleton.bones {
        let r = &bone.rest;
        world.push(
            bone.parent.map_or(DMat4::IDENTITY, |p| world[p])
                * DMat4::from_scale_rotation_translation(
                    DVec3::from_array(r.scale.map(f64::from)),
                    r.rotation(),
                    r.position(),
                ),
        );
    }
    let at = |name: &str| -> anyhow::Result<V2> {
        let i = skeleton
            .bones
            .iter()
            .position(|b| b.name == name)
            .with_context(|| format!("quadruped rig lacks {name}"))?;
        let p = world[i].w_axis;
        Ok([p.y, p.z])
    };
    for b in [
        "pelvis", "spine_01", "spine_02", "spine_03", "neck", "head", "jaw", "tail_01", "tail_02",
        "tail_03",
    ] {
        at(b)?;
    }
    let mut legs = Vec::new();
    for side in FEET {
        legs.push(Leg::new(&Rest {
            hip: at(&format!("upperleg_{side}"))?,
            knee: at(&format!("lowerleg_{side}"))?,
            ankle: at(&format!("foot_{side}"))?,
            ball: at(&format!("toe_{side}"))?,
            upper: DVec3::ZERO,
            lower: DVec3::ZERO,
        }));
    }
    let scale = legs.iter().map(|l| l.max).fold(f64::INFINITY, f64::min);
    let mut files = Vec::new();
    for (clip, ticks, speed, duty, phases) in [
        ("idle", 180, 0.0, 1.0, [0.0; 4]),
        // Touchdown order: hind left, front left, hind right, front right.
        ("walk", 48, walk, 0.65, [0.75, 0.25, 0.0, 0.5]),
        ("run", 30, run, 0.45, [0.0, 0.5, 0.5, 0.0]),
        ("lunge", 48, 0.0, 1.0, [0.0; 4]),
    ] {
        let moving = speed > 0.0;
        let stride = speed * duty * f64::from(ticks) / 60.0;
        // Spend at most 3 cm of standing height. Small bodies also pitch the
        // chest slightly, using the existing spine pivot to reach transitions.
        let drop = if moving { -0.03 } else { 0.0 };
        let pitch: f64 = if moving {
            -6.0 * ((0.8 - scale) / 0.2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let pivot = at("spine_01")?;
        let mut tracks = Tracks::new();
        for tick in 0..=ticks {
            let p = f64::from(tick % ticks) / f64::from(ticks);
            // A small 45-tick head/tail sway accompanies resting breathing.
            // The independent chest breath retains its 180-tick period.
            let wave =
                libm::sin(2.0 * std::f64::consts::PI * p * if clip == "idle" { 4.0 } else { 1.0 });
            // Reduce the excursion near the turning points without increasing
            // the derivative above the plain sine: atan(k*x)/k has slope <= 1.
            let wave = if clip == "idle" {
                libm::atan(1.5 * wave) / 1.5
            } else {
                wave
            };
            let spring = if clip == "lunge" {
                let t = f64::from(tick);
                let envelope = if tick <= CREATURE_STRIKE_TICK {
                    smooth(t / f64::from(CREATURE_STRIKE_TICK))
                } else {
                    1.0 - smooth(
                        (t - f64::from(CREATURE_STRIKE_TICK))
                            / f64::from(ticks - CREATURE_STRIKE_TICK),
                    )
                };
                let square = envelope * envelope;
                square * square
            } else {
                0.0
            };
            put(
                &mut tracks,
                "pelvis",
                true,
                tick,
                [0.0, drop + scale * 0.05 * spring, -scale * 0.18 * spring],
            );
            let breath = if clip == "idle" {
                0.003 * (1.0 - libm::cos(2.0 * std::f64::consts::PI * p))
            } else {
                0.0
            };
            put(&mut tracks, "spine_01", false, tick, [0.0, pitch, 0.0]);
            put(&mut tracks, "spine_02", true, tick, [0.0, breath, 0.0]);
            put(
                &mut tracks,
                "head",
                false,
                tick,
                [wave * 1.5, -12.0 * spring, 0.0],
            );
            put(&mut tracks, "jaw", false, tick, [0.0, -24.0 * spring, 0.0]);
            for (i, bone) in ["tail_01", "tail_02", "tail_03"].iter().enumerate() {
                put(
                    &mut tracks,
                    bone,
                    false,
                    tick,
                    [
                        wave * (3.0 + f64::from(u32::try_from(i).expect("three tail bones"))),
                        -8.0 * spring,
                        0.0,
                    ],
                );
            }
            for ((leg, side), phase) in legs.iter().zip(FEET).zip(phases) {
                // Cancel chest breathing at the shoulders so idle feet stay planted.
                put(
                    &mut tracks,
                    &format!("upperleg_{side}"),
                    true,
                    tick,
                    [0.0, if side.starts_with('f') { -breath } else { 0.0 }, 0.0],
                );
                let (upper, lower, foot_pitch) = if moving {
                    let q = (p + phase).rem_euclid(1.0);
                    let (z, lift) = if q < duty {
                        // Begin the millimetric heel lift while still moving at
                        // stance speed. One tick inside contact stays below 1 mm.
                        let edge = q.min(duty - q) * f64::from(ticks);
                        let lift = if edge < 1.0 {
                            0.003 - 0.00205 * edge
                        } else if edge < 2.0 {
                            0.00095 * (2.0 - edge) * (2.0 - edge)
                        } else {
                            0.0
                        };
                        (-stride / 2.0 + speed * q * f64::from(ticks) / 60.0, lift)
                    } else {
                        let s = (q - duty) / (1.0 - duty);
                        let tangent = speed * (1.0 - duty) * f64::from(ticks) / 60.0;
                        let edge = if clip == "walk" { 1.0 } else { 0.6 }
                            / ((1.0 - duty) * f64::from(ticks));
                        // Retain the stance tangent across the key interval at
                        // each contact, then use a Hermite return between them.
                        let middle = ((s - edge) / (1.0 - 2.0 * edge)).clamp(0.0, 1.0);
                        let span = stride + 2.0 * tangent * edge;
                        let z = if s < edge {
                            stride / 2.0 + tangent * s
                        } else if s > 1.0 - edge {
                            -stride / 2.0 + tangent * (s - 1.0)
                        } else {
                            span * (0.5 - smooth(middle))
                                + tangent
                                    * (1.0 - 2.0 * edge)
                                    * middle
                                    * (1.0 - middle)
                                    * (1.0 - 2.0 * middle)
                        };
                        let distance = s.min(1.0 - s) * (1.0 - duty) * f64::from(ticks);
                        let arc = libm::sin(std::f64::consts::PI * s);
                        let lift = 0.003 + 0.002 * distance.min(1.0) + scale * 0.24 * (arc * arc);
                        (z, lift)
                    };
                    let hip = add(
                        if side.starts_with('f') {
                            add(pivot, rot(sub(leg.hip, pivot), pitch.to_radians()))
                        } else {
                            leg.hip
                        },
                        [drop, 0.0],
                    );
                    let toe = [leg.ball[0] + lift, leg.hip[1] + z];
                    let ray = sub(toe, hip);
                    // Articulate the paw toward the hip-to-toe line for reach.
                    // Taller legs can keep a flatter paw. A smooth angle avoids
                    // a knee/ankle kink when a reach constraint becomes active.
                    let foot_angle = ang(ray) + 0.4 + 1.5 * (scale - 0.6).max(0.0);
                    let ankle = sub(
                        toe,
                        [
                            length(leg.foot) * libm::cos(foot_angle),
                            length(leg.foot) * libm::sin(foot_angle),
                        ],
                    );
                    let dv = sub(ankle, hip);
                    let d = length(dv);
                    if d >= leg.max || d <= (leg.lt - leg.ls).abs() {
                        bail!(
                            "{clip} speed {speed} m/s: {side} leg cannot reach at tick {tick}: ankle {ankle:?}, toe {toe:?}, hip {hip:?}, d {d}, max {}",
                            leg.max
                        );
                    }
                    let c = ((leg.lt * leg.lt + d * d - leg.ls * leg.ls) / (2.0 * leg.lt * d))
                        .clamp(-1.0, 1.0);
                    let bend = if leg.thigh[0] * leg.shin[1] - leg.thigh[1] * leg.shin[0] > 0.0 {
                        -1.0
                    } else {
                        1.0
                    };
                    let a = ang(dv) + bend * libm::acos(c);
                    let knee = add(hip, [leg.lt * libm::cos(a), leg.lt * libm::sin(a)]);
                    (
                        wrap(a - ang(leg.thigh)).to_degrees(),
                        wrap(ang(sub(ankle, knee)) - ang(leg.shin)).to_degrees(),
                        wrap(foot_angle - ang(leg.foot)).to_degrees(),
                    )
                } else if side.starts_with('f') {
                    (spring * -12.0, spring * 15.0, 0.0)
                } else {
                    (spring * -8.0, spring * -10.0, 0.0)
                };
                put(
                    &mut tracks,
                    &format!("upperleg_{side}"),
                    false,
                    tick,
                    [
                        0.0,
                        upper
                            - if moving && side.starts_with('f') {
                                pitch
                            } else {
                                0.0
                            },
                        0.0,
                    ],
                );
                put(
                    &mut tracks,
                    &format!("lowerleg_{side}"),
                    false,
                    tick,
                    [0.0, lower - upper, 0.0],
                );
                put(
                    &mut tracks,
                    &format!("foot_{side}"),
                    false,
                    tick,
                    [0.0, foot_pitch - lower, 0.0],
                );
            }
        }
        let mut comment = vec![format!(
            "Quadruped {clip}, speed {speed} m/s. Written by oxel anims."
        )];
        if clip == "lunge" {
            comment.push(format!(
                "strike_tick: {CREATURE_STRIKE_TICK} (60 Hz, non-looping; returns to stance)."
            ));
        }
        let mut text = write(name, &comment, ticks, &tracks);
        // A track can contain both position and rotation keys. The humanoid
        // writer has historically emitted one channel per bone.
        for side in FEET {
            text = text.replace(
                &format!("        ]),\n        (bone: \"upperleg_{side}\", rot: ["),
                "        ], rot: [",
            );
        }
        if clip == "lunge" {
            text = text.replacen("looped: true", "looped: false", 1);
            text = text.replacen(
                "    tracks: [",
                &format!("    events: [({CREATURE_STRIKE_TICK}, \"strike\")],\n    tracks: ["),
                1,
            );
        }
        files.push((format!("{name}_{clip}"), text));
    }
    Ok(files)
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
        // The rest positions measured from the fitted woman, to 3 decimals.
        let tol = 0.0006;
        assert!(close2(r.hip, [0.870, 0.089], tol), "{:?}", r.hip);
        assert!(close2(r.knee, [0.476, 0.057], tol), "{:?}", r.knee);
        assert!(close2(r.ankle, [0.073, 0.076], tol), "{:?}", r.ankle);
        assert!(close2(r.ball, [0.012, -0.040], tol), "{:?}", r.ball);
        let up = DVec3::new(-0.167, -0.183, -0.004);
        let lo = DVec3::new(-0.117, -0.128, -0.144);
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

    fn creature_set(sk: &SkeletonData, files: &[(String, String)]) -> AssetSet {
        let mut sources = vec![("skeleton/test.ron".to_string(), skeleton_ron(sk, 1.0))];
        sources.extend(
            files
                .iter()
                .map(|(n, s)| (format!("anim/{n}.ron"), s.clone())),
        );
        let refs: Vec<_> = sources
            .iter()
            .map(|(n, s)| (n.as_str(), s.as_str()))
            .collect();
        AssetSet::build(&refs).expect("creature clips build")
    }

    #[test]
    fn creature_feet_loops_strike_and_crossfades() {
        creature_checks(true);
    }

    #[test]
    fn creature_crossfades_independent() {
        creature_checks(false);
    }

    fn creature_checks(feet: bool) {
        let demo = demo();
        let body = demo
            .bodies
            .iter()
            .find(|b| b.name == "yard_wolf")
            .expect("wolf");
        let original = &demo.skeletons[usize::try_from(body.skeleton.0).expect("index")];
        for (height, extent) in [
            (0.6, 0.8),
            (
                body.shoulder_height.expect("height"),
                body.body_length.expect("length"),
            ),
            (1.0, 2.5),
        ] {
            // Independently scale shoulder height and total length to the
            // supported endpoints, preserving each rest bone orientation.
            let mut sk = original.clone();
            let sy = f64::from(height / body.shoulder_height.expect("height"));
            let sz = f64::from(extent / body.body_length.expect("length"));
            let mut world: Vec<DMat4> = Vec::new();
            let mut scaled: Vec<DMat4> = Vec::new();
            for b in &mut sk.bones {
                let local = DMat4::from_scale_rotation_translation(
                    DVec3::from_array(b.rest.scale.map(f64::from)),
                    b.rest.rotation(),
                    b.rest.position(),
                );
                let w = b.parent.map_or(DMat4::IDENTITY, |i| world[i]) * local;
                let mut target = w;
                target.w_axis.y *= sy;
                target.w_axis.z *= sz;
                let new_local = b.parent.map_or(DMat4::IDENTITY, |i| scaled[i].inverse()) * target;
                b.rest.pos = new_local.w_axis.truncate().as_vec3().to_array();
                world.push(w);
                scaled.push(target);
            }
            let files = creature_cycles("test", &sk, &[1.0, 2.5]).expect("gaits");
            assert_eq!(
                files,
                creature_cycles("test", &sk, &[1.0, 2.5]).expect("repeat")
            );
            let set = creature_set(&sk, &files);
            // Pin the resting period independently of the crossfade bound:
            // the old 20-tick swish must fail even when its fades pass.
            let idle = anim(&set, "test_idle");
            for bone in ["head", "tail_01", "tail_02", "tail_03"] {
                let index = set.skeletons[0]
                    .bones
                    .iter()
                    .position(|b| b.name == bone)
                    .expect("bone");
                let keys = &idle
                    .tracks
                    .iter()
                    .find(|track| track.bone == index)
                    .expect("sway track")
                    .rot;
                // Recorded HEAD 20-tick swish peaks: head 0.46 degrees/tick,
                // tail_03 1.55. Also cap speed at the plain 45-tick sine
                // derivative, so easing cannot inflate the fade reference.
                let amplitude = match bone {
                    "head" => 1.5,
                    "tail_01" => 3.0,
                    "tail_02" => 4.0,
                    _ => 5.0,
                };
                let peak = keys
                    .windows(2)
                    .map(|k| f64::from((k[1].value[0] - k[0].value[0]).abs()))
                    .fold(0.0_f64, f64::max);
                assert!(
                    peak <= amplitude * std::f64::consts::TAU / 45.0 + 0.01,
                    "plain sine speed cap: {bone}: {peak}"
                );
                let old_peak = match bone {
                    "head" => 0.46,
                    "tail_01" => 0.93,
                    "tail_02" => 1.24,
                    _ => 1.55,
                };
                assert!(peak < old_peak, "slower than recorded 20-tick swish");
                for tick in 0..135 {
                    assert_eq!(
                        keys[tick].value,
                        keys[tick + 45].value,
                        "45 tick {bone} sway"
                    );
                }
                // The eased sway peaks at amplitude * atan(1.5) / 1.5; require most
                // of each bone's own excursion, so a shrunken swing fails.
                let excursion = amplitude * libm::atan(1.5) / 1.5;
                assert!(
                    f64::from(keys[11].value[0]) > 0.75 * excursion,
                    "visible resting sway: {bone}"
                );
                assert!(
                    f64::from(keys[34].value[0]) < -0.75 * excursion,
                    "full resting cycle: {bone}"
                );
            }
            let sk = &set.skeletons[0];
            let rig = Rig::new(SkeletonId(0), sk);
            let all: Vec<_> = (0..rig.len()).collect();
            for a in &set.anims {
                if !feet {
                    continue;
                }
                assert_eq!(a.looped, a.name != "test_lunge");
                for track in &a.tracks {
                    for keys in [&track.pos, &track.rot] {
                        if let (Some(first), Some(last)) = (keys.first(), keys.last()) {
                            assert_eq!((first.tick, last.tick), (0, a.length));
                            assert_eq!(first.value, last.value, "{}", a.name);
                        }
                    }
                }
                for side in FEET {
                    let foot = bone(sk, &format!("toe_{side}"));
                    if a.name == "test_lunge" {
                        continue;
                    }
                    let rest = compose(&rig, &rig.rest()).expect("rest")[foot].w_axis.y;
                    let mut count = 0u32;
                    let mut interior = 0u32;
                    let mut worst: f64 = 0.0;
                    let mut worst_phase = 0.0;
                    let rest_pose = compose(&rig, &rig.rest()).expect("rest");
                    let hip = bone(sk, &format!("upperleg_{side}"));
                    let knee = bone(sk, &format!("lowerleg_{side}"));
                    let ankle = bone(sk, &format!("foot_{side}"));
                    let reach = (rest_pose[hip].w_axis - rest_pose[knee].w_axis).length()
                        + (rest_pose[knee].w_axis - rest_pose[ankle].w_axis).length();
                    let mut margin = f64::INFINITY;
                    let mut reach_pose = String::new();
                    for i in 0..a.length * SUB {
                        let t = f64::from(i) / f64::from(SUB);
                        if a.name == "test_walk" || a.name == "test_run" {
                            let pose = at(&rig, a, &[hip, ankle, foot], t);
                            let remaining = reach - (pose[1] - pose[0]).length();
                            assert!(
                                remaining > 0.0,
                                "runtime ankle reach {} {side} at {t}: {remaining}",
                                a.name
                            );
                            assert!(
                                pose[2].y >= rest - PLANTED,
                                "toe penetrated ground {} {side} at {t}",
                                a.name
                            );
                            if remaining < margin {
                                margin = remaining;
                                let foot_angle =
                                    libm::atan2(pose[2].z - pose[1].z, pose[2].y - pose[1].y)
                                        .to_degrees();
                                reach_pose = format!(
                                    "tick {t}, ankle {:?}, foot angle {foot_angle:.3} deg, toe clearance {:.6}",
                                    pose[1],
                                    pose[2].y - rest
                                );
                            }
                        }
                        let p = at(&rig, a, &[foot], t)[0];
                        let q = at(&rig, a, &[foot], t + 1.0 / f64::from(SUB))[0];
                        if a.name == "test_walk" || a.name == "test_run" {
                            let index = FEET.iter().position(|s| *s == side).expect("foot");
                            let (duty, offset) = if a.name == "test_walk" {
                                (0.65, [0.75, 0.25, 0.0, 0.5][index])
                            } else {
                                (0.45, [0.0, 0.5, 0.5, 0.0][index])
                            };
                            let phase =
                                (t + offset * f64::from(a.length)).rem_euclid(f64::from(a.length));
                            if phase >= 1.0
                                && phase + 1.0 / f64::from(SUB) <= duty * f64::from(a.length) - 1.0
                            {
                                assert!(
                                    (p.y - rest).abs() <= 0.001 && (q.y - rest).abs() <= 0.001,
                                    "interior {} {side} t {t}: {} {}",
                                    a.name,
                                    p.y - rest,
                                    q.y - rest
                                );
                                interior += 1;
                            }
                        }
                        if p.y <= rest + PLANTED && q.y <= rest + PLANTED {
                            assert!(
                                p.y >= rest - PLANTED && q.y >= rest - PLANTED,
                                "stance left ground {} {side} at {t}: {} {} vs {rest}",
                                a.name,
                                p.y,
                                q.y
                            );
                            let v = if a.name == "test_walk" {
                                1.0
                            } else if a.name == "test_run" {
                                2.5
                            } else {
                                0.0
                            };
                            let error = ((q - p) * (60.0 * f64::from(SUB)) - DVec3::Z * v).length();
                            if error > worst {
                                worst = error;
                                worst_phase = t;
                            }
                            count += 1;
                        }
                    }
                    let share = f64::from(count) / f64::from(a.length * SUB);
                    if a.name != "test_idle" {
                        println!(
                            "reach {height}/{extent} {} {side}: margin {margin:.6}, {reach_pose}",
                            a.name
                        );
                    }
                    if a.name != "test_idle" {
                        assert!(f64::from(interior) / f64::from(a.length * SUB) >= 0.25);
                    }
                    println!(
                        "{height}/{extent} {} {side}: stance {share:.3}, max velocity error {worst:.4} at {worst_phase}",
                        a.name
                    );
                    assert!(
                        share >= 0.25,
                        "each foot must have a measured stance interval"
                    );
                    let bound = if a.name == "test_idle" {
                        0.03
                    } else if a.name == "test_walk" {
                        0.15
                    } else {
                        0.375
                    };
                    assert!(worst <= bound, "{} {side}: {worst}", a.name);
                }
                if a.name == "test_walk" || a.name == "test_run" {
                    let pelvis = bone(sk, "pelvis");
                    let idle_y = at(&rig, anim(&set, "test_idle"), &[pelvis], 0.0)[0].y;
                    for i in 0..=a.length * SUB {
                        let y = at(&rig, a, &[pelvis], f64::from(i) / f64::from(SUB))[0].y;
                        assert!(
                            (y - idle_y).abs() <= 0.03001,
                            "{} pelvis drop {}",
                            a.name,
                            y - idle_y
                        );
                    }
                }
            }
            // All ordered clip pairs, 8 source and target phases, advancing
            // both clips through 8- and 12-tick linear crossfades. Bound measures
            // every composed joint, including the first and final fade steps.
            let mut largest: f64 = 0.0;
            let mut failures = Vec::new();
            for from in &set.anims {
                if feet {
                    continue;
                }
                for to in &set.anims {
                    let mut clip_step: f64 = 0.0;
                    for clip in [from, to] {
                        for i in 0..clip.length * SUB {
                            let t = f64::from(i) / f64::from(SUB);
                            for (p, q) in
                                at(&rig, clip, &all, t)
                                    .iter()
                                    .zip(at(&rig, clip, &all, t + 1.0))
                            {
                                clip_step = clip_step.max((*p - q).length());
                            }
                        }
                    }
                    for fade in [8, 12] {
                        let mut pair_largest: f64 = 0.0;
                        let mut worst_pose = String::new();
                        for fp in 0..8 {
                            for tp in 0..8 {
                                let mut previous: Option<Vec<DVec3>> = None;
                                for t in 0..=fade {
                                    let a = sample_clip(
                                        &rig,
                                        from,
                                        f64::from(fp * from.length) / 8.0 + f64::from(t),
                                    )
                                    .expect("source");
                                    let b = sample_clip(
                                        &rig,
                                        to,
                                        f64::from(tp * to.length) / 8.0 + f64::from(t),
                                    )
                                    .expect("target");
                                    let pose = oxel_anim::crossfade(
                                        &a,
                                        &b,
                                        f64::from(t) / f64::from(fade),
                                    )
                                    .expect("fade");
                                    let now: Vec<_> = compose(&rig, &pose)
                                        .expect("compose")
                                        .iter()
                                        .map(|m| m.w_axis.truncate())
                                        .collect();
                                    if let Some(prev) = previous {
                                        for (joint, (p, q)) in now.iter().zip(&prev).enumerate() {
                                            let step = (*p - *q).length();
                                            if step > pair_largest {
                                                pair_largest = step;
                                                worst_pose = format!(
                                                    "{} phases {fp}/{tp} fade tick {t}: {q:?} -> {p:?}",
                                                    sk.bones[joint].name
                                                );
                                            }
                                        }
                                    }
                                    previous = Some(now);
                                }
                            }
                        }
                        println!(
                            "{} -> {} fade {fade}: step {pair_largest:.5}, clip {clip_step:.5}",
                            from.name, to.name
                        );
                        if pair_largest > 1.5 * clip_step {
                            failures.push(format!("{} -> {} fade {fade}: {pair_largest} > 1.5 * {clip_step}; {worst_pose}",from.name,to.name));
                        }
                        largest = largest.max(pair_largest);
                    }
                }
            }
            if !feet {
                println!("{height}/{extent}: largest crossfade joint step {largest:.5} m");
            }
            assert!(failures.is_empty(), "{}", failures.join("\n"));
            let lunge = anim(&set, "test_lunge");
            let start = at(&rig, lunge, &all, 0.0);
            let end = at(&rig, lunge, &all, f64::from(lunge.length));
            assert_eq!(start, end);
            let rest_positions: Vec<_> = compose(&rig, &rig.rest())
                .expect("rest pose")
                .iter()
                .map(|m| m.w_axis.truncate())
                .collect();
            for (a, b) in start.iter().zip(rest_positions) {
                // Sampling normalizes keyed rest quaternions; FK can differ
                // from the unkeyed rest pose by floating point roundoff.
                assert!((*a - b).length() < 1e-12);
            }
            let strike = at(
                &rig,
                lunge,
                &[bone(sk, "head")],
                f64::from(CREATURE_STRIKE_TICK),
            )[0];
            assert!(strike.z < start[bone(sk, "head")].z - 0.1);
            assert!(files[3].1.contains("strike_tick: 18"));
            assert_eq!(lunge.events, [(CREATURE_STRIKE_TICK, "strike".into())]);
            assert!(
                set.anims
                    .iter()
                    .filter(|a| a.name != "test_lunge")
                    .all(|a| a.events.is_empty())
            );
            assert!(
                creature_cycles("test", sk, &[10.0, 20.0])
                    .expect_err("unreachable")
                    .to_string()
                    .contains("reach")
            );
            for speeds in [
                &[1.0][..],
                &[2.0, 1.0],
                &[f64::NAN, 2.0],
                &[1.0, f64::INFINITY],
            ] {
                assert!(creature_cycles("test", sk, speeds).is_err());
            }
            let mut missing = sk.clone();
            missing.bones[bone(sk, "toe_fl")].name = "missing".into();
            assert!(
                creature_cycles("test", &missing, &[1.0, 2.5])
                    .expect_err("missing toe")
                    .to_string()
                    .contains("toe_fl")
            );
        }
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
        // Fingerprints of the unchanged human files whose pre-edit SHA-256
        // baselines are recorded in docs/creatures.md. Regenerating the
        // committed clips cannot silently redefine this regression baseline.
        for (name, baseline) in [
            ("idle", 0xe26c3ed75985c940u64),
            ("walk", 0x1ea454390a84f2c9),
            ("run", 0xec3bb4b0ab23b115),
            ("sprint", 0x39d7f84093b913cc),
        ] {
            let file = format!("{name}.ron");
            let first = std::fs::read(a.join(&file)).expect("written");
            let fingerprint = first.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
                (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
            });
            assert_eq!(fingerprint, baseline, "human {name} changed");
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

    #[test]
    fn creature_command_is_repeatable_and_committed() {
        let dir = tempfile::tempdir().expect("directory");
        let args = |out: PathBuf| AnimsArgs {
            assets: DEMO.into(),
            body: "body/yard_wolf".into(),
            speeds: vec![1.0, 2.5],
            out,
        };
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        run(&args(a.clone())).expect("first generation");
        run(&args(b.clone())).expect("repeat generation");
        for clip in ["idle", "walk", "run", "lunge"] {
            let name = format!("yard_wolf_{clip}.ron");
            let bytes = std::fs::read(a.join(&name)).expect("generated");
            assert_eq!(bytes, std::fs::read(b.join(&name)).expect("repeat"));
            assert_eq!(
                bytes,
                std::fs::read(Path::new(DEMO).join("anim").join(&name))
                    .expect("committed creature clip"),
                "run make anims"
            );
        }
        assert!(!a.join("walk.ron").exists());
        let error = run(&AnimsArgs {
            speeds: vec![1.0, 2.5, 4.0],
            ..args(a)
        })
        .expect_err("wrong count");
        assert!(format!("{error:#}").contains("takes two speeds"));
    }
}
