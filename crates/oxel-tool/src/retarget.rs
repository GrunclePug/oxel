//! `oxel retarget`: turns a motion clip made on another skeleton (a glTF
//! binary of bones and one sampled animation, such as motion capture
//! converted by `tools/anims/fbx_to_glb.py`) into an animation file for a
//! body's rig (SPEC 9.6).
//!
//! Each mapped bone follows its source bone's turn away from the source's
//! rest pose, measured in the world: her bone is first turned to point where
//! the source bone points at rest (her A-pose arms lifted into a T-pose, say),
//! then turned with it. The keys are those turns as offsets from her rest in
//! her body's axes, so the clip plays through oxel's sampler unchanged. The
//! hips' height and sway are scaled to her hip height; their travel is taken
//! out (the walker moves the body), and `--speed` times a cycle so her stride
//! covers the ground at the game's speed.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::Args;
use oxel_asset::AssetSet;
use oxel_core::glam::{DMat4, DQuat, DVec3, EulerRot};

/// Arguments of `oxel retarget`.
#[derive(Args, Debug)]
pub struct RetargetArgs {
    /// The game's asset directory.
    #[arg(long)]
    pub assets: PathBuf,
    /// The body whose rig the clip is for: `body/<name>`.
    pub body: String,
    /// The source clip: a glTF binary of the source skeleton's bones with one
    /// sampled animation.
    #[arg(long)]
    pub source: PathBuf,
    /// Bone names: `mixamo` (Mixamo's rig onto a UE-style rig: pelvis,
    /// spine_01, upperarm_l and so on).
    #[arg(long, default_value = "mixamo")]
    pub map: String,
    /// First source frame to use, counted from 0.
    #[arg(long)]
    pub from: Option<u32>,
    /// Last source frame to use, counted from 0; defaults to the last.
    #[arg(long)]
    pub to: Option<u32>,
    /// A seamless loop: the last key repeats the first.
    #[arg(long = "loop")]
    pub looped: bool,
    /// Time the clip so the source's travel, scaled to her, is this many
    /// metres a second.
    #[arg(long, conflicts_with = "length")]
    pub speed: Option<f64>,
    /// The clip's length in ticks (60 a second), resampling the source.
    #[arg(long)]
    pub length: Option<u32>,
    /// Measure the hips' height from her lower foot rather than the floor:
    /// for clips in the air (a jump's rise and fall), whose flight the
    /// walker already moves her through.
    #[arg(long)]
    pub over_feet: bool,
    /// Hold the pelvis and legs at the first frame's pose, moving only the
    /// rest of the body: an idle the walker's stair stepping reads its legs
    /// from, which must not change with phase.
    #[arg(long)]
    pub still_legs: bool,
    /// A line describing the clip, written as its first comment.
    #[arg(long)]
    pub note: Option<String>,
    /// The animation file to write.
    #[arg(long)]
    pub out: PathBuf,
}

/// Mixamo's bone names (without the `mixamorig:` prefix) and the UE-style
/// bones they drive.
const MIXAMO: [(&str, &str); 44] = [
    ("Hips", "pelvis"),
    ("Spine", "spine_01"),
    ("Spine1", "spine_03"),
    ("Spine2", "spine_05"),
    ("Neck", "neck_01"),
    ("Head", "head"),
    ("LeftShoulder", "clavicle_l"),
    ("LeftArm", "upperarm_l"),
    ("LeftForeArm", "lowerarm_l"),
    ("LeftHand", "hand_l"),
    ("LeftHandThumb1", "thumb_01_l"),
    ("LeftHandThumb2", "thumb_02_l"),
    ("LeftHandThumb3", "thumb_03_l"),
    ("LeftHandIndex1", "index_01_l"),
    ("LeftHandIndex2", "index_02_l"),
    ("LeftHandIndex3", "index_03_l"),
    ("LeftHandMiddle1", "middle_01_l"),
    ("LeftHandMiddle2", "middle_02_l"),
    ("LeftHandMiddle3", "middle_03_l"),
    ("LeftHandRing1", "ring_01_l"),
    ("LeftHandRing2", "ring_02_l"),
    ("LeftHandRing3", "ring_03_l"),
    ("LeftHandPinky1", "pinky_01_l"),
    ("LeftHandPinky2", "pinky_02_l"),
    ("LeftHandPinky3", "pinky_03_l"),
    ("RightShoulder", "clavicle_r"),
    ("RightArm", "upperarm_r"),
    ("RightForeArm", "lowerarm_r"),
    ("RightHand", "hand_r"),
    ("RightHandThumb1", "thumb_01_r"),
    ("RightHandThumb2", "thumb_02_r"),
    ("RightHandThumb3", "thumb_03_r"),
    ("RightHandIndex1", "index_01_r"),
    ("RightHandIndex2", "index_02_r"),
    ("RightHandIndex3", "index_03_r"),
    ("RightHandMiddle1", "middle_01_r"),
    ("RightHandMiddle2", "middle_02_r"),
    ("RightHandMiddle3", "middle_03_r"),
    ("LeftUpLeg", "thigh_l"),
    ("LeftLeg", "calf_l"),
    ("LeftFoot", "foot_l"),
    ("LeftToeBase", "ball_l"),
    ("RightUpLeg", "thigh_r"),
    ("RightLeg", "calf_r"),
];

