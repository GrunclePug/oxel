//! Builds meshes from model descriptions.
//!
//! Parts become polygons in model space, each tagged with its material. Then
//! every polygon is triangulated, flat-shaded, and given texture coordinates
//! at its material's texel density: an isometric projection onto the
//! polygon's own plane, computed after the part's transform, so texels keep
//! their size on tilted, scaled and round faces. Round sides wrap the texture
//! around continuously, column by column. Polygons wind counter-clockwise
//! seen from outside.

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};

use glam::{EulerRot, Quat, Vec3};

use crate::format::{Axis, Model, Part, Shape, Transform, face_keys};
use crate::mesh::{MeshData, Surface, Vertex};
use crate::rng::Rng;

/// The most polygons one model level may have, before triangulation.
pub const MAX_POLYGONS: usize = 50_000;
/// The most triangles one model level may have.
pub const MAX_TRIANGLES: usize = 100_000;

/// The edge length, in metres, displaced faces are cut to at full detail.
/// A level with `sides` below 1 cuts to `DISPLACE_EDGE / sides`.
pub const DISPLACE_EDGE: f32 = 0.2;
/// The most triangles displacement may make in one model level; a model
/// with more displaced area gets a longer edge length, the same everywhere.
pub const DISPLACE_TRIANGLES: usize = 4_000;
/// Levels with `sides` below this keep displaced faces flat: the base shape.
const DISPLACE_MIN_SIDES: f32 = 0.5;
/// Where a displaced model's levels step down: a level drawn at
/// the first size or more is displaced as its `sides` say, one drawn down to
/// the second at most at `sides` 0.5, and one drawn smaller stays flat.
const DISPLACE_STEPS_PX: [f32; 2] = [80.0, 30.0];
/// The levels a displaced model without its own gets: (below px, sides).
const DISPLACED_LODS: [(f32, f32); 2] = [(80.0, 0.5), (30.0, 0.25)];

/// Where a polygon sits in a strip around a round shape's axis.
#[derive(Clone, Copy, Debug)]
struct Column {
    /// Index around the axis.
    k: u32,
    /// The strip runs against the polygon's own u direction (after a mirror).
    flipped: bool,
}

/// A flat polygon with its material, in model space.
#[derive(Clone, Debug)]
struct Poly {
    part: String,
    material: String,
    pts: Vec<Vec3>,
    column: Option<Column>,
}

/// One level of detail of a built model.
#[derive(Clone, Debug, PartialEq)]
pub struct LodMesh {
    /// The level applies when the projected diameter is below this many canvas pixels.
    pub below_px: f32,
    /// The mesh, or `None` if the level draws nothing.
    pub mesh: Option<MeshData>,
}

/// Errors from building a model.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ModelError {
    /// An operation names a part that doesn't exist.
    #[error("part {0:?} doesn't exist")]
    UnknownPart(String),
    /// Operations refer to each other in a loop.
    #[error("part {0:?} refers to itself through operations")]
    Cycle(String),
    /// A face has no material and there's no `"*"`.
    #[error("part {part:?}: face {face:?} has no material")]
    NoMaterial {
        /// The part.
        part: String,
        /// The face.
        face: String,
    },
    /// A material key names a face the shape doesn't produce.
    #[error("part {part:?}: no face matches {key:?} (this shape produces {produced})")]
    UnusedKey {
        /// The part.
        part: String,
        /// The key.
        key: String,
        /// The faces the shape does produce.
        produced: String,
    },
    /// A material isn't in the surface table.
    #[error("material {0:?} doesn't exist")]
    UnknownMaterial(String),
    /// A polygon's outline crosses or touches itself, so it can't be filled.
    #[error("part {0:?}: a face's outline crosses or touches itself")]
    BadPolygon(String),
    /// The model is over the geometry budget.
    #[error("part {part:?}: the model is over its budget of {limit} {what}")]
    TooBig {
        /// The part being built when the budget ran out.
        part: String,
        /// Polygons or triangles.
        what: &'static str,
        /// The budget.
        limit: usize,
    },
    /// The model references an external `.glb` mesh and must be loaded through [`crate::AssetSet`].
    #[error("model uses external mesh {0:?}; build it through AssetSet::build_with")]
    ExternalMesh(String),
}

/// Builds every level of detail of `model`. `surfaces` maps material names to surfaces.
///
/// # Errors
///
/// Returns [`ModelError`] for references that don't resolve, faces that
/// can't be filled, and models over the geometry budget.
pub fn build_model(
    model: &Model,
    surfaces: &BTreeMap<String, Surface>,
) -> Result<Vec<LodMesh>, ModelError> {
    build_model_with_displacement(model, surfaces).map(|(levels, _)| levels)
}

/// Builds levels and preserves whether level zero needs separate base geometry.
pub(crate) fn build_model_with_displacement(
    model: &Model,
    surfaces: &BTreeMap<String, Surface>,
) -> Result<(Vec<LodMesh>, bool), ModelError> {
    if let Some(mesh) = &model.mesh {
        return Err(ModelError::ExternalMesh(mesh.clone()));
    }
    let (full, displaced) = build_level(model, surfaces, 1.0, 1.0, &[])?;
    let mut levels = vec![LodMesh {
        below_px: f32::INFINITY,
        mesh: Some(full),
    }];
    if model.lod.is_empty() && displaced {
        // Displaced models get their own levels: half the displacement at a
        // coarser grid, then the base shape.
        for (below_px, sides) in DISPLACED_LODS {
            levels.push(LodMesh {
                below_px,
                mesh: Some(build_level(model, surfaces, sides, sides, &[])?.0),
            });
        }
        return Ok((levels, displaced));
    }
    // Declared levels: (below px, sides, dropped parts, culled), the full
    // level first. A displaced model's level that spans one of the
    // displacement steps is split there, keeping its shape.
    let mut spans: Vec<(f32, f32, &[String], bool)> = vec![(f32::INFINITY, 1.0, &[], false)];
    spans.extend(
        model
            .lod
            .iter()
            .map(|l| (l.below_px, l.sides, l.drop.as_slice(), l.cull)),
    );
    if displaced {
        for step in DISPLACE_STEPS_PX {
            let Some(i) = spans.iter().rposition(|s| s.0 > step) else {
                continue;
            };
            if spans.get(i + 1).is_none_or(|s| s.0 < step) && !spans[i].3 {
                spans.insert(i + 1, (step, spans[i].1, spans[i].2, false));
            }
        }
    }
    for (i, &(below_px, sides, drop, cull)) in spans.iter().enumerate().skip(1) {
        // A level's displacement follows the smallest size it is drawn at.
        let smallest = spans.get(i + 1).map_or(0.0, |s| s.0);
        let detail = if smallest >= DISPLACE_STEPS_PX[0] {
            sides
        } else if smallest >= DISPLACE_STEPS_PX[1] {
            sides.min(DISPLACE_MIN_SIDES)
        } else {
            0.0
        };
        let mesh = if cull {
            None
        } else {
            Some(build_level(model, surfaces, sides, detail, drop)?.0)
        };
        levels.push(LodMesh { below_px, mesh });
    }
    Ok((levels, displaced))
}

/// The full-detail level of `model` with no face displaced: the base shape
/// that simulation geometry such as navigation is built from, as
/// the colliders are. `None` when the model has no displaced faces, so its
/// full level already is that shape.
///
/// # Errors
///
/// Returns [`ModelError`] as [`build_model`] does.
pub fn build_base(
    model: &Model,
    surfaces: &BTreeMap<String, Surface>,
) -> Result<Option<MeshData>, ModelError> {
    if let Some(mesh) = &model.mesh {
        return Err(ModelError::ExternalMesh(mesh.clone()));
    }
    let (mesh, displaced) = build_level(model, surfaces, 1.0, 0.0, &[])?;
    Ok(displaced.then_some(mesh))
}

/// A static collision shape in model space.
#[derive(Clone, Debug, PartialEq)]
pub enum Collider {
    /// A box part: exact and cheap.
    Box {
        /// Its centre.
        center: Vec3,
        /// Its rotation.
        rot: Quat,
        /// Half its size on each axis, scale included.
        half: Vec3,
    },
    /// Every other visible part, as the convex hull of its points. An
    /// operation's copies share one hull, and concave parts collide filled in.
    Hull {
        /// The part's vertices; the hull is computed when the collider is added.
        points: Vec<Vec3>,
    },
    /// A static triangle mesh in model space (used by glTF models declaring
    /// `collide_materials`, e.g. solid tree wood without foliage cards).
    Mesh {
        /// Model-space vertices.
        vertices: Vec<Vec3>,
        /// Non-degenerate triangles as vertex indices.
        indices: Vec<[u32; 3]>,
    },
}

/// The collision shapes of `model` at full detail: a box per visible box part,
/// and the convex hull of every other visible part (physics rounds out hulls
/// thinner than 1 cm). Materials are ignored.
///
/// # Errors
///
/// Returns [`ModelError`] for references that don't resolve, and models over
/// the triangle budget.
pub fn colliders(model: &Model) -> Result<Vec<Collider>, ModelError> {
    if let Some(mesh) = &model.mesh {
        return Err(ModelError::ExternalMesh(mesh.clone()));
    }
    let mut b = Builder {
        parts: model.parts.iter().map(|p| (p.name.as_str(), p)).collect(),
        sides: 1.0,
        built: BTreeMap::new(),
        visiting: Vec::new(),
    };
    let mut out = Vec::new();
    for part in &model.parts {
        if part.hidden {
            continue;
        }
        if let Shape::Box { size } = part.shape {
            let [yaw, pitch, roll] = part.at.rot.map(f32::to_radians);
            out.push(Collider::Box {
                center: Vec3::from_array(part.at.pos),
                rot: Quat::from_euler(EulerRot::YXZ, yaw, pitch, -roll),
                half: (Vec3::from_array(size) * Vec3::from_array(part.at.scale)).abs() / 2.0,
            });
            continue;
        }
        let polys = b.part(part)?;
        let points: Vec<Vec3> = polys.iter().flat_map(|p| p.pts.iter().copied()).collect();
        if points.len() > 3 * MAX_TRIANGLES {
            return Err(too_big(&part.name, "triangles", MAX_TRIANGLES));
        }
        if !points.is_empty() {
            out.push(Collider::Hull { points });
        }
    }
    Ok(out)
}

