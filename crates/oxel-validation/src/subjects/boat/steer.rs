//! Rudders against Whicker and Fehlner 1958 and Kinnaman 1968.
use super::Rows;
use glam::{DQuat, DVec3};
use oxel_boat::body::Body;
use oxel_boat::fin::Fin;

pub fn fins() -> Rows {
    let fin = |aspect: f64| Fin {
        root: DVec3::ZERO,
        span: DVec3::NEG_Y * aspect,
        chord: DVec3::NEG_Z,
        thick: 0.15,
        aspect,
    };
    // Lift and drag at an angle to the flow, far below the surface.
    let at = |aspect: f64, reynolds: f64, degrees: f64| {
        let (s, c) = f64::to_radians(degrees).sin_cos();
        let f = fin(aspect).foil(reynolds).force(s, c, 1e3, f64::INFINITY);
        [f.normal * c - f.along * s, f.normal * s + f.along * c]
    };
    let peak = |aspect: f64, from: f64| {
        let all = (0..450).map(|i| {
            let a = i as f64 * 0.1;
            (
                a,
                at(aspect, 2.5e6, from + if from > 0. { -a } else { a })[0].abs(),
            )
        });
        all.max_by(|a, b| a.1.total_cmp(&b.1))
            .expect("there are 450 angles")
    };
    let mut out: Rows = vec![];
    let mut put = |id: &str, v: f64| out.push((id.to_string(), v));
    put("rudder.lift.1", at(1., 2.3e6, 20.)[0]);
    put("rudder.lift.2", at(2., 2.7e6, 12.)[0]);
    put("rudder.drag.2", at(2., 2.7e6, 20.)[1]);
    let (one, two) = (peak(1., 0.), peak(2., 0.));
    put("rudder.max.1", one.1);
    put("rudder.max.2", two.1);
    put("rudder.stall.1", one.0);
    put("rudder.stall.2", two.0);
    put("rudder.stalled", at(2., 2.7e6, 45.)[0]);
    put("rudder.astern.1", peak(1., 180.).1);
    put("rudder.astern.2", peak(2., 180.).1);
    let still = fin(1.5).load(
        &Body::new(1., DVec3::ONE),
        DVec3::ZERO,
        DQuat::from_rotation_y(0.52),
        10.,
        |_| DVec3::ZERO,
    );
    put("rudder.still", still[0].abs());
    out
}
