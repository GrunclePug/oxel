//! Give the wheel solver the same convex pieces the rest of the body runs into.
//! Its support map follows the moving axle, including the shoulder. A cylinder
//! at ride height attached to the chassis cannot do either.
use oxel_ground::Location;
use oxel_systems::{Slot, math::*};
use oxel_vehicle::rigid::{Mould, Obstacles, SolidHit};
use rapier3d_f64::{
    parry::{query::details::contact_support_map_support_map, shape::SupportMap},
    prelude as engine,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

/// Bodies that cannot yield, including the foundations of built things.
/// Their other contacts (including with the chassis) stay in the engine.
pub(crate) fn fixed(body: &engine::RigidBody) -> bool {
    body.is_fixed()
        || (body.is_kinematic()
            && body.linvel() == engine::Vector::ZERO
            && body.angvel() == engine::Vector::ZERO)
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

#[derive(Clone, Copy)]
struct Push {
    alpha: f64,
    dv: Vec3,
    dw: Vec3,
}

struct MobileState {
    pushes: Vec<Push>,
}

/// Piecewise-constant integration of wheel pushes applied up to `alpha` in `[0, 1]`.
fn integrate_pushes(
    pushes: &[Push],
    alpha: f64,
    span: f64,
) -> (Vec3, engine::Rotation, Vec3, Vec3) {
    let mut t = 0.;
    let mut dv_sum = [0.; 3];
    let mut dw_sum = [0.; 3];
    let mut dp = [0.; 3];
    let mut drot = engine::Rotation::IDENTITY;
    let step = |dt: f64, dv: Vec3, dw: Vec3, dp: &mut Vec3, drot: &mut engine::Rotation| {
        if dt <= 0. {
            return;
        }
        *dp = add(*dp, scale(dv, dt));
        if norm(dw) * dt > 1e-12 {
            let spin =
                engine::Rotation::from_scaled_axis(engine::Vector::from_array(scale(dw, dt)));
            *drot = (spin * *drot).normalize();
        }
    };
    for p in pushes {
        if p.alpha > alpha {
            break;
        }
        step((p.alpha - t) * span, dv_sum, dw_sum, &mut dp, &mut drot);
        t = p.alpha;
        dv_sum = add(dv_sum, p.dv);
        dw_sum = add(dw_sum, p.dw);
    }
    step((alpha - t) * span, dv_sum, dw_sum, &mut dp, &mut drot);
    (dp, drot, dv_sum, dw_sum)
}

#[derive(Clone, Copy)]
struct Inertia {
    inv_mass: f64,
    axes: [Vec3; 3],
    principal: [f64; 3],
    inv_tensor: [Vec3; 3],
    round: bool,
}

struct Mobile {
    bubble: u32,
    slot: Slot,
    origin: Location,
    pos0: engine::Pose,
    pos1: engine::Pose,
    v0: Vec3,
    w0: Vec3,
    mass: Inertia,
    friction: f64,
    supports: Vec<Vec3>,
    shapes: Vec<(engine::Pose, engine::SharedShape)>,
    reach: f64,
    state: Mutex<MobileState>,
}

/// Completed wheel-induced delta for one mobile body over the tick.
pub(crate) struct Pushed {
    pub bubble: u32,
    pub slot: Slot,
    pub delta_p: Vec3,
    pub delta_rot: engine::Rotation,
    pub delta_v: Vec3,
    pub delta_w: Vec3,
}

fn mul_mat3(m: [Vec3; 3], v: Vec3) -> Vec3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

/// The short way round from one attitude to the other, as a rotation vector.
/// Both signs of a quaternion are the same attitude.
fn turned(from: engine::Rotation, to: engine::Rotation) -> Vec3 {
    let q = to * from.inverse();
    let q = if q.w < 0. { -q } else { q };
    q.to_scaled_axis().to_array()
}

/// Orthonormal basis of immovable support normals that oppose a push along `-normal`.
/// One square to the push counts as well: a tyre that climbs an upright face
/// presses it down along the face, and the floor bears that.
fn blocked_basis(supports: &[Vec3], normal: Vec3) -> ([Vec3; 3], usize) {
    let mut basis = [[0.; 3]; 3];
    let mut count = 0;
    for &u in supports {
        if dot(normal, u) < -1e-6 {
            continue;
        }
        let mut v = u;
        for b in &basis[..count] {
            v = sub(v, scale(*b, dot(v, *b)));
        }
        let len = norm(v);
        if len > 1e-4 {
            basis[count] = scale(v, 1. / len);
            count += 1;
            if count == 3 {
                break;
            }
        }
    }
    (basis, count)
}

fn project_out(mut v: Vec3, basis: &[Vec3]) -> Vec3 {
    for &b in basis {
        v = sub(v, scale(b, dot(v, b)));
    }
    v
}

impl Inertia {
    fn axis_inertia(&self, axis: Vec3) -> f64 {
        (0..3)
            .map(|k| {
                let p = dot(axis, self.axes[k]);
                p * p * self.principal[k]
            })
            .sum()
    }

    /// Velocity impulse response `(Δv, Δw)` matching [`Self::point_mobility`] exactly.
    /// Linear motion stays orthogonal to blocked supports; spheres roll freely,
    /// flat bodies resting on one support yaw only about its normal, and pinched
    /// bodies (`basis.len() >= 2`) do not rotate during the wheel step.
    fn response(&self, r: Vec3, basis: &[Vec3], impulse: Vec3) -> (Vec3, Vec3) {
        if self.inv_mass <= 0. || basis.len() >= 3 {
            return ([0.; 3], [0.; 3]);
        }
        let dv = scale(project_out(impulse, basis), self.inv_mass);
        let dw = match (basis.len(), self.round) {
            (0, _) | (1, true) => mul_mat3(self.inv_tensor, cross(r, impulse)),
            (1, false) => {
                let b = basis[0];
                let ib = self.axis_inertia(b);
                if ib.is_finite() && ib > 0. {
                    scale(b, dot(cross(b, r), impulse) / ib)
                } else {
                    [0.; 3]
                }
            }
            _ => [0.; 3],
        };
        (dv, dw)
    }

    /// Exact symmetric positive-semidefinite 3×3 point mobility at arm `r`.
    fn point_mobility(&self, r: Vec3, supports: &[Vec3], normal: Vec3) -> [Vec3; 3] {
        if self.inv_mass <= 0. {
            return [[0.; 3]; 3];
        }
        let (basis, count) = blocked_basis(supports, normal);
        if count >= 3 {
            return [[0.; 3]; 3];
        }
        let cols = [X, Y, Z].map(|e| {
            let (dv, dw) = self.response(r, &basis[..count], e);
            add(dv, cross(dw, r))
        });
        // Symmetric matrix; rows equal columns.
        [0, 1, 2].map(|row| [cols[0][row], cols[1][row], cols[2][row]])
    }
}

impl Mobile {
    fn state_at(&self, alpha: f64, span: f64, s: &MobileState) -> (engine::Pose, Vec3, Vec3) {
        let base_t = self.pos0.translation.lerp(self.pos1.translation, alpha);
        let base_r = self.pos0.rotation.slerp(self.pos1.rotation, alpha);
        if s.pushes.is_empty() {
            return (engine::Pose::from_parts(base_t, base_r), [0.; 3], [0.; 3]);
        }
        let (dp, drot, dv, dw) = integrate_pushes(&s.pushes, alpha, span);
        let pose = engine::Pose::from_parts(
            base_t + engine::Vector::from_array(dp),
            (drot * base_r).normalize(),
        );
        (pose, dv, dw)
    }
}

/// A batch of references to the collision shapes, lasting one tick. The guest
/// may change its local origin between the body step and the first wheel step.
pub(crate) struct Blocks {
    fixed: Vec<Part>,
    mobile: Vec<Mobile>,
    span: f64,
    current_alpha: AtomicU64,
}
impl Blocks {
    pub fn new(span: f64) -> Self {
        Self {
            fixed: Vec::new(),
            mobile: Vec::new(),
            span,
            current_alpha: AtomicU64::new(0_f64.to_bits()),
        }
    }
    fn alpha(&self) -> f64 {
        f64::from_bits(self.current_alpha.load(Ordering::Relaxed))
    }
    pub fn take_fixed(&mut self, origin: Location, c: &engine::Collider, wheels: &[(Vec3, f64)]) {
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
        self.fixed.push(Part {
            centre: origin.translated(middle.to_array()),
            half,
            pose,
            shape: c.shared_shape().clone(),
        });
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "collects one body snapshot into the tick batch"
    )]
    pub fn take_mobile(
        &mut self,
        bubble: u32,
        origin: Location,
        slot: Slot,
        entry: &crate::yard::Entry,
        body: &engine::RigidBody,
        colliders: &engine::ColliderSet,
        pos0: engine::Pose,
        supports: Vec<Vec3>,
    ) {
        let local_com = entry.solver_weight().local_com;
        let to_com = |pose: engine::Pose| {
            engine::Pose::from_parts(pose.translation + pose.rotation * local_com, pose.rotation)
        };
        let pos0 = to_com(pos0);
        let pos1 = to_com(*body.position());
        let mut shapes = Vec::with_capacity(body.colliders().len());
        let mut reach = 0_f64;
        for &handle in body.colliders() {
            let c = &colliders[handle];
            let mut local = *c.position_wrt_parent().unwrap_or(&engine::Pose::IDENTITY);
            local.translation -= local_com;
            let aabb = c.shape().compute_aabb(&local);
            let corner = aabb.mins.abs().max(aabb.maxs.abs());
            reach = reach.max(corner.length());
            shapes.push((local, c.shared_shape().clone()));
        }
        if shapes.is_empty() {
            return;
        }
        let round = shapes.len() == 1 && shapes[0].1.as_ball().is_some();
        let mass = if entry.led.is_some() || entry.weight.mass() <= 0. {
            Inertia {
                inv_mass: 0.,
                axes: [X, Y, Z],
                principal: [f64::INFINITY; 3],
                inv_tensor: [[0.; 3]; 3],
                round,
            }
        } else {
            let turn = pos1.rotation.to_array();
            let axes = [X, Y, Z].map(|a| {
                rotate(
                    turn,
                    entry
                        .weight
                        .principal_inertia_local_frame
                        .mul_vec3(engine::Vector::from_array(a))
                        .to_array(),
                )
            });
            let ease = entry.weight.inv_principal_inertia.to_array();
            let principal = ease.map(|e| if e > 0. { 1. / e } else { f64::INFINITY });
            let inv_tensor = [0, 1, 2].map(|r| {
                [0, 1, 2].map(|s| (0..3).map(|k| axes[k][r] * axes[k][s] * ease[k]).sum())
            });
            Inertia {
                inv_mass: 1. / entry.weight.mass(),
                axes,
                principal,
                inv_tensor,
                round,
            }
        };
        self.mobile.push(Mobile {
            bubble,
            slot,
            origin,
            pos0,
            pos1,
            v0: body.linvel().to_array(),
            w0: body.angvel().to_array(),
            mass,
            friction: entry.solid.friction,
            supports,
            shapes,
            reach,
            state: Mutex::new(MobileState { pushes: Vec::new() }),
        });
    }
    pub fn finish(self) -> Option<Arc<Self>> {
        (!self.fixed.is_empty() || !self.mobile.is_empty()).then(|| Arc::new(self))
    }
    pub fn drain_pushed(&self) -> Vec<Pushed> {
        let mut out = Vec::new();
        for m in &self.mobile {
            let mut s = m.state.lock().expect("mobile obstacle state");
            if s.pushes.is_empty() {
                continue;
            }
            let (delta_p, delta_rot, delta_v, delta_w) = integrate_pushes(&s.pushes, 1., self.span);
            out.push(Pushed {
                bubble: m.bubble,
                slot: m.slot,
                delta_p,
                delta_rot,
                delta_v,
                delta_w,
            });
            s.pushes.clear();
        }
        out
    }
}

/// Shared handle handed to [`oxel_ground::Land::set_obstacles`].
pub(crate) struct Shared(pub Arc<Blocks>);

impl Obstacles for Shared {
    fn near(&self, at: Location, reach: f64) -> bool {
        if self
            .0
            .fixed
            .iter()
            .any(|part| part.within(at, reach).is_some())
        {
            return true;
        }
        let alpha = self.0.alpha();
        self.0.mobile.iter().any(|m| {
            if m.origin.chart != at.chart {
                return false;
            }
            let s = m.state.lock().expect("mobile obstacle state");
            let (pose, _, _) = m.state_at(alpha, self.0.span, &s);
            let centre = m.origin.translated(pose.translation.to_array());
            let offset = centre.relative_to(at);
            (0..3).all(|i| offset[i].abs() <= m.reach + reach)
        })
    }
    fn moves(&self) -> bool {
        !self.0.mobile.is_empty()
    }
    fn moving_near(&self, at: Location, reach: f64) -> bool {
        self.0.mobile.iter().any(|m| {
            if m.origin.chart != at.chart {
                return false;
            }
            let s = m.state.lock().expect("mobile obstacle state");
            if m.pos0 == m.pos1 && s.pushes.is_empty() {
                return false;
            }
            // Cover the whole tick, regardless of where another vehicle
            // left the clock. Each push can carry the centre farther.
            let [a, b] = [m.pos0.translation, m.pos1.translation];
            let point = engine::Vector::from_array(at.relative_to(m.origin));
            let nearest = point.clamp(a.min(b), a.max(b));
            let extra: f64 = s.pushes.iter().map(|p| norm(p.dv) * (1. - p.alpha)).sum();
            (point - nearest).abs().max_element() <= reach + m.reach + self.0.span * extra
        })
    }
    fn advance(&self, alpha: f64) {
        self.0
            .current_alpha
            .store(alpha.clamp(0., 1.).to_bits(), Ordering::Relaxed);
    }
    fn contacts(
        &self,
        hub: Location,
        tyre: &Mould,
        axle: Vec3,
        travel: f64,
        send: &mut dyn FnMut(SolidHit),
    ) {
        let rubber = Rubber(tyre, axle);
        let reach = tyre.reach() + travel;
        for part in &self.0.fixed {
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
                send(SolidHit {
                    arm: (pose * contact.point2).to_array(),
                    normal: (-contact.normal1).to_array(),
                    body: None,
                    velocity: [0.; 3],
                    drift: [0.; 3],
                    spin: [0.; 3],
                    mobility: [[0.; 3]; 3],
                    friction: None,
                });
            }
        }
        let alpha = self.0.alpha();
        for (id, m) in self.0.mobile.iter().enumerate() {
            if m.origin.chart != hub.chart {
                continue;
            }
            let (body_pose, s_dv, s_dw) = {
                let s = m.state.lock().expect("mobile obstacle state");
                m.state_at(alpha, self.0.span, &s)
            };
            let inv_span = if self.0.span > 0. {
                1. / self.0.span
            } else {
                0.
            };
            let base_v = scale(
                (m.pos1.translation - m.pos0.translation).to_array(),
                inv_span,
            );
            let base_w = scale(turned(m.pos0.rotation, m.pos1.rotation), inv_span);
            let com = m.origin.translated(body_pose.translation.to_array());
            let rel_com = com.relative_to(hub);
            let pad = reach + m.reach;
            if (0..3).any(|i| rel_com[i].abs() > pad) {
                continue;
            }
            let com_in_hub =
                engine::Pose::from_parts(engine::Vector::from_array(rel_com), body_pose.rotation);
            for (local, shape) in &m.shapes {
                let pose = com_in_hub * *local;
                let convex = shape.as_support_map().expect("every solid piece is convex");
                if let Some(contact) =
                    contact_support_map_support_map(&pose, &rubber, convex, travel)
                {
                    let arm = (pose * contact.point2).to_array();
                    let normal = (-contact.normal1).to_array();
                    let r = sub(arm, rel_com);
                    let (basis, count) = blocked_basis(&m.supports, normal);
                    let mut v_phys = add(m.v0, s_dv);
                    for &b in &basis[..count] {
                        let vn = dot(v_phys, b);
                        if vn < 0. {
                            v_phys = sub(v_phys, scale(b, vn));
                        }
                    }
                    let velocity = add(v_phys, cross(add(m.w0, s_dw), r));
                    let spin = add(base_w, s_dw);
                    let drift = add(add(base_v, s_dv), cross(spin, r));
                    let mobility = m.mass.point_mobility(r, &m.supports, normal);
                    send(SolidHit {
                        arm,
                        normal,
                        body: Some(id),
                        velocity,
                        drift,
                        spin,
                        mobility,
                        friction: Some(m.friction),
                    });
                }
            }
        }
    }
    fn push(&self, body: usize, point: Location, normal: Vec3, impulse: Vec3) -> Vec3 {
        let Some(m) = self.0.mobile.get(body) else {
            return [0.; 3];
        };
        if m.mass.inv_mass <= 0. {
            return [0.; 3];
        }
        let alpha = self.0.alpha();
        let mut s = m.state.lock().expect("mobile obstacle state");
        let (body_pose, _, _) = m.state_at(alpha, self.0.span, &s);
        let com = m.origin.translated(body_pose.translation.to_array());
        let r = point.relative_to(com);
        let (basis, count) = blocked_basis(&m.supports, normal);
        let (dv, dw) = m.mass.response(r, &basis[..count], impulse);
        let idx = s.pushes.partition_point(|p| p.alpha <= alpha);
        s.pushes.insert(idx, Push { alpha, dv, dw });
        dw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_mobility_matches_push_and_is_symmetric() {
        let q = turn(unit_or([1., 2., 3.], Y), 0.7);
        let axes = [X, Y, Z].map(|a| rotate(q, a));
        let principal = [0.4, 0.9, 1.3];
        let ease = principal.map(|i| 1. / i);
        let inv_tensor = [0, 1, 2]
            .map(|r| [0, 1, 2].map(|s| (0..3).map(|k| axes[k][r] * axes[k][s] * ease[k]).sum()));
        let r = [0.05, 0.06, -0.11];
        let normal = unit_or([0.1, 0.7, -0.7], Y);
        let impulse = [3.5, -14., 9.2];
        for (supports, round) in [
            (vec![], false),
            (vec![Y], true),
            (vec![Y], false),
            (vec![Y, [0., 0., -1.]], false),
        ] {
            let body = Inertia {
                inv_mass: 0.05,
                axes,
                principal,
                inv_tensor,
                round,
            };
            let m = body.point_mobility(r, &supports, normal);
            for i in 0..3 {
                for j in 0..3 {
                    assert!((m[i][j] - m[j][i]).abs() < 1e-12, "asymmetric M[{i}][{j}]");
                }
            }
            let (basis, count) = blocked_basis(&supports, normal);
            let (dv, dw) = body.response(r, &basis[..count], impulse);
            let actual = add(dv, cross(dw, r));
            let predicted = mul_mat3(m, impulse);
            for k in 0..3 {
                assert!(
                    (actual[k] - predicted[k]).abs() < 1e-12,
                    "mismatch on axis {k}: {actual:?} vs {predicted:?}"
                );
            }
            if supports.len() == 1 && !round {
                assert!(dv[1].abs() < 1e-12 && dw[0].abs() < 1e-12 && dw[2].abs() < 1e-12);
            }
        }
        // A radial normal impulse on a sphere resting on the floor adds zero spin.
        let r_ball = scale(normal, 0.06);
        let (basis, count) = blocked_basis(&[Y], normal);
        let sphere = Inertia {
            inv_mass: 0.1,
            axes: [X, Y, Z],
            principal: [0.0144; 3],
            inv_tensor: [
                [1. / 0.0144, 0., 0.],
                [0., 1. / 0.0144, 0.],
                [0., 0., 1. / 0.0144],
            ],
            round: true,
        };
        let (_, dw) = sphere.response(r_ball, &basis[..count], scale(normal, -10.));
        assert!(norm(dw) < 1e-12, "spurious sphere spin {dw:?}");
    }

    #[test]
    fn either_sign_of_an_attitude_is_the_same_turn() {
        let from = engine::Rotation::from_axis_angle(engine::Vector::new(0.6, 0.8, 0.), 3.1);
        let to = engine::Rotation::from_axis_angle(engine::Vector::Z, 0.01) * from;
        for to in [to, -to] {
            let by = turned(from, to);
            assert!(norm(sub(by, [0., 0., 0.01])) < 1e-9, "{by:?}");
        }
    }

    #[test]
    fn a_tyre_that_climbs_an_upright_face_does_not_press_the_block_into_the_floor() {
        let block = Inertia {
            inv_mass: 0.02,
            axes: [X, Y, Z],
            principal: [2.; 3],
            inv_tensor: [[0.5, 0., 0.], [0., 0.5, 0.], [0., 0., 0.5]],
            round: false,
        };
        let face = [0., 0., -1.];
        let (basis, count) = blocked_basis(&[Y], face);
        let (dv, dw) = block.response([0.1, 0.1, -0.3], &basis[..count], [0., -900., 2000.]);
        assert!(dv[1].abs() < 1e-12 && dv[2] > 39., "{dv:?}");
        assert!(dw[0].abs() < 1e-12 && dw[2].abs() < 1e-12, "{dw:?}");
        // What it stands against on the other side does not hold it back.
        assert_eq!(blocked_basis(&[[0., 0., 1.]], face).1, 0);
    }

    fn rolling_ball() -> Mobile {
        Mobile {
            bubble: 1,
            slot: Slot::fixed(7),
            origin: Location::ZERO,
            pos0: engine::Pose::from_translation(engine::Vector::new(0., 0., 0.)),
            pos1: engine::Pose::from_translation(engine::Vector::new(0.4, 0., 0.)),
            v0: [10., 0., 0.],
            w0: [0.; 3],
            mass: Inertia {
                inv_mass: 0.1,
                axes: [X, Y, Z],
                principal: [1.; 3],
                inv_tensor: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                round: true,
            },
            friction: 0.5,
            supports: vec![],
            shapes: vec![(engine::Pose::IDENTITY, engine::SharedShape::ball(0.1))],
            reach: 0.1,
            state: Mutex::new(MobileState { pushes: Vec::new() }),
        }
    }

    #[test]
    fn a_parked_vehicle_wakes_only_for_motion_in_reach() {
        let mut blocks = Blocks::new(0.04);
        let mut still = rolling_ball();
        still.pos1 = still.pos0;
        still.v0 = [0.; 3];
        let mut away = rolling_ball();
        away.slot = Slot::fixed(8);
        away.origin = Location::new(4., 0., 0.);
        blocks.mobile.extend([still, away]);
        let shared = Shared(blocks.finish().expect("two balls"));
        assert!(shared.moves() && shared.near(Location::ZERO, 1.));
        assert!(!shared.moving_near(Location::ZERO, 1.));
        assert!(shared.moving_near(Location::new(4.49, 0., 0.), 0.));
        // Another wheel sets the nearer ball rolling in this very tick.
        shared.push(0, Location::ZERO, X, scale(X, 10.));
        assert!(shared.moving_near(Location::new(0.12, 0., 0.), 0.));
    }

    #[test]
    fn multi_vehicle_advance_and_push_stays_causal() {
        let span = 0.04;
        let blocks = Arc::new(Blocks {
            fixed: Vec::new(),
            mobile: vec![rolling_ball()],
            span,
            current_alpha: AtomicU64::new(0_f64.to_bits()),
        });
        let shared = Shared(blocks.clone());
        let pose_x = |alpha: f64| {
            shared.advance(alpha);
            let s = blocks.mobile[0].state.lock().expect("state");
            blocks.mobile[0]
                .state_at(blocks.alpha(), span, &s)
                .0
                .translation
                .x
        };
        // Vehicle 1 steps to end of tick and pushes at alpha = 0.5 (dv_x = +2 m/s).
        assert!((pose_x(0.25) - 0.1).abs() < 1e-12);
        assert!((pose_x(0.5) - 0.2).abs() < 1e-12);
        shared.push(
            0,
            Location::ZERO.translated([0.2, 0., 0.]),
            [1., 0., 0.],
            [20., 0., 0.],
        );
        assert!((pose_x(0.875) - (0.35 + 2. * 0.375 * span)).abs() < 1e-12);
        // Vehicle 2 starts a fresh substep loop at alpha = 0.125: must see the start
        // of the tick (not stuck at 0.875) and must not see vehicle 1's future push.
        assert!((pose_x(0.125) - 0.05).abs() < 1e-12);
        // Vehicle 2 pushes at alpha = 0.25 (dv_z = +3 m/s).
        shared.advance(0.25);
        shared.push(
            0,
            Location::ZERO.translated([0.1, 0., 0.]),
            [0., 0., 1.],
            [0., 0., 30.],
        );
        let drained = blocks.drain_pushed();
        assert_eq!(drained.len(), 1);
        assert!((drained[0].delta_v[0] - 2.).abs() < 1e-12);
        assert!((drained[0].delta_v[2] - 3.).abs() < 1e-12);
        assert!((drained[0].delta_p[0] - 2. * 0.5 * span).abs() < 1e-12);
        assert!((drained[0].delta_p[2] - 3. * 0.75 * span).abs() < 1e-12);
    }

    #[test]
    fn coated_body_wheel_contacts_and_pushes_use_center_of_mass() {
        use crate::{Bodies, Pose, Shape, Solid};
        use oxel_ground::{Column, Domain};
        use oxel_vehicle::build::Tyre;

        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            height: -5.,
            ..Column::default()
        });
        let bodies = Bodies::join(&mut world);
        let slot = bodies.add(
            &mut world,
            Solid::new(Shape::cuboid([0.5; 3]), 100.),
            Pose::at(Location::new(0., 2., 0.)),
        );
        // Add a 100 kg coat centered at local [+0.4, 0, 0], shifting CoM by +0.2 m along X
        // while keeping the solver frame origin fixed at [0, 0, 0].
        let coat_kg = 100.;
        bodies.weigh(
            &mut world,
            slot,
            coat_kg,
            [0.4 * coat_kg, 0., 0.],
            [4., 16., 16., 0., 0., 0.],
        );
        let span = 0.04;
        let (bubble_id, origin, true_com, solver_origin, blocks) = {
            let mut yard = world.graph_mut().edit(&bodies.yard);
            let (bubble_id, handle) = {
                let entry = yard.entries.get(slot).expect("body exists");
                (entry.bubble, entry.handle)
            };
            {
                let body = &mut yard.bubbles.get_mut(&bubble_id).unwrap().world.bodies[handle];
                body.set_linvel(engine::Vector::ZERO, true);
                body.set_angvel(engine::Vector::new(0., 0., 2.), true);
            }
            let bubble = &yard.bubbles[&bubble_id];
            let entry = yard.entries.get(slot).expect("body exists");
            let body = &bubble.world.bodies[handle];
            let true_com = bubble.origin.translated(body.center_of_mass().to_array());
            let solver_origin = bubble.origin.translated(body.translation().to_array());
            assert!(
                (true_com.relative_to(solver_origin)[0] - 0.2).abs() < 1e-9,
                "coat should shift CoM by +0.2 m along X"
            );
            let mut blocks = Blocks::new(span);
            blocks.take_mobile(
                bubble_id,
                bubble.origin,
                slot,
                entry,
                body,
                &bubble.world.colliders,
                *body.position(),
                vec![],
            );
            (
                bubble_id,
                bubble.origin,
                true_com,
                solver_origin,
                blocks.finish().expect("mobile block"),
            )
        };
        let shared = Shared(blocks.clone());
        shared.advance(0.5);

        // 1. Contact kinematics: a tyre touching the +Z face near true_com.x should report
        // velocity v_com + w x (arm - true_com), NOT w x (arm - solver_origin).
        let mould = Mould::of(&Tyre::default());
        let hub = solver_origin.translated([0.2, 0., 0.5 + mould.tyre().radius - 0.01]);
        let mut hits = Vec::new();
        shared.contacts(hub, &mould, X, 0.05, &mut |hit| hits.push(hit));
        assert!(!hits.is_empty(), "tyre should contact the +Z face");
        for hit in &hits {
            let contact_world = hub.translated(hit.arm);
            let r_true = contact_world.relative_to(true_com);
            let expected_v = cross([0., 0., 2.], r_true);
            assert!(
                norm(sub(hit.velocity, expected_v)) < 1e-6,
                "contact velocity {:?} should match w x r_com {:?} (r_com={r_true:?})",
                hit.velocity,
                expected_v
            );
        }

        // 2. Push through the true CoM must add zero angular velocity.
        let dw_com = shared.push(0, true_com, [0., 0., 1.], [0., 0., 50.]);
        assert!(
            norm(dw_com) < 1e-12,
            "push through true CoM must not spin the body: dw={dw_com:?}"
        );

        // 3. Off-CoM push integrated back via apply_wheel_push must translate the true CoM
        // by delta_p rather than pivoting about the solver origin.
        let off_com = true_com.translated([0., 0., 0.5]);
        let dw_off = shared.push(0, off_com, [1., 0., 0.], [200., 0., 0.]);
        assert!(norm(dw_off) > 0.1, "off-CoM push should induce spin");
        let mut drained = blocks.drain_pushed();
        assert_eq!(drained.len(), 1);
        let pushed = drained.remove(0);
        let expected_com = true_com.translated(pushed.delta_p);
        let mut yard = world.graph_mut().edit(&bodies.yard);
        let yard = &mut *yard;
        let bubble = yard.bubbles.get_mut(&bubble_id).expect("bubble");
        bubble.apply_wheel_push(&mut yard.entries, pushed, span);
        let handle = yard.entries.get(slot).unwrap().handle;
        let after_com = origin.translated(bubble.world.bodies[handle].center_of_mass().to_array());
        let err = norm(after_com.relative_to(expected_com));
        assert!(
            err < 1e-9,
            "apply_wheel_push shifted CoM by {err} m away from expected delta_p"
        );
    }
}
