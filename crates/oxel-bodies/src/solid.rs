//! What a body is made of: forms of known density, joined for good.
use crate::{
    Surface,
    guest::{FREE, HELD, lane_groups},
    inertia::Weight,
    yard::Entry,
};
use oxel_hydro::Form;
use oxel_systems::math::{
    IDENTITY, X, Z, add, compose, cross, inverse, norm, rotate, scale, sub, turn,
};
pub use oxel_systems::pieces::Shape;
use oxel_systems::{
    Quat, Vec3,
    pieces::{Piece, Pieces},
    skin,
};
use rapier3d_f64::prelude as engine;

/// One form in a [`Solid`].
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Part {
    pub shape: Shape,
    /// Where it sits in the axes of the solid.
    pub at: Vec3,
    pub turn: Quat,
    /// kg/m³ of the whole form, hollows included.
    pub density: f64,
    /// Whether it touches ground and other bodies. Ballast does not.
    pub touches: bool,
}

/// A rigid thing before it is anywhere. Its axes and its origin are yours:
/// the centre of mass follows from the parts.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Solid {
    pub parts: Vec<Part>,
    /// A known surface takes precedence when the other one is known too.
    pub surface: Option<Surface>,
    /// Share of the outer face carrying a film of water.
    pub wet: f64,
    /// Friction against another body. That of two is the mean of both, and on
    /// ground the weaker of this and what the soil itself bears.
    pub friction: f64,
    /// Speed after a blow over the speed before it, against other bodies.
    pub bounce: f64,
}

impl Part {
    pub fn new(shape: Shape, density: f64) -> Self {
        Self {
            shape,
            at: [0.; 3],
            turn: IDENTITY,
            density,
            touches: true,
        }
    }
    pub fn at(self, at: Vec3) -> Self {
        Self { at, ..self }
    }
    pub fn turned(self, turn: Quat) -> Self {
        Self { turn, ..self }
    }
    /// Weight that nothing can touch: an engine block, sand in a keel.
    pub fn ballast(self) -> Self {
        Self {
            touches: false,
            ..self
        }
    }
    pub(crate) fn pose(&self) -> engine::Pose {
        pose(self.at, self.turn)
    }
    pub(crate) fn mass(&self) -> f64 {
        Weight::of(&self.shape.engine(), self.density).mass
    }
}
impl From<(Shape, f64)> for Part {
    fn from((shape, density): (Shape, f64)) -> Self {
        Self::new(shape, density)
    }
}

