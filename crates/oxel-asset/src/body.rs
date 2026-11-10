//! Skinned bodies (SPEC 9.6): a glTF binary with three skinned detail levels
//! and the rig they're skinned to, validated and flattened for the renderer.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DMat4, DQuat, DVec3, EulerRot};
use gltf::buffer::Source;
use gltf::mesh::{Mode, Semantic};

use crate::format::{Body, Bone, Skeleton, Transform};
use crate::{MaterialId, SkeletonId};

/// Detail levels a body has, full detail first.
pub const LEVELS: usize = 3;
/// The triangle count each level aims at.
pub const TRIANGLES: [usize; LEVELS] = [12_000, 6_000, 3_000];
/// How far a level's triangle count may stray from its aim, as a fraction.
pub const TRIANGLE_TOLERANCE: f64 = 0.25;
/// The shortest and tallest a body may stand, in metres.
pub const HEIGHT_RANGE: (f32, f32) = (1.4, 2.1);
/// How far, in metres, a bone's rest position may lie outside the bounding
/// box of the body's full-detail mesh. Joint centres sit inside the flesh, so
/// a fitted rig needs no slack beyond fitting and rounding error; 5 cm allows
/// that while a rig sized for another body (10% off is 15 cm on a 1.5 m body)
/// fails.
pub const RIG_MARGIN: f64 = 0.05;
/// The most a vertex's joint weights may differ from summing to one.
pub const WEIGHT_TOLERANCE: f32 = 1e-3;

/// A built skinned body.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyData {
    /// The file's name; its skeleton has the same name.
    pub name: String,
    /// The rig, registered as `skeleton/<name>`.
    pub skeleton: SkeletonId,
    /// The detail levels, full detail first ([`LEVELS`] of them).
    pub levels: Vec<BodyLevel>,
    /// Which level to draw by projected size: full detail first, at `below_px` infinity.
    pub lods: Vec<BodyLodData>,
    /// Per skeleton bone, the matrix taking the mesh into the bone's rest
    /// space, column-major (glTF's inverse bind matrices, reordered to the
    /// skeleton's bones).
    pub inverse_bind: Vec<[[f32; 4]; 4]>,
    /// Standing height of the full-detail mesh in metres.
    pub height: f32,
}

/// One detail level: an indexed triangle mesh, each vertex skinned to up to four bones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BodyLevel {
    /// Rest-pose positions in metres.
    pub positions: Vec<[f32; 3]>,
    /// Unit normals, one per vertex.
    pub normals: Vec<[f32; 3]>,
    /// Bone indices into the skeleton's [`crate::SkeletonData::bones`].
    pub joints: Vec<[u16; 4]>,
    /// The weight of each of `joints`, summing to one.
    pub weights: Vec<[f32; 4]>,
    /// Vertex indices, three per triangle.
    pub triangles: Vec<[u32; 3]>,
    /// The material of each triangle.
    pub materials: Vec<MaterialId>,
}

/// A body's level of detail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyLodData {
    /// Projected size in canvas pixels below which this applies.
    pub below_px: f32,
    /// The level to draw, or `None` to draw nothing.
    pub level: Option<usize>,
}

/// The bones an arm hangs from: each arm is its clavicle and every bone
/// below it (upper arm, forearm, hand, fingers and twist bones).
pub const ARM_ROOTS: [&str; 2] = ["clavicle_l", "clavicle_r"];

/// Which of `skeleton`'s bones belong to an arm ([`ARM_ROOTS`] and their
/// descendants), one flag per bone in skeleton order.
pub fn arm_bones(skeleton: &crate::SkeletonData) -> Vec<bool> {
    let mut arm: Vec<bool> = Vec::with_capacity(skeleton.bones.len());
    for bone in &skeleton.bones {
        // Parents come before their children.
        let inherited = bone.parent.is_some_and(|p| arm[p]);
        arm.push(inherited || ARM_ROOTS.contains(&bone.name.as_str()));
    }
    arm
}

/// The triangles of `level` that belong to the arms, in mesh order: those
/// whose three vertices carry, on average, at least half their weight on
/// bones `arm` flags (see [`arm_bones`]). The first-person viewmodel draws
/// a body as these (SPEC 7.7).
pub fn arm_triangles(level: &BodyLevel, arm: &[bool]) -> Vec<[u32; 3]> {
    let on_arm = |v: u32| -> f32 {
        let Ok(v) = usize::try_from(v) else {
            return 0.0;
        };
        let (Some(joints), Some(weights)) = (level.joints.get(v), level.weights.get(v)) else {
            return 0.0;
        };
        joints
            .iter()
            .zip(weights)
            .filter(|(j, _)| arm.get(usize::from(**j)).copied().unwrap_or(false))
            .map(|(_, w)| *w)
            .sum()
    };
    level
        .triangles
        .iter()
        .filter(|t| t.iter().map(|&v| on_arm(v)).sum::<f32>() >= 1.5)
        .copied()
        .collect()
}

/// A problem in a body file: the text to locate it by, which appearance of
/// that text (from 0), and the message.
pub(crate) type Problem = (String, usize, String);

/// A loaded body: its rig as a skeleton, to register, and the built body
/// (with a placeholder skeleton ID).
pub(crate) struct Loaded {
    pub skeleton: Skeleton,
    pub data: BodyData,
}

