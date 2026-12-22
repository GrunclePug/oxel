//! Static glTF binary (`.glb`) models: multi-material, smooth-normal, custom-UV
//! meshes with optional multi-LOD tiers (`lod0`, `lod1`, ...) for `assets/model/`.

use std::collections::{BTreeMap, BTreeSet};

use glam::{Mat3, Mat4, Vec2, Vec3};
use gltf::buffer::Source;
use gltf::mesh::Mode;

use crate::format::Model;
use crate::library::ModelAsset;
use crate::mesh::{FLAG_PBR, MeshData, NO_TEXTURE, Surface, Vertex};
use crate::model::{Collider, LodMesh, MAX_TRIANGLES, bounding_sphere};
use crate::pbr::MaterialMaps;
use crate::texture::TextureData;

type Problem = (String, usize, String);

struct NodeMesh {
    mesh_index: usize,
    world: Mat4,
}

/// Parses a static `.glb` mesh referenced by `model`, validates its materials
/// and LODs, and packs every level into Oxel's texel-space `MeshData`.
pub(crate) fn load(
    file: &str,
    name: &str,
    model: &Model,
    bytes: &[u8],
    surfaces: &BTreeMap<String, Surface>,
    maps: &[MaterialMaps],
    textures: &[TextureData],
) -> Result<ModelAsset, Vec<Problem>> {
    let mesh_file = model.mesh.as_deref().unwrap_or("");
    let near_mesh = format!("mesh: {mesh_file:?}");
    let fail = |msg: String| Err(vec![(near_mesh.clone(), 0, msg)]);

    if bytes.len() < 12 || !bytes.starts_with(b"glTF") {
        return fail(format!("{mesh_file}: isn't a glTF binary (.glb)"));
    }
    let declared_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    if declared_len < 12 || declared_len > bytes.len() {
        return fail(format!(
            "{mesh_file}: invalid glTF binary header length ({declared_len} for {} bytes)",
            bytes.len()
        ));
    }
    let glb = match gltf::Glb::from_slice(&bytes[..declared_len]) {
        Ok(g) => g,
        Err(e) => return fail(format!("{mesh_file}: isn't a valid glTF binary: {e}")),
    };
    let root = match gltf::json::Root::from_slice(&glb.json) {
        Ok(r) => r,
        Err(e) => return fail(format!("{mesh_file}: isn't valid glTF JSON: {e}")),
    };
    // Guard against gltf-json 1.4.1 indexing `root.accessors[idx]` directly inside
    // `primitive_validate_hook` before accessor bounds are checked.
    for (mi, mesh) in root.meshes.iter().enumerate() {
        for (pi, prim) in mesh.primitives.iter().enumerate() {
            if let Some(pos_idx) = prim.attributes.get(&gltf::json::validation::Checked::Valid(
                gltf::Semantic::Positions,
            )) && pos_idx.value() >= root.accessors.len()
            {
                return fail(format!(
                    "{mesh_file}: mesh {mi} primitive {pi} POSITION accessor {} is out of range",
                    pos_idx.value()
                ));
            }
        }
    }
    let document = match gltf::Document::from_json(root) {
        Ok(d) => d,
        Err(e) => return fail(format!("{mesh_file}: isn't a valid glTF binary: {e}")),
    };
    let gltf = gltf::Gltf {
        document,
        blob: glb.bin.map(std::borrow::Cow::into_owned),
    };
    let blob = gltf.blob.as_deref();
    for buffer in gltf.buffers() {
        if !matches!(buffer.source(), Source::Bin) || blob.is_none() {
            return fail(format!(
                "{mesh_file}: buffer {} isn't embedded; export a .glb with its data inside",
                buffer.index()
            ));
        }
    }

    let nodes = match collect_scene_meshes(&gltf) {
        Ok(nodes) => nodes,
        Err(msg) => return fail(format!("{mesh_file}: {msg}")),
    };
    if nodes.is_empty() {
        return fail(format!("{mesh_file}: contains no meshes"));
    }

    let meshes: Vec<gltf::Mesh<'_>> = gltf.meshes().collect();
    let any_lod_named = nodes
        .iter()
        .any(|nm| lod_index(meshes[nm.mesh_index].name().unwrap_or("")).is_some());

    let mut problems: Vec<Problem> = Vec::new();
    let mut by_lod: BTreeMap<u32, Vec<&NodeMesh>> = BTreeMap::new();
    for nm in &nodes {
        let mname = meshes[nm.mesh_index].name().unwrap_or("");
        if any_lod_named {
            match lod_index(mname) {
                Some(k) => by_lod.entry(k).or_default().push(nm),
                None => problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} has no `.lod<k>` suffix, while other meshes in the file do"
                    ),
                )),
            }
        } else {
            by_lod.entry(0).or_default().push(nm);
        }
    }
    if !by_lod.contains_key(&0) {
        problems.push((
            near_mesh.clone(),
            0,
            format!("{mesh_file}: has no full-detail level (lod0)"),
        ));
    }

    // Collect which LOD levels the RON actually requests (always 0, plus non-culled lods).
    let mut wanted_lods: BTreeSet<u32> = BTreeSet::new();
    wanted_lods.insert(0);
    for (i, lod) in model.lod.iter().enumerate() {
        if lod.cull {
            continue;
        }
        if let Some(k) = lod.mesh {
            if !by_lod.contains_key(&k) {
                problems.push((
                    "below_px".into(),
                    i,
                    format!("{mesh_file}: has no detail level lod{k}"),
                ));
            } else {
                wanted_lods.insert(k);
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    let mut used_materials: BTreeSet<String> = BTreeSet::new();
    let mut built_lods: BTreeMap<u32, MeshData> = BTreeMap::new();
    let mut collide_verts: Vec<Vec3> = Vec::new();
    let mut collide_tris: Vec<[u32; 3]> = Vec::new();
    for &k in &wanted_lods {
        let group = &by_lod[&k];
        let collide_buf = if k == 0 && !model.collide_materials.is_empty() {
            Some((&mut collide_verts, &mut collide_tris))
        } else {
            None
        };
        let mesh_data = build_lod(
            file,
            mesh_file,
            k,
            group,
            &meshes,
            blob,
            model,
            surfaces,
            maps,
            textures,
            &mut used_materials,
            collide_buf,
            &mut problems,
        );
        built_lods.insert(k, mesh_data);
    }

    for key in model.materials.keys() {
        if !used_materials.contains(key) {
            problems.push((
                format!("{key:?}:"),
                0,
                format!("{mesh_file}: has no glTF material {key:?}"),
            ));
        }
    }
    if !model.collide_materials.is_empty() && collide_tris.is_empty() && problems.is_empty() {
        problems.push((
            "collide_materials".into(),
            0,
            format!("{mesh_file}: collide_materials matched no non-degenerate triangles on lod0"),
        ));
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    let colliders = if collide_tris.is_empty() {
        Vec::new()
    } else {
        vec![Collider::Mesh {
            vertices: collide_verts,
            indices: collide_tris,
        }]
    };

    let lod0 = built_lods.remove(&0).expect("lod0 built above");
    let (center, radius) = bounding_sphere(&lod0);
    let mut lods = Vec::with_capacity(1 + model.lod.len());
    lods.push(LodMesh {
        below_px: f32::INFINITY,
        mesh: Some(lod0),
    });
    for lod in &model.lod {
        if lod.cull {
            lods.push(LodMesh {
                below_px: lod.below_px,
                mesh: None,
            });
        } else {
            let k = lod.mesh.expect("validated lod.mesh");
            let m = built_lods.get(&k).cloned().expect("wanted lod built above");
            lods.push(LodMesh {
                below_px: lod.below_px,
                mesh: Some(m),
            });
        }
    }

    Ok(ModelAsset {
        name: name.to_string(),
        lods,
        center,
        radius,
        colliders,
        base: None,
    })
}

/// Parses `"lod<k>"` or `"<prefix>.lod<k>"` into `Some(k)`.
fn lod_index(name: &str) -> Option<u32> {
    let suffix = name
        .rsplit_once(".lod")
        .map(|(_, s)| s)
        .or_else(|| name.strip_prefix("lod"))?;
    let k: u32 = suffix.parse().ok()?;
    (suffix == k.to_string()).then_some(k)
}

/// Validates that the entire document's node graph is a disjoint union of strict
/// trees (glTF 2.0 §3.5.2), ensures every selected scene root has no parent
/// elsewhere in the document, and iteratively accumulates world transforms for
/// every reachable node carrying a mesh. Falls back to every mesh at identity
/// when the file defines no scene nodes with meshes.
fn collect_scene_meshes(gltf: &gltf::Gltf) -> Result<Vec<NodeMesh>, String> {
    let node_count = gltf.nodes().len();
    let mut parents: Vec<Option<usize>> = vec![None; node_count];
    for node in gltf.nodes() {
        let p_idx = node.index();
        for child in node.children() {
            let c_idx = child.index();
            if parents[c_idx].is_some() {
                return Err(format!(
                    "node {c_idx} is referenced by more than one parent"
                ));
            }
            parents[c_idx] = Some(p_idx);
        }
    }
    // Detect cycles across all nodes in the document iteratively (0 = unvisited,
    // 1 = current chain, 2 = verified acyclic).
    let mut state = vec![0u8; node_count];
    let mut chain: Vec<usize> = Vec::new();
    for start in 0..node_count {
        if state[start] != 0 {
            continue;
        }
        chain.clear();
        let mut cur = Some(start);
        while let Some(idx) = cur {
            match state[idx] {
                1 => return Err(format!("node hierarchy contains a cycle at node {idx}")),
                2 => break,
                _ => {
                    state[idx] = 1;
                    chain.push(idx);
                    cur = parents[idx];
                }
            }
        }
        for &idx in &chain {
            state[idx] = 2;
        }
    }

    let mut out = Vec::new();
    let scene = gltf.default_scene().or_else(|| gltf.scenes().next());
    if let Some(scene) = scene {
        let mut roots_seen: BTreeSet<usize> = BTreeSet::new();
        let mut stack: Vec<(gltf::Node<'_>, Mat4)> = Vec::new();
        let roots: Vec<gltf::Node<'_>> = scene.nodes().collect();
        for root in &roots {
            let r_idx = root.index();
            if parents[r_idx].is_some() {
                return Err(format!("scene root node {r_idx} has a parent node"));
            }
            if !roots_seen.insert(r_idx) {
                return Err(format!("scene lists root node {r_idx} more than once"));
            }
        }
        for root in roots.into_iter().rev() {
            stack.push((root, Mat4::IDENTITY));
        }
        while let Some((node, parent)) = stack.pop() {
            let local = Mat4::from_cols_array_2d(&node.transform().matrix());
            let world = parent * local;
            if let Some(mesh) = node.mesh() {
                out.push(NodeMesh {
                    mesh_index: mesh.index(),
                    world,
                });
            }
            let children: Vec<gltf::Node<'_>> = node.children().collect();
            for child in children.into_iter().rev() {
                stack.push((child, world));
            }
        }
    }
    if out.is_empty() {
        for mesh in gltf.meshes() {
            out.push(NodeMesh {
                mesh_index: mesh.index(),
                world: Mat4::IDENTITY,
            });
        }
    }
    Ok(out)
}

fn check_view_range(
    view: &gltf::buffer::View<'_>,
    offset: usize,
    count: usize,
    elem_size: usize,
    blob: Option<&[u8]>,
    label: &str,
) -> Result<(), String> {
    let Some(bytes) = blob else {
        return Err(format!("{label} buffer data is missing"));
    };
    if !matches!(view.buffer().source(), Source::Bin) {
        return Err(format!("{label} references a non-embedded buffer"));
    }
    let view_end = view
        .offset()
        .checked_add(view.length())
        .ok_or_else(|| format!("{label} buffer view range overflows"))?;
    if view_end > bytes.len() {
        return Err(format!("{label} buffer view exceeds embedded buffer"));
    }
    let stride = view.stride().unwrap_or(elem_size);
    if stride < elem_size {
        return Err(format!(
            "{label} buffer view stride ({stride}) is smaller than element size ({elem_size})"
        ));
    }
    let span = count
        .checked_sub(1)
        .and_then(|n| stride.checked_mul(n))
        .and_then(|s| s.checked_add(elem_size))
        .and_then(|s| offset.checked_add(s))
        .ok_or_else(|| format!("{label} accessor byte range overflows"))?;
    if span > view.length() {
        return Err(format!("{label} accessor exceeds its buffer view"));
    }
    Ok(())
}

/// Validates a glTF accessor's type, non-zero element count, decoded budget,
/// stride, byte ranges, and sparse index ordering before calling `gltf`'s
/// unchecked `Reader` helpers.
fn validate_accessor(
    accessor: &gltf::Accessor<'_>,
    blob: Option<&[u8]>,
    expected_dims: gltf::accessor::Dimensions,
    allowed_types: &[gltf::accessor::DataType],
    max_count: usize,
    label: &str,
) -> Result<(), String> {
    if accessor.dimensions() != expected_dims {
        return Err(format!(
            "{label} has unsupported accessor type {:?}",
            accessor.dimensions()
        ));
    }
    if !allowed_types.contains(&accessor.data_type()) {
        return Err(format!(
            "{label} has unsupported component type {:?}",
            accessor.data_type()
        ));
    }
    let count = accessor.count();
    if count == 0 {
        return Err(format!("{label} accessor has zero elements"));
    }
    if count > max_count {
        return Err(format!(
            "{label} accessor count ({count}) exceeds mesh budget ({max_count})"
        ));
    }
    let elem_size = accessor.size();
    if elem_size == 0 {
        return Err(format!("{label} accessor has zero element size"));
    }
    if let Some(view) = accessor.view() {
        check_view_range(&view, accessor.offset(), count, elem_size, blob, label)?;
    }
    if let Some(sparse) = accessor.sparse() {
        let scount = sparse.count();
        if scount == 0 {
            return Err(format!("{label} sparse accessor has zero entries"));
        }
        if scount > count {
            return Err(format!(
                "{label} sparse count ({scount}) exceeds accessor count ({count})"
            ));
        }
        let sidx = sparse.indices();
        let idx_type = sidx.index_type();
        let idx_size = idx_type.size();
        let idx_view = sidx.view();
        check_view_range(&idx_view, sidx.offset(), scount, idx_size, blob, label)?;
        let sval = sparse.values();
        check_view_range(&sval.view(), sval.offset(), scount, elem_size, blob, label)?;

        // glTF 2.0 §3.6.2.3: sparse indices must be strictly increasing and < accessor.count.
        let bytes = blob.expect("checked in check_view_range");
        let base = idx_view.offset() + sidx.offset();
        let stride = idx_view.stride().unwrap_or(idx_size);
        let mut prev: Option<usize> = None;
        for i in 0..scount {
            let at = base + i * stride;
            let idx = match idx_type {
                gltf::accessor::sparse::IndexType::U8 => usize::from(bytes[at]),
                gltf::accessor::sparse::IndexType::U16 => {
                    usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
                }
                gltf::accessor::sparse::IndexType::U32 => {
                    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
                        as usize
                }
            };
            if idx >= count {
                return Err(format!(
                    "{label} sparse index {idx} is out of range for count {count}"
                ));
            }
            if let Some(p) = prev
                && idx <= p
            {
                return Err(format!(
                    "{label} sparse indices must be strictly increasing ({idx} after {p})"
                ));
            }
            prev = Some(idx);
        }
    } else if accessor.view().is_none() {
        return Err(format!("{label} accessor has no buffer view"));
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal glTF LOD packing helper passes validated context directly"
)]
fn build_lod<'a>(
    _file: &str,
    mesh_file: &str,
    lod_k: u32,
    group: &[&NodeMesh],
    meshes: &[gltf::Mesh<'a>],
    blob: Option<&'a [u8]>,
    model: &Model,
    surfaces: &BTreeMap<String, Surface>,
    maps: &[MaterialMaps],
    textures: &[TextureData],
    used_materials: &mut BTreeSet<String>,
    mut collider_mesh: Option<(&mut Vec<Vec3>, &mut Vec<[u32; 3]>)>,
    problems: &mut Vec<Problem>,
) -> MeshData {
    let get = |buffer: gltf::Buffer<'_>| match buffer.source() {
        Source::Bin => blob,
        Source::Uri(_) => None,
    };
    let near_mesh = format!("mesh: {mesh_file:?}");
    let mut out = MeshData::default();
    let mut tri_count = 0usize;
    let mut decoded_verts = 0usize;
    let max_elements = MAX_TRIANGLES * 3;

    for nm in group {
        let mesh = &meshes[nm.mesh_index];
        let mname = mesh.name().unwrap_or("<unnamed>");
        let world = nm.world;
        let det = world.determinant();
        if !det.is_finite() || det.abs() <= 1e-12 {
            problems.push((
                near_mesh.clone(),
                0,
                format!("{mesh_file}: mesh {mname:?} has a degenerate node transform"),
            ));
            continue;
        }
        let flip_winding = det < 0.0;
        let normal_mat = Mat3::from_mat4(world).inverse().transpose();

        for prim in mesh.primitives() {
            if prim.mode() != Mode::Triangles {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} primitive {} isn't a triangle list",
                        prim.index()
                    ),
                ));
                continue;
            }
            let Some(gltf_mat) = prim.material().name() else {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} primitive {} has no named glTF material",
                        prim.index()
                    ),
                ));
                continue;
            };
            used_materials.insert(gltf_mat.to_string());
            let Some(game_mat) = model.materials.get(gltf_mat) else {
                problems.push((
                    "materials".into(),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} uses glTF material {gltf_mat:?}, which materials doesn't map"
                    ),
                ));
                continue;
            };
            let Some(surface) = surfaces.get(game_mat) else {
                // Already reported against the materials map.
                continue;
            };

            let Some(pos_acc) = prim.get(&gltf::Semantic::Positions) else {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} primitive {} has no POSITION",
                        prim.index()
                    ),
                ));
                continue;
            };
            if let Err(err) = validate_accessor(
                &pos_acc,
                blob,
                gltf::accessor::Dimensions::Vec3,
                &[gltf::accessor::DataType::F32],
                max_elements,
                "POSITION",
            ) {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} primitive {}: {err}",
                        prim.index()
                    ),
                ));
                continue;
            }
            decoded_verts = decoded_verts.saturating_add(pos_acc.count());
            if decoded_verts > max_elements {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: lod{lod_k} decodes over {max_elements} vertices (got {decoded_verts})"
                    ),
                ));
                return out;
            }
            if let Some(nrm_acc) = prim.get(&gltf::Semantic::Normals)
                && let Err(err) = validate_accessor(
                    &nrm_acc,
                    blob,
                    gltf::accessor::Dimensions::Vec3,
                    &[gltf::accessor::DataType::F32],
                    max_elements,
                    "NORMAL",
                )
            {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} primitive {}: {err}",
                        prim.index()
                    ),
                ));
                continue;
            }
            if let Some(uv_acc) = prim.get(&gltf::Semantic::TexCoords(0))
                && let Err(err) = validate_accessor(
                    &uv_acc,
                    blob,
                    gltf::accessor::Dimensions::Vec2,
                    &[
                        gltf::accessor::DataType::F32,
                        gltf::accessor::DataType::U8,
                        gltf::accessor::DataType::U16,
                    ],
                    max_elements,
                    "TEXCOORD_0",
                )
            {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} primitive {}: {err}",
                        prim.index()
                    ),
                ));
                continue;
            }
            if let Some(idx_acc) = prim.indices()
                && let Err(err) = validate_accessor(
                    &idx_acc,
                    blob,
                    gltf::accessor::Dimensions::Scalar,
                    &[
                        gltf::accessor::DataType::U8,
                        gltf::accessor::DataType::U16,
                        gltf::accessor::DataType::U32,
                    ],
                    max_elements,
                    "indices",
                )
            {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} primitive {}: {err}",
                        prim.index()
                    ),
                ));
                continue;
            }

            let reader = prim.reader(get);
            let Some(pos_iter) = reader.read_positions() else {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} primitive {} POSITION couldn't be read",
                        prim.index()
                    ),
                ));
                continue;
            };
            let positions: Vec<Vec3> = pos_iter
                .map(|p| world.transform_point3(Vec3::from_array(p)))
                .collect();
            if !positions
                .iter()
                .all(|p| p.is_finite() && p.abs().max_element() <= 1e4)
            {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} primitive {} has non-finite or out-of-range positions (> 10 km)",
                        prim.index()
                    ),
                ));
                continue;
            }

            let raw_normals: Option<Vec<Vec3>> = if prim.get(&gltf::Semantic::Normals).is_some() {
                let Some(nrm_iter) = reader.read_normals() else {
                    problems.push((
                        near_mesh.clone(),
                        0,
                        format!(
                            "{mesh_file}: mesh {mname:?} primitive {} NORMAL couldn't be read",
                            prim.index()
                        ),
                    ));
                    continue;
                };
                let mut ns = Vec::with_capacity(positions.len());
                let mut bad_normal = false;
                for n in nrm_iter {
                    let v = Vec3::from_array(n);
                    let v_len = v.length();
                    if !v.is_finite() || !v_len.is_finite() || v_len <= 1e-6 {
                        bad_normal = true;
                        break;
                    }
                    let tn = normal_mat * v;
                    let len = tn.length();
                    if !tn.is_finite() || !len.is_finite() || len <= 1e-6 {
                        bad_normal = true;
                        break;
                    }
                    let unit = tn / len;
                    if !unit.is_finite() || unit.length_squared() <= 0.5 {
                        bad_normal = true;
                        break;
                    }
                    ns.push(unit);
                }
                if bad_normal {
                    problems.push((
                        near_mesh.clone(),
                        0,
                        format!(
                            "{mesh_file}: mesh {mname:?} primitive {} has a zero or non-finite NORMAL",
                            prim.index()
                        ),
                    ));
                    continue;
                }
                if ns.len() != positions.len() {
                    problems.push((
                        near_mesh.clone(),
                        0,
                        format!(
                            "{mesh_file}: mesh {mname:?} primitive {} NORMAL count mismatches POSITION",
                            prim.index()
                        ),
                    ));
                    continue;
                }
                Some(ns)
            } else {
                None
            };

            let raw_uvs: Option<Vec<Vec2>> = if prim.get(&gltf::Semantic::TexCoords(0)).is_some() {
                let Some(tc) = reader.read_tex_coords(0) else {
                    problems.push((
                        near_mesh.clone(),
                        0,
                        format!(
                            "{mesh_file}: mesh {mname:?} primitive {} TEXCOORD_0 couldn't be read",
                            prim.index()
                        ),
                    ));
                    continue;
                };
                Some(tc.into_f32().map(Vec2::from_array).collect())
            } else {
                None
            };
            if surface.layer != NO_TEXTURE && raw_uvs.is_none() {
                problems.push((
                    format!("{gltf_mat:?}:"),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} primitive {} has no TEXCOORD_0, but material {game_mat:?} is textured",
                        prim.index()
                    ),
                ));
                continue;
            }
            let (tex_u, tex_v) = if surface.layer == NO_TEXTURE {
                (0.0_f32, 0.0_f32)
            } else if (surface.flags & FLAG_PBR) != 0 {
                let s = maps
                    .get(surface.layer as usize)
                    .map_or(0.0, |m| m.size as f32);
                (s, s)
            } else {
                textures
                    .get(surface.layer as usize)
                    .map_or((0.0, 0.0), |t| (t.width as f32, t.height as f32))
            };
            if let Some(uvs) = &raw_uvs {
                if uvs.len() != positions.len() {
                    problems.push((
                        near_mesh.clone(),
                        0,
                        format!(
                            "{mesh_file}: mesh {mname:?} primitive {} TEXCOORD_0 count mismatches POSITION",
                            prim.index()
                        ),
                    ));
                    continue;
                }
                if !uvs.iter().all(|uv| {
                    uv.is_finite()
                        && (tex_u <= 0.0 || (uv.x * tex_u).is_finite())
                        && (tex_v <= 0.0 || (uv.y * tex_v).is_finite())
                }) {
                    problems.push((
                        near_mesh.clone(),
                        0,
                        format!(
                            "{mesh_file}: mesh {mname:?} primitive {} has non-finite or out-of-range TEXCOORD_0",
                            prim.index()
                        ),
                    ));
                    continue;
                }
            }

            let indices: Vec<u32> = if prim.indices().is_some() {
                let Some(idx) = reader.read_indices() else {
                    problems.push((
                        near_mesh.clone(),
                        0,
                        format!(
                            "{mesh_file}: mesh {mname:?} primitive {} indices couldn't be read",
                            prim.index()
                        ),
                    ));
                    continue;
                };
                idx.into_u32().collect()
            } else {
                let Ok(count) = u32::try_from(positions.len()) else {
                    problems.push((
                        near_mesh.clone(),
                        0,
                        format!("{mesh_file}: lod{lod_k} exceeds u32 vertex indices"),
                    ));
                    return out;
                };
                (0..count).collect()
            };
            if !indices.len().is_multiple_of(3) {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} primitive {} index count isn't a multiple of 3",
                        prim.index()
                    ),
                ));
                continue;
            }
            let mut tris: Vec<[usize; 3]> = Vec::with_capacity(indices.len() / 3);
            let mut bad_idx = false;
            for chunk in indices.as_chunks::<3>().0 {
                let [a, b, c] = if flip_winding {
                    [chunk[0] as usize, chunk[2] as usize, chunk[1] as usize]
                } else {
                    [chunk[0] as usize, chunk[1] as usize, chunk[2] as usize]
                };
                if a >= positions.len() || b >= positions.len() || c >= positions.len() {
                    bad_idx = true;
                    break;
                }
                tris.push([a, b, c]);
            }
            if bad_idx {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: mesh {mname:?} primitive {} has out-of-bounds indices",
                        prim.index()
                    ),
                ));
                continue;
            }

            let added_tris = tris.len() * if surface.double_sided { 2 } else { 1 };
            tri_count = tri_count.saturating_add(added_tris);
            if tri_count > MAX_TRIANGLES {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!(
                        "{mesh_file}: lod{lod_k} has over {MAX_TRIANGLES} triangles (got {tri_count})"
                    ),
                ));
                return out;
            }

            let base_uvs: Vec<Vec2> = raw_uvs.unwrap_or_else(|| vec![Vec2::ZERO; positions.len()]);
            // Per glTF 2.0 §3.7.2.1, when NORMAL is absent, emit flat face normals
            // without smoothing across shared vertices. With authored normals, pack
            // only referenced vertices so unreferenced vertices cannot bloat buffers.
            let (positions, normals, uvs, tris) = match raw_normals {
                Some(ns) => compact_referenced(&positions, &ns, &base_uvs, &tris),
                None => expand_flat_normals(&positions, &base_uvs, &tris),
            };
            if let Some((c_verts, c_tris)) = collider_mesh.as_mut()
                && model.collide_materials.iter().any(|m| m == gltf_mat)
            {
                append_collider_tris(&positions, &tris, c_verts, c_tris);
            }
            let (tangents, bitangents) = derive_tangents(&positions, &normals, &uvs, &tris);

            let Ok(base_v) = u32::try_from(out.vertices.len()) else {
                problems.push((
                    near_mesh.clone(),
                    0,
                    format!("{mesh_file}: lod{lod_k} exceeds u32 vertex indices"),
                ));
                return out;
            };
            for i in 0..positions.len() {
                let (uv, tan, bitan) = if tex_u > 0.0 && tex_v > 0.0 {
                    (
                        [uvs[i].x * tex_u, uvs[i].y * tex_v],
                        (tangents[i] / tex_u).to_array(),
                        (bitangents[i] / tex_v).to_array(),
                    )
                } else {
                    ([0.0, 0.0], tangents[i].to_array(), bitangents[i].to_array())
                };
                out.vertices.push(Vertex {
                    pos: positions[i].to_array(),
                    normal: normals[i].to_array(),
                    color: surface.tint,
                    uv,
                    tangent: tan,
                    bitangent: bitan,
                    layer: surface.layer,
                    flags: surface.flags,
                });
            }
            for &[a, b, c] in &tris {
                out.indices.push(base_v + a as u32);
                out.indices.push(base_v + b as u32);
                out.indices.push(base_v + c as u32);
            }

            if surface.double_sided {
                let Ok(back_v) = u32::try_from(out.vertices.len()) else {
                    problems.push((
                        near_mesh.clone(),
                        0,
                        format!("{mesh_file}: lod{lod_k} exceeds u32 vertex indices"),
                    ));
                    return out;
                };
                for i in 0..positions.len() {
                    let (uv, tan, bitan) = if tex_u > 0.0 && tex_v > 0.0 {
                        (
                            [uvs[i].x * tex_u, uvs[i].y * tex_v],
                            (tangents[i] / tex_u).to_array(),
                            (bitangents[i] / tex_v).to_array(),
                        )
                    } else {
                        ([0.0, 0.0], tangents[i].to_array(), bitangents[i].to_array())
                    };
                    out.vertices.push(Vertex {
                        pos: positions[i].to_array(),
                        normal: (-normals[i]).to_array(),
                        color: surface.tint,
                        uv,
                        tangent: tan,
                        bitangent: bitan,
                        layer: surface.layer,
                        flags: surface.flags,
                    });
                }
                for &[a, b, c] in &tris {
                    out.indices.push(back_v + a as u32);
                    out.indices.push(back_v + c as u32);
                    out.indices.push(back_v + b as u32);
                }
            }
        }
    }

    if out.indices.is_empty() && problems.is_empty() {
        problems.push((
            near_mesh,
            0,
            format!("{mesh_file}: lod{lod_k} has no triangles"),
        ));
    }
    out
}

