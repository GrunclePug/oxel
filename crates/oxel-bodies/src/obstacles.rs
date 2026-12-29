//! Give the wheel solver the same convex pieces the rest of the body runs into.
//! Its support map follows the moving axle, including the shoulder. A cylinder
//! at ride height attached to the chassis cannot do either.
use oxel_ground::Location;
use oxel_systems::math::*;
use oxel_vehicle::rigid::{Mould, Obstacles};
use rapier3d_f64::{
    parry::{query::details::contact_support_map_support_map, shape::SupportMap},
    prelude as engine,
};

/// Bodies that cannot yield, including the foundations of built things.
/// Their other contacts (including with the chassis) stay in the engine.
pub(crate) fn fixed(body: &engine::RigidBody) -> bool {
    body.is_kinematic()
        && body.linvel() == engine::Vector::ZERO
        && body.angvel() == engine::Vector::ZERO
}

struct Rubber<'a>(&'a Mould, Vec3);
impl SupportMap for Rubber<'_> {
    fn local_support_point(&self, dir: engine::Vector) -> engine::Vector {
        engine::Vector::from_array(self.0.support(self.1, dir.to_array()))
    }
}

struct Part {
    centre: Location,
    half: Vec3,
    /// Pose about the centre of the bounding box, in chart axes.
    pose: engine::Pose,
    shape: engine::SharedShape,
}
impl Part {
    fn within(&self, at: Location, reach: f64) -> Option<Vec3> {
        if self.centre.chart != at.chart {
            return None;
        }
        let offset = self.centre.relative_to(at);
        (0..3)
            .all(|i| offset[i].abs() <= self.half[i] + reach)
            .then_some(offset)
    }
}

/// A batch of references to the collision shapes, lasting one tick. The guest
/// may change its local origin between the body step and the first wheel step.
#[derive(Default)]
pub(crate) struct Blocks(Vec<Part>);
impl Blocks {
    pub fn take(&mut self, origin: Location, c: &engine::Collider, wheels: &[(Vec3, f64)]) {
        let bounds = c.compute_aabb();
        let middle = bounds.center();
        let half = bounds.half_extents().to_array();
        if !wheels
            .iter()
            .any(|(p, r)| (0..3).all(|i| (middle[i] - p[i]).abs() <= half[i] + r))
        {
            return;
        }
        let mut pose = *c.position();
        pose.translation -= middle;
        self.0.push(Part {
            centre: origin.translated(middle.to_array()),
            half,
            pose,
            shape: c.shared_shape().clone(),
        });
    }
    pub fn finish(self) -> Option<Box<dyn Obstacles>> {
        (!self.0.is_empty()).then(|| Box::new(self) as Box<dyn Obstacles>)
    }
}

impl Obstacles for Blocks {
    fn near(&self, at: Location, reach: f64) -> bool {
        self.0.iter().any(|part| part.within(at, reach).is_some())
    }
    fn contacts(
        &self,
        hub: Location,
        tyre: &Mould,
        axle: Vec3,
        travel: f64,
        send: &mut dyn FnMut(Vec3, Vec3),
    ) {
        let rubber = Rubber(tyre, axle);
        let reach = tyre.reach() + travel;
        for part in &self.0 {
            let Some(offset) = part.within(hub, reach) else {
                continue;
            };
            let mut pose = part.pose;
            pose.translation += engine::Vector::from_array(offset);
            let convex = part
                .shape
                .as_support_map()
                .expect("every solid piece is convex");
            if let Some(contact) = contact_support_map_support_map(&pose, &rubber, convex, travel) {
                // Parry reports each witness in its own axes. The tyre frame
                // is world aligned with the hub as origin.
                send(
                    (pose * contact.point2).to_array(),
                    (-contact.normal1).to_array(),
                );
            }
        }
    }
}
