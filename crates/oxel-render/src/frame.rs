//! Stage 1: interpolate two snapshots into the frame to draw (SPEC 7.2).

use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    Attached, CameraState, Environment, Instance, InstanceFlags, PointLight, Snapshot, Tick,
};

/// What one rendered frame shows: the interpolated camera and instances.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// The later snapshot's tick.
    pub tick: Tick,
    /// Interpolation factor between the snapshots, 0 to 1.
    pub alpha: f64,
    /// The render tick skinned bodies are posed at: the earlier snapshot's
    /// tick, `alpha` of the way to the later one's (SPEC 5.15).
    pub sample_tick: f64,
    /// The last whole tick the frame has reached: the later snapshot's at
    /// alpha 1, the earlier one's before. Stepped animation bands snap it
    /// with integer arithmetic (SPEC 7.9).
    pub whole_tick: Tick,
    /// Interpolated camera.
    pub camera: CameraState,
    /// Interpolated world instances, in key order.
    pub instances: Vec<Instance>,
    /// Viewmodel instances from the later snapshot.
    pub viewmodel: Vec<Instance>,
    /// Bone-attached instances from the later snapshot: their offsets are
    /// in their bones' frames, and the bodies they hang from interpolate.
    pub attached: Vec<Attached>,
    /// Interpolated lights, in key order.
    pub lights: Vec<PointLight>,
    /// The later snapshot's environment.
    pub environment: Environment,
}

impl Frame {
    /// Interpolates from `prev` (alpha 0) to `curr` (alpha 1).
    ///
    /// Instances are matched by key. An instance only in `curr`, or flagged
    /// [`InstanceFlags::TELEPORTED`], is drawn where `curr` has it; one only in
    /// `prev` isn't drawn. A skinned instance carries `curr`'s animation
    /// state, which the renderer samples at [`Frame::sample_tick`].
    pub fn interpolate(prev: &Snapshot, curr: &Snapshot, alpha: f64) -> Self {
        let alpha = alpha.clamp(0.0, 1.0);
        // At alpha 1 the frame is exactly `curr`, so a screenshot at tick t shows tick t's state.
        let exact = alpha >= 1.0;
        let mut instances = Vec::with_capacity(curr.instances.len());
        let mut old = prev.instances.iter().peekable();
        for new in &curr.instances {
            while old.next_if(|o| o.key < new.key).is_some() {}
            let matched = old.next_if(|o| o.key == new.key);
            let inst = match matched {
                // Unmoved instances keep their exact transform, so anything keyed on it
                // (the shadow cache) sees no change between ticks.
                Some(o) if o.pos == new.pos && o.rot == new.rot && o.scale == new.scale => *new,
                Some(o) if !exact && !new.flags.contains(InstanceFlags::TELEPORTED) => Instance {
                    pos: o.pos.lerp(new.pos, alpha),
                    rot: o.rot.slerp(new.rot, alpha),
                    scale: lerp32(o.scale, new.scale, alpha),
                    ..*new
                },
                _ => *new,
            };
            instances.push(inst);
        }
        // Ticks stay far below 2^52, where u64 to f64 is exact.
        let (from, to) = (prev.tick.0 as f64, curr.tick.0 as f64);
        Self {
            tick: curr.tick,
            alpha,
            sample_tick: if exact {
                to
            } else {
                from + (to - from) * alpha
            },
            whole_tick: if exact { curr.tick } else { prev.tick },
            camera: if exact || curr.camera_cut {
                curr.camera
            } else {
                camera_lerp(&prev.camera, &curr.camera, alpha)
            },
            instances,
            viewmodel: curr.viewmodel.clone(),
            attached: curr.attached.clone(),
            lights: curr
                .lights
                .iter()
                .map(|new| match prev.lights.iter().find(|o| o.key == new.key) {
                    Some(o) if !exact && o.pos != new.pos => PointLight {
                        pos: o.pos.lerp(new.pos, alpha),
                        ..*new
                    },
                    _ => *new,
                })
                .collect(),
            environment: curr.environment,
        }
    }
}