/// Mapped bones Mixamo's list above leaves for a second table, to keep each
/// readable: the right ring and pinky fingers and the right foot.
const MIXAMO_MORE: [(&str, &str); 8] = [
    ("RightHandRing1", "ring_01_r"),
    ("RightHandRing2", "ring_02_r"),
    ("RightHandRing3", "ring_03_r"),
    ("RightHandPinky1", "pinky_01_r"),
    ("RightHandPinky2", "pinky_02_r"),
    ("RightHandPinky3", "pinky_03_r"),
    ("RightFoot", "foot_r"),
    ("RightToeBase", "ball_r"),
];

/// For lining her rest up with the source's: the bone each bone points at.
/// A bone that points at none (head, toes, finger tips) turns with its
/// parent's lining up.
fn aims(target: &str) -> Option<String> {
    let side = |s: &str| target.ends_with(s);
    let s = if side("_l") { "_l" } else { "_r" };
    let base = target.trim_end_matches("_l").trim_end_matches("_r");
    let next = match base {
        "pelvis" => "spine_01",
        "spine_01" => "spine_03",
        "spine_03" => "spine_05",
        "spine_05" => "neck_01",
        "neck_01" => "head",
        "clavicle" => "upperarm",
        "upperarm" => "lowerarm",
        "lowerarm" => "hand",
        "hand" => "middle_01",
        "thigh" => "calf",
        "calf" => "foot",
        "foot" => "ball",
        f => {
            let (finger, joint) = f.rsplit_once('_')?;
            let n = match joint {
                "01" => "02",
                "02" => "03",
                _ => return None,
            };
            return Some(format!("{finger}_{n}{s}"));
        }
    };
    Some(
        if matches!(
            base,
            "pelvis" | "spine_01" | "spine_03" | "spine_05" | "neck_01"
        ) {
            next.to_string()
        } else {
            format!("{next}{s}")
        },
    )
}

/// A source node: its parent, rest transform and animation curves.
struct Node {
    name: String,
    parent: Option<usize>,
    rest: (DVec3, DQuat, DVec3),
    translation: Option<Curve<DVec3>>,
    rotation: Option<Curve<DQuat>>,
    scale: Option<Curve<DVec3>>,
}

/// Samples at times in seconds.
struct Curve<T> {
    times: Vec<f64>,
    values: Vec<T>,
}

impl<T: Copy> Curve<T> {
    fn at(&self, t: f64, mix: impl Fn(T, T, f64) -> T) -> T {
        let i = self.times.partition_point(|&x| x <= t);
        if i == 0 {
            return self.values[0];
        }
        if i >= self.times.len() {
            return self.values[self.values.len() - 1];
        }
        let (t0, t1) = (self.times[i - 1], self.times[i]);
        let f = if t1 > t0 { (t - t0) / (t1 - t0) } else { 0.0 };
        mix(self.values[i - 1], self.values[i], f)
    }
}

struct Source {
    nodes: Vec<Node>,
    /// The first and last sample times, and the sample step.
    start: f64,
    end: f64,
    step: f64,
}

