//! One force law for every blade: propeller sections, rudders, skegs. It holds
//! for flow from any side, stalled, cavitating and open to the air.
use std::f64::consts::PI;

pub const RHO: f64 = 1000.;
/// Earth reference for standalone tests and measurements.
pub use oxel_ground::systems::GRAVITY as G;
pub const NU: f64 = 1.1e-6;

/// Coefficients along the normal, from face to back, and along the chord,
/// from nose to tail, over the dynamic pressure.
#[derive(Clone, Copy, Debug, Default)]
pub struct Force {
    pub normal: f64,
    pub along: f64,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub struct Foil {
    /// Lift slope per radian of the attached flow.
    pub slope: f64,
    /// Zero-lift angle of the camber, in radians, positive towards the back.
    pub camber: f64,
    /// Sine of the angle at which half the lift is lost, from nose and from tail.
    pub stall: [f64; 2],
    /// Width of the stall, on the same scale.
    pub soft: f64,
    /// Normal force across the flow.
    pub plate: f64,
    /// Drag of the attached flow.
    pub skin: f64,
    /// Lift of the flow round the tips of a short wing, with the angle squared.
    pub cross: f64,
    /// Drag that the tip vortices cost, over lift squared.
    pub induced: f64,
    /// Thickness over chord.
    pub thick: f64,
}

/// Friction of a smooth turbulent surface, ITTC 1957.
pub fn friction(reynolds: f64) -> f64 {
    0.075 / (reynolds.max(1e4).log10() - 2.).powi(2)
}

/// Pressure on a plate whose back lies in a cavity (Kirchhoff and Rayleigh).
/// In a row of blades each one finds only the layer of water that the one
/// before let through: `gap`, over the chord. Turning all of it by the angle
/// of the plate gives the most.
fn face(s: f64, gap: f64) -> f64 {
    if s <= 0. {
        return 0.;
    }
    1. / ((4. + PI * s) / (2. * PI * s) + 1. / (2. * gap.max(1e-9) * s))
}
/// How much lower the mean pressure on a back can get than that on its face
/// before it is a cavity. Both sides of a thick blade already pull by twice
/// its thickness, which leaves that much less.
fn back(sigma: f64, thick: f64) -> f64 {
    if sigma <= 0. {
        0.
    } else {
        sigma * sigma / (sigma + 2. * thick)
    }
}

impl Foil {
    /// `s` and `c` are the parts of the flow across and along the chord.
    /// `sigma` is the head over the cavity's pressure over the dynamic pressure,
    /// `gap` the water between this blade and the one before, over the chord.
    pub fn force(&self, s: f64, c: f64, sigma: f64, gap: f64) -> Force {
        let backwards = c < 0.;
        let run = c.abs();
        let bent = s + self.camber * run;
        let attached = self.slope * run * bent + self.cross * s * s.abs();
        let stall = self.stall[usize::from(backwards)];
        let hold = 1. / (1. + ((s.abs() - stall) / self.soft).exp());
        let apart = self.plate * 0.505 * s / (0.222 * s.abs() + 0.283);
        let wet = hold * attached + (1. - hold) * apart;
        // The back cannot pull below the pressure of the cavity.
        let limit = face((s + 0.5 * self.camber) * wet.signum(), gap) + back(sigma, self.thick);
        let ratio = wet.abs() / limit.max(1e-9);
        let left = if ratio < 0.4 {
            1.
        } else {
            (1. + ratio.powi(6)).powf(-1. / 6.)
        };
        // Attached flow pulls the nose forward, so that its force is pure lift.
        let suction = hold * attached * s / run.max(0.05) * left.powi(3) * 0.95;
        let lost = self.induced * (hold * attached * left).powi(2);
        Force {
            normal: wet * left + lost * s,
            along: (self.skin * run - suction + lost * run) * c.signum(),
        }
    }
}
