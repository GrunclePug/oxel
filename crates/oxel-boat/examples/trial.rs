//! Sea trials on still, deep water without a world: how the boat gets going, runs, turns and
//! stops. Anything that can be tuned goes by its path, in SI.
//!
//! `cargo run --release -p oxel-boat --example trial -- "engine/total power=2.2e6" "hull/mass without engines=4000"`
//!
//! `rate=480` takes that many steps a second, and `turn=60` only turns, for 60 s.
use glam::DVec3;
use oxel_boat::{Boat, body::Sea, tuning::Helm, vessel::Vessel};
use oxel_ground::{
    Location,
    systems::params::{Order, Value},
};

const KNOT: f64 = 0.5144;

fn args() -> impl Iterator<Item = (String, f64)> {
    std::env::args().skip(1).map(|arg| {
        let (path, value) = arg.split_once('=').expect("path=value");
        (path.to_owned(), value.parse().expect("a number"))
    })
}
fn arg(name: &str) -> Option<f64> {
    args()
        .find(|(path, _)| path == name)
        .map(|(_, value)| value)
}
fn boat() -> (Vessel, Helm) {
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    for (path, value) in args().filter(|(path, _)| path.contains('/')) {
        let order = Order::Set(path, Value::Number(value));
        let faults = order.obey(&mut boat);
        assert!(faults.is_empty(), "{faults:?}");
    }
    boat.place(Location::ZERO, 0.);
    let helm = boat.tuning().helm.clone();
    (boat.vessel, helm)
}
fn run(
    (v, helm): &mut (Vessel, Helm),
    seconds: f64,
    throttle: f64,
    wheel: f64,
    mut each: impl FnMut(f64, &Vessel),
) {
    let h = 1. / arg("rate").unwrap_or(120.);
    for i in 0..(seconds / h) as usize {
        let (wanted, most) = (wheel * helm.most(v), helm.steers * h);
        v.wheel += (wanted - v.wheel).clamp(-most, most);
        v.drives.iter_mut().for_each(|d| d.lever(throttle, h));
        v.step(&Sea::default(), h);
        each(i as f64 * h, v);
    }
}
fn say(t: f64, v: &Vessel) {
    let d = &v.drives[0];
    println!(
        "{t:6.2} s {:6.2} m/s {:5.1} kn, trim {:5.2}, heel {:6.2}, height {:5.2} m, rises {:5.2} m/s, gear {:2}, {:5.0} rpm, thrust {:7.0} N each, air {:.2}{}",
        v.speed(),
        v.speed() / KNOT,
        v.trim(),
        v.heel(),
        v.body.at.y,
        v.body.velocity.y,
        d.gear,
        d.crank / oxel_boat::designs::RPM,
        d.thrust,
        d.wake.air,
        if d.motor.fires { "" } else { " stalled" }
    );
}
/// Each lap of a turn with full wheel: its mean diameter, speed, heel and the time it took.
fn laps(v: &mut (Vessel, Helm), seconds: f64) {
    run(v, 20., 1., 0., |_, _| {});
    let (mut turned, mut lap, mut before) = (0., [0.; 4], 0.);
    run(v, seconds, 1., 1., |t, v| {
        let dt = t - before;
        before = t;
        turned += v.body.spin.y.abs() * dt;
        for (sum, x) in lap
            .iter_mut()
            .zip([v.body.velocity.length(), v.heel(), v.trim(), 1.])
        {
            *sum += x * dt;
        }
        if turned > std::f64::consts::TAU {
            let [way, heel, trim, time] = lap;
            println!(
                "{t:6.2} s: {:6.3} m across, {:6.3} m/s, heel {:6.2}, trim {:5.2}, {time:.2} s",
                2. * way / turned,
                way / time,
                heel / time,
                trim / time
            );
            (turned, lap) = (0., [0.; 4]);
        }
    });
}
fn main() {
    let mut v = boat();
    if let Some(seconds) = arg("turn") {
        return laps(&mut v, seconds);
    }
    println!(
        "at rest: trim {:.2}, draught {:.3} m",
        v.0.trim(),
        v.0.wet.draught
    );
    let (mut hump, mut fast) = ((0f64, 0.), [f64::NAN; 2]);
    let mut next = 0.;
    run(&mut v, 25., 1., 0., |t, v| {
        if t >= next {
            say(t, v);
            next += if t < 6. { 1. } else { 3. };
        }
        hump = if v.trim() > hump.0 {
            (v.trim(), v.speed())
        } else {
            hump
        };
        for (at, mph) in fast.iter_mut().zip([20., 30.]) {
            if at.is_nan() && v.speed() > mph * 0.44704 {
                *at = t;
            }
        }
    });
    // The sheets to port, from the stern to the bow.
    for s in v.0.wet.spray.iter().filter(|s| s.side > 0.) {
        let away = s.velocity - v.0.body.velocity;
        println!(
            "spray of station {:2}: {:4.1} mm thick, {:.4} m3/s, {:5.1} m/s over the water, {:4.1} up, {:4.1} m/s past the hull",
            s.station,
            1e3 * s.thick,
            s.flow,
            s.velocity.length(),
            s.velocity.y,
            away.length()
        );
    }
    println!(
        "bow highest: {:.2} deg at {:.1} m/s. 20 mph after {:.2} s, 30 mph after {:.2} s",
        hump.0, hump.1, fast[0], fast[1]
    );
    for (name, throttle) in [("astern", -1.), ("out of gear", 0.)] {
        println!("{name}:");
        // The same run up again, since a boat with its waves cannot be copied.
        let mut v = boat();
        run(&mut v, 12., 1., 0., |_, _| {});
        let (from, mut next, mut lowest) = (v.0.body.at, 0., f64::MAX);
        let (mut stop, mut slowest) = (None, f64::NAN);
        run(&mut v, 14., throttle, 0., |t, v| {
            if t >= next {
                say(t, v);
                next += 1.;
            }
            lowest = lowest.min(v.trim());
            if v.drives[0].gear < 0. {
                slowest = slowest.min(v.drives[0].crank / oxel_boat::designs::RPM);
            }
            if stop.is_none() && v.speed() < 0.5 * KNOT {
                stop = Some((t, (v.body.at - from).length()));
            }
        });
        println!(
            "stops after {stop:.1?} s and m, bow lowest {lowest:.2} deg, engine slowest astern {slowest:.0} rpm"
        );
    }
    println!("turns:");
    let (mut lean, mut turned, mut before) = (0f64, 0., 0.);
    run(&mut v, 12., 1., 1., |t, v| {
        lean = lean.max(v.heel().abs());
        turned += v.body.spin.y.to_degrees() * (t - before);
        before = t;
    });
    let (v, _) = v;
    say(12., &v);
    let flat = DVec3::new(v.body.velocity.x, 0., v.body.velocity.z);
    let drift = v.ahead().angle_between(flat).to_degrees();
    println!(
        "turned by {turned:.0} deg, radius {:.1} m, leans {:.1} at most, slides {drift:.1} deg",
        flat.length() / v.body.spin.y.abs(),
        lean
    );
}