/// Appends non-degenerate triangles from a glTF primitive into a compact model-space
/// collider mesh buffer.
fn append_collider_tris(
    positions: &[Vec3],
    tris: &[[usize; 3]],
    out_verts: &mut Vec<Vec3>,
    out_tris: &mut Vec<[u32; 3]>,
) {
    let mut remap = vec![u32::MAX; positions.len()];
    for &[a, b, c] in tris {
        let pa = positions[a];
        let pb = positions[b];
        let pc = positions[c];
        if (pb - pa).cross(pc - pa).length_squared() <= 1e-12 {
            continue;
        }
        let mut map = |i: usize| -> u32 {
            if remap[i] == u32::MAX {
                remap[i] = u32::try_from(out_verts.len()).expect("collider vertices fit u32");
                out_verts.push(positions[i]);
            }
            remap[i]
        };
        let ia = map(a);
        let ib = map(b);
        let ic = map(c);
        out_tris.push([ia, ib, ic]);
    }
}

/// Compacts an indexed primitive to only the vertices referenced by `tris`,
/// preserving smooth normals and shared indices without packing unused vertices.
fn compact_referenced(
    positions: &[Vec3],
    normals: &[Vec3],
    uvs: &[Vec2],
    tris: &[[usize; 3]],
) -> (Vec<Vec3>, Vec<Vec3>, Vec<Vec2>, Vec<[usize; 3]>) {
    let mut remap = vec![usize::MAX; positions.len()];
    let mut out_pos = Vec::new();
    let mut out_nrm = Vec::new();
    let mut out_uv = Vec::new();
    let mut out_tris = Vec::with_capacity(tris.len());
    for &[a, b, c] in tris {
        let mut tri = [0usize; 3];
        for (slot, orig) in tri.iter_mut().zip([a, b, c]) {
            let mapped = if remap[orig] == usize::MAX {
                let next = out_pos.len();
                remap[orig] = next;
                out_pos.push(positions[orig]);
                out_nrm.push(normals[orig]);
                out_uv.push(uvs[orig]);
                next
            } else {
                remap[orig]
            };
            *slot = mapped;
        }
        out_tris.push(tri);
    }
    (out_pos, out_nrm, out_uv, out_tris)
}

