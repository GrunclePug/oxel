//! Keep the downhill end of a tilted body on the ground.
use rapier3d_f64::{
    geometry::{ContactData, ContactManifold, ContactManifoldData},
    math::{Pose, Vector},
    parry::{
        query::{
            ClosestPoints, Contact, ContactManifoldsWorkspace, DefaultQueryDispatcher,
            NonlinearRigidMotion, PersistentQueryDispatcher, QueryDispatcher, ShapeCastHit,
            ShapeCastOptions, ShapeDistance, ShapeIntersection, TrackedContact, Unsupported,
            details::{NormalConstraints, contact_manifolds_heightfield_shape_shapes},
        },
        shape::{PackedFeatureId, Shape, Triangle},
    },
};

/// Use the solver's penetration tolerance for missing contacts too.
pub(crate) struct Ground {
    pub tolerance: f64,
}

impl PersistentQueryDispatcher<ContactManifoldData, ContactData> for Ground {
    fn contact_manifolds(
        &self,
        pose: &Pose,
        a: &dyn Shape,
        b: &dyn Shape,
        prediction: f64,
        contacts: &mut Vec<ContactManifold>,
        workspace: &mut Option<ContactManifoldsWorkspace>,
    ) -> Result<(), Unsupported> {
        if (a.as_heightfield().is_some() && b.as_support_map().is_some())
            || (b.as_heightfield().is_some() && a.as_support_map().is_some())
        {
            contact_manifolds_heightfield_shape_shapes(
                self, pose, a, b, prediction, contacts, workspace,
            );
            Ok(())
        } else {
            DefaultQueryDispatcher.contact_manifolds(pose, a, b, prediction, contacts, workspace)
        }
    }

    fn contact_manifold_convex_convex(
        &self,
        pose: &Pose,
        a: &dyn Shape,
        b: &dyn Shape,
        first: Option<&dyn NormalConstraints>,
        second: Option<&dyn NormalConstraints>,
        prediction: f64,
        contacts: &mut ContactManifold,
    ) -> Result<(), Unsupported> {
        DefaultQueryDispatcher
            .contact_manifold_convex_convex(pose, a, b, first, second, prediction, contacts)?;
        if let Some(face) = a.as_triangle() {
            support(face, b, *pose, false, self.tolerance, contacts);
        } else if let Some(face) = b.as_triangle() {
            support(face, a, pose.inverse(), true, self.tolerance, contacts);
        }
        Ok(())
    }
}

/// Parry clips at most four consecutive corners of a hull face. When it
/// corrects the normal at an internal edge it also drops the original
/// witness point. The whole low end of a broad face can then go missing.
/// Give the solver the true support point if it lies under this triangle.
fn support(
    face: &Triangle,
    body: &dyn Shape,
    pose: Pose,
    flipped: bool,
    tolerance: f64,
    contacts: &mut ContactManifold,
) {
    let (Some(up), Some(shape)) = (face.normal(), body.as_support_map()) else {
        return;
    };
    let down = pose.rotation.inverse() * -up;
    let own = shape.local_support_point_toward(down);
    let at = pose * own;
    let dist = (at - face.a).dot(up);
    if dist >= -tolerance || contacts.points.iter().any(|p| p.dist <= dist + tolerance) {
        return;
    }
    let ground = at - up * dist;
    for (a, b) in [(face.a, face.b), (face.b, face.c), (face.c, face.a)] {
        if (b - a).cross(ground - a).dot(up) < 0. {
            return;
        }
    }
    (contacts.local_n1, contacts.local_n2) = if flipped { (down, up) } else { (up, down) };
    // All points in the manifold share the face normal now.
    if !contacts.points.is_empty() {
        let relative = if flipped { pose.inverse() } else { pose };
        contacts.update_separations(&relative);
    }
    contacts.points.push(TrackedContact::flipped(
        ground,
        own,
        PackedFeatureId::face(0),
        PackedFeatureId::UNKNOWN,
        dist,
        flipped,
    ));
}

// All queries other than the persistent contacts above stay with Parry.
macro_rules! forward {
    ($name:ident($($arg:ident: $ty:ty),* $(,)?) -> $result:ty) => {
        fn $name(&self, $($arg: $ty),*) -> Result<$result, Unsupported> {
            DefaultQueryDispatcher.$name($($arg),*)
        }
    };
}
impl QueryDispatcher for Ground {
    forward!(intersection_test(pose: &Pose, a: &dyn Shape, b: &dyn Shape) -> ShapeIntersection);
    forward!(distance(pose: &Pose, a: &dyn Shape, b: &dyn Shape) -> ShapeDistance);
    forward!(
        contact(pose: &Pose, a: &dyn Shape, b: &dyn Shape, prediction: f64) -> Option<Contact>
    );
    forward!(
        closest_points(pose: &Pose, a: &dyn Shape, b: &dyn Shape, limit: f64) -> ClosestPoints
    );
    forward!(
        cast_shapes(
            pose: &Pose,
            velocity: Vector,
            a: &dyn Shape,
            b: &dyn Shape,
            options: ShapeCastOptions,
        ) -> Option<ShapeCastHit>
    );
    forward!(
        cast_shapes_nonlinear(
            ma: &NonlinearRigidMotion,
            a: &dyn Shape,
            mb: &NonlinearRigidMotion,
            b: &dyn Shape,
            start: f64,
            end: f64,
            stop: bool,
        ) -> Option<ShapeCastHit>
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use rapier3d_f64::parry::shape::Ball;

    /// The anchors belong to different frames. A contact must also stay
    /// within its triangle, or the bank would continue over a pit.
    #[test]
    fn a_missing_contact_belongs_to_the_triangle_under_it() {
        let face = Triangle::new(Vector::ZERO, Vector::Z, Vector::X);
        let ball = Ball::new(0.1);
        for flipped in [false, true] {
            let mut contacts = ContactManifold::new();
            let outside = Pose::translation(0.75, 0.08, 0.75);
            support(&face, &ball, outside, flipped, 0.005, &mut contacts);
            assert!(contacts.points.is_empty());
            let inside = Pose::translation(0.25, 0.08, 0.25);
            for _ in 0..2 {
                support(&face, &ball, inside, flipped, 0.005, &mut contacts);
            }
            assert_eq!(contacts.points.len(), 1);
            let p = contacts.points[0];
            let (ground, own, up) = if flipped {
                (p.local_p2, p.local_p1, contacts.local_n2)
            } else {
                (p.local_p1, p.local_p2, contacts.local_n1)
            };
            assert_eq!(up, Vector::Y);
            assert_eq!(ground, Vector::new(0.25, 0., 0.25));
            assert!((p.dist + 0.02).abs() < 1e-12);
            assert_eq!(inside * own, ground + up * p.dist);
        }
    }
}
