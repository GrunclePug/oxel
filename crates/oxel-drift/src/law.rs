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

use oxel_systems::{STANDARD_GRAVITY, params};
const KARMAN: f64 = 0.4;

params! {
    /// How the wind picks up loose snow and sand.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Lifts {
        /// How much snow the wind carries for the same drag.
        pub snow: f64 = 8.3, "snow carried" [0.0..=40., "", 0.1];
        /// How much sand the wind carries for the same drag.
        pub sand: f64 = 6.3, "sand carried" [0.0..=40., "", 0.1];
        /// Drag over weight at which loose snow starts to drift.
        pub starts: f64 = 0.18, "snow lets go at" [0.05..=0.6, "", 0.01];
        /// Distance over which snow picks up to a full load.
        pub pick: f64 = 20., "way to pick up" [1.0..=200., "m", 1.];
        /// Wind 10 m up that begins to raise dust from dry sand.
        pub dust: f64 = 6.5, "dust rises at" [1.0..=40., "m/s", 0.5];
        /// Wind 10 m up in which sandstorm dust cuts sight to a kilometre.
        pub storm: f64 = 13., "sandstorm at" [2.0..=60., "m/s", 0.5];
        /// Fall speed of fine blowing snow grains.
        pub snow_falls: f64 = 0.3, "snow falls" [0.02..=2., "m/s", 0.02];
        /// Fall speed of fine dust suspended in a sandstorm.
        pub dust_falls: f64 = 0.1, "dust falls" [0.01..=2., "m/s", 0.01];
    }
}

/// The numbers behind what flies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LawParams {
    /// Grains fly on down to this share of the wind that starts dry loose ones
    /// (Bagnold 1941, 0.8 to 0.85 in the review of Kok and others 2012).
    pub on: f64,
    /// Size of drifted snow, m. Whatever fell, what flies is broken to 0.1 to 0.36
    /// mm (Clifton and others 2006, Nishimura and others 1998).
    pub snow: f64,
    /// How much of the spare drag becomes load, for snow and for sand. For snow it
    /// fits the drift that Nishimura and others 1998 measured in a tunnel, 0.42 u³
    /// kg/m/s from 0.23 to 0.39 m/s. For sand it is the mean of three beaches and
    /// dunes with 5.8 to 7.3 (Martin and Kok 2017).
    pub carry: [f64; 2],
    /// Roughness in m of snow at rest. In a tunnel it was 0.04 to 0.13 mm (Clifton
    /// and others 2006).
    pub rough: f64,
    /// Mean height in grains of sand that flies, 138 to 218 in any wind (Martin and
    /// Kok 2017).
    pub hop: f64,
    /// Way in m over which snow picks up, 13 to 26 over fields (Kobayashi 1972).
    pub pick: f64,
    /// Size in m of the grains of snow on the ground, the density in kg/m³ at which
    /// their bond is as strong as their weight, and the power it grows with.
    pub lies: f64,
    pub bonds: [f64; 2],
    /// Friction that starts natural snow, over the root of its weight (Clifton and
    /// others 2006), and by how much more it takes once it had been wet, relative
    /// to -7 °C dry snow (Li and Pomeroy 1997).
    pub starts: f64,
    pub wetted: f64,
    /// Roughness of the air under flying grains, over u²/2g (Owen 1964).
    pub owen: f64,
    /// Sight in m over open snow times the fifth power of the wind (Tabler 2003).
    pub sight: f64,
    /// Wind 10 m up in m/s that begins to raise dust from dry ground (Gillette and
    /// Passi 1988), and the one in which one sees no more than a kilometre. That is
    /// where a sandstorm begins for observers, but the wind for it is a guess.
    pub dust: [f64; 2],
    /// Speed in m/s at which small snow and dust fall. Guesses for grains of 80 and
    /// of 40 µm.
    pub falls: [f64; 2],
}
impl LawParams {
    pub const CALIBRATED: Self = Self {
        on: 0.8,
        snow: 0.36e-3,
        carry: [8.3, 6.3],
        rough: 1e-4,
        hop: 178.,
        pick: 20.,
        lies: 0.37e-3,
        bonds: [350., 8.],
        starts: 0.18,
        wetted: 9.9 / 8.33,
        owen: 0.021,
        sight: 1.1e8,
        dust: [6.5, 13.],
        falls: [0.3, 0.1],
    };
}
impl Default for LawParams {
    fn default() -> Self {
        Self::CALIBRATED
    }
}
const P: LawParams = LawParams::CALIBRATED;

/// What flies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grain {
    /// Snow that has drifted some way.
    Snow,
    /// Quartz sand of so many metres across.
    Sand(f64),
}

