//! When grains start to fly, how much of them a wind carries, how high and how
//! far.
//!
//! Snow and sand follow the same law. Air that drags hard enough at a surface
//! tears grains loose. Once some fly, the ones that land splash up others, so
//! they keep flying in a weaker wind. The more fly, the more they brake the air
//! near the ground, until it just keeps them flying. So the load grows with what
//! the drag has to spare.
//!
//! All `friction` here is a friction speed in m/s, the root of drag over density,
//! and `air` the density of the air in kg/m³. [`friction`] gives it for a wind.

use terrain_systems::GRAVITY;
const KARMAN: f64 = 0.4;

/// Grains fly on down to this share of the wind that starts dry loose ones
/// (Bagnold 1941, 0.8 to 0.85 in the review of Kok and others 2012).
const ON: f64 = 0.8;

/// What flies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grain {
    /// Snow that has drifted some way. Whatever fell, what flies is broken to
    /// 0.1 to 0.36 mm (Clifton and others 2006, Nishimura and others 1998).
    Snow,
    /// Quartz sand of so many metres across.
    Sand(f64),
}

impl Grain {
    /// m.
    pub fn diameter(self) -> f64 {
        match self {
            Grain::Snow => 0.36e-3,
            Grain::Sand(diameter) => diameter,
        }
    }
    /// Of a grain and not of the heap, kg/m³.
    pub fn density(self) -> f64 {
        match self {
            Grain::Snow => 917.,
            Grain::Sand(_) => 2650.,
        }
    }
    /// How much of the spare drag becomes load. For snow it fits the drift that
    /// Nishimura and others 1998 measured in a tunnel, 0.42 u³ kg/m/s from 0.23
    /// to 0.39 m/s. For sand it is the mean of three beaches and dunes with 5.8
    /// to 7.3 (Martin and Kok 2017).
    fn carry(self) -> f64 {
        match self {
            Grain::Snow => 8.3,
            Grain::Sand(_) => 6.3,
        }
    }
    /// Roughness in m of a surface at rest. Snow in a tunnel had 0.04 to 0.13 mm
    /// (Clifton and others 2006). Flat sand has a twelfth of its grain.
    pub fn rough(self) -> f64 {
        match self {
            Grain::Snow => 1e-4,
            Grain::Sand(diameter) => diameter / 12.,
        }
    }
    /// Mean height of what flies, m. It thins out upwards by a factor of e over
    /// each such height. For snow it is u²/(0.39 g), between the 0.36 and 0.42 of
    /// Nishimura and others 1998. For sand it is 138 to 218 grains in any wind
    /// (Martin and Kok 2017).
    pub fn hop(self, friction: f64) -> f64 {
        match self {
            Grain::Snow => friction * friction / (0.39 * GRAVITY),
            Grain::Sand(diameter) => 178. * diameter,
        }
    }
    /// Way in m over which a load that is too much for the wind settles by a
    /// factor of e. Hops of snow are 5 to 14 cm long in 5 m/s of wind 1 m up and
    /// 11 to 30 cm in 10 m/s (Kobayashi 1972).
    pub fn settle(self, friction: f64, air: f64) -> f64 {
        match self {
            Grain::Snow => 0.44 * friction,
            Grain::Sand(_) => self.pick(air),
        }
    }
    /// Way in m over which a load that is too small comes closer by a factor of
    /// e to what the wind can carry. Over snow fields it is 13 to 26 m (Kobayashi
    /// 1972). Over loose sand it is 1.4 to 2.5 grains times the density of a grain
    /// over that of the air (Andreotti and others 2010).
    pub fn pick(self, air: f64) -> f64 {
        match self {
            Grain::Snow => 20.,
            Grain::Sand(diameter) => 2. * self.density() / air * diameter,
        }
    }
    /// Where the wind starts to move dry loose round grains (Shao and Lu 2000,
    /// with 2.9e-4 N/m from Kok and Renno 2006). It holds from 50 µm to 2 mm.
    fn loose(self, air: f64) -> f64 {
        let weight = (self.density() - air) / air * GRAVITY * self.diameter();
        0.111 * (weight + 2.9e-4 / (air * self.diameter())).sqrt()
    }
}

/// A surface as the wind finds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub grain: Grain,
    /// The friction speed from which on it gives grains away.
    pub start: f64,
    /// The one that keeps grains flying over it.
    pub keep: f64,
}

