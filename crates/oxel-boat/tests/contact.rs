//! The picture and the spray solver receive one account for the whole tick.
use glam::DVec3;
use oxel_boat::{Boat, foil::RHO};
use oxel_ground::{
    Ground, Guest, Jet, Location,
    systems::{
        ground::Surface,
        params::{Order, Value},
    },
};

#[derive(Default)]
struct Pool {
    flow: [f64; 2],
    volume: f64,
    carried: DVec3,
}
impl Ground for Pool {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            height: -12.,
            water_depth: 12.,
            water_velocity: self.flow,
            ..Surface::default()
        }
    }
    fn peel(&mut self, jet: &Jet) -> [f64; 3] {
        assert!(
            DVec3::from(jet.across).length() > 0.,
            "sheet with no source"
        );
        self.volume += jet.volume;
        self.carried += DVec3::from(jet.velocity) * jet.volume;
        [0.; 3]
    }
}

fn powered(at: Location) -> Boat {
    let mut boat = Boat::landing_craft(at, 0.);
    assert!(
        Order::Set("engine/total power".into(), Value::Number(2.2e6))
            .obey(&mut boat)
            .is_empty()
    );
    boat.place(at, 0.);
    boat.controls.throttle = 1.;
    boat
}

#[test]
fn the_pressure_rows_balance_the_solver_and_the_sheets_that_leave_the_chines() {
    let at = Location::at_cell(1 << 60, -(1 << 58));
    let current = DVec3::new(0.6, 0., -0.35);
    for rate in [15, 60, 240] {
        let mut lake = Pool {
            flow: [current.x, current.z],
            ..Pool::default()
        };
        let mut boat = powered(at);
        let mut volume = 0.;
        let mut carried = DVec3::ZERO;
        let mut active = [false; 2];
        for i in 0..rate * 5 {
            let dt = 1. / f64::from(rate);
            boat.meet(&mut lake, at, dt);
            let c = boat.contact();
            assert!(std::ptr::eq(
                c,
                boat.wake().expect("waves").contact.as_ref()
            ));
            assert_eq!(c.dt, dt);
            assert_eq!(c.length, boat.vessel.wet.keel);
            let keys = c.strips.iter().map(|s| (s.side, s.station));
            assert!(keys.is_sorted_by(|a, b| a < b));
            let pose = boat.pose();
            let mut water = DVec3::from(c.other);
            for s in &c.strips {
                let v = DVec3::from(s.velocity);
                let gained = (v - current) * (RHO * s.flow * dt);
                assert!(gained.distance(s.impulse.into()) < 1e-8);
                water += DVec3::from(s.load);
                volume += s.flow * dt;
                carried += v * (s.flow * dt);
                assert!(s.thick >= 0. && s.flow >= 0.);
                let local = |p: Location| {
                    pose.turn.inverse() * DVec3::from(p.relative_to(pose.at)) + pose.centre
                };
                let z = (s.station as f64 + 0.5) * s.width;
                assert!((local(s.root).z - z).abs() < 1e-8);
                assert!((local(s.inner).z - z).abs() < 1e-8);
                if s.flow > 1e-5 && boat.gauges().speed > 18. {
                    let outward = (pose.turn.inverse() * (v - current)).x * f64::from(s.side);
                    if outward > 1. {
                        active[usize::from(s.side < 0)] = true;
                    }
                }
            }
            let error = water.distance(c.total.into());
            assert!(error < 1e-7, "tick {i} at {rate} Hz: {error} N s");
        }
        assert_eq!(active, [true; 2]);
        assert!(volume > 0.01);
        assert!((volume - lake.volume).abs() < 1e-9);
        assert!(carried.distance(lake.carried) < 1e-8);
    }
}

#[test]
fn the_old_picture_survives_a_tick_but_a_dry_boat_leaves_no_ghost() {
    let mut boat = powered(Location::ZERO);
    let mut pool = Pool::default();
    boat.meet(&mut pool, Location::ZERO, 1. / 60.);
    let old = boat.wake().expect("first picture").clone();
    boat.vessel.body.at.y += 10.;
    boat.meet(&mut pool, Location::ZERO, 1. / 60.);
    assert!(!old.contact.strips.is_empty());
    assert!(boat.contact().strips.is_empty());
    assert_eq!(boat.contact().length, 0.);
    boat.place(Location::ZERO, 1.);
    assert!(boat.contact().strips.is_empty());
}

#[test]
fn the_waterline_remains_when_the_boat_sleeps() {
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    let mut pool = Pool::default();
    for _ in 0..180 {
        boat.meet(&mut pool, Location::ZERO, 1. / 60.);
    }
    assert!(boat.rests());
    boat.meet(&mut pool, Location::ZERO, 1. / 15.);
    let report = boat.contact();
    assert_eq!(report.dt, 1. / 15.);
    assert!(report.length > 0. && !report.strips.is_empty());
    assert!(
        report
            .strips
            .iter()
            .all(|s| s.flow == 0. && s.load == [0.; 3])
    );
    assert_eq!(report.total, [0.; 3]);
    assert_eq!(
        report,
        boat.wake().expect("sleeping waterline").contact.as_ref()
    );
}
