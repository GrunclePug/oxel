//! Straight launch, refitting the outboards on the floating hull at tick 0,
//! like the boat-waterline lab replay. No bottom, wind, current or outside waves.
//! Open the throttle on the first whole tick at or after 5/60 s (0.1 s at
//! 30 Hz). Tick is zero-based and t is elapsed time after the step.
use oxel_boat::Boat;
use oxel_ground::{
    Ground, Guest, Location,
    systems::{
        ground::Surface,
        params::{Order, Value},
    },
};

struct Lake;
impl Ground for Lake {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            height: -12.,
            water_depth: 12.,
            ..Surface::default()
        }
    }
}

fn main() {
    let slam = std::env::args().any(|a| a == "--slam");
    let rates = std::env::args().any(|a| a == "--rates");
    println!(
        "mw,hz,tick,t,kmh,trim,draft,wet,length,thrust_n,tilt_deg,vertical_ms,vertical_g,heel_deg"
    );
    eprintln!("mw,mass_kg,cg_y,cg_z");
    for power in [2.2e6, 4.4e6] {
        for hz in [60, 30, 120] {
            if hz != 60 && !rates {
                continue;
            }
            let mut boat = Boat::landing_craft(Location::ZERO, 0.);
            let set = Order::Set("engine/total power".into(), Value::Number(power));
            assert!(set.obey(&mut boat).is_empty());
            let h = 1. / f64::from(hz);
            for tick in 0..10 * hz {
                let t = f64::from(tick) * h;
                if t >= 5. / 60. {
                    boat.controls.throttle = 1.;
                }
                // Spread the same impulse over 1/30 s at every rate. Let the
                // hull, propellers and wake carry the flight and re-entry.
                if slam && (5 * hz..5 * hz + hz / 30).contains(&tick) {
                    boat.shove(&[0., 6. * boat.vessel.mass() * 30. * h, 0., 0., 0., 0.]);
                }
                let before = boat.vessel.body.velocity.y;
                boat.meet(&mut Lake, Location::ZERO, h);
                let v = &boat.vessel;
                if tick == 0 && hz == 60 {
                    eprintln!("{},{},{},{}", power / 1e6, v.mass(), v.centre.y, v.centre.z);
                }
                let t = f64::from(tick + 1) * h;
                let y = v.body.velocity.y;
                let draft = (v.body.turn * v.centre).y - v.body.at.y;
                let kmh = 3.6 * v.body.velocity.x.hypot(v.body.velocity.z);
                let thrust = v.drives.iter().map(|d| d.thrust).sum::<f64>();
                println!(
                    "{},{hz},{tick},{t:.6},{kmh:.6},{:.6},{draft:.6},{:.6},{:.6},{thrust:.3},{:.4},{y:.6},{:.5},{:.5}",
                    power / 1e6,
                    v.trim(),
                    v.wet.draught,
                    v.wet.keel,
                    v.drives[0].tilt.to_degrees(),
                    (y - before) / (h * v.body.gravity),
                    v.heel()
                );
            }
        }
    }
}
