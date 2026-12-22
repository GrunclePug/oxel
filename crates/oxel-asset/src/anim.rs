//! Animations: keyframe tracks validated against their skeleton.

#[cfg(feature = "pipeline")]
use std::collections::BTreeMap;

use crate::SkeletonId;
#[cfg(feature = "pipeline")]
use crate::format::Anim;
use crate::format::Interp;
#[cfg(feature = "pipeline")]
use crate::skeleton::SkeletonData;

/// A built animation.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimData {
    /// The file's name.
    pub name: String,
    /// The skeleton it animates.
    pub skeleton: SkeletonId,
    /// Length in ticks; keys lie in `0..=length`.
    pub length: u32,
    /// Whether it repeats.
    pub looped: bool,
    /// Interpolation between keys.
    pub interp: Interp,
    /// Named events in file order. Non-looping ticks lie in `0..=length`;
    /// looping ticks lie in `0..length`, so the seam has one occurrence.
    pub events: Vec<(u32, String)>,
    /// The tracks, in file order.
    pub tracks: Vec<TrackData>,
}

impl AnimData {
    /// Names occurring at an elapsed integer tick since playback began, in file order.
    /// Tick zero occurs on start and at each loop wrap. A non-looping clip's
    /// endpoint occurs once at `length`; holding its final pose emits nothing.
    /// This query stores no playback state; consumers query each tick once.
    pub fn events_at(&self, elapsed: u64) -> impl Iterator<Item = &str> {
        let tick = if self.looped {
            elapsed.checked_rem(u64::from(self.length))
        } else {
            Some(elapsed)
        };
        self.events
            .iter()
            .filter_map(move |(at, name)| (Some(u64::from(*at)) == tick).then_some(name.as_str()))
    }
}

/// One bone's keys, each list strictly increasing in tick.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackData {
    /// Index of the bone in the skeleton's [`crate::SkeletonData::bones`].
    pub bone: usize,
    /// Rotation keys: yaw, pitch and roll in degrees.
    pub rot: Vec<Key>,
    /// Position keys, in metres relative to the parent.
    pub pos: Vec<Key>,
}

/// One keyframe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    /// The tick it falls on.
    pub tick: u32,
    /// The value at that tick.
    pub value: [f32; 3],
}

/// A problem in an animation file: the text to locate it by, which appearance
/// of that text (from 0), and the message.
#[cfg(feature = "pipeline")]
pub(crate) type Problem = (String, usize, String);

