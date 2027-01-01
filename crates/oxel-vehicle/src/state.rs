//! Resume a rig between steps. The moulds are immutable functions of the
//! tyres. Coat loads on the chassis and wheels are solver state.
use crate::{
    Vehicle, fleet,
    rigid::{CoatLoad, Mould, Parking, Stance, Tenth},
};
use oxel_systems::state::{self, invalid};
use serde::{Deserialize, Deserializer};
use std::{
    io,
    sync::{Arc, LazyLock},
};

const VERSION: u16 = 9;
const TENTH: u16 = 10;
const ELEVENTH: u16 = 11;
const WITH_RIDER: u16 = 12;

static NAMES: LazyLock<Vec<&str>> = LazyLock::new(|| fleet::all().map(|b| b.name).into());

pub(crate) fn build_name<'de, D: Deserializer<'de>>(d: D) -> Result<&'static str, D::Error> {
    let name = <&str>::deserialize(d)?;
    NAMES
        .iter()
        .copied()
        .find(|&n| n == name)
        .ok_or_else(|| serde::de::Error::custom("unknown vehicle build"))
}

fn valid_coat(load: &CoatLoad) -> bool {
    load.kg.is_finite()
        && load.kg >= 0.
        && load.first.iter().chain(&load.second).all(|v| v.is_finite())
}

fn check(v: &Vehicle) -> io::Result<()> {
    let n = v.build.mounts.len();
    if !NAMES.contains(&v.build.name)
        || v.build.axles.len() > n
        || v.wheels.len() != n
        || v.leans.len() != v.build.body.points.len()
        || !v.is_sound()
        || !(-1. ..=1.).contains(&v.feels.aims)
        || !v.power.valid_intake()
        || !v.power.fuel_kg.is_finite()
        || v.power.fuel_kg < 0.
        || !valid_coat(&v.body_coat)
        // The boots, the frame and the stand come after the wheels.
        || v.first.checked_add(n + 4).is_none()
        || v.power.gears != v.build.gears
        || v.power.gears.ratios.is_empty()
        || !(-1..=v.power.gears.ratios.len() as i32).contains(&v.power.drive.gear)
    {
        return Err(invalid("incompatible vehicle state"));
    }
    v.build.check().map_err(invalid)?;
    for (i, mount) in v.build.mounts.iter().enumerate() {
        let w = &v.wheels[i];
        if w.mount != *mount
            || !valid_coat(&w.coat)
            || !w.coating_kg.is_finite()
            || w.coating_kg != w.coat.kg
            || !(0. ..=1.).contains(&w.coverage)
            || !w.moisture.is_finite()
        {
            return Err(invalid("wheel does not fit build"));
        }
    }
    Ok(())
}

pub fn encode(v: &Vehicle, parked: &Parking) -> io::Result<Vec<u8>> {
    check(v)?;
    if v.moulds.len() != v.wheels.len()
        || v.moulds
            .iter()
            .zip(&v.wheels)
            .any(|(m, w)| m.tyre() != &w.mount.tyre)
    {
        return Err(invalid("wrong tyre mould"));
    }
    if let Some(stance) = &v.stance {
        if !stance.valid() {
            return Err(invalid("bad rider or side stand state"));
        }
        state::encode(*b"RIGS", WITH_RIDER, &(v, parked, stance))
    } else {
        state::encode(*b"RIGS", VERSION, &(v, parked))
    }
}