/// Validates `body` and the glTF `bytes` it names (`None` if there's no such
/// file) and builds it. `materials` maps every game material to its ID.
pub(crate) fn load(
    name: &str,
    body: &Body,
    bytes: Option<&[u8]>,
    materials: &BTreeMap<String, MaterialId>,
) -> Result<Loaded, Vec<Problem>> {
    let mut problems = Vec::new();
    let mesh_at = format!("mesh: {:?}", body.mesh);
    let lods = check_lods(body, &mut problems);
    for (key, material) in &body.materials {
        if !materials.contains_key(material) {
            problems.push((
                format!("{key:?}: {material:?}"),
                0,
                format!("material {material:?} doesn't exist"),
            ));
        }
    }
    let file = &body.mesh;
    if file.contains('/') || !file.ends_with(".glb") {
        problems.push((
            mesh_at,
            0,
            format!("mesh {file:?}: name a .glb file beside the body file"),
        ));
        return Err(problems);
    }
    let Some(bytes) = bytes else {
        problems.push((mesh_at, 0, format!("mesh file {file:?} doesn't exist")));
        return Err(problems);
    };
    let read = match read(bytes) {
        Ok(read) => read,
        Err(messages) => {
            for m in messages {
                problems.push((mesh_at.clone(), 0, format!("{file}: {m}")));
            }
            return Err(problems);
        }
    };
    let mut levels = Vec::new();
    for (i, mesh) in read.meshes.into_iter().enumerate() {
        let mut level = BodyLevel {
            positions: mesh.positions,
            normals: mesh.normals,
            joints: mesh.joints,
            weights: mesh.weights,
            triangles: Vec::new(),
            materials: Vec::new(),
        };
        for (gltf_material, triangles) in mesh.primitives {
            match body.materials.get(&gltf_material) {
                Some(m) => {
                    if let Some(&id) = materials.get(m) {
                        level
                            .materials
                            .extend(std::iter::repeat_n(id, triangles.len()));
                        level.triangles.extend(triangles);
                    }
                }
                None => problems.push((
                    "materials".into(),
                    0,
                    format!(
                        "{file}: mesh {i} uses glTF material {gltf_material:?}, which materials doesn't map"
                    ),
                )),
            }
        }
        levels.push(level);
    }
    for key in body.materials.keys() {
        if !read.material_names.contains(key) {
            problems.push((
                format!("{key:?}:"),
                0,
                format!("{file} has no glTF material {key:?}"),
            ));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Loaded {
        skeleton: read.skeleton,
        data: BodyData {
            name: name.to_string(),
            skeleton: SkeletonId(0),
            levels,
            lods,
            inverse_bind: read.inverse_bind,
            height: read.height,
        },
    })
}

/// Checks the `lod` list and returns the levels to draw, full detail first.
fn check_lods(body: &Body, problems: &mut Vec<Problem>) -> Vec<BodyLodData> {
    let mut lods = vec![BodyLodData {
        below_px: f32::INFINITY,
        level: Some(0),
    }];
    let mut last = f32::INFINITY;
    let mut last_level = 0;
    for (i, lod) in body.lod.iter().enumerate() {
        let at = || ("below_px".to_string(), i);
        if !(lod.below_px > 0.0 && lod.below_px < last) {
            let (near, n) = at();
            problems.push((
                near,
                n,
                "lod below_px values must be positive and decreasing".into(),
            ));
        }
        last = lod.below_px;
        let level = match (lod.mesh, lod.cull) {
            (Some(m), false) => {
                let m = usize::try_from(m).unwrap_or(usize::MAX);
                if !(1..LEVELS).contains(&m) || m < last_level {
                    let (near, n) = at();
                    problems.push((
                        near,
                        n,
                        format!(
                            "lod mesh must be 1 to {} and not fall back to more detail",
                            LEVELS - 1
                        ),
                    ));
                }
                last_level = m;
                Some(m)
            }
            (None, true) => None,
            _ => {
                let (near, n) = at();
                problems.push((near, n, "a body lod either names a mesh or culls".into()));
                None
            }
        };
        lods.push(BodyLodData {
            below_px: lod.below_px,
            level,
        });
    }
    lods
}

/// What a valid glTF body holds.
struct Read {
    skeleton: Skeleton,
    inverse_bind: Vec<[[f32; 4]; 4]>,
    meshes: Vec<ReadMesh>,
    material_names: BTreeSet<String>,
    height: f32,
}

/// One glTF mesh: its vertices, joints remapped to skeleton bones, and its
/// triangles grouped by glTF material name.
struct ReadMesh {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
    primitives: Vec<(String, Vec<[u32; 3]>)>,
}

/// Parses and checks the glTF binary, returning every problem found.
fn read(bytes: &[u8]) -> Result<Read, Vec<String>> {
    if !bytes.starts_with(b"glTF") {
        return Err(vec!["isn't a glTF binary (.glb)".into()]);
    }
    let gltf = gltf::Gltf::from_slice(bytes)
        .map_err(|e| vec![format!("isn't a valid glTF binary: {e}")])?;
    let blob = gltf.blob.as_deref();
    for buffer in gltf.buffers() {
        if !matches!(buffer.source(), Source::Bin) || blob.is_none() {
            return Err(vec![format!(
                "buffer {} isn't embedded; export a .glb with its data inside",
                buffer.index()
            )]);
        }
    }
    let get = |buffer: gltf::Buffer<'_>| match buffer.source() {
        Source::Bin => blob,
        Source::Uri(_) => None,
    };

    let skins: Vec<gltf::Skin<'_>> = gltf.skins().collect();
    let [skin] = skins.as_slice() else {
        return Err(vec![format!(
            "has {} skins; a body is skinned to one rig",
            skins.len()
        )]);
    };
    let (skeleton, bone_of, inverse_bind) = rig(&gltf, skin, get)?;

    let meshes: Vec<gltf::Mesh<'_>> = gltf.meshes().collect();
    if meshes.len() != LEVELS {
        return Err(vec![format!(
            "has {} meshes; a body has {LEVELS} detail levels, of about {}, {} and {} triangles",
            meshes.len(),
            TRIANGLES[0],
            TRIANGLES[1],
            TRIANGLES[2]
        )]);
    }
    let mut problems = Vec::new();
    let mut material_names = BTreeSet::new();
    let mut read_meshes = Vec::new();
    for mesh in &meshes {
        let i = mesh.index();
        let users: Vec<gltf::Node<'_>> = gltf
            .nodes()
            .filter(|n| n.mesh().is_some_and(|m| m.index() == i))
            .collect();
        if users.is_empty()
            || users
                .iter()
                .any(|n| n.skin().is_none_or(|s| s.index() != skin.index()))
        {
            problems.push(format!("mesh {i} isn't skinned to the rig"));
        }
        match read_mesh(mesh, &bone_of, get, &mut material_names) {
            Ok(m) => {
                let tris: usize = m.primitives.iter().map(|(_, t)| t.len()).sum();
                let want = TRIANGLES[i];
                let slack = (want as f64 * TRIANGLE_TOLERANCE) as usize;
                if tris.abs_diff(want) > slack {
                    problems.push(format!(
                        "mesh {i} has {tris} triangles; detail level {i} has about {want} (within {}%)",
                        (TRIANGLE_TOLERANCE * 100.0) as u32
                    ));
                }
                read_meshes.push(m);
            }
            Err(mut p) => problems.append(&mut p),
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let ys = read_meshes[0].positions.iter().map(|p| p[1]);
    let (lo, hi) = ys.fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), y| {
        (lo.min(y), hi.max(y))
    });
    let height = hi - lo;
    if !(HEIGHT_RANGE.0..=HEIGHT_RANGE.1).contains(&height) {
        return Err(vec![format!(
            "the body is {height:.3} m tall; a body is {} to {} m",
            HEIGHT_RANGE.0, HEIGHT_RANGE.1
        )]);
    }
    rig_fits(&skeleton, &read_meshes[0].positions)?;
    Ok(Read {
        skeleton,
        inverse_bind,
        meshes: read_meshes,
        material_names,
        height,
    })
}

