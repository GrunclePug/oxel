//! What an engine drinks from.
use crate::burn::gas::R;
use oxel_systems::keep;

/// A liquid near its boiling point, and its vapour.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fluid {
    /// kg/kmol
    pub mass: f64,
    /// J/kg
    pub latent: f64,
    /// ln p = a - b/T in Pa and K. All 0 for one that does not boil here.
    boil: [f64; 2],
    /// kg/m³ at 0 K on a straight line, and its slope per K.
    dense: [f64; 2],
}
impl Fluid {
    /// From two points of a table: temperature, pressure, density, latent heat.
    fn between(mass: f64, a: [f64; 4], b: [f64; 4]) -> Self {
        let slope = (b[1] / a[1]).ln() / (1. / a[0] - 1. / b[0]);
        let k = (b[2] - a[2]) / (b[0] - a[0]);
        Self {
            mass,
            latent: 0.5 * (a[3] + b[3]),
            boil: [a[1].ln() + slope / a[0], slope],
            dense: [a[2] - k * a[0], k],
        }
    }
    pub fn methane() -> Self {
        let warm = [117.91, 1.646e5, 413.1, 499.3e3];
        Self::between(16.04, [100.07, 0.346e5, 438.8, 530.5e3], warm)
    }
    pub fn oxygen() -> Self {
        let warm = [100.69, 2.691e5, 1087.2, 202.0e3];
        Self::between(32.0, [90.16, 1.010e5, 1141.3, 213.1e3], warm)
    }
    /// A liquid that does not boil here and keeps its density.
    pub fn storable(mass: f64, density: f64) -> Self {
        Self {
            mass,
            latent: 4e5,
            dense: [density, 0.],
            ..Self::default()
        }
    }
    /// A gas in a bottle.
    pub fn gas(mass: f64) -> Self {
        Self {
            mass,
            ..Self::default()
        }
    }
    pub fn boils(&self) -> bool {
        self.boil[1] > 0.
    }
    /// Pa over the liquid at rest.
    pub fn vapour(&self, t: f64) -> f64 {
        if self.boils() && t > 0. {
            (self.boil[0] - self.boil[1] / t).exp()
        } else {
            0.
        }
    }
    /// kg/m³ of the liquid.
    pub fn density(&self, t: f64) -> f64 {
        if self.dense[0] > 0. {
            (self.dense[0] + self.dense[1] * t).max(1.)
        } else {
            0.
        }
    }
    /// kg/m³ of the vapour.
    pub fn thin(&self, p: f64, t: f64) -> f64 {
        p * self.mass / (R * t)
    }
}
keep!(Fluid {
    mass,
    latent,
    boil,
    dense
});