impl Solid {
    /// One form of one density in kg/m³. Wood has 400 to 800, a packed crate
    /// 200 to 600, stone 2600, steel 7850.
    pub fn new(shape: Shape, density: f64) -> Self {
        Self::of([Part::new(shape, density)])
    }
    pub fn of(parts: impl IntoIterator<Item = Part>) -> Self {
        Self {
            parts: parts.into_iter().collect(),
            surface: None,
            wet: 0.,
            friction: Pieces::default().friction,
            bounce: 0.1,
        }
    }
    pub fn with(mut self, part: impl Into<Part>) -> Self {
        self.parts.push(part.into());
        self
    }
    /// Make the whole thing weigh this much, with the same distribution.
    pub fn weighing(mut self, kg: f64) -> Self {
        let scale = kg / self.weight().mass();
        self.parts.iter_mut().for_each(|p| p.density *= scale);
        self
    }
    /// Use the pair law against ground and other named surfaces.
    pub fn surface(self, surface: Surface) -> Self {
        Self {
            surface: Some(surface),
            ..self
        }
    }
    /// Initial share under water, from dry to a complete film.
    pub fn wet(self, wet: f64) -> Self {
        Self {
            wet: wet.clamp(0., 1.),
            ..self
        }
    }
    /// Use a constant again, even if a surface was given before.
    pub fn rubbing(self, friction: f64) -> Self {
        Self {
            friction,
            surface: None,
            ..self
        }
    }
    pub fn bouncing(self, bounce: f64) -> Self {
        Self { bounce, ..self }
    }
    pub fn mass(&self) -> f64 {
        self.weight().mass()
    }
    /// In the axes of the solid.
    pub fn centre_of_mass(&self) -> Vec3 {
        self.weight().local_com.to_array()
    }
    /// What of it others run into, from its centre of mass: all but ballast.
    pub fn pieces(&self) -> Pieces {
        self.pieces_about(self.centre_of_mass())
    }
    /// The same, measured from a shifted centre of mass (e.g. with a coat on).
    pub(crate) fn pieces_about(&self, com: Vec3) -> Pieces {
        let parts = self.parts.iter().filter(|p| p.touches);
        Pieces::new(parts.map(|p| {
            Piece::new(p.shape.clone())
                .at(sub(p.at, com))
                .turned(p.turn)
        }))
        .rubbing(self.friction)
    }
    /// Its skin of small faces for ground, water and air, from its centre of mass
    /// and with no face longer than `pitch` m. Ballast has none.
    pub fn skin(&self, pitch: f64) -> skin::Form {
        let com = self.centre_of_mass();
        let parts = self.parts.iter().filter(|p| p.touches);
        let forms = parts.map(|p| p.shape.skin(pitch).moved(p.turn, sub(p.at, com)));
        forms.reduce(skin::Form::plus).unwrap_or_default()
    }
    /// Radius of the largest of its parts that can roll, m.
    pub(crate) fn round(&self) -> f64 {
        let parts = self.parts.iter().filter(|p| p.touches);
        parts.map(|p| p.shape.roundness()).fold(0., f64::max)
    }
    pub(crate) fn drag(&self) -> Drag {
        Drag(
            self.parts
                .iter()
                .filter(|p| p.touches)
                .map(|p| {
                    let (form, turn) = p.shape.form();
                    (form, compose(p.turn, turn))
                })
                .collect(),
        )
    }
    pub(crate) fn bare_weight(&self) -> Weight {
        let parts: Vec<_> = self
            .parts
            .iter()
            .map(|p| {
                let pose = p.pose();
                Weight::of(&p.shape.engine(), p.density).moved(pose.translation, pose.rotation)
            })
            .collect();
        let all = Weight::sum(&parts);
        assert!(
            all.mass > 0. && all.mass.is_finite(),
            "a body needs a mass, not {} kg",
            all.mass
        );
        all
    }
    pub(crate) fn weight(&self) -> engine::MassProperties {
        self.bare_weight().engine()
    }
}