pub fn decode(bytes: &[u8]) -> io::Result<(Vehicle, Parking)> {
    let (mut v, parked, mounted): (Vehicle, Parking, Option<Box<Stance>>) =
        if let Ok((v, p)) = state::decode(*b"RIGS", VERSION, bytes) {
            (v, p, None)
        } else if let Ok((v, p, old)) = state::decode::<(_, _, Tenth)>(*b"RIGS", TENTH, bytes) {
            (v, p, Some(Box::new(old.into())))
        } else if let Ok((v, p, mut s)) =
            state::decode::<(_, _, Box<Stance>)>(*b"RIGS", ELEVENTH, bytes)
        {
            if !s.old_readings_valid() {
                return Err(invalid("bad rider or side stand state"));
            }
            s.take_readings_again();
            (v, p, Some(s))
        } else {
            let (v, p, s) = state::decode(*b"RIGS", WITH_RIDER, bytes)?;
            (v, p, Some(s))
        };
    // Not in the row, see `Mount::drags`.
    if let Some(own) = fleet::all().into_iter().find(|b| b.name == v.build.name) {
        let mounts = &mut Arc::make_mut(&mut v.build).mounts;
        for ((mount, w), own) in mounts.iter_mut().zip(&mut v.wheels).zip(&own.mounts) {
            mount.drags = own.drags;
            w.mount.drags = own.drags;
        }
    }
    check(&v)?;
    v.moulds = v.build.mounts.iter().map(|m| Mould::of(&m.tyre)).collect();
    v.stance = mounted;
    if let Some(s) = v.stance.as_deref()
        && (v.build.rider.is_none() || !s.valid())
    {
        return Err(invalid("bad rider or side stand state"));
    }
    v.fit_rider();
    Ok((v, parked))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excess_axles_are_rejected_before_counting_wheels() {
        let mut v = Vehicle::default();
        let build = std::sync::Arc::make_mut(&mut v.build);
        build.axles = vec![build.axles[0]; 256];
        let bytes = state::encode(*b"RIGS", VERSION, &(v, Parking::default())).unwrap();
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn unknown_static_name_is_rejected_before_saving() {
        let mut build = fleet::pickup();
        std::sync::Arc::make_mut(&mut build).name = "Farm pickup";
        assert!(encode(&Vehicle::new(build), &Parking::default()).is_err());
    }

    struct Roadside;
    impl oxel_systems::ground::Ground for Roadside {
        fn sample(&self, _: f64, _: f64) -> oxel_systems::ground::Surface {
            Default::default()
        }
    }
    impl crate::Road for Roadside {}

    #[test]
    fn a_paddling_rider_resumes_on_the_same_foot() -> io::Result<()> {
        let park = Parking::default();
        let mut v = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &Roadside);
        v.stance.as_mut().unwrap().person.height = 1.83;
        let back = crate::Controls {
            throttle: -1.,
            steer: 0.3,
            ..Default::default()
        };
        for _ in 0..53 {
            v.step(1. / 60., back, &mut Roadside);
        }
        assert!(v.feels.walks > 0.);
        let (mut w, _) = decode(&encode(&v, &park)?)?;
        assert_eq!(v.stance, w.stance);
        for _ in 0..64 {
            v.step(1. / 60., back, &mut Roadside);
            w.step(1. / 60., back, &mut Roadside);
            assert_eq!(v.position, w.position);
            assert_eq!(v.orientation, w.orientation);
            assert_eq!(v.feels.soles, w.feels.soles);
        }
        Ok(())
    }

    /// Rows that commit 6f62e4c07 wrote, before `Mount::drags`. A test that writes its old row
    /// with the structs of today passes whatever became of them, and one parked pickup that
    /// does not open keeps a host from starting its world.
    #[test]
    fn rigs_that_an_older_build_saved_still_open() -> io::Result<()> {
        let rows: [(&str, &[u8]); 2] = [
            (
                "Pickup",
                include_bytes!("../data/rigs/pickup-6f62e4c07.bin"),
            ),
            (
                "Motorcycle",
                include_bytes!("../data/rigs/motorcycle-6f62e4c07.bin"),
            ),
        ];
        for ((what, row), own) in rows.into_iter().zip([fleet::pickup(), fleet::motorcycle()]) {
            let (mut v, park) = decode(row)?;
            assert_eq!(v.build.name, own.name, "{what}");
            assert_eq!(v.build.mounts, own.mounts, "{what}");
            let at = v.position;
            for _ in 0..60 {
                v.step(
                    1. / 60.,
                    crate::Controls {
                        brake: true,
                        ..Default::default()
                    },
                    &mut Roadside,
                );
            }
            assert!(
                v.is_sound() && (v.position[1] - at[1]).abs() < 0.1,
                "{what}: {:?}",
                v.position
            );
            assert_eq!(
                decode(&encode(&v, &park)?)?.0.wheels[0].mount,
                own.mounts[0],
                "{what}"
            );
        }
        Ok(())
    }

    #[test]
    fn a_parked_bike_keeps_its_support_and_an_old_rig_still_opens() -> io::Result<()> {
        use crate::Controls;
        let park = Parking::default();
        let mut v = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &Roadside);
        let old = state::encode(*b"RIGS", VERSION, &(&v, &park))?;
        assert_eq!(decode(&old)?.0.mass(), v.mass());
        v.side_stand(true);
        let empty = Controls {
            engine_off: true,
            brake: true,
            ..Controls::default()
        };
        for _ in 0..300 {
            v.step(1. / 60., empty, &mut Roadside);
        }
        assert!(v.stand_load() > 100. && !v.chassis_grounded);
        let (mut w, _) = decode(&encode(&v, &park)?)?;
        assert_eq!(v.stand_load(), w.stand_load());
        assert_eq!(v.stand_shoe(), w.stand_shoe());
        assert_eq!(v.mass(), w.mass());
        for _ in 0..60 {
            v.step(1. / 60., empty, &mut Roadside);
            w.step(1. / 60., empty, &mut Roadside);
            assert_eq!(v.position, w.position);
            assert_eq!(v.orientation, w.orientation);
        }
        Ok(())
    }

    /// Riders were saved in another layout up to version 10.
    #[test]
    fn a_rider_of_an_older_save_rides_on() -> io::Result<()> {
        let gas = crate::Controls {
            throttle: 0.4,
            ..Default::default()
        };
        let mut v = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &Roadside);
        v.stance.as_mut().unwrap().person.height = 1.65;
        for _ in 0..120 {
            v.step(1. / 60., gas, &mut Roadside);
        }
        let stance = v.stance.as_deref().unwrap();
        let old = (&v, Parking::default(), Tenth::from(stance));
        let (mut w, _) = decode(&state::encode(*b"RIGS", TENTH, &old)?)?;
        let now = w.stance.as_deref().unwrap();
        assert_eq!((now.person, now.feet), (stance.person, stance.feet));
        assert_eq!(w.stand_shoe(), v.stand_shoe());
        assert_eq!((w.position, w.velocity), (v.position, v.velocity));
        for _ in 0..180 {
            w.step(1. / 60., gas, &mut Roadside);
        }
        assert!(!w.fallen && w.speed() > v.speed(), "{} m/s", w.speed());
        Ok(())
    }

    #[test]
    fn fleet_and_loaded_coat() -> io::Result<()> {
        let park = Parking::default();
        for build in fleet::all() {
            let mut v = Vehicle::new(build);
            v.velocity[0] = -0.;
            v.body_wears(CoatLoad {
                kg: 14.5,
                first: [0.2, 1.1, -0.5],
                second: [1.2, 0.8, 2.4, 0.1, -0.2, 0.05],
            });
            v.wears(
                0,
                CoatLoad {
                    kg: 2.25,
                    first: [0.01, -0.02, 0.03],
                    second: [0.1, 0.2, 0.2, 0., 0., 0.],
                },
                0.65,
            );
            v.wheels[0].moisture = 0.4;
            let bytes = encode(&v, &park)?;
            let (w, parked) = decode(&bytes)?;
            assert_eq!(w.moulds, v.moulds);
            assert_eq!(
                state::encode(*b"FULL", 1, &v)?,
                state::encode(*b"FULL", 1, &w)?
            );
            assert_eq!(encode(&w, &parked)?, bytes);
            v.wheels.pop();
            let wrong = state::encode(*b"RIGS", VERSION, &(&v, &park))?;
            assert!(decode(&wrong).is_err());
        }
        Ok(())
    }
}