impl Source {
    fn read(path: &std::path::Path) -> anyhow::Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let gltf =
            gltf::Gltf::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))?;
        let blob = gltf
            .blob
            .as_deref()
            .context("the glTF has no binary chunk")?;
        let doc = &gltf.document;
        let mut parent = vec![None; doc.nodes().len()];
        for n in doc.nodes() {
            for c in n.children() {
                parent[c.index()] = Some(n.index());
            }
        }
        let mut nodes: Vec<Node> = doc
            .nodes()
            .map(|n| {
                let (t, r, s) = n.transform().decomposed();
                Node {
                    name: n.name().unwrap_or("").to_string(),
                    parent: parent[n.index()],
                    rest: (
                        DVec3::from_array(t.map(f64::from)),
                        DQuat::from_array(r.map(f64::from)).normalize(),
                        DVec3::from_array(s.map(f64::from)),
                    ),
                    translation: None,
                    rotation: None,
                    scale: None,
                }
            })
            .collect();
        let anim = doc
            .animations()
            .next()
            .context("the glTF has no animation")?;
        let (mut start, mut end, mut step) = (f64::MAX, f64::MIN, f64::MAX);
        for ch in anim.channels() {
            let reader = ch.reader(|b| (b.index() == 0).then_some(blob));
            let times: Vec<f64> = reader
                .read_inputs()
                .context("a channel has no times")?
                .map(f64::from)
                .collect();
            if let (Some(a), Some(b)) = (times.first(), times.last()) {
                start = start.min(*a);
                end = end.max(*b);
            }
            for w in times.windows(2) {
                if w[1] > w[0] {
                    step = step.min(w[1] - w[0]);
                }
            }
            let node = &mut nodes[ch.target().node().index()];
            match reader.read_outputs().context("a channel has no values")? {
                gltf::animation::util::ReadOutputs::Translations(v) => {
                    let values = v.map(|p| DVec3::from_array(p.map(f64::from))).collect();
                    node.translation = Some(Curve { times, values });
                }
                gltf::animation::util::ReadOutputs::Rotations(v) => {
                    let values = v
                        .into_f32()
                        .map(|q| DQuat::from_array(q.map(f64::from)).normalize())
                        .collect();
                    node.rotation = Some(Curve { times, values });
                }
                gltf::animation::util::ReadOutputs::Scales(v) => {
                    let values = v.map(|p| DVec3::from_array(p.map(f64::from))).collect();
                    node.scale = Some(Curve { times, values });
                }
                gltf::animation::util::ReadOutputs::MorphTargetWeights(_) => {}
            }
        }
        if start > end || step == f64::MAX {
            bail!("the animation has no samples");
        }
        Ok(Self {
            nodes,
            start,
            end,
            step,
        })
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.nodes
            .iter()
            .position(|n| n.name.rsplit(':').next() == Some(name))
    }

    /// Every node's world matrix at time `t`, or at rest when `t` is `None`.
    fn world(&self, t: Option<f64>) -> Vec<DMat4> {
        let mut out: Vec<Option<DMat4>> = vec![None; self.nodes.len()];
        for i in 0..self.nodes.len() {
            self.world_of(i, t, &mut out);
        }
        out.into_iter()
            .map(|m| m.unwrap_or(DMat4::IDENTITY))
            .collect()
    }

    fn world_of(&self, i: usize, t: Option<f64>, out: &mut [Option<DMat4>]) -> DMat4 {
        if let Some(m) = out[i] {
            return m;
        }
        let n = &self.nodes[i];
        let (mut p, mut r, mut s) = n.rest;
        if let Some(t) = t {
            if let Some(c) = &n.translation {
                p = c.at(t, |a, b, f| a.lerp(b, f));
            }
            if let Some(c) = &n.rotation {
                r = c.at(t, |a, b, f| a.slerp(b, f));
            }
            if let Some(c) = &n.scale {
                s = c.at(t, |a, b, f| a.lerp(b, f));
            }
        }
        let local = DMat4::from_scale_rotation_translation(s, r, p);
        let m = match n.parent {
            Some(q) => self.world_of(q, t, out) * local,
            None => local,
        };
        out[i] = Some(m);
        m
    }
}

fn rot_of(m: &DMat4) -> DQuat {
    m.to_scale_rotation_translation().1.normalize()
}