/// What the engine, the water and the ground make of a shape.
pub(crate) trait Forms {
    fn engine(&self) -> engine::SharedShape;
    /// The form whose drag it has, and how that lies in its axes.
    fn form(&self) -> (Form, Quat);
    fn skin(&self, pitch: f64) -> skin::Form;
    /// Radius with which it rolls over the ground, 0 for what has edges.
    fn roundness(&self) -> f64;
}
impl Forms for Shape {
    fn engine(&self) -> engine::SharedShape {
        use engine::SharedShape as S;
        match self {
            Self::Ball { radius } => S::ball(*radius),
            Self::Cuboid { half: [x, y, z] } => S::cuboid(*x, *y, *z),
            Self::Cylinder { radius, half } => S::cylinder(*half, *radius),
            Self::Capsule { radius, half } => S::capsule_y(*half, *radius),
            Self::Hull { points } => {
                let points: Vec<_> = points
                    .iter()
                    .map(|p| engine::Vector::from_array(*p))
                    .collect();
                S::convex_hull(&points).expect("the points of a hull span a volume")
            }
        }
    }
    fn form(&self) -> (Form, Quat) {
        // Along X there, along Y here.
        let upright = turn(Z, std::f64::consts::FRAC_PI_2);
        match self {
            Self::Ball { radius } => (Form::Ball { radius: *radius }, IDENTITY),
            Self::Cuboid { half } => (
                Form::Block {
                    size: half.map(|h| 2. * h),
                },
                IDENTITY,
            ),
            Self::Cylinder { radius, half } => (
                Form::Rod {
                    radius: *radius,
                    length: 2. * half,
                },
                upright,
            ),
            Self::Capsule { radius, half } => (
                Form::Rod {
                    radius: *radius,
                    length: 2. * (half + radius),
                },
                upright,
            ),
            // A block of its proportions and its volume.
            Self::Hull { .. } => {
                let hull = self.engine();
                let size = hull.compute_local_aabb().extents().to_array();
                let share = (hull.mass_properties(1.).mass() / size.iter().product::<f64>()).cbrt();
                (
                    Form::Block {
                        size: size.map(|s| s * share),
                    },
                    IDENTITY,
                )
            }
        }
    }
    fn skin(&self, pitch: f64) -> skin::Form {
        // About Z there, along Y here.
        let upright = turn(X, -std::f64::consts::FRAC_PI_2);
        let round =
            |profile: &[[f64; 2]]| skin::Form::round(profile, pitch).moved(upright, [0.; 3]);
        match self {
            Self::Ball { radius } => skin::Form::ball(*radius, pitch),
            Self::Cuboid { half } => skin::Form::block(half.map(|h| 2. * h), pitch),
            Self::Cylinder { radius, half } => round(&[[*radius, -half], [*radius, *half]]),
            Self::Capsule { radius, half } => {
                let turns = (std::f64::consts::FRAC_PI_2 * radius / pitch)
                    .ceil()
                    .clamp(3., 12.);
                let arc = |i: f64| (std::f64::consts::FRAC_PI_2 * i / turns).sin_cos();
                let quarter: Vec<_> = (0..=turns as usize)
                    .map(|i| arc(i as f64))
                    .map(|(s, c)| [radius * s, half + radius * c])
                    .collect();
                let low = quarter.iter().map(|[r, z]| [*r, -z]);
                round(&low.chain(quarter.iter().rev().copied()).collect::<Vec<_>>())
            }
            Self::Hull { .. } => {
                let hull = self.engine();
                let (points, sides) = hull
                    .as_convex_polyhedron()
                    .expect("a hull is one")
                    .to_trimesh();
                let corners = sides
                    .iter()
                    .map(|side| side.map(|i| points[i as usize].to_array()));
                skin::Form {
                    faces: corners.flat_map(|c| triangles(c, pitch)).collect(),
                    ..skin::Form::default()
                }
                .rough(0.5)
            }
        }
    }
    fn roundness(&self) -> f64 {
        match self {
            Self::Ball { radius }
            | Self::Cylinder { radius, .. }
            | Self::Capsule { radius, .. } => *radius,
            _ => 0.,
        }
    }
}

/// A triangle, against the clock seen from outside, cut into equal ones.
fn triangles([a, b, c]: [Vec3; 3], pitch: f64) -> Vec<skin::Face> {
    let longest = [sub(b, a), sub(c, b), sub(a, c)]
        .map(norm)
        .into_iter()
        .fold(0., f64::max);
    let twice = cross(sub(b, a), sub(c, a));
    let n = (longest / pitch).ceil().max(1.) as usize;
    let part = 1. / n as f64;
    let (along, up) = (scale(sub(b, a), part), scale(sub(c, a), part));
    // Row `j` has upright ones and, between them, others that stand on their heads.
    let middle = |i: usize, j: usize, third: f64| {
        add(
            a,
            add(scale(along, i as f64 + third), scale(up, j as f64 + third)),
        )
    };
    let rows = (0..n).flat_map(|j| (0..n - j).map(move |i| (i, j)));
    let all = rows.flat_map(|(i, j)| {
        let hangs = (i + j + 1 < n).then(|| middle(i, j, 2. / 3.));
        std::iter::once(middle(i, j, 1. / 3.)).chain(hangs)
    });
    let (size, area) = (norm(twice), 0.5 * norm(twice) * part * part);
    if size <= 0. {
        return vec![];
    }
    all.map(|at| skin::Face {
        at,
        out: scale(twice, 1. / size),
        area,
        velocity: [0.; 3],
    })
    .collect()
}