/// Unshares vertices per triangle and assigns each triangle its flat geometric
/// face normal (glTF 2.0 §3.7.2.1).
fn expand_flat_normals(
    positions: &[Vec3],
    uvs: &[Vec2],
    tris: &[[usize; 3]],
) -> (Vec<Vec3>, Vec<Vec3>, Vec<Vec2>, Vec<[usize; 3]>) {
    let mut out_pos = Vec::with_capacity(tris.len() * 3);
    let mut out_nrm = Vec::with_capacity(tris.len() * 3);
    let mut out_uv = Vec::with_capacity(tris.len() * 3);
    let mut out_tris = Vec::with_capacity(tris.len());
    for &[a, b, c] in tris {
        let raw = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
        let len = raw.length();
        let face_n = if len > 1e-12 && raw.is_finite() {
            raw / len
        } else {
            Vec3::Y
        };
        let base = out_pos.len();
        out_pos.extend_from_slice(&[positions[a], positions[b], positions[c]]);
        out_nrm.extend_from_slice(&[face_n, face_n, face_n]);
        out_uv.extend_from_slice(&[uvs[a], uvs[b], uvs[c]]);
        out_tris.push([base, base + 1, base + 2]);
    }
    (out_pos, out_nrm, out_uv, out_tris)
}