/// Ratio of specific heats of a gas in a tank.
const GAMMA: f64 = 1.35;
/// Heat that warms 1 kg of cold liquid by 1 K, in J.
const LIQUID_HEAT: f64 = 2000.;
/// K of the vapour that an engine boils and sends back to push the liquid out.
const PUSHER: f64 = 250.;
/// J/m² of the skin of a cold liquid, oxygen or methane.
const SKIN: f64 = 0.0135;
/// Below this ratio of weight to skin (the Bond number) liquid stays where it is.
const HEAVY: f64 = 10.;
/// m/s² by which liquid leaves the outlet in free fall. A guess: no measurement
/// was found, and what a crew and thin air do to a ship is about this small.
const DRIFT: f64 = 0.01;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tank {
    pub fluid: Fluid,
    /// m³
    pub volume: f64,
    /// kg
    pub liquid: f64,
    /// kg of the same matter above the liquid.
    pub gas: f64,
    /// K of the liquid.
    pub t: f64,
    /// K of the gas.
    pub warm: f64,
    /// Pa kept while an engine runs. 0 for a bottle, which only empties.
    pub hold: f64,
    /// Pa at which the vent opens.
    pub vent: f64,
    /// W through the walls.
    pub leak: f64,
    /// Share of the outlet that liquid covers.
    pub settled: f64,
}
keep!(Tank {
    fluid,
    volume,
    liquid,
    gas,
    t,
    warm,
    hold,
    vent,
    leak,
    settled
});
impl Tank {
    /// A tank with this much liquid at `t`, `room` times as large as it needs,
    /// that keeps a pressure while an engine runs.
    pub fn new(fluid: Fluid, t: f64, liquid: f64, room: f64, hold: f64) -> Self {
        let liquid = liquid.max(0.);
        let dense = fluid.density(t).max(1.);
        let volume = (room.max(1.) * liquid / dense).max(1e-6);
        let mut k = Self {
            fluid,
            volume,
            liquid,
            t,
            hold,
            gas: 0.,
            warm: 1.5 * t,
            vent: 1.3 * hold,
            leak: 0.,
            settled: 1.,
        };
        k.gas = k.needs(hold);
        k
    }
    /// A bottle of gas at a pressure and temperature.
    pub fn bottle(mass: f64, volume: f64, p: f64, t: f64) -> Self {
        let fluid = Fluid::gas(mass);
        Self {
            fluid,
            volume,
            gas: fluid.thin(p, t) * volume,
            t,
            warm: t,
            vent: 1.5 * p,
            ..Self::default()
        }
    }
    /// m³ of gas.
    fn space(&self) -> f64 {
        let filled = if self.liquid > 0. {
            self.liquid / self.fluid.density(self.t)
        } else {
            0.
        };
        (self.volume - filled).max(1e-4 * self.volume)
    }
    fn needs(&self, p: f64) -> f64 {
        self.fluid.thin(p, self.warm) * self.space()
    }
    pub fn p(&self) -> f64 {
        if self.gas <= 0. || self.volume <= 0. {
            return 0.;
        }
        self.gas / self.fluid.thin(1., self.warm) / self.space()
    }
    pub fn mass(&self) -> f64 {
        self.liquid + self.gas
    }
    /// Share of the outlet that gives liquid. The last 0.3 % of a tank come out
    /// mixed with gas.
    pub fn wet(&self) -> f64 {
        if self.fluid.density(self.t) <= 0. {
            return 0.;
        }
        let sump = 0.003 * self.fluid.density(self.t) * self.volume;
        self.settled * (self.liquid / sump).min(1.)
    }
    /// Turns liquid into gas of temperature `t`.
    fn boil(&mut self, kg: f64, t: f64) {
        let kg = kg.min(self.liquid);
        if kg > 0. {
            self.warm = (self.warm * self.gas + t * kg) / (self.gas + kg);
            self.liquid -= kg;
            self.gas += kg;
        }
    }
    /// Takes up to `kg` out, `wet` of it as liquid. Returns what came.
    pub(crate) fn draw(&mut self, kg: f64, wet: f64) -> f64 {
        let before = self.mass();
        let liquid = (kg * wet)
            .min(self.liquid)
            .max(kg - self.gas)
            .min(self.liquid);
        let gas = (kg - liquid).clamp(0., self.gas);
        self.liquid -= liquid;
        self.lose(gas);
        before - self.mass()
    }
    /// The gas that stays expands and cools.
    fn lose(&mut self, gas: f64) {
        if gas > 0. {
            self.warm *= (1. - gas / self.gas).max(1e-3).powf(GAMMA - 1.);
            self.gas -= gas;
        }
    }
    /// Heat, vent and pressure. Returns kg that left through the vent.
    pub fn step(&mut self, dt: f64, running: bool) -> f64 {
        if self.leak > 0. {
            if self.fluid.boils() && self.liquid > 0. {
                self.boil(self.leak * dt / self.fluid.latent, self.t);
            } else if self.gas > 0. {
                let cv = R / self.fluid.mass / (GAMMA - 1.);
                self.warm += self.leak * dt / (self.gas * cv);
            }
        }
        if running && self.p() < self.hold {
            // The engine boils a little of the flow and sends it back.
            let short = self.needs(self.hold) * self.warm / PUSHER - self.gas * self.warm / PUSHER;
            self.boil(short, PUSHER);
        }
        let floor = self.fluid.vapour(self.t);
        if self.p() < floor && self.liquid > 0. {
            // It boils by itself, and that cools it.
            let min_t = f64::from(50);
            let room_e = (self.t - min_t).max(0.) * LIQUID_HEAT;
            let cap = if self.fluid.latent > room_e {
                self.liquid * room_e / (self.fluid.latent - room_e)
            } else {
                self.liquid
            };
            let kg = (self.needs(floor) - self.gas).clamp(0., self.liquid.min(cap));
            if kg > 0. {
                self.t = (self.t - kg * self.fluid.latent / ((self.liquid + kg) * LIQUID_HEAT))
                    .max(min_t);
                self.boil(kg, self.t);
            }
        }
        let over = if self.p() > self.vent {
            self.gas - self.needs(self.vent)
        } else {
            0.
        };
        self.lose(over);
        over
    }
    /// The liquid falls to the outlet while the tank is pushed by more than its
    /// skin holds, and drifts off in free fall. `pull` is what a scale at the
    /// outlet feels, in m/s².
    pub fn slosh(&mut self, pull: f64, dt: f64) {
        if dt <= 0. || !dt.is_finite() || self.volume <= 0. {
            return;
        }
        let radius = (0.75 * self.volume / std::f64::consts::PI).cbrt();
        let bond = self.fluid.density(self.t) * pull * radius * radius / SKIN;
        let (side, pull) = if bond > HEAVY {
            (1., pull)
        } else {
            (-1., (-pull).max(DRIFT))
        };
        self.settled = (self.settled + side * dt / settling(2. * radius, pull)).clamp(0., 1.);
    }
}

