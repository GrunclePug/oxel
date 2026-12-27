//! Force the hull through a small vertical or angular sinusoid, about the
//! CG of the refitted launch. Resolve the load against displacement and
//! velocity. Subtract the instantaneous captive reaction before estimating
//! added mass, so hydrostatic and steady planing stiffness stay out of it.
use glam::{DQuat, DVec3};
use oxel_boat::{Boat, body::Sea};
use oxel_ground::{
    Location,
    systems::params::{Order, Value},
};
use std::f64::consts::TAU;

fn main() {
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    let set = Order::Set("engine/total power".into(), Value::Number(2.2e6));
    assert!(set.obey(&mut boat).is_empty());
    boat.place(Location::ZERO, 0.);
    let v = boat.vessel;
    let mut b = v.body;
    b.free = [0.; 6];
    let level = (DQuat::from_rotation_x(-4_f64.to_radians()) * v.centre).y - 0.31;
    println!("kmh,hz,motion,load,stiffness,added_mass,damping,lag_deg");
    for speed in [40., 60., 85., 110.] {
        for hz in [0.5, 0.75, 1., 1.5] {
            for pitch in [false, true] {
                let amplitude = if pitch { 0.1_f64.to_radians() } else { 0.01 };
                let omega = TAU * hz;
                let h = 1. / (hz * 480.);
                let mut moving = v.hull.clone();
                let mut rigid = v.hull.clone();
                moving.forget();
                let mut coeff = [[0.; 3]; 2];
                for step in 0..960 {
                    let (s, c) = (TAU * f64::from(step) / 480.).sin_cos();
                    let a = amplitude * c;
                    let rate = -amplitude * omega * s;
                    b.turn =
                        DQuat::from_rotation_x(-4_f64.to_radians() - if pitch { a } else { 0. });
                    b.at.y = level + if pitch { 0. } else { a };
                    b.velocity = DVec3::Z * (speed / 3.6);
                    b.spin = DVec3::ZERO;
                    rigid.forget();
                    let fixed = rigid.step(&b, v.centre, &[0.; 6], &Sea::default(), h);
                    if pitch {
                        b.spin.x = -rate;
                    } else {
                        b.velocity.y = rate;
                    }
                    let actual = moving.step(&b, v.centre, &[0.; 6], &Sea::default(), h);
                    if step >= 480 {
                        for (k, i) in [1, 3].into_iter().enumerate() {
                            let scale = if k == 0 { 1. } else { -1. } * 2. / (480. * h * amplitude);
                            let base = scale * fixed.impulse[i];
                            let excess = scale * actual.impulse[i] - base;
                            coeff[k][0] -= base * c;
                            coeff[k][1] += excess * c / omega.powi(2);
                            coeff[k][2] += excess * s / omega;
                        }
                    }
                }
                for (load, [k, m, c]) in ["lift", "moment"].into_iter().zip(coeff) {
                    let motion = if pitch { "pitch" } else { "heave" };
                    let lag = (omega * c).atan2(m * omega * omega - k).to_degrees();
                    println!("{speed},{hz},{motion},{load},{k:.6},{m:.6},{c:.6},{lag:.5}");
                }
            }
        }
    }
}
