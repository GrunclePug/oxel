use super::Physics;
use glam::{DQuat, DVec3};
pub fn world(slope: bool, step: bool) -> Physics {
    let mut p = Physics::new();
    p.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::IDENTITY,
        DVec3::new(8.0, 0.1, 12.0),
    );
    if step {
        p.add_box(
            DVec3::new(0.0, 0.075, -5.0),
            DQuat::IDENTITY,
            DVec3::new(8.0, 0.075, 3.0),
        );
    }
    if slope {
        let angle = 20.0_f64.to_radians();
        p.add_box(
            DVec3::new(0.0, oxel_core::libm::sin(angle) * 3.0 - 0.1, -5.0),
            DQuat::from_rotation_x(angle),
            DVec3::new(8.0, 0.1, 3.0),
        );
    }
    p.step();
    p
}
