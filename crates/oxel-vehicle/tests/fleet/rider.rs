//! What the player asks for and what somebody who can ride does with it, from many starts.
use super::balance::{RATES, rolling};
use super::*;

/// Numbers from 0 to 1 that look random and are the same in every run.
struct Dice(u64);
impl Dice {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 40) as f64 / (1_u64 << 24) as f64
    }
    fn within(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.next()
    }
    fn side(&mut self) -> f64 {
        if self.next() < 0.5 { -1. } else { 1. }
    }
}

/// A slope of one material.
struct Bank {
    material: u32,
    moisture: f64,
    grade: [f64; 2],
}
impl Bank {
    fn any(dice: &mut Dice, most: f64) -> Self {
        let material = [0, 1, 2, 4][(dice.next() * 4.) as usize];
        Self {
            material,
            moisture: if material == 4 { 0.85 } else { 0. },
            grade: [dice.within(-most, most), dice.within(-most, most)],
        }
    }
}
impl Ground for Bank {
    fn sample(&self, x: f64, z: f64) -> Surface {
        let [a, b] = self.grade;
        Surface {
            height: a * x + b * z,
            normal: unit_or([-a, 1., -b], Y),
            material: self.material,
            moisture: self.moisture,
            ..Surface::default()
        }
    }
}
impl Road for Bank {}

/// Whatever the machine does, the engine gets as much throttle as the player asks for, a turn
/// of the wrist later. Only a change of gears closes it for a moment.
#[test]
fn the_throttle_is_the_players_alone() {
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        let mut dice = Dice(1);
        for k in 0..36 {
            let mut road = Bank::any(&mut dice, 0.15);
            let mut bike = rolling(&road, dice.within(0., 12.));
            let (mut asks, mut steer) = (1., 0.);
            let (mut since, mut gear) = (0., 0);
            let mut spins = 0_f64;
            for i in 0..5 * hz {
                if i % hz == 0 {
                    asks = if i % (2 * hz) == 0 { 1. } else { dice.next() };
                    steer = if dice.next() < 0.5 {
                        0.
                    } else {
                        dice.within(-1., 1.)
                    };
                    since = 0.;
                }
                bike.step(dt, go(asks, steer), &mut road);
                // Whoever lies there lets go of the grip. Falls have their own tests.
                if bike.fallen || bike.chassis_grounded || bike.lean()[0].abs() > 1.1 {
                    break;
                }
                let now = bike.telemetry();
                if now.gear != gear {
                    (gear, since) = (now.gear, 0.);
                }
                since += dt;
                spins = spins.max(bike.wheels[1].patch_speed.slip);
                assert!(
                    since < 0.5 || (now.gas - asks).abs() < 0.02,
                    "{hz} Hz, ride {k}, {:.2} s: {} instead of {asks}, lean {:?}, slip {}",
                    f64::from(i) * dt,
                    now.gas,
                    bike.lean(),
                    bike.wheels[1].patch_speed.slip
                );
            }
        }
    }
}

/// In a bend at up to 15 km/h the inside boot is out over the ground, also where the rear
/// wheel spins and slides and on any slope, and nothing goes down.
#[test]
fn the_inside_foot_is_out_in_slow_bends_and_catches_slides() {
    slow_bends(&RATES, 0..36, 5);
}

#[test]
#[ignore = "frame touches at 5.05 s, see GrunclePug/oxel#165"]
fn a_bend_on_pulsed_gas_holds_through_the_next_release() {
    slow_bends(&[60], 27..28, 7);
}

fn slow_bends(rates: &[i32], rides: std::ops::Range<i32>, seconds: i32) {
    for &hz in rates {
        let dt = 1. / f64::from(hz);
        let mut dice = Dice(2);
        for k in 0..rides.end {
            let mut road = Bank::any(&mut dice, 0.18);
            let hold = dice.within(1.2, 4.);
            let side = dice.side();
            let steer = side * dice.within(0.6, 1.);
            if k < rides.start {
                continue;
            }
            let mut bike = rolling(&road, hold);
            let foot = usize::from(side < 0.);
            let (mut bends, mut out) = (0, 0);
            for i in 0..seconds * hz {
                let t = f64::from(i) * dt;
                // Every other one is ridden with all of the gas or none, as keys do.
                let gas = if k % 2 == 0 {
                    (0.1 + 0.4 * (hold - ahead(&bike))).clamp(0., 1.)
                } else {
                    f64::from(u8::from(t % 1.1 < 0.4))
                };
                bike.step(dt, go(gas, steer), &mut road);
                let [lean, _] = bike.lean();
                assert!(
                    !bike.fallen && !bike.chassis_grounded,
                    "{hz} Hz, ride {k}, {t:.2} s: lies at {lean} rad, {} m/s",
                    ahead(&bike)
                );
                if t > 0.8 && side * lean > 0. && (0.5..4.1).contains(&ahead(&bike)) {
                    bends += 1;
                    out += i32::from(bike.feet()[foot] > 0.9);
                }
            }
            assert!(
                f64::from(out) >= 0.9 * f64::from(bends),
                "{hz} Hz, ride {k}: foot out in {out} of {bends} steps"
            );
        }
    }
}

