//! The actual rows sent to whitewater as a 2.2 MW boat accelerates on a lake.
use glam::DVec3;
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
            height: -20.,
            water_depth: 20.,
            ..Surface::default()
        }
    }
}

fn main() {
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    let set = Order::Set("engine/total power".into(), Value::Number(2.2e6));
    assert!(set.obey(&mut boat).is_empty());
    boat.place(Location::ZERO, 0.);
    boat.controls.throttle = 1.;
    let mut targets = [40., 60., 85.].into_iter().peekable();
    println!(
        "target,kmh,keel,station,side,inner_x,inner_z,root_x,root_z,chine_x,chine_z,vx,vy,vz,litres_s,mm,load_n,jet_n"
    );
    for _ in 0..900 {
        boat.meet(&mut Lake, Location::ZERO, 1. / 60.);
        let speed = boat.gauges().speed * 3.6;
        if speed < *targets.peek().expect("speed to sample") {
            continue;
        }
        let target = targets.next().expect("target");
        let pose = boat.pose();
        let local =
            |p: Location| pose.turn.inverse() * DVec3::from(p.relative_to(pose.at)) + pose.centre;
        let c = boat.contact();
        let mut rest = DVec3::from(c.total) - DVec3::from(c.other);
        let mut flow = 0.;
        for s in &c.strips {
            let [a, b, p] = [s.inner, s.root, s.chine].map(local);
            let v = pose.turn.inverse() * DVec3::from(s.velocity);
            let load = DVec3::from(s.load);
            flow += s.flow;
            rest -= load;
            println!(
                "{target},{speed},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                c.length,
                s.station,
                s.side,
                a.x,
                a.z,
                b.x,
                b.z,
                p.x,
                p.z,
                v.x,
                v.y,
                v.z,
                1e3 * s.flow,
                1e3 * s.thick,
                -load.y / c.dt,
                DVec3::from(s.impulse).length() / c.dt
            );
        }
        eprintln!(
            "{speed:.1} km/h, {:.2} m of keel, {:.2} L/s, {:.3e} N s unaccounted",
            c.length,
            flow * 1e3,
            rest.length()
        );
        if targets.peek().is_none() {
            return;
        }
    }
    panic!("failed to reach the last measurement speed");
}
