//! Between-tick storage for both the guest and the standalone solver.
use super::*;
use oxel_ground::systems::state::{self, invalid};
use rustfft::{Fft, FftPlanner};
use std::io;

pub(crate) fn plans() -> [Arc<dyn Fft<f32>>; 2] {
    let mut p = FftPlanner::new();
    [p.plan_fft_forward(1), p.plan_fft_inverse(1)]
}

const VERSION: u16 = 1;

fn check(v: &Vessel) -> io::Result<()> {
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
    state::encode(*b"HULL", VERSION, v)
}

pub fn decode_vessel(bytes: &[u8]) -> io::Result<Vessel> {
    let mut v = state::decode(*b"HULL", VERSION, bytes)?;
    rebuild(&mut v)?;
    Ok(v)
}

fn check_guest(b: &Boat) -> io::Result<()> {
    let n = b.vessel.drives.len();
    if n == 0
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
    state::encode(*b"BOAT", VERSION, b)
}

pub fn decode(bytes: &[u8]) -> io::Result<Boat> {
    let mut b: Boat = state::decode(*b"BOAT", VERSION, bytes)?;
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
