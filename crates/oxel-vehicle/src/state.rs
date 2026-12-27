//! Resume a rig between steps. The moulds are immutable functions of the
//! tyres. Loaded treads, including their sector sums, are solver state.
mod coat;
use crate::{
    Vehicle, fleet,
    rigid::{Mould, Parking},
};
use coat::Coat;
use oxel_systems::state::{self, invalid};
use serde::{Deserialize, Deserializer};
use std::{io, sync::LazyLock};

const VERSION: u16 = 3;

static NAMES: LazyLock<Vec<&str>> = LazyLock::new(|| fleet::all().map(|b| b.name).into());

pub(crate) fn build_name<'de, D: Deserializer<'de>>(d: D) -> Result<&'static str, D::Error> {
    let name = <&str>::deserialize(d)?;
    NAMES
        .iter()
        .copied()
        .find(|&n| n == name)
        .ok_or_else(|| serde::de::Error::custom("unknown vehicle build"))
}

fn check(v: &Vehicle, bins: usize) -> io::Result<()> {
    let n = v.build.mounts.len();
    if !NAMES.contains(&v.build.name)
        || v.build.axles.len() > n
        || v.wheels.len() != n
        || v.treads.len() != n
        || v.leans.len() != v.build.body.points.len()
        || !v.is_sound()
        || v.first.checked_add(n).is_none()
        || v.power.gears != v.build.gears
        || v.power.gears.ratios.is_empty()
        || !(-1..=v.power.gears.ratios.len() as i32).contains(&v.power.drive.gear)
    {
        return Err(invalid("incompatible vehicle state"));
    }
    v.build.check().map_err(invalid)?;
    for (i, mount) in v.build.mounts.iter().enumerate() {
        if v.wheels[i].mount != *mount
            || v.treads[i].as_ref().is_some_and(|t| {
                (t.around, t.across, t.cells.len()) != (448, 32, bins)
                    || (t.radius, t.width) != (mount.tyre.radius, mount.tyre.width)
            })
        {
            return Err(invalid("wheel or tread does not fit build"));
        }
    }
    Ok(())
}

pub fn encode(v: &Vehicle, parked: &Parking) -> io::Result<Vec<u8>> {
    check(v, 448 * 32)?;
    if v.moulds.len() != v.wheels.len()
        || v.moulds
            .iter()
            .zip(&v.wheels)
            .any(|(m, w)| m.tyre() != &w.mount.tyre)
    {
        return Err(invalid("wrong tyre mould"));
    }
    let mut v = v.clone();
    let mut coats = vec![];
    for (i, tread) in v.treads.iter_mut().enumerate() {
        if let Some(t) = tread {
            coats.push(Coat::take(t, &v.moulds[i], v.wheels[i].right()));
        }
    }
    state::encode(*b"RIGS", VERSION, &(v, parked, coats))
}

pub fn decode(bytes: &[u8]) -> io::Result<(Vehicle, Parking)> {
    let (mut v, parked, coats): (Vehicle, Parking, Vec<Coat>) =
        state::decode(*b"RIGS", VERSION, bytes)?;
    check(&v, 0)?;
    if coats.len() != v.treads.iter().flatten().count() {
        return Err(invalid("incompatible tread count"));
    }
    v.moulds = v.build.mounts.iter().map(|m| Mould::of(&m.tyre)).collect();
    let mut coats = coats.into_iter();
    for (i, tread) in v.treads.iter_mut().enumerate() {
        if let Some(t) = tread {
            coats
                .next()
                .expect("counted")
                .restore(t, &v.moulds[i], v.wheels[i].right())?;
        }
    }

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
        let bytes = state::encode(
            *b"RIGS",
            VERSION,
            &(v, Parking::default(), Vec::<Coat>::new()),
        )
        .unwrap();
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn unknown_static_name_is_rejected_before_saving() {
        let mut build = fleet::pickup();
        std::sync::Arc::make_mut(&mut build).name = "Farm pickup";
        assert!(encode(&Vehicle::new(build), &Parking::default()).is_err());
    }

    #[test]
    fn fleet_and_loaded_tread() -> io::Result<()> {
        let park = Parking::default();
        for build in fleet::all() {
            let mut v = Vehicle::new(build);
            v.velocity[0] = -0.;
            v.treads[0] = Some(Box::new(v.tread(0).clone()));
            let tread = v.treads[0].as_mut().unwrap();
            tread.cells[100].mineral_kg[2] = 0.03125;
            tread.cells[101].water_kg = -0.;
            tread.cells[101].depth_m = -0.;
            tread.cells[102].snow_kg = 0.5;
            tread.cells[102].snow_density = 350.;
            tread.cells[102].snow_temperature = -2.;
            tread.revision = 9;
            tread.sector_revision[0] = 9;
            v.wheels[0].cargo.mineral_kg[2] = 0.03125;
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
