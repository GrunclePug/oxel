//! Two ends of the same simulation crossing a detail boundary.
use glam::DVec3;
use oxel_boat::Boat;
use oxel_ground::{Ground, Guest, Jet, Location, systems::ground::Surface};

#[derive(Default)]
struct Lake {
    jets: usize,
    bar: bool,
}
impl Ground for Lake {
    fn sample(&self, _: f64, z: f64) -> Surface {
        let depth = if self.bar && z > 5. { 1. } else { 8. };
        Surface {
            height: -depth,
            water_depth: depth,
            ..Default::default()
        }
    }
    fn peel(&mut self, _: &Jet) -> [f64; 3] {
        self.jets += 1;
        [0.; 3]
    }
}

fn launch() -> Boat {
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    boat.controls.throttle = 1.;
    boat.observe(&[], false);
    boat
}
const DT: f64 = 1. / 60.;

#[test]
fn a_saved_boat_sails_on_from_afar_and_returns() -> std::io::Result<()> {
    use oxel_boat::state::{decode, encode, encode_vessel};
    let mut lake = Lake::default();
    let mut live = launch();
    live.vessel.body.velocity.z = 11.;
    let from = live.at();
    // Ten steps end between two readings of the table.
    for _ in 0..10 {
        live.observe(&[], false);
        live.meet(&mut lake, from, DT);
    }
    assert!(live.is_distant());
    let mut resumed = decode(&encode(&live)?)?;
    assert!(resumed.is_distant());
    for i in 0..40 {
        let near = [live.at()];
        let players = if i < 20 { &near[..0] } else { &near };
        for b in [&mut live, &mut resumed] {
            b.observe(players, false);
            b.meet(&mut lake, from, DT);
        }
        assert_eq!(live.is_distant(), i < 20);
        // Each names its new wake for itself, so ask the hulls.
        let [a, b] = [&live, &resumed].map(|b| encode_vessel(&b.vessel));
        assert!(a? == b?, "they part at step {i}");
    }
    Ok(())
}

#[test]
fn approach() {
    let mut lake = Lake::default();
    let mut boat = launch();
    boat.vessel.body.velocity.z = 11.;
    let from = boat.at();
    let observer = from.translated([0., 0., 226.]);
    let mut changed = false;
    println!("trace,time_s,distance_m,far,z_m,speed_m_s,trim_deg,draught_m,y_m,heel_deg");
    for i in 0..480 {
        let p = boat.pose();
        let old = boat.gauges();
        let far = boat.is_distant();
        let distance = observer.relative_to(p.at)[2];
        boat.observe(&[observer], false);
        boat.meet(&mut lake, from, DT);
        let g = boat.gauges();
        let [_, y, z] = boat.at().relative_to(from);
        println!(
            "trace,{:.6},{distance:.6},{},{z:.6},{:.6},{:.6},{:.6},{y:.6},{:.6}",
            (i + 1) as f64 * DT,
            u8::from(boat.is_distant()),
            g.speed,
            g.trim,
            g.draught,
            g.heel
        );
        if far && !boat.is_distant() {
            assert!(distance <= 162. && distance > 161.);
            assert!((DVec3::from(boat.at().relative_to(p.at)) - p.velocity * DT).length() < 0.01);
            assert!((g.speed - old.speed).abs() < 0.1);
            assert!((g.trim - old.trim).abs() < 0.1);
            assert!((g.clearance - old.clearance).abs() < 0.01);
            assert!(
                (g.draught - old.draught).abs() < 0.005,
                "{} {}",
                old.draught,
                g.draught
            );
            changed = true;
        }
        if !changed {
            assert!(boat.is_distant());
            assert!(boat.contact().strips.is_empty() && boat.wake().is_none());
            assert_eq!(lake.jets, 0);
        }
    }
    assert!(changed && boat.wake().is_some() && !boat.contact().strips.is_empty() && lake.jets > 0);
}

#[test]
fn same_helm_over_elapsed_time() {
    let run = |dt: f64| {
        let mut boat = launch();
        boat.controls.wheel = 0.3;
        for _ in 0..(6. / dt).round() as usize {
            boat.meet(&mut Lake::default(), Location::ZERO, dt);
            assert!(boat.is_distant());
        }
        let g = boat.gauges();
        assert!(
            g.fuel > 0.
                && g.speed > 7.
                && g.heel < -1.
                && boat.at().relative_to(Location::ZERO)[0] > 2.
        );
        let momentum = boat.vessel.momentum();
        for (p, j) in momentum.into_iter().zip(boat.vessel.books) {
            assert!((p + j).abs() < 1e-6);
        }
        boat
    };
    let fine = run(1. / 240.);
    for dt in [1. / 15., DT, 1. / 113.] {
        let coarse = run(dt);
        let gap = DVec3::from(coarse.at().relative_to(fine.at())).length();
        assert!(gap < 0.5, "dt {dt}, gap {gap}");
        assert!((coarse.gauges().speed - fine.gauges().speed).abs() < 0.1);
    }
}

#[test]
fn restore_between_samples_and_keep_what_is_aboard() {
    let mut boat = launch();
    let mut lake = Lake::default();
    boat.meet(&mut lake, Location::ZERO, 0.047);
    assert!(boat.is_distant());
    let saved = boat.checkpoint();
    let mut other = Boat::restore(&saved);
    for i in 0..40 {
        for b in [&mut boat, &mut other] {
            b.controls.wheel = -0.2;
            b.observe(&[], i >= 32);
            b.meet(&mut lake, Location::ZERO, DT);
        }
        assert_eq!(boat.at(), other.at());
        assert_eq!(boat.pose().turn, other.pose().turn);
        assert_eq!(boat.pose().velocity, other.pose().velocity);
        assert_eq!(boat.is_distant(), i < 32);
    }
    for case in 0..5 {
        let mut b = Boat::restore(&saved);
        match case {
            0 => b.vessel.body.mass += 100.,
            1 => b.vessel.wells[0].volume = 0.15,
            2 => b.shove(&[30., 0., 0., 0., 0., 0.]),
            3 => lake.bar = true,
            _ => {
                lake.bar = false;
                b.observe(&[Location::new(900., 0., 0.), b.at()], false);
            }
        }
        b.meet(&mut lake, Location::ZERO, DT);
        assert!(!b.is_distant(), "case {case}");
        assert!(b.vessel.patch.is_some());
        match case {
            0 => assert_eq!(b.body().mass, boat.body().mass + 100.),
            1 => assert!(b.gauges().aboard > 0.14),
            2 => assert!(b.body().velocity.x > 0.),
            _ => {}
        }
    }
}
