//! Regenerate data/cruise.csv. Tow the powered launch at a fixed horizontal
//! speed along its keel. Let sway, heave, pitch, roll and yaw find their own
//! balance. Read thrust on both shafts and the horizontal force left over
//! from one free step. Measure again in a turn.
use glam::DVec3;
use oxel_boat::{Boat, Controls, body::Sea, tuning::Tuning, vessel::Vessel};
use oxel_ground::Location;

fn tow(v: &mut Vessel, helm: &Tuning, speed: f64, controls: Controls) -> [f64; 11] {
    const HZ: usize = 120;
    const H: f64 = 1. / HZ as f64;
    let mut means = [0.; 11];
    for step in 0..6 * HZ {
        let ahead = (v.ahead() * DVec3::new(1., 0., 1.)).normalize();
        v.body.velocity += ahead * (speed - v.body.velocity.dot(ahead));
        helm.steer(v, controls, H);
        v.step(&Sea::default(), H);
        if step < 4 * HZ {
            continue;
        }
        let thrust = v.drives.iter().map(|d| d.thrust).sum::<f64>();
        let ahead = (v.ahead() * DVec3::new(1., 0., 1.)).normalize();
        let force = v.mass() * (v.body.velocity.dot(ahead) - speed) / H;
        let fuel = v.drives.iter().map(|d| d.made.fuel).sum::<f64>();
        let samples = [
            thrust,
            thrust - force,
            v.body.at.y,
            v.trim(),
            v.wet.draught,
            v.drives[0].crank,
            v.drives[0].spin,
            fuel,
            v.heel(),
            v.body.spin.y,
            v.body.velocity.dot(DVec3::Y.cross(ahead)),
        ];
        for (mean, sample) in means.iter_mut().zip(samples) {
            *mean += sample / (2 * HZ) as f64;
        }
    }
    means
}

fn main() {
    println!(
        "speed_m_s,lever,wheel,thrust_N,resistance_N,centre_m,trim_deg,draught_m,crank_rad_s,spin_rad_s,fuel_kg_s,heel_deg,yaw_rad_s,sway_m_s"
    );
    let helm = Tuning::default();
    for i in 0..=10 {
        let speed = 2. * f64::from(i);
        for throttle in [0., helm.helm.neutral, 0.5, 1.] {
            let mut v = Boat::landing_craft(Location::ZERO, 0.).vessel;
            for wheel in [0., 1.] {
                let row = tow(
                    &mut v,
                    &helm,
                    speed,
                    Controls {
                        off: false,
                        throttle,
                        wheel,
                        tilt: 0.,
                    },
                );
                print!("{speed},{throttle},{wheel}");
                for value in row {
                    assert!(value.is_finite());
                    print!(",{value:.7}");
                }
                println!();
            }
        }
    }
}