/// Validates `anim` against `skeletons` (`name -> (id, built skeleton)`; a
/// name mapped to `None` exists but failed to build) and builds it.
#[cfg(feature = "pipeline")]
pub(crate) fn check(
    name: &str,
    anim: &Anim,
    skeletons: &BTreeMap<&str, (SkeletonId, Option<&SkeletonData>)>,
) -> Result<AnimData, Vec<Problem>> {
    let mut problems = Vec::new();
    let mut event_names = BTreeMap::new();
    for (tick, event) in &anim.events {
        let message = if *tick > anim.length || (anim.looped && *tick == anim.length) {
            Some(format!(
                "event {event:?} at tick {tick} is outside {} (length {})",
                if anim.looped {
                    "0..length"
                } else {
                    "0..=length"
                },
                anim.length
            ))
        } else if event.trim().is_empty() {
            Some(format!("event at tick {tick} needs a non-empty name"))
        } else if event_names.insert((*tick, event.as_str()), ()).is_some() {
            Some(format!("duplicate event {event:?} at tick {tick}"))
        } else {
            None
        };
        if let Some(message) = message {
            problems.push(("events:".into(), 0, message));
        }
    }
    if anim.length == 0 {
        problems.push(("length".into(), 0, "length must be at least 1 tick".into()));
    }
    let Some(&(id, skeleton)) = skeletons.get(anim.skeleton.as_str()) else {
        problems.push((
            format!("skeleton: {:?}", anim.skeleton),
            0,
            format!("skeleton {:?} doesn't exist", anim.skeleton),
        ));
        return Err(problems);
    };
    // A skeleton that failed reports its own errors.
    let Some(skeleton) = skeleton else {
        return Err(problems);
    };
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    let (mut rot_n, mut pos_n) = (0, 0);
    let mut tracks = Vec::new();
    for track in &anim.tracks {
        let b = track.bone.as_str();
        let needle = format!("bone: {b:?}");
        let n = *seen.get(b).unwrap_or(&0);
        seen.insert(b, n + 1);
        if n == 1 {
            problems.push((needle.clone(), 1, format!("bone {b:?} has two tracks")));
        }
        let bone = skeleton.bones.iter().position(|x| x.name == b);
        if bone.is_none() {
            problems.push((
                needle.clone(),
                n,
                format!("skeleton {:?} has no bone {b:?}", anim.skeleton),
            ));
        }
        if track.rot.is_none() && track.pos.is_none() {
            problems.push((
                needle.clone(),
                n,
                format!("track for bone {b:?} needs rot or pos keys"),
            ));
        }
        let mut lists = [Vec::new(), Vec::new()];
        for (slot, field, keys, count) in [
            (0, "rot:", &track.rot, &mut rot_n),
            (1, "pos:", &track.pos, &mut pos_n),
        ] {
            let Some(keys) = keys else { continue };
            let at = *count;
            *count += 1;
            let what = &field[..3];
            let mut bad = |m: String| problems.push((field.to_string(), at, m));
            if keys.is_empty() {
                bad(format!("bone {b:?}: {what} has no keys"));
            }
            if keys.windows(2).any(|w| w[0].0 >= w[1].0) {
                bad(format!(
                    "bone {b:?}: {what} key ticks must strictly increase"
                ));
            }
            if let Some((t, _)) = keys.iter().find(|(t, _)| *t > anim.length) {
                bad(format!(
                    "bone {b:?}: {what} key at tick {t} is outside 0..={}",
                    anim.length
                ));
            }
            if keys.iter().any(|(_, v)| v.iter().any(|x| !x.is_finite())) {
                bad(format!("bone {b:?}: {what} values must be finite"));
            }
            lists[slot] = keys
                .iter()
                .map(|&(tick, value)| Key { tick, value })
                .collect();
        }
        let [rot, pos] = lists;
        if let Some(bone) = bone {
            tracks.push(TrackData { bone, rot, pos });
        }
    }
    if problems.is_empty() {
        Ok(AnimData {
            name: name.to_string(),
            skeleton: id,
            length: anim.length,
            looped: anim.looped,
            interp: anim.interp,
            events: anim.events.clone(),
            tracks,
        })
    } else {
        Err(problems)
    }
}

#[cfg(all(test, feature = "pipeline"))]
mod tests {
    use super::Key;
    use crate::format::Interp;
    use crate::{AssetSet, SkeletonId};