/// The centre of a mesh's bounding box and the radius of the sphere about it
/// that contains every vertex.
pub fn bounding_sphere(mesh: &MeshData) -> ([f32; 3], f32) {
    if mesh.vertices.is_empty() {
        return ([0.0; 3], 0.0);
    }
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for v in &mesh.vertices {
        lo = lo.min(Vec3::from_array(v.pos));
        hi = hi.max(Vec3::from_array(v.pos));
    }
    let c = (lo + hi) / 2.0;
    let r = mesh
        .vertices
        .iter()
        .map(|v| Vec3::from_array(v.pos).distance(c))
        .fold(0.0, f32::max);
    (c.to_array(), r)
}

struct Builder<'a> {
    parts: BTreeMap<&'a str, &'a Part>,
    sides: f32,
    built: BTreeMap<String, Vec<Poly>>,
    visiting: Vec<String>,
}

/// One level: round shapes at `sides`, displaced faces at `detail` (flat
/// below 0.5), `drop`ped parts left out.
fn build_level(
    model: &Model,
    surfaces: &BTreeMap<String, Surface>,
    sides: f32,
    detail: f32,
    drop: &[String],
) -> Result<(MeshData, bool), ModelError> {
    let mut b = Builder {
        parts: model.parts.iter().map(|p| (p.name.as_str(), p)).collect(),
        sides,
        built: BTreeMap::new(),
        visiting: Vec::new(),
    };
    let mut polys = Vec::new();
    for part in &model.parts {
        if part.hidden || drop.contains(&part.name) {
            continue;
        }
        polys.extend(b.part(part)?);
        if polys.len() > MAX_POLYGONS {
            return Err(too_big(&part.name, "polygons", MAX_POLYGONS));
        }
    }
    emit_all(&polys, surfaces, detail)
}

/// One box of [`boxes_mesh`].
#[derive(Clone, Debug)]
pub struct PlacedBox {
    /// Size in metres.
    pub size: [f32; 3],
    /// Its one surface.
    pub surface: Surface,
    /// Where its centre goes, in metres.
    pub pos: [f32; 3],
    /// Its turn about +Y, in degrees.
    pub yaw: f32,
}

/// Boxes as one mesh, built as one model's `Box` parts are at `sides`
/// detail: faces whose surface has a height map are displaced, within one
/// budget, as scene brushes are.
///
/// # Errors
///
/// Returns [`ModelError::TooBig`] when the boxes are over the triangle budget.
pub fn boxes_mesh(boxes: &[PlacedBox], sides: f32) -> Result<MeshData, ModelError> {
    let mut polys = Vec::new();
    let mut surfaces = BTreeMap::new();
    for (i, b) in boxes.iter().enumerate() {
        let name = format!("box{i}");
        let local = box_faces(Vec3::from_array(b.size))
            .into_iter()
            .map(|f| Poly {
                part: name.clone(),
                material: name.clone(),
                pts: f.pts,
                column: None,
            })
            .collect();
        let at = Transform {
            pos: b.pos,
            rot: [b.yaw, 0.0, 0.0],
            scale: [1.0; 3],
        };
        polys.extend(transform(local, &at));
        surfaces.insert(name, b.surface.clone());
    }
    Ok(emit_all(&polys, &surfaces, sides)?.0)
}

/// Whether faces in `surface` are displaced at fine enough levels: it has a
/// height map and one side (a two-sided sheet has no inside to sink into).
fn displaceable(surface: &Surface) -> bool {
    surface.displacement.is_some() && !surface.double_sided
}

/// The mesh of `polys` at `sides` detail, and whether any face is
/// displaceable (whatever this level does with it).
fn emit_all(
    polys: &[Poly],
    surfaces: &BTreeMap<String, Surface>,
    sides: f32,
) -> Result<(MeshData, bool), ModelError> {
    let mut mesh = MeshData::default();
    let mut any = false;
    let mut displaced = Vec::new();
    for poly in polys {
        let surface = surfaces
            .get(&poly.material)
            .ok_or_else(|| ModelError::UnknownMaterial(poly.material.clone()))?;
        if displaceable(surface) {
            any = true;
            if sides >= DISPLACE_MIN_SIDES {
                if let Some(frame) = frame(poly, surface, false)? {
                    displaced.push((poly, surface, frame));
                }
                continue;
            }
        }
        emit(&mut mesh, poly, surface, false)?;
        if surface.double_sided {
            emit(&mut mesh, poly, surface, true)?;
        }
        if mesh.indices.len() / 3 > MAX_TRIANGLES {
            return Err(too_big(&poly.part, "triangles", MAX_TRIANGLES));
        }
    }
    if let Some((first, _, _)) = displaced.first() {
        let part = first.part.clone();
        let mut contacts = Vec::new();
        for poly in polys {
            if let Some(f) = frame(poly, &Surface::flat([1.0; 3]), false)? {
                contacts.push(Contact::new(poly, f));
            }
        }
        displace(&mut mesh, &displaced, &contacts, sides);
        if mesh.indices.len() / 3 > MAX_TRIANGLES {
            return Err(too_big(&part, "triangles", MAX_TRIANGLES));
        }
    }
    Ok((mesh, any))
}

/// How far from a face a point may be and still lie on it, in metres.
const ON_FACE: f32 = 1e-4;

/// A face of the model that displaced vertices may touch: where a vertex
/// lies on a face that isn't one of its own (a box standing on a floor, a
/// lintel's end against a wall), it stays at the base shape, so the two
/// meet there instead of each sinking into its own side.
struct Contact<'a> {
    poly: &'a Poly,
    frame: Frame,
    lo: Vec3,
    hi: Vec3,
}

impl<'a> Contact<'a> {
    fn new(poly: &'a Poly, frame: Frame) -> Self {
        let (lo, hi) = frame
            .pts
            .iter()
            .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(l, h), &p| {
                (l.min(p), h.max(p))
            });
        let pad = Vec3::splat(ON_FACE);
        Self {
            poly,
            frame,
            lo: lo - pad,
            hi: hi + pad,
        }
    }

    /// Whether `p` lies on the face, within [`ON_FACE`] of it.
    fn holds(&self, p: Vec3) -> bool {
        if p.cmplt(self.lo).any() || p.cmpgt(self.hi).any() {
            return false;
        }
        let f = &self.frame;
        if (p - f.pts[0]).dot(f.n).abs() > ON_FACE {
            return false;
        }
        f.tris.iter().any(|&[a, b, c]| {
            [(a, b), (b, c), (c, a)].into_iter().all(|(i, j)| {
                let e = f.pts[j] - f.pts[i];
                // The distance of p inside the edge, in metres.
                e.cross(p - f.pts[i]).dot(f.n) >= -ON_FACE * e.length()
            })
        })
    }
}

/// A vertex position's identity: its bits, with -0 folded into 0. Faces
/// built from the same corners share them exactly.
type Key = [u32; 3];

fn key(p: Vec3) -> Key {
    (p + Vec3::ZERO).to_array().map(f32::to_bits)
}

/// A triangle being cut, and which of its edges (`pts[i]` to `pts[i + 1]`)
/// lie on the rim of the displaced surface, where it stays at the base shape.
#[derive(Clone, Copy)]
struct Cut {
    pts: [Vec3; 3],
    rim: [bool; 3],
}

impl Cut {
    /// The same triangle starting at corner `k`.
    fn turned(self, k: usize) -> Cut {
        Cut {
            pts: std::array::from_fn(|i| self.pts[(i + k) % 3]),
            rim: std::array::from_fn(|i| self.rim[(i + k) % 3]),
        }
    }
}

/// Deep enough for a 1 km face bisected to 1 cm triangles; cutting always
/// ends far sooner.
const MAX_CUTS: u32 = 64;

/// Cuts `t` until no edge is longer than `edge`, halving its longest edge at
/// its midpoint each time, so thin faces are cut into well-shaped triangles
/// rather than thinner copies of themselves. Every edge longer than `edge`
/// is eventually halved, and its halves again while they are long, whatever
/// order the triangles around it are cut in, so the faces either side of an
/// edge cut it the same way and their vertices meet. Midpoints of rim edges
/// go into `pinned`.
fn cut(t: Cut, edge: f32, depth: u32, out: &mut Vec<Cut>, pinned: &mut BTreeSet<Key>) {
    let len: [f32; 3] = std::array::from_fn(|i| t.pts[i].distance_squared(t.pts[(i + 1) % 3]));
    // The longest edge, the first of equals.
    let k = (1..3).fold(0, |k, i| if len[i] > len[k] { i } else { k });
    if len[k] <= edge * edge || depth >= MAX_CUTS {
        out.push(t);
        return;
    }
    let t = t.turned(k);
    let [p0, p1, p2] = t.pts;
    let [r0, r1, r2] = t.rim;
    let m0 = (p0 + p1) * 0.5;
    if r0 {
        pinned.insert(key(m0));
    }
    let halves = [
        Cut {
            pts: [p0, m0, p2],
            rim: [r0, false, r2],
        },
        Cut {
            pts: [m0, p1, p2],
            rim: [r0, r1, false],
        },
    ];
    for h in halves {
        cut(h, edge, depth + 1, out, pinned);
    }
}