/// What a body has against water or air that runs past it.
#[derive(Clone, Debug)]
pub(crate) struct Drag(Vec<(Form, Quat)>);
/// Kinematic viscosity of water, m²/s, for which the forms have their tables.
const WATER: f64 = 1e-6;
impl Drag {
    /// Drag over the dynamic pressure, m², for a flow along `way`, a direction in
    /// the axes of the body, at `speed` m/s, with a kinematic viscosity in m²/s.
    pub fn area(&self, way: Vec3, speed: f64, viscosity: f64) -> f64 {
        let one = |(form, turn): &(Form, Quat)| {
            let way = inverse(*turn, way);
            let areas = form.areas(speed * WATER / viscosity);
            (0..3).map(|k| areas[k] * way[k] * way[k]).sum::<f64>()
        };
        self.0.iter().map(one).sum()
    }
    pub fn in_water(&self, way: Vec3, speed: f64) -> f64 {
        self.area(way, speed, WATER)
    }
}

/// Give the engine all of a body that touches others.
pub(crate) fn clothe(world: &mut engine::PhysicsWorld, entry: &Entry) {
    let held = entry.root().is_some();
    let groups = match entry.frail.as_ref().and_then(|f| f.rod.lane) {
        Some(lane) => lane_groups(lane, held),
        None if held => HELD,
        None => FREE,
    };
    let hooks = if entry.solid.surface.is_some() {
        engine::ActiveHooks::MODIFY_SOLVER_CONTACTS
    } else {
        engine::ActiveHooks::empty()
    };
    for (index, part) in entry
        .solid
        .parts
        .iter()
        .enumerate()
        .filter(|(_, p)| p.touches)
    {
        let mut pose = part.pose();
        pose.translation -= engine::Vector::from_array(entry.com);
        let collider = engine::ColliderBuilder::new(part.shape.engine())
            .user_data(index as u128)
            .position(pose)
            .density(0.)
            .active_hooks(hooks)
            .friction(entry.solid.friction)
            .restitution(entry.solid.bounce)
            .collision_groups(groups);
        world.insert_collider(collider, Some(entry.handle));
    }
    // Otherwise the engine drops every push before its first step.
    world.bodies[entry.handle].recompute_mass_properties_from_colliders(&world.colliders);
}
pub(crate) fn pose(at: Vec3, turn: Quat) -> engine::Pose {
    engine::Pose::from_parts(
        engine::Vector::from_array(at),
        engine::Rotation::from_array(turn),
    )
}
/// Where the centre of mass is when the origin of the solid is at `at`, and back.
pub(crate) fn centre(at: Vec3, turn: Quat, com: Vec3) -> Vec3 {
    add(at, rotate(turn, com))
}
pub(crate) fn origin(centre: Vec3, turn: Quat, com: Vec3) -> Vec3 {
    sub(centre, rotate(turn, com))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A skin is closed, lies about the centre of mass and holds the volume that has
    /// the mass.
    #[test]
    fn every_shape_has_a_skin() {
        let corners = [
            [0., 0., 0.],
            [0.4, 0., 0.],
            [0., 0.5, 0.],
            [0., 0., 0.3],
            [0.4, 0.5, 0.3],
        ]
        .to_vec();
        for shape in [
            Shape::ball(0.3),
            Shape::cuboid([0.3, 0.2, 0.1]),
            Shape::Cylinder {
                radius: 0.2,
                half: 0.4,
            },
            Shape::Capsule {
                radius: 0.2,
                half: 0.4,
            },
            Shape::Hull { points: corners },
        ] {
            let part = Part::new(shape, 1000.)
                .at([3., 2., 1.])
                .turned(turn(X, 0.7));
            let solid = Solid::of([part]);
            let form = solid.skin(0.05);
            let sum = |f: &dyn Fn(&skin::Face) -> Vec3| {
                form.faces
                    .iter()
                    .fold([0.; 3], |sum, face| add(sum, f(face)))
            };
            assert!(norm(sum(&|f| scale(f.out, f.area))) < 1e-9);
            // The pressure of still water goes through the middle of the volume.
            let moment = sum(&|f| cross(f.at, scale(f.out, f.area * f.at[1])));
            assert!(norm(moment) < 1e-3 * form.volume(), "{moment:?}");
            assert!(
                (1000. * form.volume() / solid.mass() - 1.).abs() < 0.02,
                "{} m³",
                form.volume()
            );
        }
    }
}
