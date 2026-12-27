//! Drive the actual skiff controls on still water, with or without a bank.
use super::*;
use oxel_boat::state::{decode, encode, encode_vessel};
use oxel_ground::systems::ground::Surface;

struct Lake {
    bank: f64,
}
impl Ground for Lake {
    fn sample(&self, x: f64, _: f64) -> Surface {
        if x > self.bank {
            Surface {
                height: 0.2,
                ..Default::default()
            }
        } else {
            Surface {
                height: -8.,
                water_depth: 8.,
                ..Default::default()
            }
        }
    }
}
const DT: f64 = 1. / 60.;
fn launch() -> Launch {
    let mut craft = Launch::with(skiff());
    // As on a server without a nearby viewer, skip only the 3D wash.
    craft.observe(&[], false);
    craft
}
fn drive(craft: &mut Launch, ticks: usize, keys: &[Key]) {
    assert!(keys.iter().all(|k| SKIFF.keys.contains(k)));
    let helm = Helm {
        held: keys.iter().copied().collect(),
        ..Helm::default()
    };
    let mut water = Lake {
        bank: f64::INFINITY,
    };
    for _ in 0..ticks {
        craft.steer(Some(&helm), DT);
        craft.meet(&mut water, Location::ZERO, DT);
    }
}

#[test]
fn both_oars_drive_straight_and_one_alone_turns() {
    for (keys, sign) in [
        (&[Key::J, Key::K][..], 0.),
        (&[Key::J], -1.),
        (&[Key::K], 1.),
    ] {
        let mut craft = launch();
        let rest = craft.with.boat.skiff().unwrap().oar(1.);
        drive(&mut craft, 120, &[]);
        drive(&mut craft, 100, keys);
        let b = &craft.with.boat;
        assert_eq!(b.gauges().gear, 0.);
        let bow = b.vessel.ahead();
        if sign == 0. {
            assert!(b.gauges().speed > 0.4 && bow.x.abs() < 0.03);
        } else {
            assert!(bow.x * sign > 0.1, "{keys:?} {bow:?}");
        }
        drive(&mut craft, 36, &[]);
        assert_eq!(craft.with.boat.skiff().unwrap().oar(1.), rest);
    }
}

#[test]
fn the_port_blade_cannot_pull_on_a_dry_bank() {
    let mut craft = launch();
    let helm = Helm {
        held: [Key::J].into_iter().collect(),
        ..Helm::default()
    };
    for _ in 0..80 {
        craft.steer(Some(&helm), DT);
        craft.meet(&mut Lake { bank: 1.2 }, Location::ZERO, DT);
    }
    let b = &craft.with.boat;
    assert!(b.gauges().speed.abs() < 0.01 && b.vessel.ahead().x.abs() < 0.01);
}

#[test]
fn a_lean_on_the_stick_leaves_the_tiller_alone() {
    let mut craft = launch();
    let mut helm = Helm::default();
    helm.controls.steer = 0.6;
    helm.lean = 0.6;
    craft.steer(Some(&helm), DT);
    assert_eq!(craft.with.boat.controls.wheel, 0.);
    helm.lean = 0.;
    craft.steer(Some(&helm), DT);
    assert_eq!(craft.with.boat.controls.wheel, 0.6);
}

#[test]
fn a_tiller_turns_the_single_screw_under_power() {
    let mut craft = launch();
    assert_eq!(craft.with.boat.vessel.drives.len(), 1);
    let mut helm = Helm::default();
    helm.controls.throttle = 0.65;
    for tick in 0..210 {
        if tick == 120 {
            assert!(craft.with.boat.gauges().speed > 2.);
            helm.controls.steer = 0.6;
        }
        craft.steer(Some(&helm), DT);
        craft.meet(
            &mut Lake {
                bank: f64::INFINITY,
            },
            Location::ZERO,
            DT,
        );
    }
    assert!(craft.with.boat.vessel.ahead().x > 0.1);
}

#[test]
fn stand_at_the_rail_ship_water_capsize_and_right() -> std::io::Result<()> {
    let mut craft = launch();
    drive(&mut craft, 45, &[]);
    drive(&mut craft, 75, &[Key::I]);
    assert!(craft.with.boat.gauges().heel.abs() < 1.);
    let mut most: f64 = 0.;
    for _ in 0..200 {
        drive(&mut craft, 1, &[Key::I, Key::U]);
        let b = &craft.with.boat;
        if most <= 0.01 && b.gauges().aboard > 0.01 {
            let mut resumed = decode(&encode(b)?)?;
            let mut live = b.clone();
            for _ in 0..12 {
                for boat in [&mut live, &mut resumed] {
                    boat.meet(
                        &mut Lake {
                            bank: f64::INFINITY,
                        },
                        Location::ZERO,
                        DT,
                    );
                }
            }
            assert!(encode_vessel(&resumed.vessel)? == encode_vessel(&live.vessel)?);
        }
        most = most.max(b.gauges().aboard);
    }
    assert!(most > 0.01, "{most} m³");
    assert!(craft.with.boat.gauges().heel.abs() > 140.);
    drive(&mut craft, 190, &[Key::B]);
    assert!(craft.with.boat.gauges().heel.abs() < 6.);
    drive(&mut craft, 60, &[]);
    assert!(craft.with.boat.gauges().heel.abs() < 8.);
    Ok(())
}