impl Grain {
    /// m.
    pub fn diameter(self) -> f64 {
        match self {
            Grain::Snow => P.snow,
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
    /// How much of the spare drag becomes load.
    fn carry_with(self, lifts: &Lifts) -> f64 {
        match self {
            Grain::Snow => lifts.snow,
            Grain::Sand(_) => lifts.sand,
        }
    }
    /// Roughness in m of a surface at rest. Flat sand has a twelfth of its grain.
    pub fn rough(self) -> f64 {
        match self {
            Grain::Snow => P.rough,
            Grain::Sand(diameter) => diameter / 12.,
        }
    }
    /// Mean height of what flies, m. It thins out upwards by a factor of e over
    /// each such height. For snow it is u²/(0.39 g), between the 0.36 and 0.42 of
    /// Nishimura and others 1998. For sand it is so many grains in any wind.
    pub fn hop(self, friction: f64, g: f64) -> f64 {
        match self {
            Grain::Snow => friction * friction / (0.39 * g),
            Grain::Sand(diameter) => P.hop * diameter,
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
        self.pick_with(air, &Lifts::default())
    }
    /// Same as [`pick`](Self::pick), using tuned [`Lifts`].
    pub fn pick_with(self, air: f64, lifts: &Lifts) -> f64 {
        match self {
            Grain::Snow => lifts.pick,
            Grain::Sand(diameter) => 2. * self.density() / air * diameter,
        }
    }
    /// Where the wind starts to move dry loose round grains (Shao and Lu 2000,
    /// with 2.9e-4 N/m from Kok and Renno 2006). It holds from 50 µm to 2 mm.
    fn loose(self, air: f64, g: f64) -> f64 {
        let weight = (self.density() - air) / air * g * self.diameter();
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
            grain: P.lies,
            bond: (density / P.bonds[0]).powf(P.bonds[1]),
            celsius,
            wetted,
        }
    }
    /// The wind that starts it and that keeps it going. Snow that had been wet took
    /// 9.9 m/s of wind instead of 7.7 in the mean, or 8.33 at -7 C (Li and Pomeroy
    /// 1997), matching `oxel-soil`'s floor rather than multiplying temperature twice.
    pub fn surface(&self, air: f64, g: f64) -> Surface {
        self.surface_with(air, g, &Lifts::default())
    }
    /// Same as [`surface`](Self::surface), using tuned [`Lifts`].
    pub fn surface_with(&self, air: f64, g: f64, lifts: &Lifts) -> Surface {
        let ice = Grain::Snow.density();
        // Sintering bond is calibrated against Earth grain weight; only weight scales with g.
        let weight = (ice - air) / air * self.grain * (g + STANDARD_GRAVITY * self.bond);
        let warm = sticky(self.celsius);
        let held = if self.wetted {
            warm.max(P.wetted)
        } else {
            warm
        };
        Surface {
            grain: Grain::Snow,
            start: lifts.starts * weight.sqrt() * held,
            // Nishimura and others 1998 found 0.15 m/s at -18 C.
            keep: P.on * Grain::Snow.loose(air, g) * warm / sticky(-18.),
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
    pub fn sand(diameter: f64, water: f64, air: f64, g: f64) -> Self {
        let grain = Grain::Sand(diameter);
        let dry = grain.loose(air, g);
        // Fecan capillary adhesion is surface-tension-driven and calibrated on Earth.
        let dry0 = grain.loose(air, STANDARD_GRAVITY);
        Self {
            grain,
            start: (dry * dry + dry0 * dry0 * 1.21 * water.max(0.).powf(0.68)).sqrt(),
            keep: P.on * dry,
        }
    }
    /// What a steady wind carries over it in kg/s for each metre across, once it
    /// has picked up all that it can. The form is that of Martin and Kok 2017, and
    /// for sand it holds up to four times the drag that keeps grains flying.
    pub fn load(&self, friction: f64, air: f64, g: f64) -> f64 {
        self.load_with(friction, air, g, &Lifts::default())
    }
    /// Same as [`load`](Self::load), using tuned [`Lifts`].
    pub fn load_with(&self, friction: f64, air: f64, g: f64, lifts: &Lifts) -> f64 {
        let spare = air * (friction * friction - self.keep * self.keep);
        self.grain.carry_with(lifts) * self.keep / g * spare.max(0.)
    }
    /// Friction speed under a wind of `speed` m/s at `height` m over open flat
    /// ground. Flying grains brake the air like a rougher ground of 0.021 u²/2g
    /// (Owen 1964, and Clifton and others 2006 for snow).
    pub fn friction(&self, speed: f64, height: f64, g: f64) -> f64 {
        let over = |rough: f64| KARMAN * speed / (height / rough).ln();
        let still = over(self.grain.rough());
        if still < self.start {
            return still;
        }
        // Each round comes closer by a factor of ten.
        (0..4).fold(still, |u, _| {
            over((P.owen * u * u / (2. * g)).max(self.grain.rough()))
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
    50_f64.ln() * speed.powi(5) / P.sight
}

/// The same for the dust that a wind raises from open dry sand. What rises grows
/// with U⁴ (1 - Uₜ/U) (Gillette and Passi 1988), and the wind that rises with it
/// thins it out by U.
pub fn haze_of_sand(speed: f64) -> f64 {
    haze_of_sand_with(speed, &Lifts::default())
}
/// Same as [`haze_of_sand`], using tuned [`Lifts`].
pub fn haze_of_sand_with(speed: f64, lifts: &Lifts) -> f64 {
    let starts = lifts.dust;
    let storm = lifts.storm.max(starts + 1.);
    let raised = |speed: f64| speed.powi(2) * (speed - starts).max(0.);
    50_f64.ln() / 1000. * raised(speed) / raised(storm)
}

/// How much of what hangs in the air hangs `high` metres up, over that at `eye`
/// metres. It falls with a power of the height that is the speed of fall over 0.4
/// friction speeds, for snow (Budd, Dingle and Radok 1966) as for dust.
pub fn aloft(grain: Grain, friction: f64, [eye, high]: [f64; 2]) -> f64 {
    aloft_with(grain, friction, [eye, high], &Lifts::default())
}
/// Same as [`aloft`], using tuned [`Lifts`].
pub fn aloft_with(grain: Grain, friction: f64, [eye, high]: [f64; 2], lifts: &Lifts) -> f64 {
    let falls = match grain {
        Grain::Snow => lifts.snow_falls,
        Grain::Sand(_) => lifts.dust_falls,
    };
    (high / eye).powf(-falls / (KARMAN * friction))
}
