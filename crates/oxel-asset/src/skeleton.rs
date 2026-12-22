//! Skeletons: validated bone hierarchies with rest transforms.

#[cfg(feature = "pipeline")]
use std::collections::BTreeMap;

#[cfg(feature = "pipeline")]
use crate::format::Skeleton;
use crate::format::Transform;

/// A built skeleton.
#[derive(Clone, Debug, PartialEq)]
pub struct SkeletonData {
    /// The file's name.
    pub name: String,
    /// The bones, in file order; a parent always comes before its children.
    pub bones: Vec<BoneData>,
}

/// One bone of a built skeleton.
#[derive(Clone, Debug, PartialEq)]
pub struct BoneData {
    /// The bone's name.
    pub name: String,
    /// Index of the parent bone in [`SkeletonData::bones`]; `None` for the root.
    pub parent: Option<usize>,
    /// The rest transform relative to the parent.
    pub rest: Transform,
}

/// A problem in a skeleton file: the text to locate it by, which appearance of
/// that text (from 0), and the message.
#[cfg(feature = "pipeline")]
pub(crate) type Problem = (String, usize, String);

/// Validates `skeleton` and builds it, or returns its problems.
#[cfg(feature = "pipeline")]
pub(crate) fn check(name: &str, skeleton: &Skeleton) -> Result<SkeletonData, Vec<Problem>> {
    let mut problems = Vec::new();
    let mut index: BTreeMap<&str, usize> = BTreeMap::new();
    let mut root: Option<&str> = None;
    let mut bones = Vec::new();
    for (i, bone) in skeleton.bones.iter().enumerate() {
        let b = bone.name.as_str();
        let def = format!("name: {b:?}");
        if index.contains_key(b) {
            problems.push((def.clone(), 1, format!("bone {b:?} appears twice")));
        }
        let parent = match &bone.parent {
            None => {
                if let Some(first) = root {
                    problems.push((
                        def.clone(),
                        0,
                        format!(
                            "bone {b:?} has no parent, but {first:?} is already the root: a skeleton has one root"
                        ),
                    ));
                } else {
                    root = Some(b);
                }
                None
            }
            Some(p) => {
                let needle = format!("parent: {p:?}");
                match index.get(p.as_str()) {
                    Some(&j) => Some(j),
                    None if skeleton.bones[i..].iter().any(|later| &later.name == p) => {
                        problems.push((
                            needle,
                            0,
                            format!("bone {b:?}: parent {p:?} must be listed before it"),
                        ));
                        None
                    }
                    None => {
                        problems.push((
                            needle,
                            0,
                            format!("bone {b:?}: parent {p:?} doesn't exist"),
                        ));
                        None
                    }
                }
            }
        };
        let at = &bone.at;
        let finite = at
            .pos
            .iter()
            .chain(&at.rot)
            .chain(&at.scale)
            .all(|v| v.is_finite());
        if !finite || at.scale.contains(&0.0) || at.pos.iter().any(|v| v.abs() > 1e4) {
            problems.push((
                def,
                0,
                format!("bone {b:?}: position, rotation and scale must be finite, within 10 km, with no zero scale"),
            ));
        }
        index.entry(b).or_insert(i);
        bones.push(BoneData {
            name: bone.name.clone(),
            parent,
            rest: bone.at,
        });
    }
    if root.is_none() {
        problems.push((
            "bones".into(),
            0,
            "a skeleton needs one root bone, with no parent".into(),
        ));
    }
    if problems.is_empty() {
        Ok(SkeletonData {
            name: name.to_string(),
            bones,
        })
    } else {
        Err(problems)
    }
}

#[cfg(all(test, feature = "pipeline"))]
mod tests {
    use crate::AssetSet;
    use crate::format::Transform;