/// Appends displaced faces: each is cut to the level's edge
/// length, and every vertex sinks below the base surface by the height maps
/// of the faces that share it, averaged, along their averaged normal,
/// scaled so each face's plane sinks by that amount. Vertices are shared
/// exactly between faces, so seams don't open; where a face meets one that
/// isn't displaced (or an open edge), the rim stays at the base shape, and
/// so does every vertex lying on another face it touches ([`Contact`]).
#[expect(
    clippy::cast_precision_loss,
    reason = "triangle counts are bounded below 2^24 by the displacement budget"
)]
fn displace(
    mesh: &mut MeshData,
    faces: &[(&Poly, &Surface, Frame)],
    contacts: &[Contact],
    sides: f32,
) {
    let detail = sides.min(1.0);
    // Outline edges with no reverse on another displaced face are rims.
    let mut outline: BTreeSet<(Key, Key)> = BTreeSet::new();
    for (_, _, f) in faces {
        for i in 0..f.pts.len() {
            outline.insert((key(f.pts[i]), key(f.pts[(i + 1) % f.pts.len()])));
        }
    }
    // Cutting leaves edges between half and the whole of `edge` long, about
    // 4 triangles per edge squared of area: start where that fits the budget,
    // then lengthen the edge until the count does.
    let area: f32 = faces.iter().map(|(_, _, f)| f.area).sum();
    // Coarser levels get a smaller budget, so they cost less even when the
    // budget sets the edge length. Budgets are far below 2^24, exact in f32.
    let budget = DISPLACE_TRIANGLES as f32 * detail * detail;
    let mut edge = (DISPLACE_EDGE / detail).max(libm::sqrtf(4.0 * area / budget));
    loop {
        let (cuts, pinned) = cut_faces(faces, &outline, edge);
        let count: usize = cuts.iter().map(Vec::len).sum();
        // Counts are under 2^24 here (the budget's fourfold at most), exact.
        if count as f32 <= budget {
            sink_faces(mesh, faces, contacts, &cuts, &pinned, edge, detail);
            return;
        }
        edge *= libm::sqrtf(count as f32 / budget) * 1.05;
    }
}

/// Cuts each face to `edge`, returning the triangles and the vertices that
/// stay at the base shape.
fn cut_faces(
    faces: &[(&Poly, &Surface, Frame)],
    outline: &BTreeSet<(Key, Key)>,
    edge: f32,
) -> (Vec<Vec<Cut>>, BTreeSet<Key>) {
    let mut pinned: BTreeSet<Key> = BTreeSet::new();
    let mut cuts: Vec<Vec<Cut>> = Vec::with_capacity(faces.len());
    for (_, _, f) in faces {
        // Edges inside the polygon (its triangulation's diagonals) appear
        // both ways among its triangles.
        let mut inner: BTreeSet<(usize, usize)> = BTreeSet::new();
        for &[a, b, c] in &f.tris {
            inner.extend([(a, b), (b, c), (c, a)]);
        }
        let mut out = Vec::new();
        for &[a, b, c] in &f.tris {
            let rim = [(a, b), (b, c), (c, a)].map(|(i, j)| {
                !inner.contains(&(j, i)) && !outline.contains(&(key(f.pts[j]), key(f.pts[i])))
            });
            for (i, j) in [(a, b), (b, c), (c, a)].into_iter().zip(rim) {
                if j {
                    pinned.extend([key(f.pts[i.0]), key(f.pts[i.1])]);
                }
            }
            let t = Cut {
                pts: [f.pts[a], f.pts[b], f.pts[c]],
                rim,
            };
            cut(t, edge, 0, &mut out, &mut pinned);
        }
        cuts.push(out);
    }
    (cuts, pinned)
}

/// Appends the cut faces with every vertex not pinned sunk by the height
/// maps of the faces around it.
fn sink_faces(
    mesh: &mut MeshData,
    faces: &[(&Poly, &Surface, Frame)],
    contacts: &[Contact],
    cuts: &[Vec<Cut>],
    pinned: &BTreeSet<Key>,
    edge: f32,
    detail: f32,
) {
    // The displaced faces each vertex belongs to.
    let mut own: BTreeMap<Key, Vec<&Poly>> = BTreeMap::new();
    for ((poly, _, _), out) in faces.iter().zip(cuts) {
        for c in out {
            for p in c.pts {
                let v = own.entry(key(p)).or_default();
                if !v.iter().any(|q| std::ptr::eq(*q, *poly)) {
                    v.push(poly);
                }
            }
        }
    }
    // Vertices on a face not their own (a contact) stay at the base shape.
    let mut pinned = pinned.clone();
    for (k, polys) in &own {
        if pinned.contains(k) {
            continue;
        }
        let p = Vec3::from_array(k.map(f32::from_bits));
        let touches = contacts
            .iter()
            .any(|c| !polys.iter().any(|q| std::ptr::eq(*q, c.poly)) && c.holds(p));
        if touches {
            pinned.insert(*k);
        }
    }
    // Per vertex: the faces' normals and sinks, each face counted once.
    let mut normal: BTreeMap<Key, (Vec3, f32, u32)> = BTreeMap::new();
    let mut seen: BTreeSet<(Key, usize)> = BTreeSet::new();
    for (fi, ((_, surface, f), out)) in faces.iter().zip(cuts).enumerate() {
        let disp = surface
            .displacement
            .as_deref()
            .expect("displaced faces have a height map");
        for c in out {
            for p in c.pts {
                let k = key(p);
                if pinned.contains(&k) || !seen.insert((k, fi)) {
                    continue;
                }
                let sink = disp.sink(f.uv(p), 0.5 * edge * f.density);
                let e = normal.entry(k).or_insert((Vec3::ZERO, 0.0, 0));
                e.0 += f.n;
                e.1 += sink;
                e.2 += 1;
            }
        }
    }
    let moved = |p: Vec3| -> Vec3 {
        let Some(&(sum, sink, count)) = normal.get(&key(p)) else {
            return p;
        };
        // Faces are at most a few thousand around one point, exact in f32.
        let n = f32::from(u16::try_from(count).expect("at most 50000 faces meet at a vertex"));
        // How far along the averaged normal each face's plane moves per metre.
        let along = sum.length() / n;
        if along < 0.25 {
            return p;
        }
        p - sum.normalize() * (sink / n * detail / along.max(0.5))
    };
    for ((_, surface, f), out) in faces.iter().zip(cuts) {
        for c in out {
            let base = u32::try_from(mesh.vertices.len())
                .expect("budgets keep meshes under 2^32 vertices");
            for p in c.pts {
                mesh.vertices.push(Vertex {
                    pos: moved(p).to_array(),
                    normal: f.n.to_array(),
                    color: surface.tint,
                    uv: f.uv(p),
                    tangent: (f.u / f.density).to_array(),
                    bitangent: (f.v / f.density).to_array(),
                    layer: surface.layer,
                    flags: surface.flags,
                });
            }
            mesh.indices.extend([base, base + 1, base + 2]);
        }
    }
}

fn too_big(part: &str, what: &'static str, limit: usize) -> ModelError {
    ModelError::TooBig {
        part: part.to_string(),
        what,
        limit,
    }
}

impl Builder<'_> {
    /// The polygons of `part` in model space, building referenced parts first.
    fn part(&mut self, part: &Part) -> Result<Vec<Poly>, ModelError> {
        if let Some(p) = self.built.get(&part.name) {
            return Ok(p.clone());
        }
        if self.visiting.contains(&part.name) {
            return Err(ModelError::Cycle(part.name.clone()));
        }
        self.visiting.push(part.name.clone());
        let local = match &part.shape {
            Shape::Mirror { part: name, axis } => {
                let i = match axis {
                    Axis::X => 0,
                    Axis::Y => 1,
                    Axis::Z => 2,
                };
                let mut out = self.source(name)?;
                for poly in &mut out {
                    for p in &mut poly.pts {
                        p[i] = -p[i];
                    }
                    mirror(poly);
                }
                out
            }
            Shape::Array {
                part: name,
                count,
                step,
            } => {
                let one = self.source(name)?;
                let total = one
                    .len()
                    .saturating_mul(usize::try_from(*count).unwrap_or(usize::MAX));
                if total > MAX_POLYGONS {
                    return Err(too_big(&part.name, "polygons", MAX_POLYGONS));
                }
                let step = Vec3::from_array(*step);
                let mut out = Vec::with_capacity(total);
                for k in 0..*count {
                    // Counts are at most 256, exact in f32.
                    let offset = step * k as f32;
                    out.extend(one.iter().cloned().map(|mut poly| {
                        for p in &mut poly.pts {
                            *p += offset;
                        }
                        poly
                    }));
                }
                out
            }
            shape => {
                let faces = primitive(shape, self.sides);
                let produced: BTreeSet<&str> = faces.iter().map(|f| f.name).collect();
                for key in part.material.keys() {
                    let used = key == "*"
                        || produced
                            .iter()
                            .any(|f| face_keys(f).contains(&key.as_str()));
                    if !used {
                        return Err(ModelError::UnusedKey {
                            part: part.name.clone(),
                            key: key.clone(),
                            produced: produced.iter().copied().collect::<Vec<_>>().join(", "),
                        });
                    }
                }
                let mut out = Vec::new();
                for f in faces {
                    out.push(Poly {
                        part: part.name.clone(),
                        material: resolve(part, f.name)?,
                        pts: f.pts,
                        column: f.column.map(|k| Column { k, flipped: false }),
                    });
                }
                out
            }
        };
        let placed = transform(local, &part.at);
        self.visiting.pop();
        self.built.insert(part.name.clone(), placed.clone());
        Ok(placed)
    }

    fn source(&mut self, name: &str) -> Result<Vec<Poly>, ModelError> {
        let p = *self
            .parts
            .get(name)
            .ok_or_else(|| ModelError::UnknownPart(name.to_string()))?;
        self.part(p)
    }
}

fn resolve(part: &Part, face: &str) -> Result<String, ModelError> {
    face_keys(face)
        .into_iter()
        .find_map(|k| part.material.get(k).cloned())
        .ok_or_else(|| ModelError::NoMaterial {
            part: part.name.clone(),
            face: face.to_string(),
        })
}

