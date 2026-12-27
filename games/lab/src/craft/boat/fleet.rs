//! A headless Lake drive. Four boats eastbound, followed across their wakes
//! by four heading north. Include the last asynchronous race in the clock.
use super::*;
use oxel_ground::{Controls, WaterDetail};
use std::time::{Duration, Instant};

struct Timed {
    ship: Racing,
    mode: &'static str,
    guest: Duration,
}

impl Guest for Timed {
    fn at(&self) -> Location {
        self.ship.at()
    }
    fn supports(&self, hold: &mut dyn FnMut(Location)) {
        self.ship.supports(hold);
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        let t = Instant::now();
        if self.mode == "flat" {
            self.ship.boat.meet(ground, origin, dt);
        } else {
            self.ship.meet(ground, origin, dt);
        }
        self.guest += t.elapsed();
    }
}

// These counters overlap one another and the main thread. Compare changes
// in wall time with a whole stage disabled to find its cost on the tick.
fn wash(boat: &mut Timed) -> f64 {
    let race = boat.ship.water.race();
    race.spent.iter().chain(&race.water.spent).sum()
}

fn drive(count: usize, mode: &'static str, run: usize) {
    let mut lake = Domain::new_empty(crate::maps::lake::Lake);
    if mode == "off" {
        lake.set_water(oxel_ground::WaterSettings {
            detail: WaterDetail::Off,
            ..lake.water()
        });
    }
    let mut boats: Vec<_> = (0..count)
        .map(|i| {
            let lane = (i % 4) as f64 * 5.;
            let (x, z, heading) = if i < 4 {
                (-41., 100. + lane, TAU / 4.)
            } else {
                (-37. + lane, 78., 0.)
            };
            let at = Location::new(x, 0., z);
            assert!(lake.sample(at).water > 2.5);
            let mut boat = Boat::landing_craft(at, heading);
            boat.controls.throttle = 1.;
            boat.vessel.body.velocity = DQuat::from_rotation_y(heading) * DVec3::Z * 13.;
            if mode == "flat" {
                boat.vessel.patch = None;
            }
            Timed {
                ship: Racing::new(boat),
                mode,
                guest: Duration::ZERO,
            }
        })
        .collect();
    let mut start = Instant::now();
    let mut from = vec![];
    let mut strips = 0;
    let mut particles = 0;
    let mut crossings = 0;
    let mut work = 0.;
    let mut tiles = 0;
    let mut through = 0.;
    const WARM: usize = 60;
    const STEPS: usize = 120;
    for tick in 0..WARM + STEPS {
        if tick == WARM {
            for b in &mut boats {
                work -= wash(b);
                from.push(b.at());
                b.guest = Duration::ZERO;
            }
            start = Instant::now();
        }
        let player = match mode {
            "all" | "shore" => Location::new(-5., 0., 101.),
            "far" => Location::new(-20., 0., 400.),
            "hull" => Location::new(-20., 0., 200.),
            _ => Location::new(-20., 0., 100.),
        };
        for b in &mut boats {
            // All eight are inside the original 40 m wash radius. Supplying
            // the launch itself as an observer retains the original tile count.
            let at = b.at();
            if matches!(mode, "all" | "shore") {
                assert!(DVec3::from(at.relative_to(player)).length() <= 40.);
            }
            b.ship
                .boat
                .observe(&[if mode == "all" { at } else { player }], false);
        }
        let mut guests: Vec<&mut (dyn Guest + Send)> = boats.iter_mut().map(|b| b as _).collect();
        lake.step_among(
            1. / 60.,
            Controls::default(),
            Some(Location::new(-20., 0., 100.)),
            &mut guests,
        );
        if tick >= WARM {
            strips += boats
                .iter()
                .map(|b| b.ship.boat.contact().strips.len())
                .sum::<usize>();
            particles += lake.particles().len();
            for b in boats.iter().skip(4) {
                let [x, _, z] = b.at().relative_to(Location::ZERO);
                for east in &boats[..4] {
                    let [bow, _, lane] = east.at().relative_to(Location::ZERO);
                    if (z - lane).abs() < 0.2 && x < bow - 5. {
                        through += east.ship.boat.wave(b.at()).abs();
                    }
                }
            }
        }
    }
    for b in &mut boats {
        work += wash(b);
        let water = &b.ship.water.race().water;
        assert_eq!(water.books.faults, 0);
        tiles += water.map.live.len();
    }
    let ms = |d: Duration| d.as_secs_f64() * 1e3 / STEPS as f64;
    let total = ms(start.elapsed());
    let mut travel = 0.;
    for (i, b) in boats.iter().enumerate() {
        let delta = b.at().relative_to(from[i]);
        let advance = if i < 4 { delta[0] } else { delta[2] };
        assert!(
            advance > 10. && b.ship.boat.gauges().speed > 5.,
            "{i} {advance}"
        );
        if i >= 4 {
            let z = from[i].relative_to(Location::ZERO)[2];
            crossings += (0..4)
                .filter(|j| (z..z + advance).contains(&(100. + 5. * f64::from(*j))))
                .count();
        }
        travel += advance;
    }
    assert!(count == 1 || crossings >= 12);
    if mode == "far" {
        assert!(boats.iter().all(|b| b.ship.boat.is_distant()));
        assert_eq!((strips, particles), (0, 0));
    } else {
        assert!(strips > 0 && particles > 0);
        if mode != "flat" && count == 8 {
            assert!(through > 0.);
        }
        if matches!(mode, "near" | "shore" | "all") {
            assert!(work > 0.);
        }
    }
    if matches!(mode, "all" | "shore") {
        eprintln!("{mode} {count} boats, {tiles} live tiles at finish");
    }
    let guest = ms(boats.iter().map(|b| b.guest).sum());
    let work = work * 1e3 / STEPS as f64;
    println!(
        "fleet,{run},{count},{mode},{total:.4},{guest:.4},{work:.4},{travel:.1},{crossings},{through:.6},{strips},{particles}"
    );
}

#[test]
#[ignore = "measure the cost of a Lake tick without drawing"]
fn crossing_wakes() {
    let mut cases = [(1, "near"), (8, "near"), (8, "far"), (1, "far")];
    match std::env::var("OXEL_FLEET").as_deref() {
        Ok("wash") => {
            let mut modes = ["all", "shore"];
            for run in 1..=5 {
                for mode in modes {
                    drive(8, mode, run);
                }
                modes.reverse();
            }
        }
        Ok("wash-pilot") => {
            for mode in ["all", "shore"] {
                drive(8, mode, 0);
            }
        }
        Ok("measure") => {
            for run in 1..=5 {
                for (count, mode) in cases {
                    drive(count, mode, run);
                }
                cases.reverse();
            }
        }
        Ok("pilot") => {
            drive(8, "far", 0);
            drive(8, "hull", 0);
        }
        _ => {
            for mode in ["near", "hull", "flat", "off"] {
                drive(8, mode, 0);
            }
        }
    }
}