    #[test]
    fn builds_bones_in_file_order_with_parents_and_rest_transforms() {
        let text = r#"Skeleton(
    bones: [
        (name: "root"),
        (name: "hips",    parent: "root",  at: (pos: (0.0, 0.95, 0.0))),
        (name: "chest",   parent: "hips",  at: (pos: (0.0, 0.25, 0.0), rot: (10.0, 0.0, 0.0))),
        (name: "arm_r",   parent: "chest", at: (pos: (-0.2, 0.22, 0.0))),
        (name: "head",    parent: "chest", at: (pos: (0.0, 0.32, 0.0), scale: (2.0, 2.0, 2.0))),
    ],
)"#;
        let set = AssetSet::build(&[
            ("skeleton/humanoid.ron", text),
            ("skeleton/arm.ron", r#"Skeleton(bones: [(name: "a")])"#),
        ])
        .expect("valid");
        let names: Vec<&str> = set.skeletons.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["arm", "humanoid"]);
        let s = &set.skeletons[1];
        let bones: Vec<(&str, Option<usize>)> = s
            .bones
            .iter()
            .map(|b| (b.name.as_str(), b.parent))
            .collect();
        assert_eq!(
            bones,
            [
                ("root", None),
                ("hips", Some(0)),
                ("chest", Some(1)),
                ("arm_r", Some(2)),
                ("head", Some(2)),
            ]
        );
        assert_eq!(s.bones[0].rest, Transform::default());
        assert_eq!(
            s.bones[2].rest,
            Transform {
                pos: [0.0, 0.25, 0.0],
                rot: [10.0, 0.0, 0.0],
                scale: [1.0; 3]
            }
        );
        assert_eq!(s.bones[4].rest.scale, [2.0; 3]);
    }

    #[test]
    fn reports_bad_skeletons_with_locations() {
        let cases: &[(&str, &str, &str)] = &[
            (
                "duplicate name",
                "Skeleton(bones: [\n  (name: \"root\"),\n  (name: \"a\", parent: \"root\"),\n  (name: \"a\", parent: \"root\"),\n])",
                "skeleton/s.ron:4:4: bone \"a\" appears twice",
            ),
            (
                "second root",
                "Skeleton(bones: [\n  (name: \"root\"),\n  (name: \"other\"),\n])",
                "skeleton/s.ron:3:4: bone \"other\" has no parent, but \"root\" is already the root: a skeleton has one root",
            ),
            (
                "missing parent",
                "Skeleton(bones: [\n  (name: \"root\"),\n  (name: \"a\", parent: \"nope\"),\n])",
                "skeleton/s.ron:3:15: bone \"a\": parent \"nope\" doesn't exist",
            ),
            (
                "parent after child",
                "Skeleton(bones: [\n  (name: \"root\"),\n  (name: \"a\", parent: \"b\"),\n  (name: \"b\", parent: \"root\"),\n])",
                "skeleton/s.ron:3:15: bone \"a\": parent \"b\" must be listed before it",
            ),
            (
                "own parent",
                "Skeleton(bones: [\n  (name: \"root\"),\n  (name: \"a\", parent: \"a\"),\n])",
                "skeleton/s.ron:3:15: bone \"a\": parent \"a\" must be listed before it",
            ),
            (
                "non-finite position",
                "Skeleton(bones: [\n  (name: \"root\"),\n  (name: \"a\", parent: \"root\", at: (pos: (inf, 0.0, 0.0))),\n])",
                "skeleton/s.ron:3:4: bone \"a\": position, rotation and scale must be finite, within 10 km, with no zero scale",
            ),
            (
                "non-finite rotation",
                "Skeleton(bones: [\n  (name: \"root\", at: (rot: (NaN, 0.0, 0.0))),\n])",
                "skeleton/s.ron:2:4: bone \"root\": position, rotation and scale must be finite, within 10 km, with no zero scale",
            ),
            (
                "zero scale",
                "Skeleton(bones: [\n  (name: \"root\", at: (scale: (1.0, 0.0, 1.0))),\n])",
                "skeleton/s.ron:2:4: bone \"root\": position, rotation and scale must be finite, within 10 km, with no zero scale",
            ),
            (
                "too far",
                "Skeleton(bones: [\n  (name: \"root\", at: (pos: (0.0, 2e4, 0.0))),\n])",
                "skeleton/s.ron:2:4: bone \"root\": position, rotation and scale must be finite, within 10 km, with no zero scale",
            ),
            (
                "no root",
                "Skeleton(bones: [])",
                "skeleton/s.ron:1:10: a skeleton needs one root bone, with no parent",
            ),
            (
                "unknown field",
                "Skeleton(bones: [(name: \"root\", length: 1.0)])",
                "skeleton/s.ron:1:",
            ),
        ];
        for (what, text, want) in cases {
            let err = AssetSet::build(&[("skeleton/s.ron", text)])
                .expect_err(what)
                .to_string();
            assert!(err.starts_with(want), "{what}: got {err}");
        }
    }
}