fn fallback_frame(n: Vec3) -> (Vec3, Vec3) {
    let ref_axis = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let t = ref_axis.cross(n).normalize_or_zero();
    let t = if t.length_squared() > 0.5 { t } else { Vec3::X };
    let b = n.cross(t).normalize_or_zero();
    (t, b)
}

/// Computes per-vertex metres-per-UV `(dP/du, dP/dv)` averaged over triangles,
/// matching `BodyLevel::derive_tangents` and falling back to an orthonormal
/// tangent frame when UV area is degenerate.
fn derive_tangents(
    positions: &[Vec3],
    normals: &[Vec3],
    uvs: &[Vec2],
    tris: &[[usize; 3]],
) -> (Vec<Vec3>, Vec<Vec3>) {
    let mut sums = vec![(Vec3::ZERO, Vec3::ZERO, 0.0_f32); positions.len()];
    for &[a, b, c] in tris {
        let e1 = positions[b] - positions[a];
        let e2 = positions[c] - positions[a];
        let d1 = uvs[b] - uvs[a];
        let d2 = uvs[c] - uvs[a];
        let det = d1.x * d2.y - d2.x * d1.y;
        if det.is_nan() || det.abs() <= 1e-12 {
            continue;
        }
        let du = (e1 * d2.y - e2 * d1.y) / det;
        let dv = (e2 * d1.x - e1 * d2.x) / det;
        if !(du.is_finite() && dv.is_finite()) {
            continue;
        }
        for v in [a, b, c] {
            sums[v].0 += du;
            sums[v].1 += dv;
            sums[v].2 += 1.0;
        }
    }
    let mut tangents = Vec::with_capacity(positions.len());
    let mut bitangents = Vec::with_capacity(positions.len());
    for (i, (t, b, k)) in sums.into_iter().enumerate() {
        if k > 0.0 && t.length_squared() > 1e-12 && b.length_squared() > 1e-12 {
            tangents.push(t / k);
            bitangents.push(b / k);
        } else {
            let (ft, fb) = fallback_frame(normals[i]);
            tangents.push(ft);
            bitangents.push(fb);
        }
    }
    (tangents, bitangents)
}

