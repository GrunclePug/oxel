//! Metric modular kits and blueprints. Rotations are integer quarter turns.

use crate::{ModelAsset, ModelId};
use glam::DVec3;
use serde::Deserialize;
use std::collections::BTreeMap;
#[cfg(feature = "pipeline")]
use std::collections::BTreeSet;

/// A rigid placement shared by drawing, collision and navigation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuildingPose {
    /// World position of the blueprint origin.
    pub origin: DVec3,
    /// Rotation aligning local +Y with the platform normal.
    pub rotation: glam::DQuat,
}

impl BuildingPose {
    /// Composes a platform frame with the building's snapped yaw.
    pub fn on_platform(origin: DVec3, tilt: glam::DQuat, turns: u16) -> Self {
        let frame = Self {
            origin,
            rotation: tilt,
        };
        let (_, rotation) = frame.instance(&Instance {
            model: ModelId(0),
            pos: DVec3::ZERO,
            turns,
        });
        Self { origin, rotation }
    }

    /// Composes a platform frame with an arbitrary yaw angle in radians about local +Y.
    pub fn on_platform_yaw(origin: DVec3, tilt: glam::DQuat, yaw_rad: f64) -> Self {
        Self {
            origin,
            rotation: tilt * glam::DQuat::from_rotation_y(yaw_rad),
        }
    }

    /// Transforms all eight corners to a conservative world axis-aligned box.
    pub fn bounds(self, bounds: [[f64; 3]; 2]) -> [DVec3; 2] {
        (0..8)
            .map(|i| {
                self.origin
                    + self.rotation
                        * DVec3::new(
                            bounds[i & 1][0],
                            bounds[(i >> 1) & 1][1],
                            bounds[(i >> 2) & 1][2],
                        )
            })
            .fold(
                [DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)],
                |[lo, hi], p| [lo.min(p), hi.max(p)],
            )
    }

    /// World transform for one module, including its snapped yaw.
    pub fn instance(self, instance: &Instance) -> (DVec3, glam::DQuat) {
        let yaw = match instance.turns % 4 {
            0 => glam::DQuat::IDENTITY,
            1 => glam::DQuat::from_xyzw(
                0.0,
                std::f64::consts::FRAC_1_SQRT_2,
                0.0,
                std::f64::consts::FRAC_1_SQRT_2,
            ),
            2 => glam::DQuat::from_xyzw(0.0, 1.0, 0.0, 0.0),
            _ => glam::DQuat::from_xyzw(
                0.0,
                -std::f64::consts::FRAC_1_SQRT_2,
                0.0,
                std::f64::consts::FRAC_1_SQRT_2,
            ),
        };
        (
            self.origin + self.rotation * instance.pos,
            self.rotation * yaw,
        )
    }
}

/// A kit under `kit/<name>.ron`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kit {
    /// Metres per grid cell (2 or 4).
    pub grid: f64,
    /// Named reusable modules.
    pub pieces: BTreeMap<String, Piece>,
}

/// A reusable module; geometry and collision come from a standard model.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    /// Model asset name.
    pub model: String,
    /// Collision and navigation geometry; omitted keeps the model geometry.
    #[serde(default)]
    pub collision: Collision,
    /// Connection points in local metres.
    #[serde(default)]
    pub sockets: BTreeMap<String, Socket>,
    /// Stair modules require connected lower and upper sockets.
    #[serde(default)]
    pub stairs: bool,
    /// Empty local volume required for a doorway (min, max).
    #[serde(default)]
    pub doorway: Option<[[f64; 3]; 2]>,
}

/// Collision policy for a whole kit piece, in model-local metres.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub enum Collision {
    /// Preserve the model colliders and full-detail navigation triangles.
    #[default]
    Model,
    /// Draw only; still checked against doorway clearance.
    None,
    /// Replace collision and navigation with an axis-aligned box (min, max).
    Box([[f64; 3]; 2]),
}