/// How snow lies on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snow {
    /// Size of the grains as the wind feels them, m. For stars about a third of
    /// their width.
    pub grain: f64,
    /// Pull between grains over their weight. 0 is loose.
    pub bond: f64,
    pub celsius: f64,
    /// It melted or got rain since it fell.
    pub wetted: bool,
}

impl Snow {
    /// The best guess when only its density in kg/m³ is known. Snow that
    /// settled by itself lies loose up to some 250 kg/m³. What wheels or storms
    /// pressed holds the better the denser it is. Observers saw hard old snow hold
    /// up to 1 m/s (Pomeroy and others 1993, after Li and Pomeroy 1997). No table
    /// of density against friction exists for it, so 350 and the power are a
    /// guess between those two.
    pub fn of(density: f64, celsius: f64, wetted: bool) -> Self {
        Self {
            grain: 0.37e-3,
            bond: (density / 350.).powi(8),
            celsius,
            wetted,
        }
    }
    /// 0.18 is the fit of Clifton and others 2006 to natural snow in a tunnel.
    /// Snow that had been wet took 9.9 m/s of wind instead of 7.7 (Li and
    /// Pomeroy 1997).
    pub fn surface(&self, air: f64) -> Surface {
        let ice = Grain::Snow.density();
        let weight = (ice - air) / air * GRAVITY * self.grain * (1. + self.bond);
        let held = if self.wetted { 9.9 / 7.7 } else { 1. };
        Surface {
            grain: Grain::Snow,
            start: 0.18 * weight.sqrt() * sticky(self.celsius) * held,
            // Nishimura and others 1998 found 0.15 m/s at -18 C.
            keep: ON * Grain::Snow.loose(air) * sticky(self.celsius) / sticky(-18.),
        }
    }
}

/// Warm snow sticks. The wind at the start of drift over 16 prairie stations and
/// six winters, 9.43 + 0.18 T + 0.0033 T² m/s (Li and Pomeroy 1997), over what it
/// was at -7 C, the mean of the tunnel runs that give the rest. Colder than -27 C
/// it no longer falls.
fn sticky(celsius: f64) -> f64 {
    let t = celsius.clamp(-27., 0.);
    (9.43 + 0.18 * t + 0.0033 * t * t) / 8.33
}

impl Surface {
    /// Sand of so many metres across, with water in percent of its dry mass. 1.21
    /// and 0.68 come from 140 runs in five tunnels, for soil without clay (Fecan
    /// and others 1999).
    pub fn sand(diameter: f64, water: f64, air: f64) -> Self {
        let grain = Grain::Sand(diameter);
        let dry = grain.loose(air);
        Self {
            grain,
            start: dry * (1. + 1.21 * water.max(0.).powf(0.68)).sqrt(),
            keep: ON * dry,
        }
    }
    /// What a steady wind carries over it in kg/s for each metre across, once it
    /// has picked up all that it can. The form is that of Martin and Kok 2017, and
    /// for sand it holds up to four times the drag that keeps grains flying.
    pub fn load(&self, friction: f64, air: f64) -> f64 {
        let spare = air * (friction * friction - self.keep * self.keep);
        self.grain.carry() * self.keep / GRAVITY * spare.max(0.)
    }
    /// Friction speed under a wind of `speed` m/s at `height` m over open flat
    /// ground. Flying grains brake the air like a rougher ground of 0.021 u²/2g
    /// (Owen 1964, and Clifton and others 2006 for snow).
    pub fn friction(&self, speed: f64, height: f64) -> f64 {
        let over = |rough: f64| KARMAN * speed / (height / rough).ln();
        let still = over(self.grain.rough());
        if still < self.start {
            return still;
        }
        // Each round comes closer by a factor of ten.
        (0..4).fold(still, |u, _| {
            over((0.021 * u * u / (2. * GRAVITY)).max(self.grain.rough()))
        })
    }
}

/// Water in percent of the dry mass, from the share of the pores that it fills
/// and the density of the dry heap in kg/m³.
pub fn water_percent(pores: f64, heap: f64) -> f64 {
    100. * pores * 1000. * (1. / heap - 1. / 2650.)
}

/// Share of light that drifting snow takes from each metre of a ray at the height
/// of a driver's eye, by the wind 10 m up. Over open land with snow enough one
/// sees 1.1e8/U⁵ metres far (Tabler 2003, eq. 3.5), and there a dark thing has a
/// fiftieth of its contrast left.
pub fn haze_of_snow(speed: f64) -> f64 {
    50_f64.ln() * speed.powi(5) / 1.1e8
}