#[cfg(test)]
mod tests {
    use crate::AssetSet;
    use crate::mesh::{FLAG_CUTOUT, FLAG_FOLIAGE, FLAG_PBR};

    /// Builds a minimal valid 1-buffer GLB from JSON string and raw binary payload.
    fn pack_glb(json: &str, bin: &[u8]) -> Vec<u8> {
        let mut json_bytes = json.as_bytes().to_vec();
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let mut bin_bytes = bin.to_vec();
        while !bin_bytes.len().is_multiple_of(4) {
            bin_bytes.push(0);
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin_bytes.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes()); // JSON
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E_4942u32.to_le_bytes()); // BIN
        out.extend_from_slice(&bin_bytes);
        out
    }

    fn png_1x1(rgba: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 1, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("png header");
        writer.write_image_data(&rgba).expect("png data");
        drop(writer);
        out
    }

    fn sample_glb(multi_lod: bool) -> Vec<u8> {
        // Two triangles (a 1x1 m quad) in XY at z = 0, facing +Z, plus a 1-tri LOD1.
        let mut bin = Vec::new();
        let push_f32s = |bin: &mut Vec<u8>, vals: &[f32]| {
            let offset = bin.len();
            for v in vals {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            (offset, bin.len() - offset)
        };
        let push_u16s = |bin: &mut Vec<u8>, vals: &[u16]| {
            let offset = bin.len();
            for v in vals {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            while !bin.len().is_multiple_of(4) {
                bin.push(0);
            }
            (offset, vals.len() * 2)
        };
        let (pos_off, pos_len) = push_f32s(
            &mut bin,
            &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0],
        );
        let (nrm_off, nrm_len) = push_f32s(
            &mut bin,
            &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
        );
        let (uv_off, uv_len) = push_f32s(&mut bin, &[0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
        let (idx0_off, idx0_len) = push_u16s(&mut bin, &[0, 1, 2, 0, 2, 3]);
        let (idx1_off, idx1_len) = push_u16s(&mut bin, &[0, 1, 2]);
        let mesh0_name = if multi_lod { "leaf.lod0" } else { "leaf" };
        let extra_mesh = if multi_lod {
            r#",{"name":"leaf.lod1","primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2},"indices":4,"material":0}]}"#
        } else {
            ""
        };
        let extra_node = if multi_lod {
            r#",{"mesh":1,"translation":[0,2,0]}"#
        } else {
            ""
        };
        let scene_nodes = if multi_lod { "[0,1]" } else { "[0]" };
        let json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "scene":0,
              "scenes":[{{"nodes":{scene_nodes}}}],
              "nodes":[{{"mesh":0,"translation":[0,2,0]}}{extra_node}],
              "materials":[{{"name":"foliage_mat"}}],
              "meshes":[{{"name":"{mesh0_name}","primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}{extra_mesh}],
              "buffers":[{{"byteLength":{}}}],
              "bufferViews":[
                {{"buffer":0,"byteOffset":{pos_off},"byteLength":{pos_len}}},
                {{"buffer":0,"byteOffset":{nrm_off},"byteLength":{nrm_len}}},
                {{"buffer":0,"byteOffset":{uv_off},"byteLength":{uv_len}}},
                {{"buffer":0,"byteOffset":{idx0_off},"byteLength":{idx0_len}}},
                {{"buffer":0,"byteOffset":{idx1_off},"byteLength":{idx1_len}}}
              ],
              "accessors":[
                {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
                {{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}},
                {{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}},
                {{"bufferView":3,"componentType":5123,"count":6,"type":"SCALAR"}},
                {{"bufferView":4,"componentType":5123,"count":3,"type":"SCALAR"}}
              ]
            }}"#,
            bin.len()
        );
        pack_glb(&json, &bin)
    }

    #[test]
    fn loads_static_gltf_multi_lod_double_sided_pbr_model() {
        let glb = sample_glb(true);
        let base = png_1x1([60, 140, 40, 255]);
        let surf = png_1x1([128, 128, 220, 0]);
        let sources = [
            (
                "material/leaf.ron",
                r#"Material(base: "leaf.base.png", surface: "leaf.surface.png", alpha: Cutout, double_sided: true, foliage: true)"#,
            ),
            (
                "model/branch.ron",
                r#"Model(
                    mesh: "branch.glb",
                    materials: {"foliage_mat": "leaf"},
                    lod: [(below_px: 48.0, mesh: 1), (below_px: 8.0, cull: true)],
                )"#,
            ),
        ];
        let binaries: [(&str, &[u8]); 3] = [
            ("material/leaf.base.png", &base),
            ("material/leaf.surface.png", &surf),
            ("model/branch.glb", &glb),
        ];
        let set = AssetSet::build_with(&sources, &binaries).expect("static gltf model builds");
        assert_eq!(set.models.len(), 1);
        let m = &set.models[0];
        assert_eq!(m.lods.len(), 3);
        let lod0 = m.lods[0].mesh.as_ref().expect("lod0");
        let lod1 = m.lods[1].mesh.as_ref().expect("lod1");
        assert!(m.lods[2].mesh.is_none());
        // Double-sided: 2 tris -> 4 tris (12 indices) on lod0, 1 tri -> 2 tris (6 indices) on lod1.
        assert_eq!(lod0.indices.len(), 12);
        assert_eq!(lod1.indices.len(), 6);
        // Node translation (0, 2, 0) applied, PBR flags preserved, UVs scaled to the map's 1x1 texel size.
        assert!((lod0.vertices[0].pos[1] - 2.0).abs() < 1e-5);
        assert_eq!(
            lod0.vertices[0].flags & (FLAG_PBR | FLAG_CUTOUT | FLAG_FOLIAGE),
            FLAG_PBR | FLAG_CUTOUT | FLAG_FOLIAGE
        );
        assert!((lod0.vertices[1].uv[0] - 1.0).abs() < 1e-3);
        // Back face has flipped normal.
        assert!((lod0.vertices[4].normal[2] + 1.0).abs() < 1e-5);
    }

    #[test]
    fn rejects_invalid_gltf_model_definitions() {
        let glb = sample_glb(false);
        let base = png_1x1([60, 140, 40, 255]);
        let surf = png_1x1([128, 128, 220, 0]);
        let binaries: [(&str, &[u8]); 3] = [
            ("material/leaf.base.png", &base),
            ("material/leaf.surface.png", &surf),
            ("model/branch.glb", &glb),
        ];
        // Unmapped glTF material.
        let err = AssetSet::build_with(
            &[
                (
                    "material/leaf.ron",
                    r#"Material(base: "leaf.base.png", surface: "leaf.surface.png")"#,
                ),
                (
                    "model/branch.ron",
                    r#"Model(mesh: "branch.glb", materials: {"wrong_name": "leaf"})"#,
                ),
            ],
            &binaries,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("foliage_mat"), "{err}");

        // Mixing primitive parts with glTF mesh.
        let err2 = AssetSet::build_with(
            &[
                (
                    "material/leaf.ron",
                    r#"Material(base: "leaf.base.png", surface: "leaf.surface.png")"#,
                ),
                (
                    "model/branch.ron",
                    r#"Model(mesh: "branch.glb", materials: {"foliage_mat": "leaf"}, parts: [(name: "a", shape: Box(size: (1,1,1)), material: {"*": "leaf"})])"#,
                ),
            ],
            &binaries,
        )
        .unwrap_err()
        .to_string();
        assert!(err2.contains("uses mesh, not parts"), "{err2}");
    }

    #[test]
    fn rejects_cyclic_node_hierarchy_and_invalid_accessors() {
        let base = png_1x1([60, 140, 40, 255]);
        let surf = png_1x1([128, 128, 220, 0]);
        let sources = [
            (
                "material/leaf.ron",
                r#"Material(base: "leaf.base.png", surface: "leaf.surface.png")"#,
            ),
            (
                "model/branch.ron",
                r#"Model(mesh: "branch.glb", materials: {"foliage_mat": "leaf"})"#,
            ),
        ];

        // 1. Cyclic node graph (node 0 -> node 1 -> node 0) returns an error instead of recursing.
        let mut pos_bin = Vec::new();
        for v in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            pos_bin.extend_from_slice(&v.to_le_bytes());
        }
        let cyclic_json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "scene":0,
              "scenes":[{{"nodes":[0]}}],
              "nodes":[{{"mesh":0,"children":[1]}},{{"children":[0]}}],
              "materials":[{{"name":"foliage_mat"}}],
              "meshes":[{{"name":"leaf","primitives":[{{"attributes":{{"POSITION":0}},"material":0}}]}}],
              "buffers":[{{"byteLength":{}}}],
              "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":{}}}],
              "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}}]
            }}"#,
            pos_bin.len(),
            pos_bin.len()
        );
        let cyclic_glb = pack_glb(&cyclic_json, &pos_bin);
        let err = AssetSet::build_with(
            &sources,
            &[
                ("material/leaf.base.png", &base),
                ("material/leaf.surface.png", &surf),
                ("model/branch.glb", &cyclic_glb),
            ],
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("cycle"), "{err}");

        // 2. Zero-count POSITION accessor returns an error without panicking in gltf.
        let zero_count_json = r#"{
          "asset":{"version":"2.0"},
          "scene":0,
          "scenes":[{"nodes":[0]}],
          "nodes":[{"mesh":0}],
          "materials":[{"name":"foliage_mat"}],
          "meshes":[{"name":"leaf","primitives":[{"attributes":{"POSITION":0},"material":0}]}],
          "buffers":[{"byteLength":12}],
          "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":12}],
          "accessors":[{"bufferView":0,"componentType":5126,"count":0,"type":"VEC3","min":[0,0,0],"max":[0,0,0]}]
        }"#;
        let zero_glb = pack_glb(zero_count_json, &[0u8; 12]);
        let err = AssetSet::build_with(
            &sources,
            &[
                ("material/leaf.base.png", &base),
                ("material/leaf.surface.png", &surf),
                ("model/branch.glb", &zero_glb),
            ],
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("zero elements"), "{err}");

        // 3. Declared index accessor whose bufferView is too short fails instead of falling back.
        let mut uv_bin = pos_bin.clone();
        let uv_off = uv_bin.len();
        for v in [0.0_f32, 0.0, 1.0, 0.0, 0.0, 1.0] {
            uv_bin.extend_from_slice(&v.to_le_bytes());
        }
        let short_idx_off = uv_bin.len();
        uv_bin.extend_from_slice(&[0u8; 4]);
        let bad_idx_json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "scene":0,
              "scenes":[{{"nodes":[0]}}],
              "nodes":[{{"mesh":0}}],
              "materials":[{{"name":"foliage_mat"}}],
              "meshes":[{{"name":"leaf","primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1}},"indices":2,"material":0}}]}}],
              "buffers":[{{"byteLength":{}}}],
              "bufferViews":[
                {{"buffer":0,"byteOffset":0,"byteLength":{}}},
                {{"buffer":0,"byteOffset":{uv_off},"byteLength":24}},
                {{"buffer":0,"byteOffset":{short_idx_off},"byteLength":4}}
              ],
              "accessors":[
                {{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
                {{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}},
                {{"bufferView":2,"componentType":5123,"count":3,"type":"SCALAR"}}
              ]
            }}"#,
            uv_bin.len(),
            pos_bin.len()
        );
        let bad_idx_glb = pack_glb(&bad_idx_json, &uv_bin);
        let err = AssetSet::build_with(
            &sources,
            &[
                ("material/leaf.base.png", &base),
                ("material/leaf.surface.png", &surf),
                ("model/branch.glb", &bad_idx_glb),
            ],
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("indices") && err.contains("exceeds"), "{err}");

        // 4. Invalid authored zero NORMAL is reported as an error instead of becoming +Y.
        let mut bad_nrm_bin = uv_bin.clone();
        let nrm_off = bad_nrm_bin.len();
        for v in [0.0_f32, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0] {
            bad_nrm_bin.extend_from_slice(&v.to_le_bytes());
        }
        let bad_nrm_json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "scene":0,
              "scenes":[{{"nodes":[0]}}],
              "nodes":[{{"mesh":0}}],
              "materials":[{{"name":"foliage_mat"}}],
              "meshes":[{{"name":"leaf","primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1,"NORMAL":2}},"material":0}}]}}],
              "buffers":[{{"byteLength":{}}}],
              "bufferViews":[
                {{"buffer":0,"byteOffset":0,"byteLength":{}}},
                {{"buffer":0,"byteOffset":{uv_off},"byteLength":24}},
                {{"buffer":0,"byteOffset":{nrm_off},"byteLength":36}}
              ],
              "accessors":[
                {{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
                {{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}},
                {{"bufferView":2,"componentType":5126,"count":3,"type":"VEC3"}}
              ]
            }}"#,
            bad_nrm_bin.len(),
            pos_bin.len()
        );
        let bad_nrm_glb = pack_glb(&bad_nrm_json, &bad_nrm_bin);
        let err = AssetSet::build_with(
            &sources,
            &[
                ("material/leaf.base.png", &base),
                ("material/leaf.surface.png", &surf),
                ("model/branch.glb", &bad_nrm_glb),
            ],
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("zero or non-finite NORMAL"), "{err}");
    }

    #[test]
    fn missing_normals_emit_flat_face_normals_and_lod_names_parse_suffix_first() {
        assert_eq!(super::lod_index("lodge.lod0"), Some(0));
        assert_eq!(super::lod_index("lodge.lod2"), Some(2));
        assert_eq!(super::lod_index("lod1"), Some(1));
        assert_eq!(super::lod_index("lodge"), None);

        // Two triangles sharing an edge at 90 degrees (XY facing +Z and YZ facing +X),
        // with NO NORMAL attribute: glTF 2.0 §3.7.2.1 requires flat per-triangle normals.
        let mut bin = Vec::new();
        let positions = [
            0.0_f32, 0.0, 0.0, // v0 (shared)
            1.0, 0.0, 0.0, // v1
            0.0, 1.0, 0.0, // v2 (shared)
            0.0, 0.0, -1.0, // v3
        ];
        for v in positions {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        let idx_off = bin.len();
        for i in [0u16, 1, 2, 0, 2, 3] {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        let json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "scene":0,
              "scenes":[{{"nodes":[0]}}],
              "nodes":[{{"mesh":0}}],
              "materials":[{{"name":"stone_mat"}}],
              "meshes":[{{"name":"lodge.lod0","primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":0}}]}}],
              "buffers":[{{"byteLength":{}}}],
              "bufferViews":[
                {{"buffer":0,"byteOffset":0,"byteLength":{idx_off}}},
                {{"buffer":0,"byteOffset":{idx_off},"byteLength":12}}
              ],
              "accessors":[
                {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[0,0,-1],"max":[1,1,0]}},
                {{"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"}}
              ]
            }}"#,
            bin.len()
        );
        let glb = pack_glb(&json, &bin);
        let sources = [
            ("material/stone.ron", r##"Material(color: "#888888")"##),
            (
                "model/corner.ron",
                r#"Model(mesh: "corner.glb", materials: {"stone_mat": "stone"})"#,
            ),
        ];
        let set = AssetSet::build_with(&sources, &[("model/corner.glb", &glb)])
            .expect("flat normal glb builds");
        let mesh = set.models[0].lods[0].mesh.as_ref().expect("lod0");
        assert_eq!(
            mesh.vertices.len(),
            6,
            "shared vertices split for flat normals"
        );
        // Triangle 0 lies in XY -> normal (0, 0, +1).
        for v in &mesh.vertices[0..3] {
            assert!((v.normal[2] - 1.0).abs() < 1e-5, "{:?}", v.normal);
        }
        // Triangle 1 lies in YZ (v0->v2 is +Y, v0->v3 is -Z, cross is -X).
        for v in &mesh.vertices[3..6] {
            assert!((v.normal[0] + 1.0).abs() < 1e-5, "{:?}", v.normal);
        }

        // Missing LOD after a culled entry reports the missing entry's own line.
        let bad_lod_ron = "Model(\n    mesh: \"corner.glb\",\n    materials: {\"stone_mat\": \"stone\"},\n    lod: [\n        (below_px: 40.0, cull: true),\n        (below_px: 10.0, mesh: 2),\n    ],\n)";
        let err = AssetSet::build_with(
            &[
                ("material/stone.ron", r##"Material(color: "#888888")"##),
                ("model/corner.ron", bad_lod_ron),
            ],
            &[("model/corner.glb", &glb)],
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("model/corner.ron:6:"), "{err}");
        assert!(err.contains("lod2"), "{err}");
    }

    #[test]
    fn guards_header_underflow_position_oob_sparse_rules_scaled_normals_and_scene_roots() {
        let base = png_1x1([60, 140, 40, 255]);
        let surf = png_1x1([128, 128, 220, 0]);
        let sources = [
            (
                "material/leaf.ron",
                r#"Material(base: "leaf.base.png", surface: "leaf.surface.png")"#,
            ),
            (
                "model/branch.ron",
                r#"Model(mesh: "branch.glb", materials: {"foliage_mat": "leaf"})"#,
            ),
        ];
        let build = |glb: &[u8]| {
            AssetSet::build_with(
                &sources,
                &[
                    ("material/leaf.base.png", &base),
                    ("material/leaf.surface.png", &surf),
                    ("model/branch.glb", glb),
                ],
            )
            .unwrap_err()
            .to_string()
        };

        // 1. GLB header declaring length < 12 returns an asset error instead of underflowing.
        let mut short_hdr = Vec::new();
        short_hdr.extend_from_slice(b"glTF");
        short_hdr.extend_from_slice(&2u32.to_le_bytes());
        short_hdr.extend_from_slice(&4u32.to_le_bytes());
        let err = build(&short_hdr);
        assert!(err.contains("header length"), "{err}");

        // 2. Out-of-range POSITION accessor index returns an error instead of panicking in gltf-json.
        let oob_pos_json = r#"{
          "asset":{"version":"2.0"},
          "scene":0,
          "scenes":[{"nodes":[0]}],
          "nodes":[{"mesh":0}],
          "materials":[{"name":"foliage_mat"}],
          "meshes":[{"name":"leaf","primitives":[{"attributes":{"POSITION":99},"material":0}]}],
          "buffers":[{"byteLength":4}],
          "accessors":[]
        }"#;
        let err = build(&pack_glb(oob_pos_json, &[0u8; 4]));
        assert!(err.contains("POSITION accessor 99"), "{err}");

        // 3. Oversized sparse accessor without a base bufferView is rejected before decoding.
        let mut sparse_bin = Vec::new();
        sparse_bin.extend_from_slice(&0u16.to_le_bytes());
        sparse_bin.extend_from_slice(&[0u8; 2]); // pad
        for v in [0.0_f32, 0.0, 0.0] {
            sparse_bin.extend_from_slice(&v.to_le_bytes());
        }
        let huge_sparse_json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "scene":0,
              "scenes":[{{"nodes":[0]}}],
              "nodes":[{{"mesh":0}}],
              "materials":[{{"name":"foliage_mat"}}],
              "meshes":[{{"name":"leaf","primitives":[{{"attributes":{{"POSITION":0}},"material":0}}]}}],
              "buffers":[{{"byteLength":{}}}],
              "bufferViews":[
                {{"buffer":0,"byteOffset":0,"byteLength":2}},
                {{"buffer":0,"byteOffset":4,"byteLength":12}}
              ],
              "accessors":[{{
                "componentType":5126,
                "count":1000000000,
                "type":"VEC3",
                "min":[0,0,0],
                "max":[1,1,0],
                "sparse":{{
                  "count":1,
                  "indices":{{"bufferView":0,"componentType":5123}},
                  "values":{{"bufferView":1}}
                }}
              }}]
            }}"#,
            sparse_bin.len()
        );
        let err = build(&pack_glb(&huge_sparse_json, &sparse_bin));
        assert!(err.contains("exceeds mesh budget"), "{err}");

        // 4. Non-increasing sparse indices are rejected (glTF 2.0 §3.6.2.3).
        let mut dup_sparse_bin = Vec::new();
        for idx in [1u16, 1u16] {
            dup_sparse_bin.extend_from_slice(&idx.to_le_bytes());
        }
        for v in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0] {
            dup_sparse_bin.extend_from_slice(&v.to_le_bytes());
        }
        let dup_sparse_json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "scene":0,
              "scenes":[{{"nodes":[0]}}],
              "nodes":[{{"mesh":0}}],
              "materials":[{{"name":"foliage_mat"}}],
              "meshes":[{{"name":"leaf","primitives":[{{"attributes":{{"POSITION":0}},"material":0}}]}}],
              "buffers":[{{"byteLength":{}}}],
              "bufferViews":[
                {{"buffer":0,"byteOffset":0,"byteLength":4}},
                {{"buffer":0,"byteOffset":4,"byteLength":24}}
              ],
              "accessors":[{{
                "componentType":5126,
                "count":3,
                "type":"VEC3",
                "min":[0,0,0],
                "max":[1,1,0],
                "sparse":{{
                  "count":2,
                  "indices":{{"bufferView":0,"componentType":5123}},
                  "values":{{"bufferView":1}}
                }}
              }}]
            }}"#,
            dup_sparse_bin.len()
        );
        let err = build(&pack_glb(&dup_sparse_json, &dup_sparse_bin));
        assert!(err.contains("strictly increasing"), "{err}");

        // 5. Near-zero authored normal is rejected in mesh space even when node scale inflates it.
        let mut scaled_bin = Vec::new();
        for v in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            scaled_bin.extend_from_slice(&v.to_le_bytes());
        }
        let uv_off = scaled_bin.len();
        for v in [0.0_f32, 0.0, 1.0, 0.0, 0.0, 1.0] {
            scaled_bin.extend_from_slice(&v.to_le_bytes());
        }
        let nrm_off = scaled_bin.len();
        for v in [1e-7_f32, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0] {
            scaled_bin.extend_from_slice(&v.to_le_bytes());
        }
        let scaled_json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "scene":0,
              "scenes":[{{"nodes":[0]}}],
              "nodes":[{{"mesh":0,"scale":[0.001,0.001,0.001]}}],
              "materials":[{{"name":"foliage_mat"}}],
              "meshes":[{{"name":"leaf","primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1,"NORMAL":2}},"material":0}}]}}],
              "buffers":[{{"byteLength":{}}}],
              "bufferViews":[
                {{"buffer":0,"byteOffset":0,"byteLength":{uv_off}}},
                {{"buffer":0,"byteOffset":{uv_off},"byteLength":24}},
                {{"buffer":0,"byteOffset":{nrm_off},"byteLength":36}}
              ],
              "accessors":[
                {{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
                {{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}},
                {{"bufferView":2,"componentType":5126,"count":3,"type":"VEC3"}}
              ]
            }}"#,
            scaled_bin.len()
        );
        let err = build(&pack_glb(&scaled_json, &scaled_bin));
        assert!(err.contains("zero or non-finite NORMAL"), "{err}");

        // 6. Scene root that is also a child of another node elsewhere in the file is rejected.
        let parented_root_json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "scene":0,
              "scenes":[{{"nodes":[1]}}],
              "nodes":[{{"children":[1],"translation":[5,0,0]}},{{"mesh":0}}],
              "materials":[{{"name":"foliage_mat"}}],
              "meshes":[{{"name":"leaf","primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1}},"material":0}}]}}],
              "buffers":[{{"byteLength":{}}}],
              "bufferViews":[
                {{"buffer":0,"byteOffset":0,"byteLength":{uv_off}}},
                {{"buffer":0,"byteOffset":{uv_off},"byteLength":24}}
              ],
              "accessors":[
                {{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
                {{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}}
              ]
            }}"#,
            scaled_bin.len()
        );
        let err = build(&pack_glb(&parented_root_json, &scaled_bin));
        assert!(err.contains("has a parent node"), "{err}");

        // 7. Finite UV that overflows f32 when scaled by map size is rejected before packing.
        let mut base2 = Vec::new();
        let mut enc = png::Encoder::new(&mut base2, 2, 2);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .expect("hdr")
            .write_image_data(&[128u8; 16])
            .expect("data");
        let mut huge_uv_bin = Vec::new();
        for v in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            huge_uv_bin.extend_from_slice(&v.to_le_bytes());
        }
        let huge_uv_off = huge_uv_bin.len();
        for v in [f32::MAX * 0.75, 0.0, 1.0, 0.0, 0.0, 1.0] {
            huge_uv_bin.extend_from_slice(&v.to_le_bytes());
        }
        let huge_uv_json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "scene":0,
              "scenes":[{{"nodes":[0]}}],
              "nodes":[{{"mesh":0}}],
              "materials":[{{"name":"foliage_mat"}}],
              "meshes":[{{"name":"leaf","primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1}},"material":0}}]}}],
              "buffers":[{{"byteLength":{}}}],
              "bufferViews":[
                {{"buffer":0,"byteOffset":0,"byteLength":{huge_uv_off}}},
                {{"buffer":0,"byteOffset":{huge_uv_off},"byteLength":24}}
              ],
              "accessors":[
                {{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
                {{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}}
              ]
            }}"#,
            huge_uv_bin.len()
        );
        let err = AssetSet::build_with(
            &sources,
            &[
                ("material/leaf.base.png", &base2),
                ("material/leaf.surface.png", &base2),
                ("model/branch.glb", &pack_glb(&huge_uv_json, &huge_uv_bin)),
            ],
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("TEXCOORD_0"), "{err}");

        // 8. Unreferenced vertices are compacted out, and cumulative decoded vertices across
        //    repeated node instances are capped at the LOD budget.
        let lod_set = AssetSet::build_with(
            &[
                (
                    "material/leaf.ron",
                    r#"Material(base: "leaf.base.png", surface: "leaf.surface.png")"#,
                ),
                (
                    "model/branch.ron",
                    r#"Model(mesh: "branch.glb", materials: {"foliage_mat": "leaf"}, lod: [(below_px: 20.0, mesh: 1)])"#,
                ),
            ],
            &[
                ("material/leaf.base.png", &base),
                ("material/leaf.surface.png", &surf),
                ("model/branch.glb", &sample_glb(true)),
            ],
        )
        .expect("multi-lod builds");
        // lod1 in sample_glb(true) has 4 source vertices but only references [0, 1, 2].
        let lod1 = lod_set.models[0].lods[1].mesh.as_ref().expect("lod1");
        assert_eq!(
            lod1.vertices.len(),
            3,
            "unreferenced vertex must not be packed"
        );

        // 12 node instances of a 30,000-vertex 1-triangle mesh decode 360,000 > 300,000 verts.
        let mut sparse_big_bin = Vec::new();
        for idx in [0u16, 1, 2] {
            sparse_big_bin.extend_from_slice(&idx.to_le_bytes());
        }
        sparse_big_bin.extend_from_slice(&[0u8; 2]); // pad to 4
        let val_off = sparse_big_bin.len();
        for v in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            sparse_big_bin.extend_from_slice(&v.to_le_bytes());
        }
        let nodes_json = (0..12)
            .map(|_| r#"{"mesh":0}"#)
            .collect::<Vec<_>>()
            .join(",");
        let roots_json = (0..12).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
        let bloated_json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "scene":0,
              "scenes":[{{"nodes":[{roots_json}]}}],
              "nodes":[{nodes_json}],
              "materials":[{{"name":"stone_mat"}}],
              "meshes":[{{"name":"leaf","primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":0}}]}}],
              "buffers":[{{"byteLength":{}}}],
              "bufferViews":[
                {{"buffer":0,"byteOffset":0,"byteLength":6}},
                {{"buffer":0,"byteOffset":{val_off},"byteLength":36}}
              ],
              "accessors":[
                {{
                  "componentType":5126,
                  "count":30000,
                  "type":"VEC3",
                  "min":[0,0,0],
                  "max":[1,1,0],
                  "sparse":{{
                    "count":3,
                    "indices":{{"bufferView":0,"componentType":5123}},
                    "values":{{"bufferView":1}}
                  }}
                }},
                {{"bufferView":0,"componentType":5123,"count":3,"type":"SCALAR"}}
              ]
            }}"#,
            sparse_big_bin.len()
        );
        let err = AssetSet::build_with(
            &[
                ("material/stone.ron", r##"Material(color: "#888888")"##),
                (
                    "model/bloated.ron",
                    r#"Model(mesh: "bloated.glb", materials: {"stone_mat": "stone"})"#,
                ),
            ],
            &[(
                "model/bloated.glb",
                &pack_glb(&bloated_json, &sparse_big_bin),
            )],
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("decodes over"), "{err}");
    }

    #[test]
    fn collide_materials_extracts_only_selected_materials_and_validates() {
        // Two primitives on lod0: "bark" (2 triangles at x in [0, 1]) and "leaf" (1 triangle at x in [10, 11]).
        let mut bin = Vec::new();
        let bark_pos: [[f32; 3]; 4] = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
        ];
        for p in bark_pos {
            for v in p {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        let bark_idx_off = bin.len();
        for idx in [0u16, 1, 2, 0, 2, 3] {
            bin.extend_from_slice(&idx.to_le_bytes());
        }
        let leaf_pos_off = bin.len();
        let leaf_pos: [[f32; 3]; 3] = [[10.0, 3.0, 0.0], [11.0, 3.0, 0.0], [10.5, 4.0, 0.0]];
        for p in leaf_pos {
            for v in p {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        let leaf_idx_off = bin.len();
        for idx in [0u16, 1, 2] {
            bin.extend_from_slice(&idx.to_le_bytes());
        }
        bin.extend_from_slice(&[0u8; 2]); // pad to 4

        let json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "scene":0,
              "scenes":[{{"nodes":[0]}}],
              "nodes":[{{"mesh":0}}],
              "materials":[{{"name":"bark"}},{{"name":"leaf"}}],
              "meshes":[{{"name":"tree","primitives":[
                {{"attributes":{{"POSITION":0}},"indices":1,"material":0}},
                {{"attributes":{{"POSITION":2}},"indices":3,"material":1}}
              ]}}],
              "buffers":[{{"byteLength":{}}}],
              "bufferViews":[
                {{"buffer":0,"byteOffset":0,"byteLength":48}},
                {{"buffer":0,"byteOffset":{bark_idx_off},"byteLength":12}},
                {{"buffer":0,"byteOffset":{leaf_pos_off},"byteLength":36}},
                {{"buffer":0,"byteOffset":{leaf_idx_off},"byteLength":6}}
              ],
              "accessors":[
                {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[0,0,0],"max":[1,2,0]}},
                {{"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"}},
                {{"bufferView":2,"componentType":5126,"count":3,"type":"VEC3","min":[10,3,0],"max":[11,4,0]}},
                {{"bufferView":3,"componentType":5123,"count":3,"type":"SCALAR"}}
              ]
            }}"#,
            bin.len()
        );
        let glb = pack_glb(&json, &bin);

        // 1. Selecting only "bark" excludes "leaf" completely from colliders.
        let set = AssetSet::build_with(
            &[
                ("material/wood.ron", r##"Material(color: "#6b4f35")"##),
                (
                    "material/foliage.ron",
                    r##"Material(color: "#2d6a32", foliage: true, double_sided: true)"##,
                ),
                (
                    "model/tree.ron",
                    r#"Model(mesh: "tree.glb", materials: {"bark": "wood", "leaf": "foliage"}, collide_materials: ["bark"])"#,
                ),
            ],
            &[("model/tree.glb", &glb)],
        )
        .expect("tree builds with wood-only collider");
        let [crate::Collider::Mesh { vertices, indices }] = set.models[0].colliders.as_slice()
        else {
            panic!(
                "expected single Mesh collider, got {:?}",
                set.models[0].colliders
            );
        };
        assert_eq!(indices.len(), 2, "only the 2 bark triangles should collide");
        assert!(
            vertices.iter().all(|v| v.x <= 1.0 + 1e-5),
            "leaf vertices at x>=10 must not enter collider: {vertices:?}"
        );

        // 2. Omitting collide_materials produces no colliders.
        let no_col = AssetSet::build_with(
            &[
                ("material/wood.ron", r##"Material(color: "#6b4f35")"##),
                ("material/foliage.ron", r##"Material(color: "#2d6a32")"##),
                (
                    "model/tree.ron",
                    r#"Model(mesh: "tree.glb", materials: {"bark": "wood", "leaf": "foliage"})"#,
                ),
            ],
            &[("model/tree.glb", &glb)],
        )
        .expect("builds without collide_materials");
        assert!(no_col.models[0].colliders.is_empty());

        // 3. Unknown, duplicate, and primitive-model collide_materials are rejected.
        for (model_ron, needle) in [
            (
                r#"Model(mesh: "tree.glb", materials: {"bark": "wood", "leaf": "foliage"}, collide_materials: ["moss"])"#,
                "isn't in materials",
            ),
            (
                r#"Model(mesh: "tree.glb", materials: {"bark": "wood", "leaf": "foliage"}, collide_materials: ["bark", "bark"])"#,
                "more than once",
            ),
            (
                r#"Model(parts: [(name: "b", shape: Box(size: (1, 1, 1)), material: {"*": "wood"})], collide_materials: ["bark"])"#,
                "only used on glTF models",
            ),
        ] {
            let err = AssetSet::build_with(
                &[
                    ("material/wood.ron", r##"Material(color: "#6b4f35")"##),
                    ("material/foliage.ron", r##"Material(color: "#2d6a32")"##),
                    ("model/tree.ron", model_ron),
                ],
                &[("model/tree.glb", &glb)],
            )
            .unwrap_err()
            .to_string();
            assert!(err.contains(needle), "expected {needle:?} in: {err}");
        }
    }
}