/// Checks that every bone's rest position, composed to body space, lies
/// inside the mesh's bounding box grown by [`RIG_MARGIN`]; the error names
/// the bone furthest outside it.
fn rig_fits(skeleton: &Skeleton, positions: &[[f32; 3]]) -> Result<(), Vec<String>> {
    let (lo, hi) = positions
        .iter()
        .fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), p| {
            let p = DVec3::from_array(p.map(f64::from));
            (lo.min(p), hi.max(p))
        });
    let mut world: Vec<(&str, DMat4)> = Vec::with_capacity(skeleton.bones.len());
    let mut worst: Option<(&str, DVec3, f64)> = None;
    for bone in &skeleton.bones {
        let at = &bone.at;
        let local = DMat4::from_scale_rotation_translation(
            DVec3::from_array(at.scale.map(f64::from)),
            at.rotation(),
            at.position(),
        );
        let parent = bone
            .parent
            .as_deref()
            .and_then(|p| world.iter().find(|(n, _)| *n == p))
            .map_or(DMat4::IDENTITY, |(_, m)| *m);
        let m = parent * local;
        let pos = m.w_axis.truncate();
        let out = (lo - pos).max(pos - hi).max(DVec3::ZERO).max_element();
        if out > RIG_MARGIN && worst.is_none_or(|(_, _, w)| out > w) {
            worst = Some((&bone.name, pos, out));
        }
        world.push((&bone.name, m));
    }
    match worst {
        None => Ok(()),
        Some((name, p, out)) => Err(vec![format!(
            "bone {name:?} rests at ({:.3}, {:.3}, {:.3}), {:.3} m outside the mesh's box ({:.3}, {:.3}, {:.3}) to ({:.3}, {:.3}, {:.3}) grown by {RIG_MARGIN} m; fit the rig to this body",
            p.x, p.y, p.z, out, lo.x, lo.y, lo.z, hi.x, hi.y, hi.z
        )]),
    }
}

/// A skeleton built from the skin's joints, the bone index of each joint (in
/// skin order), and each bone's inverse bind matrix.
type Rig = (Skeleton, Vec<u16>, Vec<[[f32; 4]; 4]>);

/// Builds the skeleton from the skin's joints: they must form one tree. Bones
/// are in depth-first order from the root, so parents come first. The root's
/// rest transform includes every node above it.
fn rig<'s>(
    gltf: &gltf::Gltf,
    skin: &gltf::Skin<'_>,
    get: impl Clone + Fn(gltf::Buffer<'_>) -> Option<&'s [u8]>,
) -> Result<Rig, Vec<String>> {
    let nodes: Vec<gltf::Node<'_>> = gltf.nodes().collect();
    let mut parent: Vec<Option<usize>> = vec![None; nodes.len()];
    for node in &nodes {
        for child in node.children() {
            parent[child.index()] = Some(node.index());
        }
    }
    let joints: Vec<usize> = skin.joints().map(|n| n.index()).collect();
    if joints.is_empty() {
        return Err(vec!["the rig has no joints".into()]);
    }
    if joints.len() > usize::from(u16::MAX) {
        return Err(vec![format!("the rig has {} joints", joints.len())]);
    }
    let mut problems = Vec::new();
    let mut slot: BTreeMap<usize, usize> = BTreeMap::new();
    for (j, &node) in joints.iter().enumerate() {
        if slot.insert(node, j).is_some() {
            problems.push(format!("node {node} is a joint twice"));
        }
    }
    let name = |node: usize| nodes[node].name().unwrap_or("").to_string();
    for &node in &joints {
        if nodes[node].name().is_none_or(str::is_empty) {
            problems.push(format!("joint node {node} has no name"));
        }
    }
    let roots: Vec<usize> = joints
        .iter()
        .copied()
        .filter(|&n| parent[n].is_none_or(|p| !slot.contains_key(&p)))
        .collect();
    if roots.len() != 1 {
        let names: Vec<String> = roots.iter().map(|&n| format!("{:?}", name(n))).collect();
        problems.push(format!(
            "the joints don't form one tree: {} roots ({})",
            roots.len(),
            names.join(", ")
        ));
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let root = roots[0];

    // Depth-first from the root, children in file order.
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if !seen.insert(n) {
            continue;
        }
        order.push(n);
        let kids: Vec<usize> = nodes[n]
            .children()
            .map(|c| c.index())
            .filter(|c| slot.contains_key(c))
            .collect();
        stack.extend(kids.into_iter().rev());
    }
    if order.len() != joints.len() {
        return Err(vec![format!(
            "the joints don't form one tree: {} of {} are below the root {:?}",
            order.len(),
            joints.len(),
            name(root)
        )]);
    }

    // The root's rest transform is its world transform.
    let mut world = local(&nodes[root]);
    let mut up = parent[root];
    let mut guard = 0;
    while let Some(p) = up {
        world = local(&nodes[p]) * world;
        up = parent[p];
        guard += 1;
        if guard > nodes.len() {
            return Err(vec!["the node hierarchy has a cycle".into()]);
        }
    }

    let mut bone_of = vec![0u16; joints.len()];
    let mut bones = Vec::new();
    for (b, &n) in order.iter().enumerate() {
        bone_of[slot[&n]] = u16::try_from(b).expect("joint count was checked to fit u16");
        let at = if n == root {
            let (s, r, t) = world.to_scale_rotation_translation();
            transform(t, r, s)
        } else {
            let (t, r, s) = nodes[n].transform().decomposed();
            transform(
                DVec3::from_array(t.map(f64::from)),
                DQuat::from_array(r.map(f64::from)),
                DVec3::from_array(s.map(f64::from)),
            )
        };
        bones.push(Bone {
            name: name(n),
            parent: (n != root).then(|| parent[n].map(name)).flatten(),
            at,
        });
    }

    let identity = DMat4::IDENTITY
        .to_cols_array_2d()
        .map(|c| c.map(|v| v as f32));
    let mut inverse_bind = vec![identity; joints.len()];
    if skin.inverse_bind_matrices().is_some() {
        let Some(ibm) = skin.reader(get).read_inverse_bind_matrices() else {
            return Err(vec!["the rig's inverse bind matrices can't be read".into()]);
        };
        let ibm: Vec<[[f32; 4]; 4]> = ibm.collect();
        if ibm.len() != joints.len() {
            return Err(vec![format!(
                "the rig has {} joints but {} inverse bind matrices",
                joints.len(),
                ibm.len()
            )]);
        }
        for (j, m) in ibm.into_iter().enumerate() {
            if m.iter().flatten().any(|v| !v.is_finite()) {
                return Err(vec![format!(
                    "joint {:?}'s inverse bind matrix isn't finite",
                    name(joints[j])
                )]);
            }
            inverse_bind[usize::from(bone_of[j])] = m;
        }
    }
    Ok((Skeleton { bones }, bone_of, inverse_bind))
}