impl Collision {
    /// Resolves the chosen collision shapes in model coordinates.
    pub fn colliders(&self, model: &ModelAsset) -> Vec<crate::Collider> {
        match self {
            Self::Model => model.colliders.clone(),
            Self::None => Vec::new(),
            Self::Box([lo, hi]) => {
                let lo = DVec3::from_array(*lo);
                let hi = DVec3::from_array(*hi);
                vec![crate::Collider::Box {
                    center: ((lo + hi) * 0.5).as_vec3(),
                    half: ((hi - lo) * 0.5).as_vec3(),
                    rot: glam::Quat::IDENTITY,
                }]
            }
        }
    }
}

/// A socket faces one of four horizontal directions, starting at +Z.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Socket {
    /// Position in local metres.
    pub pos: [f64; 3],
    /// Facing in quarter turns around +Y.
    pub facing: u8,
    /// Only sockets of the same kind may connect.
    pub kind: String,
}

/// A building under `building/<name>.ron`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Building {
    /// Kit asset name.
    pub kit: String,
    /// Modules in stable instance order.
    pub pieces: Vec<Placement>,
    /// Pairs of `(instance index, socket name)`.
    #[serde(default)]
    pub connections: Vec<[(usize, String); 2]>,
    /// Placement pairs permitted to overlap, independent of socket connections.
    #[serde(default)]
    pub joins: Vec<[usize; 2]>,
    /// Named interior room bounds in local metres (min, max).
    #[serde(default)]
    pub rooms: BTreeMap<String, [[f64; 3]; 2]>,
    /// Named traversable openings, including those without a door model.
    #[serde(default)]
    pub openings: BTreeMap<String, Opening>,
}

/// A room-owned opening in building-local metres.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    /// Name of the owning room.
    pub room: String,
    /// Threshold centre on the room floor.
    pub center: [f64; 3],
    /// Inward horizontal quarter turn about +Y, starting at +Z (0 to 3).
    pub facing: u8,
    /// Half the clear width in metres.
    pub half_width: f64,
    /// Clear height in metres.
    pub height: f64,
}

impl Opening {
    /// Transforms the threshold point and inward vector into world space.
    pub fn world_frame(&self, pose: BuildingPose) -> (DVec3, DVec3) {
        (
            pose.origin + pose.rotation * DVec3::from_array(self.center),
            pose.rotation * turn(DVec3::Z, u16::from(self.facing)),
        )
    }
}

/// A snapped module instance.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    /// Kit piece name.
    pub piece: String,
    /// Integer cell coordinate.
    pub cell: [i32; 3],
    /// Degrees: 0, 90, 180 or 270.
    #[serde(default)]
    pub rotation: u16,
}

/// Runtime module, resolved to a typed model ID.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    /// The model to draw and collide with.
    pub model: ModelId,
    /// Building-local position in metres.
    pub pos: DVec3,
    /// Quarter turns about +Y.
    pub turns: u16,
}

/// A validated blueprint, ready to place on a platform.
#[derive(Clone, Debug, PartialEq)]
pub struct BuildingData {
    /// Asset name.
    pub name: String,
    /// Module instances.
    pub instances: Vec<Instance>,
    /// Collision policies in the same order as instances.
    pub collision: Vec<Collision>,
    /// Local room bounds.
    pub rooms: BTreeMap<String, [[f64; 3]; 2]>,
    /// Doorway clearance bounds, in building coordinates.
    pub doorways: Vec<[[f64; 3]; 2]>,
    /// Named openings retaining their room ownership.
    pub openings: BTreeMap<String, Opening>,
}

impl BuildingData {
    /// Returns only the openings owned by the named room, in name order.
    pub fn room_openings(&self, room: &str) -> impl Iterator<Item = &Opening> {
        self.openings.values().filter(move |o| o.room == room)
    }
}

/// Rotates without trigonometric rounding at grid seams.
pub fn turn(v: DVec3, turns: u16) -> DVec3 {
    match turns % 4 {
        0 => v,
        1 => DVec3::new(v.z, v.y, -v.x),
        2 => DVec3::new(-v.x, v.y, -v.z),
        _ => DVec3::new(-v.z, v.y, v.x),
    }
}

#[cfg(feature = "pipeline")]
fn bounds_ok(b: &[[f64; 3]; 2]) -> bool {
    b.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1e4) && (0..3).all(|i| b[0][i] < b[1][i])
}