/// Seconds until liquid has fallen to the outlet and come to rest there.
pub fn settling(height: f64, pull: f64) -> f64 {
    3. * (2. * height / pull).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tank_loses_nothing_but_what_it_gives_and_vents() {
        let mut k = Tank::new(Fluid::oxygen(), 95., 500., 1.1, 3e5);
        k.leak = 5e4;
        let (before, mut out) = (k.mass(), 0.);
        for i in 0..20_000 {
            out += k.draw(0.04, 0.9) + k.step(1. / 60., i % 3000 < 1500);
        }
        assert!(
            out > 400. && ((k.mass() + out) / before - 1.).abs() < 1e-12,
            "{out} kg came out"
        );
        assert!(k.liquid >= 0. && k.gas >= 0. && k.t > 60. && k.warm > 0.);
    }

    #[test]
    fn liquid_leaves_the_outlet_in_free_fall_and_comes_back() {
        let mut k = Tank::new(Fluid::methane(), 112., 400., 1.2, 3e5);
        for _ in 0..60 * 120 {
            k.slosh(0., 1. / 60.);
        }
        assert_eq!(k.wet(), 0.);
        for _ in 0..60 * 20 {
            k.slosh(1.6, 1. / 60.);
        }
        assert_eq!(k.wet(), 1.);
    }

    #[test]
    fn empty_tank_and_non_positive_slosh_are_finite() {
        let mut k = Tank::new(Fluid::methane(), 112., 0., 1.1, 3e5);
        assert!(k.volume >= 1e-6);
        assert!(k.p().is_finite() && (k.p() - 3e5).abs() < 1.);
        k.slosh(0., 0.);
        k.slosh(0., -1.);
        k.slosh(1., 1. / 60.);
        assert!(k.settled.is_finite());
        let mut zero = Tank::default();
        assert_eq!(zero.p(), 0.);
        zero.slosh(1., 1. / 60.);
        assert!(zero.settled.is_finite());
    }

    #[test]
    fn warm_cryogen_density_stays_positive() {
        assert!(Fluid::methane().density(600.) >= 1.);
        assert!(Fluid::oxygen().density(600.) >= 1.);
        assert_eq!(Fluid::gas(28.).density(300.), 0.);
    }

    #[test]
    fn self_boiling_keeps_positive_temperature_and_finite_vapour() {
        let mut k = Tank::new(Fluid::methane(), 112., 500., 1.2, 3e5);
        // Almost empty tank suddenly depressurized to vacuum.
        k.liquid = 1.;
        k.gas = 0.;
        for _ in 0..10 {
            let vented = k.step(1., false);
            assert!(vented.is_finite());
            assert!(k.t >= 50., "temperature dropped to {}", k.t);
            assert!(
                k.p().is_finite() && k.p() < 1e9,
                "pressure blew up: {}",
                k.p()
            );
        }
    }
}
