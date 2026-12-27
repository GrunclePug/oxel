//! Between-tick storage for both the guest and the standalone solver.
use super::*;
use oxel_ground::systems::state::{self, invalid};
use rustfft::{Fft, FftPlanner};
use std::io;

pub(crate) fn plans() -> [Arc<dyn Fft<f32>>; 2] {
    let mut p = FftPlanner::new();
    [p.plan_fft_forward(1), p.plan_fft_inverse(1)]
}

// 1 and 2 had no mud on the hull.
const VERSION: u16 = 3;
const WITH_CREW: u16 = 4;

fn check(v: &Vessel) -> io::Result<()> {
    if let Some(s) = &v.skiff {
        s.check(v)?;
    }
    let b = &v.body;
    if !b.at.is_finite()
        || !b.turn.is_finite()
        || !b.velocity.is_finite()
        || !b.spin.is_finite()
        || !b.mass.is_finite()
        || b.mass <= 0.
        || !b.inertia.is_finite()
        || b.inertia.min_element() <= 0.
        || !v.hull.fits()
        || v.drives.iter().any(|d| {
            let n = d.prop.stations.len();
            n == 0 || [d.wake.aft.len(), d.wake.swirl.len(), d.wake.rings.len()] != [n; 3]
        })
        || v.patch.as_ref().is_some_and(|p| !p.fits())
    {
        return Err(invalid("inconsistent hull, propeller or wave grid"));
    }
    Ok(())
}

fn rebuild(v: &mut Vessel) -> io::Result<()> {
    check(v)?;
    if let Some(p) = &mut v.patch {
        p.replan();
    }
    Ok(())
}

pub fn encode_vessel(v: &Vessel) -> io::Result<Vec<u8>> {
    check(v)?;
    match &v.skiff {
        Some(s) => state::encode(*b"HULL", WITH_CREW, &(v, s)),
        None => state::encode(*b"HULL", VERSION, v),
    }
}

pub fn decode_vessel(bytes: &[u8]) -> io::Result<Vessel> {
    let mut v = match state::decode(*b"HULL", VERSION, bytes) {
        Ok(v) => v,
        Err(_) => {
            let (mut v, s): (Vessel, _) = state::decode(*b"HULL", WITH_CREW, bytes)?;
            v.skiff = Some(s);
            v
        }
    };
    rebuild(&mut v)?;
    Ok(v)
}

fn check_guest(b: &Boat) -> io::Result<()> {
    let n = b.vessel.drives.len();
    if b.skiff().is_some() && b.cruising.is_some()
        || n == 0
        || n > MOST
        || b.shafts.len() != n
        || b.vessel.patch.as_ref().is_some_and(|p| p.n != SIDE)
        || b.name == u64::MAX
        || b.fit == u64::MAX
        || b.picture
            .as_ref()
            .is_some_and(|p| p.stamp == u64::MAX || p.side != SIDE || p.cells.len() != SIDE * SIDE)
    {
        return Err(invalid("incompatible boat guest"));
    }
    Ok(())
}

pub fn encode(b: &Boat) -> io::Result<Vec<u8>> {
    check_guest(b)?;
    check(&b.vessel)?;
    match &b.vessel.skiff {
        Some(s) => state::encode(*b"BOAT", WITH_CREW, &(b, s)),
        None => state::encode(*b"BOAT", VERSION, b),
    }
}

pub fn decode(bytes: &[u8]) -> io::Result<Boat> {
    let mut b = match state::decode(*b"BOAT", VERSION, bytes) {
        Ok(b) => b,
        Err(_) => {
            let (mut b, s): (Boat, _) = state::decode(*b"BOAT", WITH_CREW, bytes)?;
            b.vessel.skiff = Some(s);
            b
        }
    };
    check_guest(&b)?;
    rebuild(&mut b.vessel)?;
    b.skins = limbs::skins(&b.vessel);
    // Reserve the identities before any new hull or picture is made.
    NAMES.fetch_max(b.name + 1, Relaxed);
    FITS.fetch_max(b.fit, Relaxed);
    if let Some(wake) = &b.picture {
        PICTURES.fetch_max(wake.stamp + 1, Relaxed);
    }
    Ok(b)
}
