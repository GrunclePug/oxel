//! Resume a rig between steps. The moulds are immutable functions of the
//! tyres. Coat loads on the chassis and wheels are solver state.
use crate::{
    Vehicle, fleet,
    rigid::{CoatLoad, Mould, Parking},
};
use oxel_systems::state::{self, invalid};
use serde::{Deserialize, Deserializer};
use std::{io, sync::LazyLock};

const VERSION: u16 = 9;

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
        || v.first.checked_add(n).is_none()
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
    state::encode(*b"RIGS", VERSION, &(v, parked))
}

pub fn decode(bytes: &[u8]) -> io::Result<(Vehicle, Parking)> {
    let (mut v, parked): (Vehicle, Parking) = state::decode(*b"RIGS", VERSION, bytes)?;
    check(&v)?;
    v.moulds = v.build.mounts.iter().map(|m| Mould::of(&m.tyre)).collect();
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