fn pos_of(m: &DMat4) -> DVec3 {
    m.w_axis.truncate()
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

/// Runs `oxel retarget`.
///
/// # Errors
///
/// Returns argument, asset, source and file errors, and a mapped bone either
/// rig lacks.
pub fn run(args: &RetargetArgs) -> anyhow::Result<()> {
    if args.map != "mixamo" {
        bail!("unknown bone map {:?}: the maps are mixamo", args.map);
    }
    let Some(name) = args.body.strip_prefix("body/") else {
        bail!("name the body as body/<name>, such as body/woman");
    };
    let (sources, binaries) =
        oxel_asset::build::read_assets(&args.assets).map_err(anyhow::Error::msg)?;
    // The clip being replaced needn't build.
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
    let src = Source::read(&args.source)?;
    let (out, report) = convert(name, skeleton, &src, args)?;
    if let Some(dir) = args.out.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    std::fs::write(&args.out, out).with_context(|| format!("write {}", args.out.display()))?;
    println!("{}: {report}", args.out.display());
    Ok(())
}

/// The animation file retargeting `src` onto `skeleton` (the rig of
/// `body/<name>`) as `args` say, and a line reporting its length, frames,
/// speed and scale.
#[expect(
    clippy::too_many_lines,
    reason = "one pass from source frames to keys, easiest read straight through"
)]
fn convert(
    name: &str,
    skeleton: &oxel_asset::SkeletonData,
    src: &Source,
    args: &RetargetArgs,
) -> anyhow::Result<(String, String)> {
    let bones = &skeleton.bones;
    let index: BTreeMap<&str, usize> = bones
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.as_str(), i))
        .collect();

    // Her rest, in body space: W (each bone's rotation) and joint positions.
    let rest_local: Vec<DQuat> = bones
        .iter()
        .map(|b| b.rest.rotation().normalize())
        .collect();
    let mut w: Vec<DQuat> = Vec::with_capacity(bones.len());
    let mut at: Vec<DVec3> = Vec::with_capacity(bones.len());
    for (i, b) in bones.iter().enumerate() {
        let (pw, pp) = b
            .parent
            .map_or((DQuat::IDENTITY, DVec3::ZERO), |p| (w[p], at[p]));
        w.push((pw * rest_local[i]).normalize());
        at.push(pp + pw * b.rest.position());
    }

    let rest_world = src.world(None);
    let mut map: Vec<(usize, usize)> = Vec::new();
    for (s, t) in MIXAMO.iter().chain(MIXAMO_MORE.iter()) {
        let si = src
            .find(s)
            .with_context(|| format!("the source has no bone {s}"))?;
        let ti = *index
            .get(t)
            .with_context(|| format!("body/{name} has no bone {t}"))?;
        map.push((ti, si));
    }
    let source_of: BTreeMap<usize, usize> = map.iter().copied().collect();

    // The source's axes onto hers: both stand Y up, so a turn about Y takes
    // the source's left-to-right shoulder line onto her +X.
    let sp = |n: &str| {
        src.find(n)
            .map(|i| pos_of(&rest_world[i]))
            .context(n.to_string())
    };
    let across = sp("RightArm")? - sp("LeftArm")?;
    let across = DVec3::new(across.x, 0.0, across.z).normalize();
    let align = DQuat::from_rotation_arc(across, DVec3::X);
    let hips = src.find("Hips").context("the source has no Hips")?;
    let hips_rest = align * pos_of(&rest_world[hips]);
    let pelvis = *index.get("pelvis").context("the rig has no pelvis")?;
    let scale = at[pelvis].y / hips_rest.y;

    // Each mapped bone of hers turned to point where its source bone points
    // at rest; bones that aim at nothing take their nearest mapped
    // ancestor's turn.
    let mut lining: Vec<DQuat> = vec![DQuat::IDENTITY; bones.len()];
    for (i, b) in bones.iter().enumerate() {
        let inherited = b.parent.map_or(DQuat::IDENTITY, |p| lining[p]);
        lining[i] = inherited;
        let Some(&si) = source_of.get(&i) else {
            continue;
        };
        let Some(aim) = aims(&b.name) else {
            continue;
        };
        let (Some(&ti), Some(sa)) = (
            index.get(aim.as_str()),
            source_of.get(index.get(aim.as_str()).unwrap_or(&usize::MAX)),
        ) else {
            continue;
        };
        let hers = (at[ti] - at[i]).normalize();
        let theirs = (align * (pos_of(&rest_world[*sa]) - pos_of(&rest_world[si]))).normalize();
        lining[i] = DQuat::from_rotation_arc(hers, theirs);
    }

    // The frames and their timing.
    let fps = 1.0 / src.step;
    let last = ((src.end - src.start) * fps).round();
    let from = f64::from(args.from.unwrap_or(0));
    let to = args.to.map_or(last, f64::from).min(last);
    if to <= from {
        bail!("--to must come after --from (the clip has frames 0..={last})");
    }
    let t0 = src.start + from / fps;
    let t1 = src.start + to / fps;
    let span = t1 - t0;
    let feet = [
        src.find("LeftFoot").context("the source has no LeftFoot")?,
        src.find("RightFoot")
            .context("the source has no RightFoot")?,
    ];
    let foot_rest = feet
        .map(|f| pos_of(&rest_world[f]).y)
        .iter()
        .copied()
        .fold(f64::MAX, f64::min);
    let hip_at = |t: f64| {
        let world = src.world(Some(t));
        let mut p = align * pos_of(&world[hips]);
        if args.over_feet {
            let low = feet
                .map(|f| pos_of(&world[f]).y)
                .iter()
                .copied()
                .fold(f64::MAX, f64::min);
            p.y -= low - foot_rest;
        }
        p
    };
    let travel = {
        let d = hip_at(t1) - hip_at(t0);
        DVec3::new(d.x, 0.0, d.z) / span
    };
    let speed_here = travel.length() * scale;
    let ticks = match (args.speed, args.length) {
        (Some(v), _) => {
            if speed_here < 1e-3 {
                bail!("--speed: the source doesn't travel");
            }
            (span * speed_here / v * 60.0).round()
        }
        (None, Some(n)) => f64::from(n),
        (None, None) => (span * 60.0).round(),
    }
    .max(1.0);
    let length = ticks as u32;

    // The hips' horizontal sway about their travel, centred over the clip.
    let samples = 64;
    let mean = (0..samples).fold(DVec3::ZERO, |acc, k| {
        let t = t0 + span * f64::from(k) / f64::from(samples);
        let p = hip_at(t) - travel * (t - t0);
        acc + DVec3::new(p.x, 0.0, p.z)
    }) / f64::from(samples);

    // With --still-legs: the pelvis and every bone below a thigh.
    let mut still = vec![false; bones.len()];
    if args.still_legs {
        for (i, b) in bones.iter().enumerate() {
            let base = b.name.trim_end_matches("_l").trim_end_matches("_r");
            still[i] = i == pelvis
                || matches!(base, "thigh" | "calf" | "foot" | "ball")
                || b.parent.is_some_and(|p| still[p] && p != pelvis);
        }
    }
    let mut rot_keys: Vec<Vec<[f64; 3]>> = vec![Vec::new(); bones.len()];
    let mut pos_keys: Vec<[f64; 3]> = Vec::new();
    for k in 0..=length {
        let k_src = if args.looped && k == length { 0 } else { k };
        let t = t0 + span * f64::from(k_src) / ticks;
        let world = src.world(Some(t));
        let mut global: Vec<DQuat> = Vec::with_capacity(bones.len());
        for (i, b) in bones.iter().enumerate() {
            let parent = b.parent.map_or(DQuat::IDENTITY, |p| global[p]);
            let g = if let Some(&si) = source_of.get(&i) {
                let turn = align
                    * rot_of(&world[si])
                    * rot_of(&rest_world[si]).inverse()
                    * align.inverse();
                (turn * lining[i] * w[i]).normalize()
            } else {
                (parent * rest_local[i]).normalize()
            };
            global.push(g);
            let local = parent.inverse() * g;
            let key = (w[i] * rest_local[i].inverse() * local * w[i].inverse()).normalize();
            let (yaw, pitch, neg_roll) = key.to_euler(EulerRot::YXZ);
            let v = [yaw.to_degrees(), pitch.to_degrees(), -neg_roll.to_degrees()];
            let first = rot_keys[i].first().copied();
            rot_keys[i].push(match first {
                Some(f) if still[i] => f,
                _ => v,
            });
        }
        let p = hip_at(t) - travel * (t - t0) - mean;
        let off = DVec3::new(p.x, p.y - hips_rest.y, p.z) * scale;
        let first = pos_keys.first().copied();
        pos_keys.push(match first {
            Some(f) if args.still_legs => f,
            _ => off.to_array(),
        });
    }

    // The file.
    let mut out = String::new();
    if let Some(note) = &args.note {
        out += &format!("// {note}\n");
    }
    let file = args
        .source
        .file_name()
        .map_or_else(String::new, |f| f.to_string_lossy().into_owned());
    out += &format!(
        "// Retargeted by oxel retarget from {file}, frames {from}..={to} at {fps:.0} fps, onto {} ({} ticks).\n",
        args.body, length
    );
    out += &format!(
        "Anim(\n    skeleton: {name:?},\n    length: {length},\n    looped: {},\n    interp: Linear,\n    tracks: [\n",
        args.looped
    );
    let keys = |keys: &[[f64; 3]], d: usize| -> String {
        let cells: Vec<String> = keys
            .iter()
            .enumerate()
            .map(|(t, v)| {
                format!(
                    "({t}, ({}, {}, {}))",
                    num(v[0], d),
                    num(v[1], d),
                    num(v[2], d)
                )
            })
            .collect();
        cells
            .chunks(4)
            .map(|row| format!("            {},\n", row.join(", ")))
            .collect()
    };
    for (i, rot) in rot_keys.iter().enumerate() {
        let turns = rot.iter().any(|v| v.iter().any(|x| x.abs() >= 0.01));
        if i != pelvis && !turns {
            continue;
        }
        out += &format!("        (bone: {:?},", bones[i].name);
        if i == pelvis {
            out += &format!(" pos: [\n{}        ],", keys(&pos_keys, 4));
        }
        if turns {
            out += &format!(" rot: [\n{}        ],", keys(rot, 2));
        }
        out += "),\n";
    }
    out += "    ],\n)\n";
    Ok((
        out,
        format!(
            "{length} ticks from frames {from}..={to} ({speed_here:.2} m/s scaled to her, x{scale:.3})"
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The UE-style rig the Mixamo map drives, with the bones Mixamo lacks
    /// between them (spine_02, spine_04, neck_02, the metacarpals), each
    /// with a rest position and a turn, as `(name, parent, pos, rot)`. Its
    /// sides mirror each other (x, yaw and roll flip), as real rigs do: the
    /// shoulder line is what lines a source up with the body's axes.
    /// A test rig bone: name, parent, rest position, rest turn.
    type TestBone = (String, Option<String>, [f64; 3], [f64; 3]);

    fn rig() -> Vec<TestBone> {
        let mut bones: Vec<TestBone> = Vec::new();
        let mut add = |name: &str, parent: Option<&str>, pos: [f64; 3], rot: [f64; 3]| {
            bones.push((name.to_string(), parent.map(str::to_string), pos, rot));
        };
        add("pelvis", None, [0.0, 0.95, 0.0], [0.0, 4.0, 0.0]);
        let spine = ["spine_01", "spine_02", "spine_03", "spine_04", "spine_05"];
        let mut up = "pelvis";
        for (k, s) in spine.iter().enumerate() {
            add(s, Some(up), [0.0, 0.08, 0.005], [0.0, -2.0 + k as f64, 0.0]);
            up = s;
        }
        add(
            "neck_01",
            Some("spine_05"),
            [0.0, 0.1, 0.0],
            [0.0, 6.0, 0.0],
        );
        add(
            "neck_02",
            Some("neck_01"),
            [0.0, 0.05, 0.0],
            [0.0, 3.0, 0.0],
        );
        add("head", Some("neck_02"), [0.0, 0.06, 0.01], [0.0, -5.0, 0.0]);
        for (s, x) in [("l", -1.0), ("r", 1.0)] {
            add(
                &format!("clavicle_{s}"),
                Some("spine_05"),
                [0.03 * x, 0.06, 0.0],
                [10.0 * x, 0.0, 5.0 * x],
            );
            add(
                &format!("upperarm_{s}"),
                Some(&format!("clavicle_{s}")),
                [0.12 * x, 0.0, 0.0],
                [0.0, 3.0, -45.0 * x],
            );
            add(
                &format!("lowerarm_{s}"),
                Some(&format!("upperarm_{s}")),
                [0.26 * x, -0.02, 0.0],
                [5.0 * x, 0.0, 0.0],
            );
            add(
                &format!("hand_{s}"),
                Some(&format!("lowerarm_{s}")),
                [0.24 * x, 0.0, 0.01],
                [0.0, 0.0, 8.0 * x],
            );
            for (k, finger) in ["thumb", "index", "middle", "ring", "pinky"]
                .iter()
                .enumerate()
            {
                let fx = 0.02 * (k as f64 - 2.0);
                let mut parent = format!("hand_{s}");
                if *finger != "thumb" {
                    let meta = format!("{finger}_metacarpal_{s}");
                    add(
                        &meta,
                        Some(&parent),
                        [0.03 * x, 0.0, fx],
                        [0.0, 2.0 * k as f64, 0.0],
                    );
                    parent = meta;
                }
                for j in 1..=3 {
                    let bone = format!("{finger}_0{j}_{s}");
                    add(
                        &bone,
                        Some(&parent),
                        [0.03 * x, -0.002, 0.0],
                        [0.0, 0.0, 4.0 * j as f64 * x],
                    );
                    parent = bone;
                }
            }
            add(
                &format!("thigh_{s}"),
                Some("pelvis"),
                [0.09 * x, -0.05, 0.0],
                [0.0, 180.0, 3.0 * x],
            );
            add(
                &format!("calf_{s}"),
                Some(&format!("thigh_{s}")),
                [0.0, 0.42, 0.0],
                [0.0, 5.0, 0.0],
            );
            add(
                &format!("foot_{s}"),
                Some(&format!("calf_{s}")),
                [0.0, 0.4, 0.0],
                [0.0, -70.0, 0.0],
            );
            add(
                &format!("ball_{s}"),
                Some(&format!("foot_{s}")),
                [0.0, 0.12, 0.0],
                [0.0, -20.0, 0.0],
            );
        }
        bones
    }

    fn quat(rot: [f64; 3]) -> DQuat {
        let [yaw, pitch, roll] = rot.map(f64::to_radians);
        DQuat::from_euler(EulerRot::YXZ, yaw, pitch, -roll)
    }

    /// A source whose mapped bones rest exactly where the rig's do, under
    /// Mixamo's names and hierarchy, with `pose` turning some of them (by
    /// Mixamo name, a turn in the parent's frame) and lowering the hips by
    /// `drop` at the second and third samples.
    fn source(pose: &[(&str, DQuat)], drop: f64) -> Source {
        let bones = rig();
        let mut global: BTreeMap<String, DMat4> = BTreeMap::new();
        for (name, parent, pos, rot) in &bones {
            let local = DMat4::from_rotation_translation(quat(*rot), DVec3::from_array(*pos));
            let g = parent.as_ref().map_or(local, |p| global[p] * local);
            global.insert(name.clone(), g);
        }
        let mixamo_parent = |s: &str| -> Option<&'static str> {
            let side = if s.starts_with("Left") {
                "Left"
            } else {
                "Right"
            };
            let base = s.trim_start_matches("Left").trim_start_matches("Right");
            let leak = |t: String| -> &'static str { Box::leak(t.into_boxed_str()) };
            Some(match base {
                "Hips" => return None,
                "Spine" | "UpLeg" => "Hips",
                "Spine1" => "Spine",
                "Spine2" | "Shoulder" => {
                    if base == "Spine2" {
                        "Spine1"
                    } else {
                        "Spine2"
                    }
                }
                "Neck" => "Spine2",
                "Head" => "Neck",
                "Arm" => leak(format!("{side}Shoulder")),
                "ForeArm" => leak(format!("{side}Arm")),
                "Hand" => leak(format!("{side}ForeArm")),
                "Leg" => leak(format!("{side}UpLeg")),
                "Foot" => leak(format!("{side}Leg")),
                "ToeBase" => leak(format!("{side}Foot")),
                f => {
                    let digit = f.chars().last().unwrap_or('1');
                    let finger = f.trim_end_matches(digit);
                    if digit == '1' {
                        leak(format!("{side}Hand"))
                    } else {
                        let prev = char::from(u8::try_from(digit).unwrap_or(b'2') - 1);
                        leak(format!("{side}{finger}{prev}"))
                    }
                }
            })
        };
        let map: Vec<(&str, &str)> = MIXAMO.iter().chain(MIXAMO_MORE.iter()).copied().collect();
        let target_of = |s: &str| map.iter().find(|(m, _)| *m == s).map(|(_, t)| *t);
        let mut nodes: Vec<Node> = Vec::new();
        let mut names: Vec<&str> = Vec::new();
        for (s, t) in &map {
            let parent = mixamo_parent(s);
            let g = global[*t];
            let local = parent.map_or(g, |p| {
                global[target_of(p).expect("mapped parent")].inverse() * g
            });
            let (scale, rot, pos) = local.to_scale_rotation_translation();
            let turn = pose.iter().find(|(n, _)| n == s).map(|(_, q)| *q);
            let times = vec![0.0, 1.0 / 60.0, 2.0 / 60.0];
            let rotation = turn.map(|q| Curve {
                times: times.clone(),
                values: vec![rot, rot * q, rot * q],
            });
            let translation = (*s == "Hips").then(|| Curve {
                times: times.clone(),
                values: vec![pos, pos - DVec3::Y * drop, pos - DVec3::Y * drop],
            });
            nodes.push(Node {
                name: format!("mixamorig:{s}"),
                parent: None,
                rest: (pos, rot, scale),
                translation,
                rotation,
                scale: None,
            });
            names.push(s);
        }
        for (i, s) in names.iter().enumerate() {
            nodes[i].parent = mixamo_parent(s).and_then(|p| names.iter().position(|n| *n == p));
        }
        // A node's parent must already have been visited by `world`; it
        // memoises, so the order here doesn't matter.
        Source {
            nodes,
            start: 0.0,
            end: 2.0 / 60.0,
            step: 1.0 / 60.0,
        }
    }

    fn skeleton_ron() -> String {
        let mut out = String::from("Skeleton(bones: [\n");
        for (name, parent, p, r) in rig() {
            let parent = parent.map_or(String::new(), |q| format!(", parent: {q:?}"));
            out += &format!(
                "  (name: {name:?}{parent}, at: (pos: ({}, {}, {}), rot: ({}, {}, {}))),\n",
                p[0], p[1], p[2], r[0], r[1], r[2]
            );
        }
        out + "])\n"
    }

    fn args() -> RetargetArgs {
        RetargetArgs {
            assets: PathBuf::new(),
            body: "body/test".into(),
            source: PathBuf::from("test.glb"),
            map: "mixamo".into(),
            from: None,
            to: None,
            looped: false,
            speed: None,
            length: None,
            over_feet: false,
            still_legs: false,
            note: None,
            out: PathBuf::new(),
        }
    }

    /// Retargeting a clip onto a rig that rests exactly where the source does
    /// reproduces the source: sampled through oxel's sampler, every mapped
    /// bone turns to the source bone's world rotation, and the hips drop by
    /// as much.
    #[test]
    fn retargeting_onto_the_same_rest_reproduces_the_motion() {
        let pose = [
            ("LeftUpLeg", DQuat::from_rotation_x(0.5)),
            ("LeftLeg", DQuat::from_rotation_x(-0.9)),
            ("Spine1", DQuat::from_rotation_y(0.35)),
            ("RightArm", DQuat::from_rotation_z(0.7)),
            ("RightHandIndex2", DQuat::from_rotation_x(0.6)),
            ("Head", DQuat::from_euler(EulerRot::YXZ, 0.3, -0.2, 0.1)),
        ];
        let src = source(&pose, 0.07);
        let skeleton_text = skeleton_ron();
        let set = AssetSet::build(&[("skeleton/test.ron", skeleton_text.as_str())]).expect("rig");
        let skeleton = &set.skeletons[0];
        let (text, _) = convert("test", skeleton, &src, &args()).expect("retargets");
        let set = AssetSet::build(&[
            ("skeleton/test.ron", skeleton_text.as_str()),
            ("anim/test.ron", text.as_str()),
        ])
        .expect("the clip builds");
        let anim = &set.anims[0];
        let rig = oxel_anim::Rig::new(anim.skeleton, &set.skeletons[0]);
        let posed = oxel_anim::compose(
            &rig,
            &oxel_anim::sample_clip(&rig, anim, 1.0).expect("samples"),
        )
        .expect("composes");
        let rest = oxel_anim::compose(&rig, &rig.rest()).expect("composes");
        let world = src.world(Some(1.0 / 60.0));
        let bones = &set.skeletons[0].bones;
        for (s, t) in MIXAMO.iter().chain(MIXAMO_MORE.iter()) {
            let si = src.find(s).expect("source bone");
            let ti = bones.iter().position(|b| b.name == *t).expect("rig bone");
            let want = rot_of(&world[si]);
            let got = rot_of(&posed[ti]);
            let err = want.angle_between(got).to_degrees();
            assert!(err < 0.02, "{t}: {err:.4} degrees from {s}");
        }
        let pelvis = bones
            .iter()
            .position(|b| b.name == "pelvis")
            .expect("pelvis");
        let dropped = pos_of(&rest[pelvis]).y - pos_of(&posed[pelvis]).y;
        assert!((dropped - 0.07).abs() < 1e-3, "the hips dropped {dropped}");
    }

    /// Mixamo's map names every target bone once and every bone it aims a
    /// target at is itself mapped.
    #[test]
    fn the_mixamo_map_is_one_to_one_and_aims_stay_inside_it() {
        let targets: Vec<&str> = MIXAMO
            .iter()
            .chain(MIXAMO_MORE.iter())
            .map(|(_, t)| *t)
            .collect();
        let unique: std::collections::BTreeSet<&str> = targets.iter().copied().collect();
        assert_eq!(unique.len(), targets.len());
        for t in &targets {
            if let Some(aim) = aims(t) {
                assert!(
                    unique.contains(aim.as_str()),
                    "{t} aims at {aim}, which isn't mapped"
                );
            }
        }
    }
}