/// Reverses a polygon after its points were mirrored, keeping it outward.
fn mirror(poly: &mut Poly) {
    poly.pts.reverse();
    if let Some(c) = &mut poly.column {
        c.flipped = !c.flipped;
    }
}

/// Scale, then rotate (yaw, pitch, roll), then translate.
fn transform(mut polys: Vec<Poly>, at: &Transform) -> Vec<Poly> {
    let scale = Vec3::from_array(at.scale);
    let [yaw, pitch, roll] = at.rot.map(f32::to_radians);
    let rot = Quat::from_euler(EulerRot::YXZ, yaw, pitch, -roll);
    let pos = Vec3::from_array(at.pos);
    let mirrored = scale.x * scale.y * scale.z < 0.0;
    for poly in &mut polys {
        for p in &mut poly.pts {
            *p = rot * (*p * scale) + pos;
        }
        if mirrored {
            mirror(poly);
        }
    }
    polys
}

/// One face of a primitive, in part space.
struct Face {
    name: &'static str,
    pts: Vec<Vec3>,
    /// Column index around the axis, for the sides of round shapes.
    column: Option<u32>,
}

fn face(name: &'static str, pts: Vec<Vec3>) -> Face {
    Face {
        name,
        pts,
        column: None,
    }
}

fn scaled(n: u32, sides: f32, min: u32) -> u32 {
    // Side counts are at most 64, exact in f32.
    (libm::ceilf(n as f32 * sides) as u32).max(min)
}

/// The faces of a primitive in part space.
fn primitive(shape: &Shape, sides: f32) -> Vec<Face> {
    match *shape {
        Shape::Box { size } => box_faces(Vec3::from_array(size)),
        Shape::Cylinder {
            radius,
            height,
            sides: n,
        } => revolve(
            &[[radius, 0.0], [radius, height]],
            scaled(n, sides, 3),
            Revolve::Solid,
        ),
        Shape::Cone {
            radius,
            height,
            sides: n,
        } => revolve(
            &[[radius, 0.0], [0.0, height]],
            scaled(n, sides, 3),
            Revolve::Solid,
        ),
        Shape::Lathe {
            ref profile,
            sides: n,
        } => revolve(profile, scaled(n, sides, 3), Revolve::Lathe),
        Shape::Sphere {
            radius,
            sides: n,
            rings,
        } => {
            let rings = scaled(rings, sides, 2);
            let profile: Vec<[f32; 2]> = (0..=rings)
                .map(|k| {
                    // Exact zeros at the poles, so they collapse to points.
                    if k == 0 {
                        return [0.0, -radius];
                    }
                    if k == rings {
                        return [0.0, radius];
                    }
                    let phi = PI * (1.0 - k as f32 / rings as f32);
                    [radius * libm::sinf(phi), radius * libm::cosf(phi)]
                })
                .collect();
            revolve(&profile, scaled(n, sides, 3), Revolve::Sphere)
        }
        Shape::Card {
            size: [width, height],
        } => vec![face(
            "front",
            vec![
                Vec3::new(-width / 2.0, 0.0, 0.0),
                Vec3::new(width / 2.0, 0.0, 0.0),
                Vec3::new(width / 2.0, height, 0.0),
                Vec3::new(-width / 2.0, height, 0.0),
            ],
        )],
        Shape::Extrude { ref outline, depth } => extrude_faces(outline, depth),
        Shape::Wedge { size } => wedge_faces(Vec3::from_array(size)),
        // Rocks are low-poly already; every level shows the same rock.
        Shape::Rock { seed, size, detail } => rock_faces(seed, size, detail),
        Shape::Mirror { .. } | Shape::Array { .. } => Vec::new(),
    }
}

fn box_faces(size: Vec3) -> Vec<Face> {
    let h = size / 2.0;
    // (face, normal, two in-face axes); corners are n + s*u + t*v, counter-clockwise.
    let faces = [
        ("+x", Vec3::X, Vec3::NEG_Z, Vec3::Y),
        ("-x", Vec3::NEG_X, Vec3::Z, Vec3::Y),
        ("+y", Vec3::Y, Vec3::X, Vec3::NEG_Z),
        ("-y", Vec3::NEG_Y, Vec3::X, Vec3::Z),
        ("+z", Vec3::Z, Vec3::X, Vec3::Y),
        ("-z", Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
    ];
    faces
        .into_iter()
        .map(|(name, n, u, v)| {
            let pts = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(s, t)| (n + u * s + v * t) * h)
                .to_vec();
            face(name, pts)
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Revolve {
    /// Cylinders and cones: sides are `side`, ends are capped.
    Solid,
    /// Lathes: segments facing up are `top`, facing down `bottom`; ends are capped.
    Lathe,
    /// Spheres: everything is `side`.
    Sphere,
}

/// A profile of `(radius, height)` points, bottom to top, revolved about +Y.
fn revolve(profile: &[[f32; 2]], n: u32, kind: Revolve) -> Vec<Face> {
    let at = |r: f32, y: f32, i: u32| {
        let t = TAU * (i % n) as f32 / n as f32;
        Vec3::new(r * libm::sinf(t), y, r * libm::cosf(t))
    };
    let mut faces = Vec::new();
    for j in 0..profile.len().saturating_sub(1) {
        let ([r0, y0], [r1, y1]) = (profile[j], profile[j + 1]);
        for i in 0..n {
            let mut pts: Vec<Vec3> = Vec::with_capacity(4);
            for (r, y, k) in [(r0, y0, i), (r0, y0, i + 1), (r1, y1, i + 1), (r1, y1, i)] {
                // A zero radius collapses two corners into one point.
                if r == 0.0 && pts.iter().any(|q| q.x == 0.0 && q.z == 0.0 && q.y == y) {
                    continue;
                }
                pts.push(at(r, y, k));
            }
            if pts.len() < 3 {
                continue;
            }
            let n = newell(&pts);
            let name = match kind {
                Revolve::Lathe if n.y > n.length() * FRAC_1_SQRT_2 => "top",
                Revolve::Lathe if n.y < -n.length() * FRAC_1_SQRT_2 => "bottom",
                _ => "side",
            };
            faces.push(Face {
                name,
                pts,
                column: Some(i),
            });
        }
    }
    if kind != Revolve::Sphere {
        let ([rb, yb], [rt, yt]) = (profile[0], profile[profile.len() - 1]);
        if rb > 0.0 {
            faces.push(face(
                "bottom",
                (0..n).rev().map(|i| at(rb, yb, i)).collect(),
            ));
        }
        if rt > 0.0 {
            faces.push(face("top", (0..n).map(|i| at(rt, yt, i)).collect()));
        }
    }
    faces
}

fn extrude_faces(outline: &[[f32; 2]], depth: f32) -> Vec<Face> {
    let mut pts: Vec<[f32; 2]> = outline.to_vec();
    if signed_area(&pts) < 0.0 {
        pts.reverse();
    }
    let z = depth / 2.0;
    let at = |p: [f32; 2], z: f32| Vec3::new(p[0], p[1], z);
    let mut faces = vec![
        face("front", pts.iter().map(|&p| at(p, z)).collect()),
        face("back", pts.iter().rev().map(|&p| at(p, -z)).collect()),
    ];
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        faces.push(face("edge", vec![at(a, z), at(a, -z), at(b, -z), at(b, z)]));
    }
    faces
}

/// The signed area of a 2D polygon: positive when counter-clockwise.
pub fn signed_area(pts: &[[f32; 2]]) -> f32 {
    (0..pts.len())
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f32>()
        / 2.0
}

fn wedge_faces(size: Vec3) -> Vec<Face> {
    let h = size / 2.0;
    let p = |x: f32, y: f32, z: f32| Vec3::new(x * h.x, y * h.y, z * h.z);
    let (bl_back, br_back) = (p(-1.0, -1.0, -1.0), p(1.0, -1.0, -1.0));
    let (bl_front, br_front) = (p(-1.0, -1.0, 1.0), p(1.0, -1.0, 1.0));
    let (tl_back, tr_back) = (p(-1.0, 1.0, -1.0), p(1.0, 1.0, -1.0));
    vec![
        face("bottom", vec![bl_back, br_back, br_front, bl_front]),
        face("back", vec![br_back, bl_back, tl_back, tr_back]),
        face("slope", vec![bl_front, br_front, tr_back, tl_back]),
        face("sides", vec![bl_back, bl_front, tl_back]),
        face("sides", vec![br_back, tr_back, br_front]),
    ]
}

/// A sphere of jittered radius, as triangles (jittered quads wouldn't be flat).
fn rock_faces(seed: u64, size: f32, detail: u32) -> Vec<Face> {
    let n = 5 + 2 * detail;
    let rings = 3 + detail;
    let mut rng = Rng::new(seed);
    let r = size / 2.0;
    let mut grid: Vec<Vec<Vec3>> = Vec::new();
    for k in 0..=rings {
        let ring = if k == 0 || k == rings {
            let y = if k == 0 { 1.0 } else { -1.0 };
            // f64 draws, narrowed: jitter needs no precision.
            vec![Vec3::new(0.0, y * 0.75, 0.0) * r * rng.range_f64(0.75, 1.15) as f32]
        } else {
            let phi = PI * k as f32 / rings as f32;
            (0..n)
                .map(|i| {
                    let t = TAU * i as f32 / n as f32;
                    let dir = Vec3::new(
                        libm::sinf(phi) * libm::sinf(t),
                        libm::cosf(phi) * 0.75,
                        libm::sinf(phi) * libm::cosf(t),
                    );
                    dir * r * rng.range_f64(0.75, 1.15) as f32
                })
                .collect()
        };
        grid.push(ring);
    }
    let get = |k: u32, i: u32| {
        let ring = &grid[usize::try_from(k).expect("small")];
        let len = u32::try_from(ring.len()).expect("small ring");
        ring[usize::try_from(i % len).expect("small")]
    };
    let mut faces = Vec::new();
    for k in 0..rings {
        for i in 0..n {
            let (a, b) = (get(k, i), get(k, i + 1));
            let (c, d) = (get(k + 1, i + 1), get(k + 1, i));
            for tri in [[a, b, c], [a, c, d]] {
                // At the poles one triangle of each pair collapses to a line.
                if tri[0] == tri[1] || tri[1] == tri[2] || tri[2] == tri[0] {
                    continue;
                }
                let mut pts = tri.to_vec();
                if newell(&pts).dot(a + b + c) < 0.0 {
                    pts.reverse();
                }
                faces.push(face("side", pts));
            }
        }
    }
    faces
}

/// The polygon's normal times twice its area (Newell's method).
fn newell(pts: &[Vec3]) -> Vec3 {
    let mut n = Vec3::ZERO;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        n += Vec3::new(
            (a.y - b.y) * (a.z + b.z),
            (a.z - b.z) * (a.x + b.x),
            (a.x - b.x) * (a.y + b.y),
        );
    }
    n
}

/// A polygon ready to emit: its outline, plane, texture projection and
/// triangulation.
struct Frame {
    pts: Vec<Vec3>,
    n: Vec3,
    /// In-plane axes: texel coordinates are `((p.u + shift) d, p.v d)`.
    u: Vec3,
    v: Vec3,
    shift: f32,
    density: f32,
    area: f32,
    tris: Vec<[usize; 3]>,
}

impl Frame {
    /// Texel coordinates of a point in the polygon's plane.
    fn uv(&self, p: Vec3) -> [f32; 2] {
        [
            (p.dot(self.u) + self.shift) * self.density,
            p.dot(self.v) * self.density,
        ]
    }
}

/// The frame of a polygon, or of its back-facing copy with `back`; `None`
/// for a polygon with no area.
fn frame(poly: &Poly, surface: &Surface, back: bool) -> Result<Option<Frame>, ModelError> {
    let pts: Vec<Vec3> = if back {
        poly.pts.iter().rev().copied().collect()
    } else {
        poly.pts.clone()
    };
    let area2 = newell(&pts);
    let n = area2.normalize_or_zero();
    if n == Vec3::ZERO {
        return Ok(None);
    }
    // Two orthonormal axes in the polygon's plane, v pointing down the face.
    let horizontal = n.y.abs() > FRAC_1_SQRT_2;
    let u = if horizontal {
        (Vec3::X - n * n.x).normalize()
    } else {
        Vec3::Y.cross(n).normalize()
    };
    let v = u.cross(n).normalize();
    // Round sides: column k spans [k w, (k + 1) w] around the axis, so the
    // texture wraps on without a seam between columns.
    let shift = match poly.column {
        Some(col) if !horizontal => {
            let (lo, hi) = pts
                .iter()
                .map(|p| p.dot(u))
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), x| {
                    (l.min(x), h.max(x))
                });
            let w = hi - lo;
            // k is at most 64, exact in f32.
            let center = (col.k as f32 + 0.5) * w;
            let forward = col.flipped == back;
            (if forward { center } else { -center }) - (lo + hi) / 2.0
        }
        _ => 0.0,
    };
    let tris = triangulate(&pts, n);
    let filled: f32 = tris
        .iter()
        .map(|&[a, b, c]| (pts[b] - pts[a]).cross(pts[c] - pts[a]).length() / 2.0)
        .sum();
    let area = area2.length() / 2.0;
    if (filled - area).abs() > area * 0.01 {
        return Err(ModelError::BadPolygon(poly.part.clone()));
    }
    Ok(Some(Frame {
        pts,
        n,
        u,
        v,
        shift,
        density: surface.density,
        area,
        tris,
    }))
}