#[cfg(feature = "pipeline")]
pub(crate) enum ErrorSite {
    Kit,
    Placement(usize),
    Connection(usize),
    Join(usize),
    Room(String),
    Opening(String),
}

/// Builds a blueprint, retaining the offending definition for diagnostics.
#[cfg(feature = "pipeline")]
pub(crate) fn assemble(
    name: &str,
    b: &Building,
    kit: &Kit,
    models: &[ModelAsset],
) -> Result<BuildingData, Vec<(ErrorSite, String)>> {
    use ErrorSite::{Connection, Kit, Placement, Room};
    let mut errors = Vec::new();
    let mut out = BuildingData {
        name: name.into(),
        instances: Vec::new(),
        collision: Vec::new(),
        rooms: b.rooms.clone(),
        doorways: Vec::new(),
        openings: b.openings.clone(),
    };
    if !matches!(kit.grid, 2.0 | 4.0) {
        errors.push((Kit, "kit grid must be 2 or 4 metres".into()));
    }
    let mut solid = Vec::new();
    let mut clearance = Vec::new();
    let mut joins = BTreeSet::new();
    for (index, &[a, c]) in b.joins.iter().enumerate() {
        if a == c
            || a >= b.pieces.len()
            || c >= b.pieces.len()
            || !joins.insert((a.min(c), a.max(c)))
        {
            errors.push((
                ErrorSite::Join(index),
                "join needs two distinct existing placements and must not be repeated".into(),
            ));
        }
    }
    for (i, p) in b.pieces.iter().enumerate() {
        let Some(piece) = kit.pieces.get(&p.piece) else {
            errors.push((Placement(i), format!("piece {:?} does not exist", p.piece)));
            continue;
        };
        if ![0, 90, 180, 270].contains(&p.rotation)
            || p.cell.iter().any(|v| f64::from(*v).abs() * kit.grid > 1e4)
        {
            errors.push((
                Placement(i),
                "rotation must be 0, 90, 180 or 270 and coordinates within 10000 metres".into(),
            ));
            continue;
        }
        let Some(m) = models.iter().position(|m| m.name == piece.model) else {
            errors.push((
                Placement(i),
                format!("model {:?} does not exist", piece.model),
            ));
            continue;
        };
        let pos = DVec3::from_array(p.cell.map(f64::from)) * kit.grid;
        let turns = p.rotation / 90;
        out.instances.push(Instance {
            model: ModelId(u32::try_from(m).expect("model count fits u32")),
            pos,
            turns,
        });
        out.collision.push(piece.collision.clone());
        // Boxes and hulls use their actual vertices, rather than whole-module
        // bounds, so a lintel and jambs leave their opening empty.
        let colliders = piece.collision.colliders(&models[m]);
        for (colliding, collider) in colliders.iter().map(|c| (true, c)).chain(
            models[m]
                .colliders
                .iter()
                .filter(|_| piece.collision != Collision::Model)
                .map(|c| (false, c)),
        ) {
            let points = match collider {
                crate::Collider::Box { center, rot, half } => (0..8)
                    .map(|n| {
                        let sign = glam::Vec3::new(
                            if n & 1 == 0 { -1.0 } else { 1.0 },
                            if n & 2 == 0 { -1.0 } else { 1.0 },
                            if n & 4 == 0 { -1.0 } else { 1.0 },
                        );
                        (*center + *rot * (*half * sign)).as_dvec3()
                    })
                    .collect::<Vec<_>>(),
                crate::Collider::Hull { points } => points.iter().map(|p| p.as_dvec3()).collect(),
                crate::Collider::Mesh { vertices, .. } => {
                    vertices.iter().map(|p| p.as_dvec3()).collect()
                }
            };
            let (lo, hi) = points.into_iter().map(|v| pos + turn(v, turns)).fold(
                (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
                |(lo, hi), v| (lo.min(v), hi.max(v)),
            );
            if colliding {
                solid.push((i, lo, hi));
            }
            clearance.push((i, lo, hi));
        }
        if let Some(bounds) = piece.doorway {
            if !bounds_ok(&bounds) {
                errors.push((Placement(i), "invalid doorway bounds".into()));
            }
            let a = pos + turn(DVec3::from_array(bounds[0]), turns);
            let z = pos + turn(DVec3::from_array(bounds[1]), turns);
            out.doorways
                .push([a.min(z).to_array(), a.max(z).to_array()]);
        }
    }
    let overlap =
        |a: DVec3, b: DVec3, c: DVec3, d: DVec3| (b.min(d) - a.max(c)).min_element() > 1e-5;
    for (n, &(i, a, b)) in solid.iter().enumerate() {
        for &(j, c, d) in &solid[..n] {
            if i != j && !joins.contains(&(i.min(j), i.max(j))) && overlap(a, b, c, d) {
                errors.push((Placement(i), format!("collision overlaps placement {j}")));
            }
        }
    }
    for &(i, a, b) in &clearance {
        for door in &out.doorways {
            if overlap(a, b, DVec3::from_array(door[0]), DVec3::from_array(door[1])) {
                errors.push((Placement(i), "doorway is obstructed".into()));
            }
        }
    }
    let mut used = BTreeSet::new();
    for (connection, pair) in b.connections.iter().enumerate() {
        let socket = |index: usize, name: &str| {
            let p = b.pieces.get(index)?;
            let s = kit.pieces.get(&p.piece)?.sockets.get(name)?;
            Some((
                DVec3::from_array(p.cell.map(f64::from)) * kit.grid
                    + turn(DVec3::from_array(s.pos), p.rotation / 90),
                (u16::from(s.facing) + p.rotation / 90) % 4,
                &s.kind,
            ))
        };
        let [(a, sa), (c, sc)] = pair;
        match (socket(*a, sa), socket(*c, sc)) {
            (Some((pa, fa, ka)), Some((pc, fc, kc)))
                if a != c && pa.distance(pc) < 1e-6 && (fa + 2) % 4 == fc && ka == kc => {}
            _ => errors.push((
                Connection(connection),
                "socket connection missing, misaligned or mismatched rotation".into(),
            )),
        }
        for endpoint in pair {
            if !used.insert(endpoint.clone()) {
                errors.push((
                    Connection(connection),
                    "socket connected more than once".into(),
                ));
            }
        }
    }
    for (i, p) in b.pieces.iter().enumerate() {
        if let Some(piece) = kit.pieces.get(&p.piece)
            && piece.stairs
        {
            let lower = piece.sockets.get("lower");
            let upper = piece.sockets.get("upper");
            if !matches!((lower,upper),(Some(a),Some(b)) if b.pos[1]>a.pos[1])
                || !["lower", "upper"]
                    .iter()
                    .all(|s| used.contains(&(i, (*s).into())))
            {
                errors.push((
                    Placement(i),
                    "stairs require connected lower and upper landings at distinct elevations"
                        .into(),
                ));
            }
        }
    }
    for (name, bounds) in &b.rooms {
        if !bounds_ok(bounds) {
            errors.push((
                Room(name.clone()),
                "room bounds must be finite, ordered and within 10000 metres".into(),
            ));
        }
    }
    for (name, opening) in &b.openings {
        let invalid = || ErrorSite::Opening(name.clone());
        let Some(bounds) = b.rooms.get(&opening.room) else {
            errors.push((invalid(), "opening room does not exist".into()));
            continue;
        };
        if !opening.center.iter().all(|v| v.is_finite())
            || !opening.half_width.is_finite()
            || opening.half_width <= 0.0
            || !opening.height.is_finite()
            || opening.height <= 0.0
            || opening.facing > 3
        {
            errors.push((
                invalid(),
                "opening needs finite coordinates, positive dimensions and facing 0 to 3".into(),
            ));
            continue;
        }
        let c = opening.center;
        let (axis, edge) = match opening.facing {
            0 => (2, 0),
            1 => (0, 0),
            2 => (2, 1),
            _ => (0, 1),
        };
        let side = 2 - axis;
        if !bounds_ok(bounds)
            || (c[1] - bounds[0][1]).abs() > 1e-6
            || (c[axis] - bounds[edge][axis]).abs() > 1e-6
            || c[side] - opening.half_width < bounds[0][side] - 1e-6
            || c[side] + opening.half_width > bounds[1][side] + 1e-6
            || c[1] + opening.height > bounds[1][1] + 1e-6
        {
            errors.push((
                invalid(),
                "opening must fit on the room floor boundary and face inward".into(),
            ));
        }
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}

#[cfg(all(test, feature = "pipeline"))]
mod tests {
    use crate::{AssetSet, library::validate};

    fn sources<'a>(kit: &'a str, building: &'a str) -> Vec<(&'a str, &'a str)> {
        vec![
            ("material/plain.ron", "Material(color: \"#808080\")"),
            (
                "model/slab.ron",
                "Model(parts: [(name: \"slab\", shape: Box(size: (4.0,0.2,4.0)), at: (pos: (0.0,-0.1,0.0)), material: {\"*\": \"plain\"})])",
            ),
            ("kit/test.ron", kit),
            ("building/test.ron", building),
        ]
    }

    const KIT: &str = "Kit(grid: 4.0, pieces: {\"floor\": (model: \"slab\", sockets: {\"edge\": (pos: (2.0,0.0,0.0), facing: 1, kind: \"floor\")})})";
    const BUILDING: &str = "Building(kit: \"test\", pieces: [\n(piece: \"floor\", cell: (0,0,0)),\n(piece: \"floor\", cell: (1,0,0), rotation: 180),\n], connections: [((0,\"edge\"),(1,\"edge\"))])";

    #[test]
    fn declared_joins_and_visual_clearance() {
        let kit = r#"Kit(grid: 4.0, pieces: {
            "roof": (model: "slab"),
            "chimney": (model: "chimney"),
            "trim": (model: "chimney", collision: None),
            "door": (model: "slab", doorway: Some(((-0.5,0.0,-0.5),(0.5,2.0,0.5)))),
        })"#;
        let building = "Building(kit: \"test\", pieces: [\n(piece: \"roof\", cell: (0,0,0)),\n(piece: \"chimney\", cell: (0,0,0)),\n], joins: [(0,1)])";
        let chimney = r#"Model(parts: [(name: "shaft", shape: Box(size: (0.8,3.0,0.8)), material: {"*": "plain"})])"#;
        let check = |kit: &str, building: &str| {
            let mut s = sources(kit, building);
            s.push(("model/chimney.ron", chimney));
            AssetSet::build(&s)
        };
        check(kit, building).unwrap();
        let e = check(kit, &building.replace("joins: [(0,1)]", "joins: []")).unwrap_err();
        assert!(
            e.0.iter().any(|e| e.file == "building/test.ron"
                && e.line == 3
                && e.message.contains("collision overlaps placement 0")),
            "{e}"
        );
        check(
            kit,
            &building
                .replace("piece: \"chimney\"", "piece: \"trim\"")
                .replace("joins: [(0,1)]", "joins: []"),
        )
        .unwrap();
        // Joins never waive doorway clearance, including visual-only trim.
        let e = check(
            kit,
            &building
                .replace("piece: \"roof\"", "piece: \"door\"")
                .replace("piece: \"chimney\"", "piece: \"trim\""),
        )
        .unwrap_err();
        assert!(
            e.0.iter()
                .any(|e| e.line == 3 && e.message.contains("doorway is obstructed")),
            "{e}"
        );
        // Each bad pair is reported at its own entry: (line, column).
        for (joins, at) in [
            ("[(0,0)]", (4, 12)),
            ("[(0,9)]", (4, 12)),
            ("[(0,1),(1,0)]", (4, 18)),
            ("[(0,1),\n(1,1)]", (5, 1)),
        ] {
            let e = check(kit, &building.replace("[(0,1)]", joins)).unwrap_err();
            let found: Vec<_> =
                e.0.iter()
                    .filter(|e| e.message.contains("join needs"))
                    .map(|e| (e.line, e.col))
                    .collect();
            assert_eq!(found, [at], "{joins}: {e}");
        }
        // Spaces before the colon are still RON, and the pair is still found.
        let spaced = building.replace("joins: [(0,1)]", "joins : [(0,0)]");
        let e = check(kit, &spaced).unwrap_err();
        let found: Vec<_> =
            e.0.iter()
                .filter(|e| e.message.contains("join needs"))
                .map(|e| (e.line, e.col))
                .collect();
        assert_eq!(found, [(4, 13)], "{e}");
        for bounds in [
            "((0.0,0.0,0.0),(0.0,1.0,1.0))",
            "((NaN,0.0,0.0),(1.0,1.0,1.0))",
            "((0.0,0.0,0.0),(10001.0,1.0,1.0))",
        ] {
            let e = check(
                &kit.replace("collision: None", &format!("collision: Box({bounds})")),
                building,
            )
            .unwrap_err();
            // At the offending piece: line 4, column 13 of the kit.
            assert!(
                e.0.iter().any(|e| e.file == "kit/test.ron"
                    && (e.line, e.col) == (4, 13)
                    && e.message.contains("collision box bounds")),
                "{e}"
            );
        }
    }

    const ROOMS: &str = "Building(kit: \"test\", pieces: [], rooms: {\n\"a\": ((-2.0,0.0,0.0),(2.0,3.0,4.0)),\n\"b\": ((2.0,0.0,0.0),(6.0,3.0,4.0)),\n}, openings: {\n\"front_a\": (room: \"a\", center: (0.0,0.0,0.0), facing: 0, half_width: 1.0, height: 2.0),\n\"front_b\": (room: \"b\", center: (4.0,0.0,0.0), facing: 0, half_width: 1.0, height: 2.0),\n})";

    #[test]
    fn openings_retain_ownership_and_transform_points_and_vectors() {
        use super::*;
        let assets = AssetSet::build(&sources(KIT, ROOMS)).unwrap();
        let building = &assets.buildings[0];
        assert_eq!(building.openings.len(), 2);
        for (room, x) in [("a", 0.0), ("b", 4.0)] {
            let openings: Vec<_> = building.room_openings(room).collect();
            assert_eq!(openings.len(), 1);
            assert_eq!(openings[0].center, [x, 0.0, 0.0]);
            for facing in 0..4 {
                let opening = Opening {
                    facing,
                    ..openings[0].clone()
                };
                for turns in 0..4 {
                    let tilt = glam::DQuat::from_rotation_arc(
                        DVec3::Y,
                        DVec3::new(0.1, 1.0, 0.2).normalize(),
                    );
                    let pose = BuildingPose::on_platform(DVec3::new(10.0, 2.0, 30.0), tilt, turns);
                    let (center, inward) = opening.world_frame(pose);
                    assert!(
                        center.distance(pose.origin + tilt * turn(DVec3::new(x, 0.0, 0.0), turns))
                            < 1e-12
                    );
                    assert!(
                        inward.distance(tilt * turn(DVec3::Z, turns + u16::from(facing))) < 1e-12
                    );
                }
            }
        }
        assert_eq!(building.room_openings("missing").count(), 0);
    }

    #[test]
    fn invalid_openings_report_the_declaration_line() {
        for (from, to, message) in [
            ("room: \"a\"", "room: \"missing\"", "room does not exist"),
            (
                "center: (0.0,0.0,0.0)",
                "center: (NaN,0.0,0.0)",
                "finite coordinates",
            ),
            ("half_width: 1.0", "half_width: -1.0", "positive dimensions"),
            ("height: 2.0", "height: 0.0", "positive dimensions"),
            ("height: 2.0", "height: inf", "positive dimensions"),
            ("facing: 0", "facing: 4", "facing 0 to 3"),
            ("facing: 0", "facing: 2", "face inward"),
            ("center: (0.0,0.0,0.0)", "center: (0.0,0.0,1.0)", "boundary"),
            (
                "center: (0.0,0.0,0.0)",
                "center: (0.0,1.0,0.0)",
                "floor boundary",
            ),
            ("half_width: 1.0", "half_width: 3.0", "boundary"),
            ("height: 2.0", "height: 4.0", "boundary"),
        ] {
            let broken = ROOMS.replacen(from, to, 1);
            let errors = validate(&sources(KIT, &broken)).unwrap_err();
            assert!(
                errors.0.iter().any(|e| e.file == "building/test.ron"
                    && e.line == 5
                    && e.message.contains(message)),
                "{to}: {errors:?}"
            );
        }
    }

    #[test]
    fn four_metre_grid_and_exact_repeated_source_locations() {
        let a = AssetSet::build(&sources(KIT, BUILDING)).unwrap();
        assert_eq!(a.buildings[0].instances[1].pos.x, 4.0);
        let broken = BUILDING.replace("rotation: 180", "rotation: 90");
        let e = validate(&sources(KIT, &broken)).unwrap_err();
        assert!(
            e.0.iter()
                .any(|e| e.line == 4 && e.message.contains("socket")),
            "{e}"
        );
        let broken = BUILDING.replace(
            "(piece: \"floor\", cell: (1",
            "(piece: \"missing\", cell: (1",
        );
        let e = validate(&sources(KIT, &broken)).unwrap_err();
        assert!(
            e.0.iter().any(|e| e.file == "building/test.ron"
                && e.line == 3
                && e.col == 2
                && e.message.contains("does not exist")),
            "{e}"
        );
    }

    #[test]
    fn diagnostics_locate_connection_room_and_socket_definitions() {
        let building = "Building(kit: \"test\", pieces: [\n(piece: \"floor\", cell: (0,0,0)),\n(piece: \"floor\", cell: (1,0,0), rotation: 180),\n], connections: [\n((0,\"edge\"),(1,\"edge\")),\n( (99,\"edge\"), (0,\"missing\") ),\n], rooms: {\n\"bad_room\": ((0.0,0.0,0.0),(0.0,1.0,1.0)),\n})";
        let e = validate(&sources(KIT, building)).unwrap_err();
        assert!(
            e.0.iter().any(|e| e.file == "building/test.ron"
                && e.line == 6
                && e.message.contains("socket connection")),
            "{e}"
        );
        assert!(
            e.0.iter().any(|e| e.file == "building/test.ron"
                && e.line == 8
                && e.message.contains("room bounds")),
            "{e}"
        );
        let kit = "Kit(grid: 4.0, pieces: {\"floor\": (model: \"slab\", sockets: {\n\"edge\": (pos: (2.0,0.0,0.0), facing: 1, kind: \"floor\"),\n\"bad_socket\": (pos: (0.0,0.0,0.0), facing: 9, kind: \"floor\"),\n})})";
        let e = validate(&sources(kit, BUILDING)).unwrap_err();
        assert!(
            e.0.iter().any(|e| e.file == "kit/test.ron"
                && e.line == 3
                && e.message.contains("socket needs")),
            "{e}"
        );
    }

    #[test]
    fn rejects_overlaps_bad_rotations_grids_and_unconnected_stairs() {
        for (kit, b) in [
            (
                KIT.to_string(),
                BUILDING.replace("cell: (1,0,0)", "cell: (0,0,0)"),
            ),
            (
                KIT.to_string(),
                BUILDING.replace("rotation: 180", "rotation: 45"),
            ),
            (KIT.replace("grid: 4.0", "grid: 3.0"), BUILDING.to_string()),
            (
                KIT.replace("model: \"slab\",", "model: \"slab\", stairs: true,"),
                BUILDING.to_string(),
            ),
        ] {
            assert!(validate(&sources(&kit, &b)).is_err());
        }
    }

    #[test]
    fn on_platform_yaw_rotates_and_tilts_around_origin() {
        use super::{BuildingPose, Instance};
        use crate::ModelId;
        use glam::{DQuat, DVec3};
        let origin = DVec3::new(12.0, 4.0, -6.0);
        let tilt = DQuat::from_rotation_x(0.05);
        let yaw = std::f64::consts::FRAC_PI_4;
        let pose = BuildingPose::on_platform_yaw(origin, tilt, yaw);
        let local = DVec3::new(2.0, 0.0, 0.0);
        let (world, rot) = pose.instance(&Instance {
            model: ModelId(0),
            pos: local,
            turns: 0,
        });
        let expected_rot = tilt * DQuat::from_rotation_y(yaw);
        let expected_world = origin + expected_rot * local;
        assert!(world.distance(expected_world) < 1e-12);
        assert!(rot.angle_between(expected_rot) < 1e-12);
    }
}
