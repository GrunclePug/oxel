//! Reduced port of engine-sim's GasSystem and CombustionChamber (MIT,
//! see oxel-machine-sound/engines/NOTICES.md). SI throughout. Carry mass
//! rather than moles, with one specific heat ratio for air and products.

pub const ATM: f64 = 101_325.;
const R: f64 = 287.;
const GAMMA: f64 = 1.4;

#[derive(Clone, Copy)]
pub struct Gas {
    pub volume: f64,
    pub mass: f64,
    pub energy: f64,
}

impl Gas {
    pub fn new(volume: f64, pressure: f64, kelvin: f64) -> Self {
        Self {
            volume,
            mass: pressure * volume / (R * kelvin),
            energy: pressure * volume / (GAMMA - 1.),
        }
    }

    pub fn pressure(&self) -> f64 {
        (GAMMA - 1.) * self.energy / self.volume
    }

    pub fn temperature(&self) -> f64 {
        (GAMMA - 1.) * self.energy / (R * self.mass)
    }

    // Work delivered to the crank, accounting for crankcase pressure.
    pub fn resize(&mut self, volume: f64) -> f64 {
        let dv = volume - self.volume;
        let work = self.pressure() * dv;
        self.volume = volume;
        self.energy -= work;
        work - ATM * dv
    }

    /// Return signed mass into the other volume, including backflow.
    pub fn flow(&mut self, other: &mut Gas, area: f64, dt: f64) -> f64 {
        if area == 0. {
            return 0.;
        }
        let (a, b) = (self.pressure(), other.pressure());
        if a < b {
            -other.discharge(self, b, a, area * dt)
        } else {
            self.discharge(other, a, b, area * dt)
        }
    }

    fn discharge(&mut self, sink: &mut Gas, high: f64, low: f64, area_time: f64) -> f64 {
        let rt = (GAMMA - 1.) * self.energy / self.mass;
        let dm = area_time * flux(high, low, rt);
        // Stop at pressure equilibrium within this substep. This also
        // bounds the outgoing enthalpy when the cylinder is nearly empty.
        let enthalpy = GAMMA * rt / (GAMMA - 1.);
        let equilibrium =
            (high - low) / ((GAMMA - 1.) * (self.volume.recip() + sink.volume.recip()));
        let moved = dm.min(equilibrium / enthalpy);
        self.mass -= moved;
        sink.mass += moved;
        self.energy -= moved * enthalpy;
        sink.energy += moved * enthalpy;
        moved
    }
}

// Isentropic nozzle mass flux (kg/m²/s). Past Mach one, reducing
// downstream pressure no longer increases the mass leaving the port.
fn flux(high: f64, low: f64, rt: f64) -> f64 {
    let ratio = low / high;
    let factor = if ratio <= 0.528_281_787_7 {
        0.684_731_456_4
    } else {
        let s = libm::pow(ratio, 1. / GAMMA);
        (2. * GAMMA / (GAMMA - 1.) * s * (s - ratio)).sqrt()
    };
    high * factor / rt.sqrt()
}

// Effective area per standard cubic foot/minute on the flow bench.
pub fn area_per_scfm(drop_pa: f64) -> f64 {
    let rt = R * 298.15;
    (0.3048 * 0.3048 * 0.3048 / 60.) * (ATM / rt) / flux(ATM, ATM - drop_pa, rt)
}

#[derive(Default)]
pub struct Flame {
    radius: f64,
    height_fraction: f64,
    joules: f64,
}

impl Flame {
    pub fn ignite(charge: f64, efficiency: f64) -> Self {
        // 12.5 molecules of oxygen per fuel molecule at stoichiometry.
        let air_fuel = 12.5 / 0.21 * 0.029 / 0.1;
        Self {
            joules: charge / (air_fuel + 1.) * 48.1e6 * efficiency,
            ..Self::default()
        }
    }

    // The burning front expands radially and down towards the piston.
    // The part already alight expands with the gas between timesteps.
    pub fn advance(&mut self, travel: f64, bore: f64, height: f64) -> f64 {
        if self.joules == 0. {
            return 0.;
        }
        let old = self.radius * self.radius * self.height_fraction;
        self.radius = (self.radius + 2. * travel / bore).min(1.);
        self.height_fraction = (self.height_fraction + travel / height).min(1.);
        let new = self.radius * self.radius * self.height_fraction;
        let heat = (new - old) * self.joules;
        if new == 1. {
            self.joules = 0.;
        }
        heat
    }
}