/// Appends a polygon as flat triangles, or its back-facing copy with `back`.
fn emit(mesh: &mut MeshData, poly: &Poly, surface: &Surface, back: bool) -> Result<(), ModelError> {
    let Some(f) = frame(poly, surface, back)? else {
        return Ok(());
    };
    // Exact for an isometric projection: one texel along u or v is 1/d metres.
    let (t, bt) = (f.u / f.density, f.v / f.density);
    for &[a, b, c] in &f.tris {
        let base =
            u32::try_from(mesh.vertices.len()).expect("budgets keep meshes under 2^32 vertices");
        for i in [a, b, c] {
            mesh.vertices.push(Vertex {
                pos: f.pts[i].to_array(),
                normal: f.n.to_array(),
                color: surface.tint,
                uv: f.uv(f.pts[i]),
                tangent: t.to_array(),
                bitangent: bt.to_array(),
                layer: surface.layer,
                flags: surface.flags,
            });
        }
        mesh.indices.extend([base, base + 1, base + 2]);
    }
    Ok(())
}

/// Ear clipping of a planar polygon whose vertices wind counter-clockwise
/// about `n`. Repeated and collinear points are dropped first. A polygon that
/// crosses or touches itself comes back partly filled, which the caller
/// detects by comparing areas.
fn triangulate(pts: &[Vec3], n: Vec3) -> Vec<[usize; 3]> {
    let u = n.any_orthonormal_vector();
    let v = n.cross(u);
    let flat: Vec<[f32; 2]> = pts.iter().map(|p| [p.dot(u), p.dot(v)]).collect();
    let size = pts
        .iter()
        .map(|p| p.distance(pts[0]))
        .fold(0.0f32, f32::max)
        .max(f32::MIN_POSITIVE);
    let eps = size * size * 1e-9;
    let cross = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let same = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() <= size * 1e-6;
    // Drop repeated points, then points on a straight line between their neighbours.
    let mut idx: Vec<usize> = Vec::with_capacity(pts.len());
    for i in 0..pts.len() {
        if idx.last().is_none_or(|&j| !same(flat[j], flat[i])) {
            idx.push(i);
        }
    }
    while idx.len() > 1 && same(flat[idx[0]], flat[idx[idx.len() - 1]]) {
        idx.pop();
    }
    let mut changed = true;
    while changed && idx.len() > 3 {
        changed = false;
        for i in 0..idx.len() {
            let m = idx.len();
            let (a, b, c) = (
                flat[idx[(i + m - 1) % m]],
                flat[idx[i]],
                flat[idx[(i + 1) % m]],
            );
            if cross(a, b, c).abs() <= eps {
                idx.remove(i);
                changed = true;
                break;
            }
        }
    }
    let mut out = Vec::new();
    while idx.len() > 3 {
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (flat[ia], flat[ib], flat[ic]);
            if cross(a, b, c) <= eps {
                continue;
            }
            let blocked = idx.iter().any(|&j| {
                let p = flat[j];
                // Points at the ear's own corners don't block it.
                !same(p, a)
                    && !same(p, b)
                    && !same(p, c)
                    && cross(a, b, p) >= -eps
                    && cross(b, c, p) >= -eps
                    && cross(c, a, p) >= -eps
            });
            if !blocked {
                out.push([ia, ib, ic]);
                idx.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            return out;
        }
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::format::Model;
    use crate::mesh::NO_TEXTURE;

    fn surfaces() -> BTreeMap<String, Surface> {
        let mut out: BTreeMap<String, Surface> = ["iron", "wood", "pitch"]
            .into_iter()
            .enumerate()
            .map(|(i, n)| {
                (
                    n.to_string(),
                    Surface::textured(u32::try_from(i).expect("small"), 16.0),
                )
            })
            .collect();
        let mut cloth = Surface::textured(3, 16.0);
        cloth.double_sided = true;
        out.insert("cloth".into(), cloth);
        out
    }

    fn parse(text: &str) -> Model {
        ron::from_str(text).unwrap_or_else(|e| panic!("{e}"))
    }

    fn one(shape: &str, at: &str) -> MeshData {
        let model = parse(&format!(
            "(parts: [(name: \"a\", shape: {shape}, material: {{ \"*\": \"iron\" }}, at: {at})])"
        ));
        let lods = build_model(&model, &surfaces()).unwrap_or_else(|e| panic!("{shape}: {e}"));
        lods[0].mesh.clone().expect("level 0 draws")
    }

    fn tris(mesh: &MeshData) -> impl Iterator<Item = [Vertex; 3]> + '_ {
        mesh.indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| t.map(|i| mesh.vertices[i as usize]))
    }

    /// Every triangle's normal agrees with its winding, and points away from `inside`.
    fn check_outward(mesh: &MeshData, inside: Vec3) {
        for [a, b, c] in tris(mesh) {
            let (pa, pb, pc) = (
                Vec3::from_array(a.pos),
                Vec3::from_array(b.pos),
                Vec3::from_array(c.pos),
            );
            let n = (pb - pa).cross(pc - pa);
            assert!(
                n.dot(Vec3::from_array(a.normal)) > 0.0,
                "winding disagrees with the normal"
            );
            assert!(
                n.dot((pa + pb + pc) / 3.0 - inside) > -1e-6,
                "triangle faces inward"
            );
        }
    }

    /// Every edge is shared by exactly two triangles in opposite directions.
    fn check_closed(mesh: &MeshData) {
        let key = |p: [f32; 3]| p.map(|c| (c * 1e4).round() as i64);
        let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
        for [a, b, c] in tris(mesh) {
            for (p, q) in [(a.pos, b.pos), (b.pos, c.pos), (c.pos, a.pos)] {
                *edges.entry((key(p), key(q))).or_default() += 1;
            }
        }
        for (&(p, q), &count) in &edges {
            let back = edges.get(&(q, p)).copied().unwrap_or(0);
            assert_eq!(count, back, "edge {p:?} -> {q:?} isn't matched");
        }
    }

    #[test]
    fn primitives_are_closed_and_face_outward() {
        let cases = [
            ("Box(size: (1.0, 2.0, 0.5))", Vec3::ZERO),
            (
                "Cylinder(radius: 0.3, height: 1.0, sides: 7)",
                Vec3::new(0.0, 0.3, 0.0),
            ),
            (
                "Cone(radius: 0.3, height: 1.0, sides: 5)",
                Vec3::new(0.0, 0.3, 0.0),
            ),
            ("Sphere(radius: 0.5, sides: 8, rings: 5)", Vec3::ZERO),
            ("Sphere(radius: 3.0, sides: 8, rings: 5)", Vec3::ZERO),
            ("Wedge(size: (1.0, 1.0, 2.0))", Vec3::new(0.0, -0.2, -0.2)),
            ("Rock(seed: 3, size: 1.0, detail: 1)", Vec3::ZERO),
            (
                "Lathe(profile: [(0.0, 0.0), (0.4, 0.0), (0.4, 0.2), (0.2, 0.3), (0.2, 0.5), (0.0, 0.5)], sides: 6)",
                Vec3::new(0.0, 0.1, 0.0),
            ),
        ];
        for (shape, inside) in cases {
            let mesh = one(shape, "()");
            check_outward(&mesh, inside);
            check_closed(&mesh);
        }
    }

    #[test]
    fn sphere_poles_collapse_at_any_size() {
        let count = |r: f32| {
            one(&format!("Sphere(radius: {r:?}, sides: 8, rings: 6)"), "()")
                .indices
                .len()
                / 3
        };
        // 8 triangles at each pole, 8 quads in each of the 4 middle bands.
        assert_eq!(count(0.5), 8 * 2 + 8 * 4 * 2);
        assert_eq!(count(5.0), count(0.5));
    }

    #[test]
    fn texels_keep_their_size_on_every_face() {
        let shapes = [
            "Box(size: (1.0, 1.0, 1.0))",
            "Cylinder(radius: 0.3, height: 1.0, sides: 8)",
            "Cone(radius: 0.5, height: 1.0, sides: 8)",
            "Sphere(radius: 0.5, sides: 8, rings: 6)",
            "Lathe(profile: [(0.0, 0.0), (0.03, 0.0), (0.06, 0.07), (0.055, 0.08), (0.0, 0.06)], sides: 8)",
            "Wedge(size: (1.0, 0.5, 2.0))",
            "Rock(seed: 9, size: 1.0, detail: 2)",
        ];
        let transforms = [
            "()",
            "(rot: (45.0, 0.0, 44.0))",
            "(scale: (2.0, 2.0, 2.0))",
            "(scale: (1.0, 3.0, 1.0))",
            "(scale: (-1.0, 1.0, 1.0), rot: (10.0, 20.0, 30.0))",
        ];
        for shape in shapes {
            for at in transforms {
                for [a, b, c] in tris(&one(shape, at)) {
                    let (t, bt) = (Vec3::from_array(a.tangent), Vec3::from_array(a.bitangent));
                    let what = format!("{shape} at {at}");
                    assert!(
                        (t.length() * 16.0 - 1.0).abs() < 1e-4,
                        "{what}: |T| d = {}",
                        t.length() * 16.0
                    );
                    assert!(
                        (bt.length() * 16.0 - 1.0).abs() < 1e-4,
                        "{what}: |B| d = {}",
                        bt.length() * 16.0
                    );
                    assert!(
                        t.dot(bt).abs() < 1e-6,
                        "{what}: T and B aren't perpendicular"
                    );
                    // Moving along T and B by the uv difference reaches the other corners.
                    for o in [b, c] {
                        let du = o.uv[0] - a.uv[0];
                        let dv = o.uv[1] - a.uv[1];
                        let predicted = Vec3::from_array(a.pos) + t * du + bt * dv;
                        assert!(predicted.distance(Vec3::from_array(o.pos)) < 1e-3, "{what}");
                    }
                }
            }
        }
    }

    #[test]
    fn round_sides_wrap_the_texture_without_seams() {
        for at in [
            "()",
            "(scale: (-1.0, 1.0, 1.0))",
            "(rot: (0.0, 0.0, 0.0), scale: (2.0, 2.0, 2.0))",
        ] {
            let mesh = one("Cylinder(radius: 0.5, height: 1.0, sides: 8)", at);
            // Where two side columns share a corner, they agree on u (except at the closing seam).
            let sides: Vec<Vertex> = mesh
                .vertices
                .iter()
                .copied()
                .filter(|v| v.normal[1].abs() < 0.5)
                .collect();
            let mut matched = 0;
            for v in &sides {
                for w in &sides {
                    if v.normal != w.normal
                        && Vec3::from_array(v.pos).distance(Vec3::from_array(w.pos)) < 1e-5
                    {
                        let du = (v.uv[0] - w.uv[0]).abs();
                        let circumference = 16.0 * 8.0 * (v.uv[0] - v.uv[0]).abs().max(1.0);
                        let _ = circumference;
                        let seam = du > 1.0;
                        if !seam {
                            assert!(du < 1e-3, "{at}: u jumps by {du} between columns");
                            matched += 1;
                        }
                    }
                }
            }
            assert!(matched > 20, "{at}: only {matched} shared corners matched");
        }
    }

    #[test]
    fn faces_get_their_own_materials() {
        let model = parse(
            r#"(parts: [(name: "c", shape: Cylinder(radius: 0.5, height: 1.0, sides: 6),
                material: { "side": "wood", "top": "pitch", "*": "iron" })])"#,
        );
        let mesh = build_model(&model, &surfaces()).expect("builds")[0]
            .mesh
            .clone()
            .expect("drawn");
        let layer_at = |pred: &dyn Fn(Vec3) -> bool| {
            mesh.vertices
                .iter()
                .filter(|v| pred(Vec3::from_array(v.normal)))
                .map(|v| v.layer)
                .collect::<BTreeSet<_>>()
        };
        assert_eq!(layer_at(&|n| n.y > 0.9), [2].into());
        assert_eq!(layer_at(&|n| n.y < -0.9), [0].into());
        assert_eq!(layer_at(&|n| n.y.abs() < 0.1), [1].into());
        assert!(mesh.vertices.iter().all(|v| v.layer != NO_TEXTURE));
    }

    #[test]
    fn lathe_segments_facing_up_are_top() {
        // A cup whose rim slopes down into a pitch-filled middle.
        let model = parse(
            r#"(parts: [(name: "cup", shape: Lathe(profile: [(0.0, 0.0), (0.03, 0.0), (0.06, 0.07), (0.055, 0.08), (0.0, 0.06)], sides: 8),
                material: { "side": "iron", "top": "pitch", "bottom": "wood" })])"#,
        );
        let mesh = build_model(&model, &surfaces()).expect("builds")[0]
            .mesh
            .clone()
            .expect("drawn");
        let pitch: Vec<&Vertex> = mesh.vertices.iter().filter(|v| v.layer == 2).collect();
        assert!(!pitch.is_empty() && pitch.iter().all(|v| v.normal[1] > 0.7));
        assert!(
            mesh.vertices
                .iter()
                .any(|v| v.layer == 1 && v.normal[1] < -0.7)
        );
    }

    #[test]
    fn keys_for_faces_a_shape_lacks_are_errors() {
        let model = parse(
            r#"(parts: [(name: "c", shape: Lathe(profile: [(0.0, 0.0), (0.1, 0.0), (0.1, 0.5), (0.0, 0.5)], sides: 6),
                material: { "*": "iron", "top": "pitch" }),
                (name: "d", shape: Cone(radius: 0.1, height: 0.5, sides: 6), material: { "*": "iron" })])"#,
        );
        build_model(&model, &surfaces()).expect("the flat top is a top");
        let model = parse(
            r#"(parts: [(name: "s", shape: Sphere(radius: 0.5, sides: 6, rings: 4), material: { "top": "iron", "*": "wood" })])"#,
        );
        let err = build_model(&model, &surfaces()).expect_err("spheres have no top");
        assert!(err.to_string().contains("no face matches \"top\""), "{err}");
    }

    #[test]
    fn concave_extrusions_triangulate_to_their_area() {
        let area = |outline: &str| {
            let mesh = one(&format!("Extrude(outline: {outline}, depth: 0.02)"), "()");
            tris(&mesh)
                .filter(|[a, ..]| a.normal[2] > 0.9)
                .map(|[a, b, c]| {
                    let (a, b, c) = (
                        Vec3::from_array(a.pos),
                        Vec3::from_array(b.pos),
                        Vec3::from_array(c.pos),
                    );
                    (b - a).cross(c - a).length() / 2.0
                })
                .sum::<f32>()
        };
        let l = "[(0.0, 0.0), (0.18, 0.0), (0.18, 0.03), (0.03, 0.03), (0.03, 0.10), (0.0, 0.10)]";
        assert!((area(l) - (0.18 * 0.03 + 0.03 * 0.07)).abs() < 1e-6);
        // Repeated and collinear points don't lose any of the face.
        let messy = "[(0.0, 0.0), (0.5, 0.0), (1.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]";
        assert!((area(messy) - 1.0).abs() < 1e-5, "{}", area(messy));
        let comb = "[(0.0, 0.0), (5.0, 0.0), (5.0, 3.0), (4.0, 3.0), (4.0, 1.0), (3.0, 1.0), (3.0, 3.0), (2.0, 3.0), (2.0, 1.0), (1.0, 1.0), (1.0, 3.0), (0.0, 3.0)]";
        // A 5 x 3 block with two 1 x 2 notches.
        assert!((area(comb) - 11.0).abs() < 1e-4, "{}", area(comb));
    }

    #[test]
    fn self_crossing_outlines_are_errors() {
        let model = parse(
            r#"(parts: [(name: "bow", shape: Extrude(outline: [(0.0, 0.0), (3.0, 3.0), (3.0, 0.0), (0.0, 1.0)], depth: 0.1), material: { "*": "iron" })])"#,
        );
        let err = build_model(&model, &surfaces()).expect_err("crosses itself");
        assert_eq!(err, ModelError::BadPolygon("bow".into()));
    }

    #[test]
    fn operations_mirror_and_repeat_parts() {
        for axis in ["X", "Y", "Z"] {
            let model = parse(&format!(
                r#"(parts: [
                    (name: "peg", shape: Box(size: (0.1, 0.1, 0.1)), material: {{ "*": "wood" }}, at: (pos: (0.5, 0.5, 0.5)), hidden: true),
                    (name: "row", shape: Array(part: "peg", count: 3, step: (0.0, 0.2, 0.0))),
                    (name: "other", shape: Mirror(part: "row", axis: {axis})),
                ])"#
            ));
            let mesh = build_model(&model, &surfaces()).expect("builds")[0]
                .mesh
                .clone()
                .expect("drawn");
            assert_eq!(mesh.indices.len(), 2 * 3 * 12 * 3);
            check_closed(&mesh);
            // Each box faces away from its own centre.
            for chunk in mesh.indices.as_chunks::<36>().0 {
                let part = MeshData {
                    vertices: mesh.vertices.clone(),
                    indices: chunk.to_vec(),
                };
                let centre = tris(&part)
                    .flat_map(|t| t.map(|v| Vec3::from_array(v.pos)))
                    .sum::<Vec3>()
                    / 36.0;
                check_outward(&part, centre);
            }
        }
    }

    #[test]
    fn double_sided_materials_add_back_faces() {
        let single = one("Box(size: (1.0, 0.01, 1.0))", "()");
        let model = parse(
            r#"(parts: [(name: "a", shape: Box(size: (1.0, 0.01, 1.0)), material: { "*": "cloth" })])"#,
        );
        let double = build_model(&model, &surfaces()).expect("builds")[0]
            .mesh
            .clone()
            .expect("drawn");
        assert_eq!(double.indices.len(), 2 * single.indices.len());
    }

    #[test]
    fn foliage_card_has_four_two_sided_triangles_and_exact_texel_axes() {
        let model = parse(
            r#"(parts: [(name: "leaf", shape: Card(size: (2.0, 3.0)), material: {"*": "cloth"})])"#,
        );
        let mesh = build_model(&model, &surfaces()).unwrap()[0]
            .mesh
            .clone()
            .unwrap();
        assert_eq!(mesh.indices.len(), 12);
        assert!(
            mesh.vertices
                .iter()
                .all(|v| v.pos[2] == 0.0 && v.pos[1] >= 0.0 && v.pos[1] <= 3.0)
        );
        for n in [-1.0, 1.0] {
            assert_eq!(
                mesh.vertices
                    .iter()
                    .filter(|v| v.normal == [0.0, 0.0, n])
                    .count(),
                6
            );
        }
        for a in &mesh.vertices {
            let rebuilt =
                Vec3::from_array(a.tangent) * a.uv[0] + Vec3::from_array(a.bitangent) * a.uv[1];
            assert!((rebuilt - Vec3::from_array(a.pos)).length() < 1e-6);
        }
    }

    #[test]
    fn lods_reduce_sides_drop_parts_and_cull() {
        let model = parse(
            r#"(parts: [
                (name: "post", shape: Cylinder(radius: 0.1, height: 1.0, sides: 8), material: { "*": "wood" }),
                (name: "cap", shape: Box(size: (0.3, 0.05, 0.3)), material: { "*": "iron" }, at: (pos: (0.0, 1.0, 0.0))),
            ], lod: [(below_px: 40, sides: 0.5), (below_px: 10, sides: 0.25, drop: ["cap"]), (below_px: 2, cull: true)])"#,
        );
        let lods = build_model(&model, &surfaces()).expect("builds");
        let tris = |i: usize| lods[i].mesh.as_ref().map(|m| m.indices.len() / 3);
        // Cylinder: sides * 2 triangles + 2 caps of (sides - 2); box: 12.
        assert_eq!(tris(0), Some(8 * 2 + 2 * 6 + 12));
        assert_eq!(tris(1), Some(4 * 2 + 2 * 2 + 12));
        assert_eq!(tris(2), Some(3 * 2 + 2));
        assert_eq!(tris(3), None);
        assert_eq!(lods[2].below_px, 10.0);
    }

    #[test]
    fn rocks_are_seeded_and_the_same_at_every_level() {
        let rock = |seed| {
            parse(&format!(
                "(parts: [(name: \"r\", shape: Rock(seed: {seed}, size: 1.0, detail: 0), material: {{ \"*\": \"iron\" }})], lod: [(below_px: 10, sides: 0.5)])"
            ))
        };
        let a = build_model(&rock(1), &surfaces()).expect("builds");
        let b = build_model(&rock(1), &surfaces()).expect("builds");
        let c = build_model(&rock(2), &surfaces()).expect("builds");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a[0].mesh, a[1].mesh);
    }

    /// Blocks 8 texels across with 2-texel joints, 4 cm deep, at 64 texels a
    /// metre (12.5 cm blocks): the shape of the demo's dressed stone.
    fn stone() -> Surface {
        let height: Vec<u8> = (0..32 * 32)
            .map(|i| {
                let (x, y) = (i % 32, i / 32);
                if x % 8 < 2 || y % 8 < 2 {
                    40
                } else {
                    u8::try_from(230 + (x * 7 + y * 13) % 25).expect("under 255")
                }
            })
            .collect();
        Surface {
            displacement: Some(std::sync::Arc::new(crate::mesh::Displacement {
                size: 32,
                depth: 0.04,
                height: std::sync::Arc::from(height),
            })),
            ..Surface::textured(0, 64.0)
        }
    }

    fn with_stone() -> BTreeMap<String, Surface> {
        let mut out = surfaces();
        out.insert("stone".into(), stone());
        out
    }

    fn full(model: &str, surfaces: &BTreeMap<String, Surface>) -> MeshData {
        build_model(&parse(model), surfaces).expect("builds")[0]
            .mesh
            .clone()
            .expect("drawn")
    }

    /// Triangle edges whose reverse no other triangle has, by exact positions.
    fn open_edges(mesh: &MeshData) -> Vec<(Vec3, Vec3)> {
        let mut count: BTreeMap<(Key, Key), i32> = BTreeMap::new();
        let mut all = Vec::new();
        for tri in mesh.indices.as_chunks::<3>().0 {
            let p = tri.map(|i| Vec3::from_array(mesh.vertices[i as usize].pos));
            for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
                *count.entry((key(a), key(b))).or_default() += 1;
                all.push((a, b));
            }
        }
        all.into_iter()
            .filter(|&(a, b)| {
                count.get(&(key(b), key(a))).copied().unwrap_or(0) < count[&(key(a), key(b))]
            })
            .collect()
    }

    /// The base level is the model built with no displacement at all, while
    /// the displaced full level differs; an undisplaced model has none.
    #[test]
    fn base_level_is_the_undisplaced_shape() {
        let wall = r#"(parts: [(name: "wall", shape: Box(size: (1.2, 2.0, 0.4)), material: { "*": "stone" }, at: (pos: (0.3, 1.0, -2.0)))])"#;
        let base = build_base(&parse(wall), &with_stone())
            .expect("builds")
            .expect("a displaced model has a base level");
        let mut flat = with_stone();
        flat.insert(
            "stone".into(),
            Surface {
                displacement: None,
                ..stone()
            },
        );
        assert_eq!(base, full(wall, &flat));
        assert_ne!(base, full(wall, &with_stone()));
        assert_eq!(build_base(&parse(wall), &flat).expect("builds"), None);
        for (surfaces, expected) in [(&with_stone(), true), (&flat, false)] {
            let (levels, displaced) =
                build_model_with_displacement(&parse(wall), surfaces).expect("builds");
            assert_eq!(displaced, expected);
            assert_eq!(levels, build_model(&parse(wall), surfaces).expect("builds"));
        }
    }

    #[test]
    fn displaced_box_has_no_gaps_along_edges() {
        let wall = r#"(parts: [(name: "wall", shape: Box(size: (1.2, 2.0, 0.4)), material: { "*": "stone" }, at: (pos: (0.3, 1.0, -2.0)))])"#;
        let mesh = full(wall, &with_stone());
        assert!(mesh.indices.len() / 3 > 1000, "cut to about 20 cm");
        // Every edge's vertices are shared, exactly, by the triangle across it.
        assert_eq!(open_edges(&mesh), Vec::new());
        // The stones sink into the base box, never out of it, and its corner
        // lines aren't straight: vertices on them sink too.
        let (center, half) = (Vec3::new(0.3, 1.0, -2.0), Vec3::new(0.6, 1.0, 0.2));
        let (mut sunk, mut corners) = (0, 0);
        for v in &mesh.vertices {
            let d = (Vec3::from_array(v.pos) - center).abs();
            assert!(d.cmple(half + 1e-5).all(), "{d} pokes out of {half}");
            let gap = half - d;
            if gap.min_element() > 0.005 {
                sunk += 1;
            }
            // Near the vertical edges at the box's x and z extremes.
            if gap.x < 0.06 && gap.z < 0.06 && gap.x > 0.005 && gap.z > 0.005 {
                corners += 1;
            }
        }
        assert!(sunk > mesh.vertices.len() / 4, "{sunk} sunk");
        assert!(corners > 20, "{corners} corner vertices sunk");
    }

    #[test]
    fn displacement_seams_follow_rotated_and_mirrored_parts() {
        let model = r#"(parts: [
            (name: "a", shape: Box(size: (1.0, 0.6, 0.3)), material: { "*": "stone" }, at: (pos: (1.0, 0.0, 0.0), rot: (30.0, 10.0, 0.0))),
            (name: "b", shape: Mirror(part: "a", axis: X)),
            (name: "c", shape: Wedge(size: (0.8, 0.5, 0.6)), material: { "*": "stone" }, at: (pos: (0.0, 1.0, 0.0))),
        ])"#;
        let mesh = full(model, &with_stone());
        assert_eq!(open_edges(&mesh), Vec::new());
    }

    #[test]
    fn displaced_faces_meet_flat_ones_at_the_base_shape() {
        let slab = r#"(parts: [(name: "slab", shape: Box(size: (1.0, 0.5, 1.0)), material: { "+y": "iron", "*": "stone" })])"#;
        let mesh = full(slab, &with_stone());
        // The displaced sides end in T-junctions along the flat top's edges:
        // each open edge lies on that outline, unmoved.
        let open = open_edges(&mesh);
        assert!(!open.is_empty());
        for (a, b) in open {
            for p in [a, b] {
                assert_eq!(p.y, 0.25, "{a} {b}");
                assert!(p.x.abs() == 0.5 || p.z.abs() == 0.5, "{a} {b}");
            }
        }
    }

    #[test]
    fn touching_displaced_boxes_meet_without_a_slit() {
        // A wall (x 0..1) on a floor (top at y 0), and a lintel (x -1..0,
        // y 0.6..1) against the wall's side: the doorway and floor line.
        let model = r#"(parts: [
            (name: "wall", shape: Box(size: (1.0, 1.0, 0.4)), material: { "*": "stone" }, at: (pos: (0.5, 0.5, 0.0))),
            (name: "lintel", shape: Box(size: (1.0, 0.4, 0.4)), material: { "*": "stone" }, at: (pos: (-0.5, 0.8, 0.0))),
            (name: "floor", shape: Box(size: (3.0, 0.2, 2.0)), material: { "*": "stone" }, at: (pos: (0.0, -0.1, 0.0))),
        ])"#;
        for level in build_model(&parse(model), &with_stone()).expect("contact model builds") {
            let Some(mesh) = level.mesh else {
                continue;
            };
            assert_eq!(open_edges(&mesh), Vec::new());
            let (mut seam, mut foot, mut under) = (0, 0, 0);
            for v in &mesh.vertices {
                let [x, y, z] = v.pos;
                // The front and back faces where the lintel meets the wall: cut
                // vertices nearest the seam are 6 cm from it, less 4 cm sink.
                if v.normal[2].abs() > 0.5 && x.abs() < 0.02 && y > 0.6 && y < 1.0 {
                    assert_eq!(x, 0.0, "slit at the lintel: {:?}", v.pos);
                    seam += 1;
                }
                // The wall's sides at its foot.
                if v.normal[1] == 0.0
                    && (-0.02..1.02).contains(&x)
                    && y.abs() < 0.02
                    && z.abs() < 0.25
                {
                    assert_eq!(y, 0.0, "slit under the wall: {:?}", v.pos);
                    foot += 1;
                }
                // The floor's top under the wall.
                if v.normal[1] > 0.5 && (0.0..=1.0).contains(&x) && z.abs() <= 0.2 && y < 0.05 {
                    assert_eq!(y, 0.0, "the floor sinks under the wall: {:?}", v.pos);
                    under += 1;
                }
            }
            if mesh.indices.len() / 3 > 36 {
                assert!(seam > 0 && foot > 0 && under > 0, "{seam} {foot} {under}");
            }
        }
    }

    #[test]
    fn displaced_models_get_levels_ending_at_the_base_shape() {
        let rock = r#"(parts: [(name: "r", shape: Rock(seed: 3, size: 1.5, detail: 1), material: { "*": "stone" })])"#;
        let lods = build_model(&parse(rock), &with_stone()).expect("builds");
        assert_eq!(
            lods,
            build_model(&parse(rock), &with_stone()).expect("builds")
        );
        let below: Vec<f32> = lods.iter().map(|l| l.below_px).collect();
        assert_eq!(below, [f32::INFINITY, 80.0, 30.0]);
        let tris = |i: usize| lods[i].mesh.as_ref().expect("drawn").indices.len() / 3;
        assert!(
            tris(0) > tris(1) && tris(1) > tris(2),
            "{tris:?}",
            tris = [tris(0), tris(1), tris(2)]
        );
        for l in &lods {
            assert_eq!(open_edges(l.mesh.as_ref().expect("drawn")), Vec::new());
        }
        // The coarsest level is the rock without displacement.
        let plain =
            build_model(&parse(&rock.replace("stone", "iron")), &surfaces()).expect("builds");
        assert_eq!(plain.len(), 1, "flat models keep their levels");
        let pos = |m: &MeshData| m.vertices.iter().map(|v| v.pos).collect::<Vec<_>>();
        assert_eq!(
            pos(lods[2].mesh.as_ref().expect("drawn")),
            pos(plain[0].mesh.as_ref().expect("drawn"))
        );
        // Models that declare their own levels keep them, split where
        // displacement steps down; levels drawn under 30 px are flat even at
        // full sides (a column's level that only drops a part).
        let declared = r#"(parts: [
            (name: "r", shape: Rock(seed: 3, size: 1.5, detail: 1), material: { "*": "stone" }),
            (name: "x", shape: Box(size: (0.1, 0.1, 0.1)), material: { "*": "iron" }, at: (pos: (0.0, 2.0, 0.0))),
        ], lod: [(below_px: 20, sides: 0.5), (below_px: 8, drop: ["x"]), (below_px: 2, cull: true)])"#;
        let counts = |lods: &[LodMesh]| -> Vec<usize> {
            lods.iter()
                .map(|l| l.mesh.as_ref().map_or(0, |m| m.indices.len() / 3))
                .collect()
        };
        let lods = build_model(&parse(declared), &with_stone()).expect("builds");
        let below: Vec<f32> = lods.iter().map(|l| l.below_px).collect();
        assert_eq!(below, [f32::INFINITY, 80.0, 30.0, 20.0, 8.0, 2.0]);
        let tris = counts(&lods);
        // The same levels unsplit, without displacement.
        let flat = counts(
            &build_model(&parse(&declared.replace("stone", "iron")), &surfaces()).expect("builds"),
        );
        assert_eq!(flat.len(), 4);
        assert!(tris[0] > tris[1] && tris[1] > flat[0], "{tris:?}");
        assert_eq!(tris[2], flat[0], "drawn under 30 px: {tris:?}");
        assert_eq!(tris[3..], flat[1..], "{tris:?} against flat {flat:?}");
    }

    #[test]
    fn big_displaced_models_keep_to_the_displacement_budget() {
        let hall = r#"(parts: [(name: "hall", shape: Box(size: (40.0, 6.0, 40.0)), material: { "*": "stone" })])"#;
        let mesh = full(hall, &with_stone());
        let tris = mesh.indices.len() / 3;
        assert!(
            (DISPLACE_TRIANGLES / 4..=DISPLACE_TRIANGLES).contains(&tris),
            "{tris} triangles"
        );
        assert_eq!(open_edges(&mesh), Vec::new());
    }

    #[test]
    fn two_sided_and_flat_faces_are_not_displaced() {
        let mut s = with_stone();
        let mut sheet = stone();
        sheet.double_sided = true;
        s.insert("sheet".into(), sheet);
        for mat in ["iron", "sheet"] {
            let model = format!(
                r#"(parts: [(name: "a", shape: Box(size: (1.0, 1.0, 1.0)), material: {{ "*": "{mat}" }})])"#
            );
            let lods = build_model(&parse(&model), &s).expect("builds");
            assert_eq!(lods.len(), 1, "{mat}");
        }
    }

    #[test]
    fn huge_models_are_errors_not_allocations() {
        let model = parse(
            r#"(parts: [
                (name: "b", shape: Box(size: (0.1, 0.1, 0.1)), material: { "*": "iron" }, hidden: true),
                (name: "row", shape: Array(part: "b", count: 256, step: (0.2, 0.0, 0.0)), hidden: true),
                (name: "grid", shape: Array(part: "row", count: 256, step: (0.0, 0.0, 0.2)), hidden: true),
                (name: "cube", shape: Array(part: "grid", count: 256, step: (0.0, 0.2, 0.0))),
            ])"#,
        );
        let err = build_model(&model, &surfaces()).expect_err("too big");
        assert!(matches!(err, ModelError::TooBig { .. }), "{err}");
    }

    #[test]
    fn bad_references_are_errors() {
        let cases = [
            (
                r#"(parts: [(name: "m", shape: Mirror(part: "nope", axis: X))])"#,
                "doesn't exist",
            ),
            (
                r#"(parts: [(name: "a", shape: Mirror(part: "b", axis: X)), (name: "b", shape: Mirror(part: "a", axis: Y))])"#,
                "itself",
            ),
            (
                r#"(parts: [(name: "a", shape: Box(size: (1.0, 1.0, 1.0)), material: { "top": "iron" })])"#,
                "no material",
            ),
            (
                r#"(parts: [(name: "a", shape: Box(size: (1.0, 1.0, 1.0)), material: { "*": "gold" })])"#,
                "gold",
            ),
        ];
        for (text, want) in cases {
            let err = build_model(&parse(text), &surfaces()).expect_err(text);
            assert!(err.to_string().contains(want), "{err}");
        }
    }

    #[test]
    fn bounding_sphere_is_centred_on_the_box() {
        let (c, r) = bounding_sphere(&one("Box(size: (2.0, 4.0, 2.0))", "(pos: (0.0, 2.0, 0.0))"));
        assert_eq!(c, [0.0, 2.0, 0.0]);
        assert!((r - 6f32.sqrt()).abs() < 1e-5);
    }

    #[test]
    fn rejects_external_glb_model_without_asset_set() {
        let model = parse(r#"(mesh: "tree.glb", materials: { "bark": "iron" })"#);
        let expected = ModelError::ExternalMesh("tree.glb".into());
        assert_eq!(build_model(&model, &surfaces()).unwrap_err(), expected);
        assert_eq!(build_base(&model, &surfaces()).unwrap_err(), expected);
        assert_eq!(colliders(&model).unwrap_err(), expected);
    }
}