fn lerp32(a: f32, b: f32, t: f64) -> f32 {
    // `t` is in [0, 1]; f32 precision is plenty for scale.
    let t = t as f32;
    a + (b - a) * t
}

/// Shortest-way angle interpolation, so a yaw wrapping from +pi to -pi doesn't spin.
fn angle_lerp(a: f64, b: f64, t: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let mut d = (b - a) % tau;
    if d > std::f64::consts::PI {
        d -= tau;
    } else if d < -std::f64::consts::PI {
        d += tau;
    }
    a + d * t
}

fn camera_lerp(a: &CameraState, b: &CameraState, t: f64) -> CameraState {
    CameraState {
        pos: a.pos.lerp(b.pos, t),
        yaw: angle_lerp(a.yaw, b.yaw, t),
        pitch: a.pitch + (b.pitch - a.pitch) * t,
        roll: angle_lerp(a.roll, b.roll, t),
        vfov: a.vfov + (b.vfov - a.vfov) * t,
    }
}

/// An instance transform relative to the camera, in f32 (SPEC section 4).
pub(crate) fn relative(
    inst: &Instance,
    eye: DVec3,
) -> (oxel_core::glam::Vec3, oxel_core::glam::Quat) {
    let offset: DVec3 = inst.pos - eye;
    let rot: DQuat = inst.rot;
    (offset.as_vec3(), rot.as_quat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_asset::ModelId;
    use oxel_core::EntityKey;

    fn inst(key: u64, x: f64, flags: InstanceFlags) -> Instance {
        Instance {
            key: EntityKey(key),
            model: ModelId(0),
            pos: DVec3::new(x, 0.0, 0.0),
            rot: DQuat::IDENTITY,
            scale: 1.0,
            flags,
            fade: 0,
            skinned: None,
        }
    }

    #[test]
    fn interpolates_matching_keys() {
        let none = InstanceFlags::default();
        let prev = Snapshot {
            instances: vec![inst(1, 0.0, none), inst(2, 0.0, none), inst(4, 0.0, none)],
            ..Default::default()
        };
        let curr = Snapshot {
            tick: Tick(5),
            instances: vec![
                inst(2, 10.0, none),
                inst(3, 10.0, none),
                inst(4, 10.0, InstanceFlags::TELEPORTED),
            ],
            ..Default::default()
        };
        let f = Frame::interpolate(&prev, &curr, 0.25);
        let got: Vec<(u64, f64)> = f.instances.iter().map(|i| (i.key.0, i.pos.x)).collect();
        assert_eq!(got, [(2, 2.5), (3, 10.0), (4, 10.0)]);
        assert_eq!(f.tick, Tick(5));
    }

    #[test]
    fn camera_interpolates_and_cuts() {
        let pi = std::f64::consts::PI;
        let a = Snapshot {
            camera: CameraState {
                pos: DVec3::ZERO,
                yaw: pi - 0.1,
                pitch: 0.2,
                roll: 0.0,
                vfov: 1.0,
            },
            ..Default::default()
        };
        let mut b = Snapshot {
            camera: CameraState {
                pos: DVec3::new(2.0, 0.0, 0.0),
                yaw: -pi + 0.1,
                pitch: 0.4,
                roll: 0.2,
                vfov: 1.2,
            },
            ..Default::default()
        };
        let mid = Frame::interpolate(&a, &b, 0.5).camera;
        assert!((mid.yaw - pi).abs() < 1e-12, "{}", mid.yaw);
        assert!((mid.pitch - 0.3).abs() < 1e-12);
        assert!((mid.roll - 0.1).abs() < 1e-12);
        assert!((mid.vfov - 1.1).abs() < 1e-12);
        assert_eq!(mid.pos, DVec3::new(1.0, 0.0, 0.0));
        assert_eq!(Frame::interpolate(&a, &b, 1.0).camera, b.camera);
        assert_eq!(
            Frame::interpolate(&a, &b, 7.0).camera,
            b.camera,
            "alpha clamps"
        );
        b.camera_cut = true;
        assert_eq!(Frame::interpolate(&a, &b, 0.5).camera, b.camera);
    }

    #[test]
    fn rotations_slerp() {
        let none = InstanceFlags::default();
        let mut p = inst(1, 0.0, none);
        let mut c = inst(1, 0.0, none);
        p.rot = DQuat::from_rotation_y(0.0);
        c.rot = DQuat::from_rotation_y(1.0);
        let prev = Snapshot {
            instances: vec![p],
            ..Default::default()
        };
        let curr = Snapshot {
            instances: vec![c],
            ..Default::default()
        };
        let f = Frame::interpolate(&prev, &curr, 0.5);
        let want = DQuat::from_rotation_y(0.5);
        assert!(f.instances[0].rot.angle_between(want) < 1e-9);
    }

    /// Bodies are posed at the render tick: the earlier snapshot's tick,
    /// alpha of the way to the later one's; at alpha 1, exactly the later one.
    #[test]
    fn sample_tick_is_the_render_tick() {
        let prev = Snapshot {
            tick: Tick(10),
            ..Default::default()
        };
        let curr = Snapshot {
            tick: Tick(11),
            ..Default::default()
        };
        let cases = [
            (0.0, 10.0, 10),
            (0.25, 10.25, 10),
            (0.5, 10.5, 10),
            (0.999, 10.999, 10),
            (1.0, 11.0, 11),
            (3.0, 11.0, 11),
        ];
        for (alpha, want, whole) in cases {
            let f = Frame::interpolate(&prev, &curr, alpha);
            assert!((f.sample_tick - want).abs() < 1e-12, "alpha {alpha}");
            assert_eq!(f.whole_tick, Tick(whole), "alpha {alpha}");
        }
    }

    /// A skinned instance moves like any other: interpolated, or snapped
    /// when teleported, and it carries the later snapshot's animation state.
    #[test]
    fn skinned_instances_interpolate_and_snap() {
        use oxel_asset::{AnimId, BodyId};
        use oxel_core::{AnimState, Clip, Skinned};
        let skinned = |key, x, flags, anim| Instance {
            skinned: Some(Skinned {
                ground: None,
                body: BodyId(0),
                anim: AnimState::new(Clip::new(AnimId(anim), Tick(0))),
                garments: None,
            }),
            ..inst(key, x, flags)
        };
        let none = InstanceFlags::default();
        let prev = Snapshot {
            tick: Tick(10),
            instances: vec![skinned(1, 0.0, none, 0), skinned(2, 0.0, none, 0)],
            ..Default::default()
        };
        let curr = Snapshot {
            tick: Tick(11),
            instances: vec![
                skinned(1, 4.0, none, 1),
                skinned(2, 4.0, InstanceFlags::TELEPORTED, 1),
            ],
            ..Default::default()
        };
        let f = Frame::interpolate(&prev, &curr, 0.5);
        let got: Vec<f64> = f.instances.iter().map(|i| i.pos.x).collect();
        assert_eq!(got, [2.0, 4.0]);
        for (i, c) in f.instances.iter().zip(&curr.instances) {
            assert_eq!(i.skinned, c.skinned, "the later state");
        }
    }

    #[test]
    fn angles_take_the_short_way() {
        let pi = std::f64::consts::PI;
        let cases = [
            (0.0, 1.0, 0.5, 0.5),
            (pi - 0.1, -pi + 0.1, 0.5, pi),
            (-pi + 0.1, pi - 0.1, 0.5, -pi),
            (0.0, 4.0 * pi, 0.5, 0.0),
        ];
        for (a, b, t, want) in cases {
            let got = angle_lerp(a, b, t);
            assert!(
                (got - want).abs() < 1e-12,
                "{a} -> {b} at {t}: {got}, want {want}"
            );
        }
    }
}