/// Whoever stops picks a side, leans onto that foot a little and stays like that.
#[test]
fn at_a_stand_one_boot_stays_where_it_is() {
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        let mut dice = Dice(3);
        for k in 0..36 {
            let mut road = Bank::any(&mut dice, 0.14);
            let mut bike = rolling(&road, if k % 2 == 0 { 0. } else { dice.within(1., 5.) });
            bike.stance.as_mut().unwrap().person.height = dice.within(1.7, 1.9);
            if k % 3 == 0 {
                // They have just sat down on it and folded the stand.
                bike.side_stand(true);
                drive(&mut bike, &mut road, dt, 2., brake());
                bike.side_stand(false);
            }
            drive(&mut bike, &mut road, dt, 4., brake());
            let place = |bike: &Vehicle, foot: usize| {
                let sole = bike.feels.soles[foot].expect("a boot on the ground");
                add(bike.position, rotate(bike.orientation, sole))
            };
            let foot = usize::from(bike.feet()[1] > bike.feet()[0]);
            let (from, lean) = (place(&bike, foot), bike.lean()[0]);
            for i in 0..10 * hz {
                bike.step(dt, brake(), &mut road);
                let feet = bike.feet();
                assert!(
                    feet[foot] > 0.99 && feet[1 - foot] < 0.01,
                    "{hz} Hz, stand {k}, step {i}: feet at {feet:?}"
                );
                let moves = norm(sub(place(&bike, foot), from));
                let leans = (bike.lean()[0] - lean).abs().to_degrees();
                assert!(
                    moves < 0.01 && leans < 0.5,
                    "{hz} Hz, stand {k}, step {i}: boot moved {moves} m, lean {leans}°"
                );
            }
            let onto = [1., -1.][foot] * bike.lean()[0].to_degrees();
            assert!(
                (1.5..12.).contains(&onto),
                "{hz} Hz, stand {k}: leans {onto}° onto it"
            );
        }
    }
}

/// The boots of somebody of 1.5 m do not reach the ground on both sides. They go over to one,
/// and do not change back and forth as that sinks in.
#[test]
fn a_short_rider_goes_over_to_one_boot_and_stays_there() {
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        let mut dice = Dice(7);
        for k in 0..36 {
            let mut road = Bank::any(&mut dice, 0.02);
            if road.material == 4 {
                road.material = 1;
                road.moisture = 0.;
            }
            let mut bike = rolling(&road, 0.);
            let height = dice.within(1.5, 1.62);
            bike.stance.as_mut().unwrap().person.height = height;
            drive(&mut bike, &mut road, dt, 4., brake());
            let what = format!("{hz} Hz, {k}: {height:.2} m on {}", road.material);
            let side = bike.lean()[0].signum();
            let mut changes = 0;
            let mut last = side;
            for _ in 0..8 * hz {
                bike.step(dt, brake(), &mut road);
                let [lean, _] = bike.lean();
                assert!(lean.abs() < 0.45, "{what}: {lean} rad");
                if lean.signum() != last {
                    last = lean.signum();
                    changes += 1;
                }
            }
            assert!(changes == 0, "{what}: changes sides {changes} times");
        }
    }
}

/// Backwards they walk it: one boot stands ahead of the hip and pushes, then the other one.
#[test]
fn backing_up_takes_a_long_push_from_a_boot_that_stands() {
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        let mut dice = Dice(4);
        for k in 0..36 {
            let mut road = Bank::any(&mut dice, 0.02);
            let mut bike = rolling(&road, 0.);
            drive(&mut bike, &mut road, dt, 1., brake());
            let mut down: [Option<(Vec3, Vec3)>; 2] = [None; 2];
            let (mut steps, mut stroke) = (0, 0.);
            let from = bike.position;
            for i in 0..8 * hz {
                bike.step(dt, go(-1., 0.), &mut road);
                for (foot, down) in down.iter_mut().enumerate() {
                    let sole = bike.feels.soles[foot].filter(|_| bike.feet()[foot] > 0.95);
                    let at = sole.map(|s| add(bike.position, rotate(bike.orientation, s)));
                    let stands = at.filter(|p| p[1] - road.height(p[0], p[2]) < 0.005);
                    match (&down, stands) {
                        (None, Some(at)) => *down = Some((at, bike.position)),
                        (Some((_, was)), None) => {
                            if i > hz {
                                steps += 1;
                                stroke += norm(sub(bike.position, *was));
                            }
                            *down = None;
                        }
                        (Some((first, _)), Some(at)) => {
                            let slides = norm(sub(at, *first));
                            assert!(
                                // Wet mud gives way under it.
                                slides < 0.03 || road.material == 4,
                                "{hz} Hz, walk {k}, step {i}: a boot slid {slides} m"
                            );
                        }
                        (None, None) => {}
                    }
                }
                assert!(!bike.fallen && !bike.chassis_grounded, "{hz} Hz, walk {k}");
            }
            assert_eq!(bike.power.drive.gear, 0, "{hz} Hz, walk {k}");
            let pace = norm(sub(bike.position, from)) / 8.;
            let rate = f64::from(steps) / 7.;
            if road.material == 4 {
                // Wet mud hardly holds a boot that pushes.
                continue;
            }
            // From that saddle a leg reaches some 0.3 m along the ground.
            assert!(
                (0.2..0.95).contains(&pace) && (0.6..2.).contains(&rate),
                "{hz} Hz, walk {k}: {pace} m/s at {rate} steps/s"
            );
            assert!(
                stroke / f64::from(steps) > 0.2,
                "{hz} Hz, walk {k}: {} m with each step",
                stroke / f64::from(steps)
            );
        }
    }
}