    const SKEL: &str = r#"Skeleton(bones: [
    (name: "root"),
    (name: "hips", parent: "root"),
    (name: "arm_r", parent: "hips"),
])"#;

    #[test]
    fn builds_tracks_with_bone_indices() {
        let anim = r#"Anim(
    skeleton: "humanoid",
    length: 48,
    looped: true,
    interp: Linear,
    tracks: [
        (bone: "arm_r", rot: [(0, (0.0, 20.0, 0.0)), (24, (0.0, -20.0, 0.0)), (48, (0.0, 20.0, 0.0))]),
        (bone: "hips",  pos: [(0, (0.0, 0.95, 0.0)), (12, (0.0, 0.93, 0.0)), (24, (0.0, 0.95, 0.0))]),
    ],
)"#;
        let set = AssetSet::build(&[
            ("skeleton/arm.ron", r#"Skeleton(bones: [(name: "a")])"#),
            ("skeleton/humanoid.ron", SKEL),
            ("anim/wave.ron", anim),
            (
                "anim/hold.ron",
                r#"Anim(skeleton: "arm", length: 1, looped: false, interp: Step, tracks: [(bone: "a", rot: [(1, (1.0, 2.0, 3.0))])])"#,
            ),
        ])
        .expect("valid");
        let names: Vec<&str> = set.anims.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["hold", "wave"]);
        let hold = &set.anims[0];
        assert_eq!(
            (hold.skeleton, hold.length, hold.looped, hold.interp),
            (SkeletonId(0), 1, false, Interp::Step)
        );
        let w = &set.anims[1];
        assert_eq!(
            (w.skeleton, w.length, w.looped, w.interp),
            (SkeletonId(1), 48, true, Interp::Linear)
        );
        let bones: Vec<usize> = w.tracks.iter().map(|t| t.bone).collect();
        assert_eq!(bones, [2, 1]);
        assert_eq!(w.tracks[0].pos, []);
        assert_eq!(
            w.tracks[0].rot[1],
            Key {
                tick: 24,
                value: [0.0, -20.0, 0.0]
            }
        );
        assert_eq!(w.tracks[1].rot, []);
        assert_eq!(w.tracks[1].pos.len(), 3);
    }

    #[test]
    fn reports_bad_anims_with_locations() {
        let head = "Anim(\n  skeleton: \"s\",\n  length: 10,\n  looped: true,\n  interp: Linear,\n  tracks: [\n";
        let cases: &[(&str, &str, &str)] = &[
            (
                "unknown skeleton",
                "Anim(\n  skeleton: \"nope\",\n  length: 10,\n  looped: true,\n  interp: Linear,\n  tracks: [],\n)",
                "anim/a.ron:2:3: skeleton \"nope\" doesn't exist",
            ),
            (
                "unknown bone",
                "    (bone: \"tail\", rot: [(0, (0.0, 0.0, 0.0))]),\n",
                "anim/a.ron:7:6: skeleton \"s\" has no bone \"tail\"",
            ),
            (
                "two tracks",
                "    (bone: \"hips\", rot: [(0, (0.0, 0.0, 0.0))]),\n    (bone: \"hips\", pos: [(0, (0.0, 0.0, 0.0))]),\n",
                "anim/a.ron:8:6: bone \"hips\" has two tracks",
            ),
            (
                "no keys",
                "    (bone: \"hips\"),\n",
                "anim/a.ron:7:6: track for bone \"hips\" needs rot or pos keys",
            ),
            (
                "empty list",
                "    (bone: \"hips\", rot: [(0, (0.0, 0.0, 0.0))]),\n    (bone: \"root\", rot: []),\n",
                "anim/a.ron:8:20: bone \"root\": rot has no keys",
            ),
            (
                "not increasing",
                "    (bone: \"hips\", pos: [(0, (0.0, 0.0, 0.0)), (5, (0.0, 0.0, 0.0)), (5, (0.0, 0.0, 0.0))]),\n",
                "anim/a.ron:7:20: bone \"hips\": pos key ticks must strictly increase",
            ),
            (
                "outside length",
                "    (bone: \"hips\", rot: [(0, (0.0, 0.0, 0.0)), (11, (0.0, 0.0, 0.0))]),\n",
                "anim/a.ron:7:20: bone \"hips\": rot key at tick 11 is outside 0..=10",
            ),
            (
                "non-finite",
                "    (bone: \"hips\", pos: [(0, (0.0, NaN, 0.0))]),\n",
                "anim/a.ron:7:20: bone \"hips\": pos values must be finite",
            ),
            (
                "non-finite inf",
                "    (bone: \"hips\", rot: [(0, (inf, 0.0, 0.0))]),\n",
                "anim/a.ron:7:20: bone \"hips\": rot values must be finite",
            ),
            (
                "zero length",
                "Anim(\n  skeleton: \"s\",\n  length: 0,\n  looped: true,\n  interp: Linear,\n  tracks: [],\n)",
                "anim/a.ron:3:3: length must be at least 1 tick",
            ),
            (
                "unknown field",
                "Anim(skeleton: \"s\", length: 1, looped: true, interp: Linear, tracks: [], speed: 2.0)",
                "anim/a.ron:1:",
            ),
        ];
        for (what, body, want) in cases {
            let text = if body.starts_with("Anim(") {
                body.to_string()
            } else {
                format!("{head}{body}  ],\n)")
            };
            let err = AssetSet::build(&[("skeleton/s.ron", SKEL), ("anim/a.ron", &text)])
                .expect_err(what)
                .to_string();
            assert!(err.starts_with(want), "{what}: got {err}");
        }
    }
}