/// A node's local transform.
fn local(node: &gltf::Node<'_>) -> DMat4 {
    let m = node.transform().matrix();
    DMat4::from_cols_array_2d(&m.map(|c| c.map(f64::from)))
}

/// A rest transform in the text convention: degrees of yaw, pitch and roll.
fn transform(t: DVec3, r: DQuat, s: DVec3) -> Transform {
    let (yaw, pitch, neg_roll) = r.normalize().to_euler(EulerRot::YXZ);
    // Degrees and metres of a rig are far inside f32's range.
    Transform {
        pos: t.to_array().map(|v| v as f32),
        rot: [yaw, pitch, -neg_roll].map(|a| a.to_degrees() as f32),
        scale: s.to_array().map(|v| v as f32),
    }
}

/// Reads one mesh's primitives into one vertex list, checking every vertex.
fn read_mesh<'s>(
    mesh: &gltf::Mesh<'_>,
    bone_of: &[u16],
    get: impl Clone + Fn(gltf::Buffer<'_>) -> Option<&'s [u8]>,
    material_names: &mut BTreeSet<String>,
) -> Result<ReadMesh, Vec<String>> {
    let i = mesh.index();
    let mut problems = Vec::new();
    let mut out = ReadMesh {
        positions: Vec::new(),
        normals: Vec::new(),
        joints: Vec::new(),
        weights: Vec::new(),
        primitives: Vec::new(),
    };
    for prim in mesh.primitives() {
        let p = prim.index();
        let at = format!("mesh {i} primitive {p}");
        if prim.mode() != Mode::Triangles {
            problems.push(format!("{at} isn't a triangle list"));
            continue;
        }
        let Some(material) = prim.material().name().map(str::to_string) else {
            problems.push(format!(
                "{at} has no named material; give it one and map it in materials"
            ));
            continue;
        };
        material_names.insert(material.clone());
        let reader = prim.reader(get.clone());
        let Some(positions) = reader.read_positions() else {
            problems.push(format!("{at} has no positions"));
            continue;
        };
        let positions: Vec<[f32; 3]> = positions.collect();
        let base = out.positions.len();
        let count = positions.len();
        if prim.get(&Semantic::Normals).is_none() {
            problems.push(format!("{at} has no normals: every vertex needs a normal"));
            continue;
        }
        let normals: Vec<[f32; 3]> = reader
            .read_normals()
            .map(Iterator::collect)
            .unwrap_or_default();
        let (Some(joints), Some(weights)) = (reader.read_joints(0), reader.read_weights(0)) else {
            problems.push(format!(
                "{at} isn't skinned: it needs JOINTS_0 and WEIGHTS_0"
            ));
            continue;
        };
        let joints: Vec<[u16; 4]> = joints.into_u16().collect();
        let weights: Vec<[f32; 4]> = weights.into_f32().collect();
        if normals.len() != count || joints.len() != count || weights.len() != count {
            problems.push(format!(
                "{at}: its normals, joints and weights don't match its {count} positions"
            ));
            continue;
        }
        // Later sets hold a fifth weight and up.
        let mut set = 1;
        while let Some(more) = reader.read_weights(set) {
            if let Some(v) = more.into_f32().position(|w| w.iter().any(|&x| x != 0.0)) {
                problems.push(format!("{at}: vertex {v} has more than four joint weights"));
            }
            set += 1;
        }
        let mut first = |what: &str, v: usize| {
            problems.push(format!("{at}: vertex {v} {what}"));
        };
        if let Some(v) = positions
            .iter()
            .position(|p| p.iter().any(|x| !x.is_finite() || x.abs() > 1e4))
        {
            first("isn't finite and within 10 km", v);
        }
        if let Some(v) = normals.iter().position(|n| {
            let len2: f32 = n.iter().map(|x| x * x).sum();
            !(len2.is_finite() && len2 > 1e-6)
        }) {
            first("has no normal (its normal is zero or not finite)", v);
        }
        if let Some(v) = weights.iter().position(|w| {
            let sum: f32 = w.iter().sum();
            w.iter().any(|x| !(x.is_finite() && *x >= 0.0)) || (sum - 1.0).abs() > WEIGHT_TOLERANCE
        }) {
            let sum: f32 = weights[v].iter().sum();
            first(
                &format!("has joint weights summing to {sum}, not 1 (within {WEIGHT_TOLERANCE})"),
                v,
            );
        }
        if let Some(v) = joints
            .iter()
            .position(|j| j.iter().any(|&k| usize::from(k) >= bone_of.len()))
        {
            first(
                &format!("names a joint past the rig's {}", bone_of.len()),
                v,
            );
        }
        let indices: Vec<u32> = match reader.read_indices() {
            Some(ix) => ix.into_u32().collect(),
            None => (0..u32::try_from(count).unwrap_or(u32::MAX)).collect(),
        };
        if !indices.len().is_multiple_of(3) {
            problems.push(format!("{at}: its index count isn't a multiple of 3"));
        }
        if let Some(&bad) = indices.iter().find(|&&ix| ix as usize >= count) {
            problems.push(format!("{at}: index {bad} is past its {count} vertices"));
        }
        if !problems.is_empty() {
            continue;
        }
        let offset = u32::try_from(base).map_err(|_| vec![format!("{at}: too many vertices")])?;
        let triangles = indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| [t[0] + offset, t[1] + offset, t[2] + offset])
            .collect();
        out.positions.extend(positions);
        out.normals.extend(normals.into_iter().map(|n| {
            let len = n.iter().map(|x| x * x).sum::<f32>().sqrt();
            n.map(|x| x / len)
        }));
        // Zero-weight slots point at the root, so every index is a bone.
        out.joints.extend(joints.iter().zip(&weights).map(|(j, w)| {
            std::array::from_fn(|k| {
                if w[k] == 0.0 {
                    0
                } else {
                    bone_of[usize::from(j[k])]
                }
            })
        }));
        out.weights.extend(weights);
        out.primitives.push((material, triangles));
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(problems)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use glam::{DQuat, DVec3};

    use super::*;
    use crate::AssetSet;
    use crate::library::validate_with;

    /// How a test body's glTF differs from a valid one.
    #[derive(Clone)]
    pub(crate) struct Spec {
        /// Triangles per mesh, one mesh each.
        pub triangles: Vec<usize>,
        pub height: f32,
        pub normals: bool,
        pub normal: [f32; 3],
        /// The weights of joints 0 and 1 at every vertex.
        pub weights: [f32; 2],
        /// A nonzero WEIGHTS_1: a fifth influence.
        pub fifth_weight: bool,
        /// A third joint outside the root's tree.
        pub two_roots: bool,
        pub material: &'static str,
        /// How much larger than the mesh the rig's translations are.
        pub rig_scale: f32,
    }

    impl Default for Spec {
        fn default() -> Self {
            Self {
                triangles: TRIANGLES.to_vec(),
                height: 1.7,
                normals: true,
                normal: [0.0, 0.0, 1.0],
                weights: [0.25, 0.75],
                fifth_weight: false,
                two_roots: false,
                material: "skin",
                rig_scale: 1.0,
            }
        }
    }

    /// The child joint's rest rotation: 90 degrees about +Y.
    const CHILD_ROT: [f32; 4] = [
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
    ];

    /// The binary chunk being written, with its views and accessors as JSON.
    #[derive(Default)]
    struct Bin {
        data: Vec<u8>,
        views: Vec<String>,
        accessors: Vec<String>,
    }

    impl Bin {
        fn push(
            &mut self,
            bytes: &[u8],
            component: u32,
            count: usize,
            ty: &str,
            extra: &str,
        ) -> usize {
            let offset = self.data.len();
            self.data.extend_from_slice(bytes);
            self.views.push(format!(
                r#"{{"buffer":0,"byteOffset":{offset},"byteLength":{}}}"#,
                bytes.len()
            ));
            self.accessors.push(format!(
                r#"{{"bufferView":{},"componentType":{component},"count":{count},"type":"{ty}"{extra}}}"#,
                self.views.len() - 1
            ));
            self.accessors.len() - 1
        }
    }

    fn f32s(v: impl IntoIterator<Item = f32>) -> Vec<u8> {
        v.into_iter().flat_map(f32::to_le_bytes).collect()
    }

    /// One skinned mesh: a vertical strip of `tris` triangles, `height` tall.
    fn strip(bin: &mut Bin, s: &Spec, tris: usize) -> String {
        let quads = tris / 2;
        let n = 2 * (quads + 1);
        let step = s.height / quads as f32;
        let positions = f32s((0..=quads).flat_map(|k| {
            let y = k as f32 * step;
            [0.0, y, 0.0, 0.1, y, 0.0]
        }));
        let p = bin.push(
            &positions,
            5126,
            n,
            "VEC3",
            &format!(r#","min":[0,0,0],"max":[0.1,{},0]"#, quads as f32 * step),
        );
        let normals = f32s((0..n).flat_map(|_| s.normal));
        let nrm = bin.push(&normals, 5126, n, "VEC3", "");
        let joints: Vec<u8> = (0..n)
            .flat_map(|_| [0u16, 1, 0, 0])
            .flat_map(u16::to_le_bytes)
            .collect();
        let j = bin.push(&joints, 5123, n, "VEC4", "");
        let weights = f32s((0..n).flat_map(|_| [s.weights[0], s.weights[1], 0.0, 0.0]));
        let w = bin.push(&weights, 5126, n, "VEC4", "");
        let indices: Vec<u8> = (0..quads)
            .flat_map(|k| {
                let a = 2 * u32::try_from(k).expect("test meshes are small");
                [a, a + 1, a + 2, a + 1, a + 3, a + 2]
            })
            .flat_map(u32::to_le_bytes)
            .collect();
        let i = bin.push(&indices, 5125, quads * 6, "SCALAR", "");
        let mut attributes = format!(r#""POSITION":{p},"JOINTS_0":{j},"WEIGHTS_0":{w}"#);
        if s.normals {
            attributes.push_str(&format!(r#","NORMAL":{nrm}"#));
        }
        if s.fifth_weight {
            let j1 = bin.push(&joints, 5123, n, "VEC4", "");
            let w1 = bin.push(
                &f32s((0..n).flat_map(|_| [0.1, 0.0, 0.0, 0.0])),
                5126,
                n,
                "VEC4",
                "",
            );
            attributes.push_str(&format!(r#","JOINTS_1":{j1},"WEIGHTS_1":{w1}"#));
        }
        format!(
            r#"{{"primitives":[{{"attributes":{{{attributes}}},"indices":{i},"material":0}}]}}"#
        )
    }

    /// A glTF binary body. Nodes: 0 an armature holding 1 the root joint,
    /// whose child is 2 "child"; 3 "stray", beside the root; then one node
    /// per mesh. The skin lists child before root, so joint indices must be
    /// remapped to bones.
    pub(crate) fn glb(s: &Spec) -> Vec<u8> {
        let mut bin = Bin::default();
        let meshes: Vec<String> = s.triangles.iter().map(|&t| strip(&mut bin, s, t)).collect();
        let joints: &[usize] = if s.two_roots { &[2, 1, 3] } else { &[2, 1] };
        // Inverse bind matrices translating x by 1, 2, 3 in skin order.
        let ibm = f32s((1..=joints.len()).flat_map(|k| {
            let mut m = [0.0f32; 16];
            for d in 0..4 {
                m[d * 5] = 1.0;
            }
            m[12] = k as f32;
            m
        }));
        let ibm = bin.push(&ibm, 5126, joints.len(), "MAT4", "");
        let mut nodes = vec![
            r#"{"name":"armature","translation":[0.05,0,0],"children":[1,3]}"#.to_string(),
            format!(
                r#"{{"name":"root","translation":[0,{},0],"children":[2]}}"#,
                0.9 * s.rig_scale
            ),
            format!(
                r#"{{"name":"child","translation":[0,{},0],"rotation":[{},{},{},{}]}}"#,
                0.5 * s.rig_scale,
                CHILD_ROT[0],
                CHILD_ROT[1],
                CHILD_ROT[2],
                CHILD_ROT[3]
            ),
            r#"{"name":"stray","translation":[0.2,0,0]}"#.to_string(),
        ];
        let mut scene = vec!["0".to_string()];
        for m in 0..meshes.len() {
            scene.push((nodes.len()).to_string());
            nodes.push(format!(r#"{{"name":"level{m}","mesh":{m},"skin":0}}"#));
        }
        let list = |v: &[String]| v.join(",");
        let joint_list: Vec<String> = joints.iter().map(usize::to_string).collect();
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{}]}}],"nodes":[{}],"skins":[{{"joints":[{}],"inverseBindMatrices":{ibm}}}],"meshes":[{}],"materials":[{{"name":"{}"}}],"accessors":[{}],"bufferViews":[{}],"buffers":[{{"byteLength":{}}}]}}"#,
            list(&scene),
            list(&nodes),
            list(&joint_list),
            list(&meshes),
            s.material,
            list(&bin.accessors),
            list(&bin.views),
            bin.data.len(),
        );
        let mut json = json.into_bytes();
        while json.len() % 4 != 0 {
            json.push(b' ');
        }
        let mut data = bin.data;
        while data.len() % 4 != 0 {
            data.push(0);
        }
        let len = |n: usize| {
            u32::try_from(n)
                .expect("test files are small")
                .to_le_bytes()
        };
        let mut out = Vec::new();
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&len(12 + 8 + json.len() + 8 + data.len()));
        out.extend_from_slice(&len(json.len()));
        out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        out.extend_from_slice(&json);
        out.extend_from_slice(&len(data.len()));
        out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    pub(crate) const BODY: &str =
        "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"skin\" },\n)";

    /// A palette, texture and material `skin`, the body `w`, and `extra`
    /// (replacing a file of the same path).
    pub(crate) fn sources(
        extra: &[(&'static str, &'static str)],
    ) -> Vec<(&'static str, &'static str)> {
        let mut s = vec![
            ("palette/p.ron", r##"Palette(colors: [("a", "#806050")])"##),
            (
                "texture/t.ron",
                "Texture(palette: \"p\", keys: [('#', \"a\")], rows: \"\n########\n########\n########\n########\n########\n########\n########\n########\n\")",
            ),
            ("material/skin.ron", "Material(texture: \"t\")"),
            ("body/w.ron", BODY),
        ];
        for &(path, text) in extra {
            s.retain(|(p, _)| *p != path);
            s.push((path, text));
        }
        s
    }

    fn build(extra: &[(&'static str, &'static str)], glb: &[u8]) -> Result<AssetSet, String> {
        AssetSet::build_with(&sources(extra), &[("body/w.glb", glb)]).map_err(|e| e.to_string())
    }

    #[test]
    fn builds_a_body_and_registers_its_skeleton() {
        let anim = r#"Anim(skeleton: "w", length: 1, looped: false, interp: Step, tracks: [(bone: "child", rot: [(1, (10.0, 0.0, 0.0))])])"#;
        let extra = [
            ("skeleton/a.ron", r#"Skeleton(bones: [(name: "a")])"#),
            ("anim/wave.ron", anim),
        ];
        let set = build(&extra, &glb(&Spec::default())).unwrap_or_else(|e| panic!("{e}"));
        // The rig is registered after the hand-written "a", in name order.
        let names: Vec<&str> = set.skeletons.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["a", "w"]);
        let body = &set.bodies[0];
        assert_eq!((body.name.as_str(), body.skeleton), ("w", SkeletonId(1)));
        assert_eq!(set.anims[0].skeleton, SkeletonId(1));

        let rig = &set.skeletons[1];
        let bones: Vec<(&str, Option<usize>)> = rig
            .bones
            .iter()
            .map(|b| (b.name.as_str(), b.parent))
            .collect();
        assert_eq!(bones, [("root", None), ("child", Some(0))]);
        // The root's rest includes the armature above it.
        let root = rig.bones[0].rest.position();
        assert!(root.distance(DVec3::new(0.05, 0.9, 0.0)) < 1e-6, "{root}");
        let child = &rig.bones[1].rest;
        assert!(child.position().distance(DVec3::new(0.0, 0.5, 0.0)) < 1e-6);
        let want = DQuat::from_array(CHILD_ROT.map(f64::from));
        assert!(
            child.rotation().dot(want).abs() > 1.0 - 1e-6,
            "{:?} vs {want:?}",
            child.rot
        );
        // Inverse bind matrices are reordered to bones: the root's is skin joint 1's.
        assert_eq!(body.inverse_bind[0][3][0], 2.0);
        assert_eq!(body.inverse_bind[1][3][0], 1.0);

        let counts: Vec<(usize, usize)> = body
            .levels
            .iter()
            .map(|l| (l.positions.len(), l.triangles.len()))
            .collect();
        assert_eq!(counts, [(12_002, 12_000), (6002, 6000), (3002, 3000)]);
        for level in &body.levels {
            assert_eq!(level.normals.len(), level.positions.len());
            assert_eq!(level.materials.len(), level.triangles.len());
            assert!(level.materials.iter().all(|&m| m == MaterialId(0)));
            // Skin joint 0 is the child (bone 1), joint 1 the root (bone 0);
            // zero-weight slots point at the root.
            assert_eq!(level.joints[0], [1, 0, 0, 0]);
            assert_eq!(level.weights[0], [0.25, 0.75, 0.0, 0.0]);
            assert_eq!(level.triangles[1], [1, 3, 2]);
        }
        assert!((body.height - 1.7).abs() < 1e-5, "{}", body.height);
        assert_eq!(
            body.lods,
            [BodyLodData {
                below_px: f32::INFINITY,
                level: Some(0)
            }]
        );

        let names = validate_with(&sources(&extra), &[("body/w.glb", &glb(&Spec::default()))])
            .expect("valid");
        let kind = |k: &str| {
            names
                .kinds
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, l)| l.clone())
                .expect("every kind is listed")
        };
        assert_eq!(kind("skeleton"), ["a", "w"]);
        assert_eq!(kind("body"), ["w"]);
    }

    #[test]
    fn lods_and_tolerances() {
        let ron = "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"skin\" },\n    lod: [(below_px: 90, mesh: 1), (below_px: 40, mesh: 2), (below_px: 1, cull: true)],\n)";
        let set =
            build(&[("body/w.ron", ron)], &glb(&Spec::default())).unwrap_or_else(|e| panic!("{e}"));
        let levels: Vec<(f32, Option<usize>)> = set.bodies[0]
            .lods
            .iter()
            .map(|l| (l.below_px, l.level))
            .collect();
        assert_eq!(
            levels,
            [
                (f32::INFINITY, Some(0)),
                (90.0, Some(1)),
                (40.0, Some(2)),
                (1.0, None)
            ]
        );
        // Weights within 1e-3 of one, triangle counts within 25%, and heights
        // at the ends of the range all pass.
        for spec in [
            Spec {
                weights: [0.25, 0.7505],
                ..Spec::default()
            },
            Spec {
                triangles: vec![10_000, 7000, 2500],
                ..Spec::default()
            },
            Spec {
                height: 1.4,
                ..Spec::default()
            },
            Spec {
                height: 1.45,
                ..Spec::default()
            },
            Spec {
                height: 2.1,
                ..Spec::default()
            },
            // The child at y 1.736, 3.6 cm above the mesh: inside the margin.
            Spec {
                rig_scale: 1.24,
                ..Spec::default()
            },
        ] {
            build(&[], &glb(&spec)).unwrap_or_else(|e| panic!("{e}"));
        }
    }

    enum Mesh {
        Glb(Spec),
        Bytes(&'static [u8]),
        Missing,
    }

    /// A check's case: its name, the mesh, sources to add, and the first error.
    type Case = (
        &'static str,
        Mesh,
        Vec<(&'static str, &'static str)>,
        &'static str,
    );

    #[test]
    fn every_check_names_the_file_and_place() {
        let spec = Spec::default;
        let cases: Vec<Case> = vec![
            (
                "two levels",
                Mesh::Glb(Spec {
                    triangles: vec![12_000, 6000],
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: has 2 meshes; a body has 3 detail levels, of about 12000, 6000 and 3000 triangles",
            ),
            (
                "four levels",
                Mesh::Glb(Spec {
                    triangles: vec![12_000, 6000, 3000, 3000],
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: has 4 meshes; a body has 3 detail levels",
            ),
            (
                "a level off its triangle count",
                Mesh::Glb(Spec {
                    triangles: vec![12_000, 6000, 1000],
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh 2 has 1000 triangles; detail level 2 has about 3000 (within 25%)",
            ),
            (
                "no normals",
                Mesh::Glb(Spec {
                    normals: false,
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh 0 primitive 0 has no normals: every vertex needs a normal",
            ),
            (
                "a zero normal",
                Mesh::Glb(Spec {
                    normal: [0.0; 3],
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh 0 primitive 0: vertex 0 has no normal (its normal is zero or not finite)",
            ),
            (
                "a fifth weight",
                Mesh::Glb(Spec {
                    fifth_weight: true,
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh 0 primitive 0: vertex 0 has more than four joint weights",
            ),
            (
                "weights summing to 0.75",
                Mesh::Glb(Spec {
                    weights: [0.5, 0.25],
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh 0 primitive 0: vertex 0 has joint weights summing to 0.75, not 1 (within 0.001)",
            ),
            (
                "weights just outside the tolerance",
                Mesh::Glb(Spec {
                    weights: [0.25, 0.752],
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh 0 primitive 0: vertex 0 has joint weights summing to 1.002",
            ),
            (
                "two root joints",
                Mesh::Glb(Spec {
                    two_roots: true,
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: the joints don't form one tree: 2 roots (\"root\", \"stray\")",
            ),
            (
                "an unmapped glTF material",
                Mesh::Glb(Spec {
                    material: "cloth",
                    ..spec()
                }),
                vec![],
                "body/w.ron:3:5: w.glb: mesh 0 uses glTF material \"cloth\", which materials doesn't map",
            ),
            (
                "a mapped material the glTF lacks",
                Mesh::Glb(spec()),
                vec![(
                    "body/w.ron",
                    "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"skin\", \"hair\": \"skin\" },\n)",
                )],
                "body/w.ron:3:34: w.glb has no glTF material \"hair\"",
            ),
            (
                "a game material that doesn't exist",
                Mesh::Glb(spec()),
                vec![(
                    "body/w.ron",
                    "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"nope\" },\n)",
                )],
                "body/w.ron:3:18: material \"nope\" doesn't exist",
            ),
            (
                "too short",
                Mesh::Glb(Spec {
                    height: 1.35,
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: the body is 1.350 m tall; a body is 1.4 to 2.1 m",
            ),
            (
                "too tall",
                Mesh::Glb(Spec {
                    height: 2.2,
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: the body is 2.200 m tall; a body is 1.4 to 2.1 m",
            ),
            (
                // Root at y 1.17, child at 1.82: 0.12 m above the 1.7 m mesh.
                "a rig 1.3x too large",
                Mesh::Glb(Spec {
                    rig_scale: 1.3,
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: bone \"child\" rests at (0.050, 1.820, 0.000), 0.120 m outside the mesh's box (0.000, 0.000, 0.000) to (0.100, 1.700, 0.000) grown by 0.05 m",
            ),
            (
                "a missing mesh file",
                Mesh::Missing,
                vec![],
                "body/w.ron:2:5: mesh file \"w.glb\" doesn't exist",
            ),
            (
                "a file that isn't glTF",
                Mesh::Bytes(b"\x89PNG\r\n\x1a\n not a body"),
                vec![],
                "body/w.ron:2:5: w.glb: isn't a glTF binary (.glb)",
            ),
            (
                "a broken glTF",
                Mesh::Bytes(b"glTF\x02\0\0\0\x10\0\0\0junk"),
                vec![],
                "body/w.ron:2:5: w.glb: isn't a valid glTF binary: ",
            ),
            (
                "a mesh that isn't a .glb",
                Mesh::Glb(spec()),
                vec![(
                    "body/w.ron",
                    "Body(\n    mesh: \"w.gltf\",\n    materials: { \"skin\": \"skin\" },\n)",
                )],
                "body/w.ron:2:5: mesh \"w.gltf\": name a .glb file beside the body file",
            ),
            (
                "a skeleton of the body's name",
                Mesh::Glb(spec()),
                vec![("skeleton/w.ron", r#"Skeleton(bones: [(name: "a")])"#)],
                "skeleton/w.ron:1:1: skeleton \"w\" clashes with body/w.ron, which brings its own skeleton; rename one",
            ),
            (
                "lods out of order",
                Mesh::Glb(spec()),
                vec![(
                    "body/w.ron",
                    "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"skin\" },\n    lod: [(below_px: 40, mesh: 1), (below_px: 90, mesh: 2)],\n)",
                )],
                "body/w.ron:4:37: lod below_px values must be positive and decreasing",
            ),
        ];
        for (name, mesh, extra, want) in cases {
            let bytes = match &mesh {
                Mesh::Glb(s) => Some(glb(s)),
                Mesh::Bytes(b) => Some(b.to_vec()),
                Mesh::Missing => None,
            };
            let binaries: Vec<(&str, &[u8])> =
                bytes.iter().map(|b| ("body/w.glb", b.as_slice())).collect();
            let err = AssetSet::build_with(&sources(&extra), &binaries)
                .map(|_| ())
                .expect_err(name)
                .to_string();
            let first = err.lines().next().unwrap_or("");
            assert!(first.starts_with(want), "{name}:\n got {err}\nwant {want}");
        }
    }

    #[test]
    fn binaries_belong_to_bodies_and_materials() {
        let err = AssetSet::build_with(&sources(&[]), &[("model/x.glb", b"glTF")])
            .map(|_| ())
            .expect_err("a model has no binary");
        assert_eq!(
            err.to_string(),
            "model/x.glb:1:1: binary files are bodies' body/<name>.glb and materials' material/<name>.png"
        );
    }

    /// The clavicles and everything below them are arm bones; the spine and
    /// head aren't. A triangle is an arm's when its vertices average at
    /// least half their weight on arm bones.
    #[test]
    fn arms_are_the_clavicles_and_below() {
        let bone = |name: &str, parent| crate::BoneData {
            name: name.into(),
            parent,
            rest: Transform::default(),
        };
        let skeleton = crate::SkeletonData {
            name: "s".into(),
            bones: vec![
                bone("root", None),
                bone("spine", Some(0)),
                bone("clavicle_l", Some(1)),
                bone("upperarm_l", Some(2)),
                bone("index_01_l", Some(3)),
                bone("head", Some(1)),
                bone("clavicle_r", Some(1)),
            ],
        };
        let arm = arm_bones(&skeleton);
        assert_eq!(arm, [false, false, true, true, true, false, true]);
        // Vertex weights on arm bone 3 against spine bone 1.
        let arm_weight = [1.0, 0.0, 0.5, 0.25, 0.75];
        let level = BodyLevel {
            joints: vec![[3, 1, 0, 0]; arm_weight.len()],
            weights: arm_weight.iter().map(|&w| [w, 1.0 - w, 0.0, 0.0]).collect(),
            triangles: vec![
                [0, 0, 0], // all on the arm
                [1, 1, 1], // none
                [2, 2, 2], // exactly half: kept
                [0, 1, 2], // averages half: kept
                [3, 3, 2], // averages a third
                [4, 4, 1], // averages a half
                [0, 1, 1], // averages a third
            ],
            ..Default::default()
        };
        assert_eq!(
            arm_triangles(&level, &arm),
            [[0, 0, 0], [2, 2, 2], [0, 1, 2], [4, 4, 1]]
        );
    }
}