/// A ramp that ends in the air, and the ground behind it.
struct Ramp {
    material: u32,
    from: f64,
    long: f64,
    high: f64,
}
impl Ground for Ramp {
    fn sample(&self, _: f64, z: f64) -> Surface {
        let along = z - self.from;
        let up = (0. ..self.long).contains(&along);
        let steep = if up { self.high / self.long } else { 0. };
        Surface {
            height: steep * along,
            normal: unit_or([0., 1., -steep], Y),
            material: self.material,
            ..Surface::default()
        }
    }
}
impl Road for Ramp {}

/// The rider keeps the gear and their weight back while the rear wheel climbs, and nobody goes
/// over the front or loses the bars.
#[test]
fn nobody_goes_over_the_front_or_off_in_a_small_jump() {
    for hz in RATES {
        let mut falls = Vec::new();
        let dt = 1. / f64::from(hz);
        let mut dice = Dice(5);
        for k in 0..36 {
            let high = dice.within(0.3, 0.8);
            let mut ramp = Ramp {
                material: [0, 1, 2][k % 3],
                from: 12.,
                long: high / dice.within(15., 20.).to_radians().tan(),
                high,
            };
            let speed = dice.within(6., 13.);
            let mut bike = rolling(&ramp, speed);
            let gas = dice.within(0.1, 0.5);
            let what = format!(
                "{hz} Hz, {k}: {high:.2} m at {:.0} km/h on {}",
                speed * 3.6,
                ramp.material
            );
            let mut gears = Vec::new();
            let mut lowest = 0_f64;
            for i in 0..5 * hz {
                bike.step(dt, go(gas, 0.), &mut ramp);
                let climbs = (0. ..ramp.long).contains(&(bike.wheels[1].position[2] - ramp.from));
                if climbs {
                    gears.push(bike.power.drive.gear);
                }
                lowest = lowest.min(bike.forward()[1].asin());
                let [lean, _] = bike.lean();
                if lean.abs() > 0.5 {
                    // A rear wheel that lands racing can slide away. That has its own tests.
                    break;
                }
                let torn = bike.stance.as_deref().unwrap().torn();
                if torn || bike.fallen || bike.chassis_grounded {
                    let nose = bike.forward()[1].asin();
                    falls.push(format!("{what}, step {i}: torn {torn}, nose {nose:.2}"));
                    break;
                }
            }
            gears.dedup();
            assert_eq!(gears.len(), 1, "{what}: gears {gears:?}");
            assert!(lowest > -0.9, "{what}: nose at {lowest} rad");
        }
        assert!(falls.is_empty(), "{}", falls.join("\n"));
    }
}

/// Watch the run out too. A rear wheel racing on touchdown can turn
/// a nose-down landing into a fall sideways a second later.
#[test]
fn a_rider_lands_a_short_lip_and_keeps_both_hands_on() {
    for hz in RATES {
        let mut ramp = Ramp {
            material: 0,
            from: 12.,
            long: 1.37,
            high: 0.49,
        };
        let mut bike = rolling(&ramp, 42. / 3.6);
        let mut flight = false;
        for i in 0..5 * hz {
            bike.step(1. / f64::from(hz), go(0.46, 0.), &mut ramp);
            flight |= bike.wheels.iter().all(|w| !w.grounded);
            let nose = bike.forward()[1].asin();
            assert!(
                nose > -0.9
                    && !bike.fallen
                    && !bike.chassis_grounded
                    && !bike.stance.as_deref().unwrap().torn(),
                "{hz} Hz, step {i}, nose {nose}, lean {:?}",
                bike.lean()
            );
        }
        assert!(flight && bike.wheels.iter().any(|w| w.grounded));
    }
}
