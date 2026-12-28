//! Exchange of suspended loads across a wetted opening. The Riemann
//! flux owns all net water transfer. Tracer diffusion is an equal volume
//! exchange in both directions, independent of the sign of advection.

use crate::{BED_DRAG_CF, Cell};

/// Additional one-way discharge per face width, m²/s, for each donor.
/// `axis` is the face normal (0 for X, 1 for Z). `wet_m` is the common
/// wetted height over the sill, `distance_m` the normal centre spacing.
/// `water_flux` is the signed advective discharge per width in m²/s.
///
/// Multiply by face width and add to **both** outgoing rates for CFL.
/// Transfer cargo concentrations only. The signed rate from A to B is
/// exchange × (cargo_A / h_A − cargo_B / h_B) for every extensive lane.
/// No change in water amount, velocities or the pressure ledger.
#[inline]
pub fn mixing_flux<const K: usize>(
    a: &Cell<K>,
    b: &Cell<K>,
    axis: usize,
    wet_m: f64,
    distance_m: f64,
    water_flux: f64,
) -> f64 {
    if wet_m <= 0. || a.depth <= 0. || b.depth <= 0. || distance_m <= 0. {
        return 0.;
    }
    // The current parallel to this face mixes tracer across it.
    // Average |u*| so opposite currents do not erase the shear.
    let tangential = if axis == 0 {
        a.vz.abs() + b.vz.abs()
    } else {
        a.vx.abs() + b.vx.abs()
    };
    // First-order upwind q C_up is q (C_a+C_b)/2 + |q|(C_a-C_b)/2.
    // Credit its diffusive term before adding the unresolved remainder.
    (mixing(0.5 * tangential, wet_m, distance_m) - 0.5 * water_flux.abs()).max(0.)
}

/// Discharge per width that a current at `speed` along a face exchanges over it,
/// Rutherford (1981), eq. 3.1, laboratory straight channels.
#[inline]
pub(crate) fn mixing(speed: f64, wet_m: f64, distance_m: f64) -> f64 {
    let diffusivity = 0.15 * BED_DRAG_CF.sqrt() * speed * wet_m;
    diffusivity * (wet_m / distance_m)
}
