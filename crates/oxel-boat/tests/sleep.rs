//! A sleeping hull still listens to the water and to the helm.
use oxel_boat::Boat;
use oxel_ground::{
    Ground, Guest, Location,
    systems::ground::{Surface, Wave},
};

#[derive(Default)]
struct Pool {
    level: f64,
    wave: f64,
    current: f64,
    bed: f64,
}
impl Ground for Pool {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            height: self.bed,
            water_depth: self.level - self.bed,
            water_velocity: [self.current, 0.],
            ..Surface::default()
        }
    }
    fn wave(&self, _: f64, _: f64) -> Wave {
        Wave {
            height: self.wave,
            ..Wave::default()
        }
    }
}

#[test]
fn the_last_drift_goes_to_the_water_once() {
    use glam::DVec3;
    let mut pool = Pool {
        bed: -4.,
        ..Pool::default()
    };
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    for _ in 0..60 {
        boat.meet(&mut pool, Location::ZERO, 1. / 15.);
    }
    assert!(boat.rests());
    boat.push(boat.pose().at, DVec3::X);
    for _ in 0..120 {
        let before = boat.vessel.momentum();
        let books = boat.vessel.books;
        // Like Racing, take the propeller wash before the next hull step.
        boat.take_race();
        let water = boat.deep();
        boat.meet(&mut pool, Location::ZERO, 1. / 60.);
        if boat.rests() {
            assert!(before[0].abs() > 1e-6);
            for k in 0..6 {
                assert!((boat.vessel.books[k] - books[k] - before[k]).abs() < 1e-8);
            }
            assert!(
                (boat.deep().x - water.x - before[0]).abs() < 1e-8,
                "before {before:?}, deep {:?}",
                boat.deep() - water
            );
            let paid = (boat.vessel.books, boat.deep());
            boat.meet(&mut pool, Location::ZERO, 1. / 60.);
            assert_eq!((boat.vessel.books, boat.deep()), paid);
            return;
        }
    }
    panic!("still awake after the push");
}
