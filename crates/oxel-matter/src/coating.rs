//! What sticks to a surface: soil, snow, ice and water, how firmly it holds and
//! how it moves when something pulls at it.
//!
//! A [`Stock`] is what lies on a small piece of a surface, a [`Base`] is what that
//! surface is made of. [`Stock::state`] gives the strength of the layer, and the
//! laws of [`State`] say what a pull does to it. Pulls are accelerations in m/s²,
//! those of gravity and of the motion of the thing together. All in `f32`, so that a
//! graphics card gets the same numbers.
use oxel_systems::{params, params::unit};

/// What can lie on a surface. Every array by material has this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Stuff {
    Gravel,
    Sand,
    Dirt,
    Mud,
    Snow,
    Ice,
    Water,
    Soot,
}
pub const STUFFS: usize = 8;
pub const ALL: [Stuff; STUFFS] = [
    Stuff::Gravel,
    Stuff::Sand,
    Stuff::Dirt,
    Stuff::Mud,
    Stuff::Snow,
    Stuff::Ice,
    Stuff::Water,
    Stuff::Soot,
];

/// That in which drops, films and dust were measured.
const STANDARD: f32 = oxel_systems::STANDARD_GRAVITY as f32;
/// Quartz, ice, water and amorphous carbon soot without voids, kg/m³.
const GRAIN: f32 = 2650.;
const ICE: f32 = 917.;
const WATER: f32 = 1000.;
const SOOT: f32 = 1800.;
/// Surface tension of water, N/m, and its viscosity at 15 °C, Pa s.
const TENSION: f32 = 0.0735;
const VISCOSITY: f32 = 1.14e-3;

impl Stuff {
    /// Of the matter itself, kg/m³.
    pub const fn density(self) -> f32 {
        match self {
            Self::Gravel | Self::Sand | Self::Dirt | Self::Mud => GRAIN,
            Self::Snow | Self::Ice => ICE,
            Self::Water => WATER,
            Self::Soot => SOOT,
        }
    }
    /// Width of its grains, m. For soils with crumbs that of the grains in them.
    pub const fn grain(self) -> f32 {
        match self {
            Self::Gravel => 0.004,
            Self::Sand => 0.00085,
            Self::Dirt | Self::Mud => 0.000_075,
            Self::Snow => 0.0005,
            Self::Soot => 1e-6,
            Self::Ice | Self::Water => 0.,
        }
    }
    /// Share of the room that it fills where it lies loose, as the ground has it.
    pub const fn loose(self) -> f32 {
        match self {
            Self::Gravel => 0.634,
            Self::Sand => 0.6,
            Self::Dirt => 0.532,
            Self::Mud => 0.483,
            Self::Snow => 0.11,
            Self::Soot => 0.25,
            Self::Ice | Self::Water => 1.,
        }
    }
    pub const fn is_soil(self) -> bool {
        (self as u8) < Self::Snow as u8
    }
    pub const fn is_soot(self) -> bool {
        matches!(self, Self::Soot)
    }
}

params! {
    /// What a surface is made of. By itself it is paint.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Base {
        /// Water that it holds as drops where it stands upright, in kg on each m².
        pub beads: f32 = Self::PAINT.beads, "holds drops" [0.0..=2., "kg/m²", 0.01];
        /// How firmly wet soil holds on it, against rubber.
        pub sticks: f32 = Self::PAINT.sticks, "holds mud" [0.0..=5., unit::PERCENT, 0.05];
        /// Friction of dry grains on it.
        pub rubs: f32 = Self::PAINT.rubs, "rubs" [0.0..=2., "", 0.05];
        /// Heat that warms its skin by a degree. What takes little freezes and dries soon.
        pub warms: f32 = Self::PAINT.warms, "takes heat" [100.0..=1e6, "J/m²K", 100.];
        /// Share of the sunlight that it turns into heat.
        pub takes: f32 = Self::PAINT.takes, "takes up sunlight" [0.0..=1., unit::PERCENT, 0.05];
    }
}
params! {
    /// How soil, snow and water behave on everything that they stick to. What is measured
    /// is 100 %.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Habits {
        /// Turn coats on or off. Off keeps no texture, runs no tick and draws no pass.
        pub on: bool = true, "coats";
        /// How firmly mud holds on to things. At nothing it falls off whatever is not flat.
        pub sticks: f32 = 1., "mud sticks" [0.0..=20., unit::PERCENT, 0.1];
        /// Strength of mud in itself. Weak mud runs, strong mud lies thick and comes off in
        /// slabs.
        pub firm: f32 = 1., "mud is firm" [0.05..=20., unit::PERCENT, 0.1];
        /// How easily mud flows once it does, against what holds it back.
        pub thick: f32 = 1., "mud flows slowly" [0.05..=50., unit::PERCENT, 0.1];
        /// Mud that slides over a face faster than this, with nothing that presses it on,
        /// has lost its hold and flies off.
        pub slips: f32 = 0.6, "mud lets go at" [0.05..=20., "m/s", 0.1];
        /// Dust that no wind and no turning takes off.
        pub dust: f32 = 1., "dust clings" [0.0..=20., unit::PERCENT, 0.1];
        /// How strongly exhaust soot clings to paint and steel.
        pub soot: f32 = 1., "soot clings" [0.0..=10., unit::PERCENT, 0.1];
        /// How fast dust and mist out of the air settle on things.
        pub settles: f32 = 1., "dust settles" [0.0..=50., unit::PERCENT, 0.1];
        /// How firmly snow holds on to things.
        pub snow: f32 = 1., "snow sticks" [0.0..=50., unit::PERCENT, 0.1];
        /// How firmly ice holds on to things.
        pub ice: f32 = 1., "ice sticks" [0.0..=10., unit::PERCENT, 0.1];
        /// Water that stays as drops instead of running off.
        pub beads: f32 = 1., "drops stay" [0.0..=10., unit::PERCENT, 0.1];
        /// How much dirt running water takes along. At nothing rain washes nothing off.
        pub washes: f32 = 1., "water washes" [0.0..=10., unit::PERCENT, 0.1];
        /// How fast wet things dry.
        pub dries: f32 = 1., "things dry" [0.0..=100., unit::PERCENT, 0.5];
        /// Air that comes to a side in the lee or to the inside of a thing, as a share of the
        /// speed around it. The air that turns round in the wake of a blunt body is still a
        /// fifth to two fifths as fast. An estimate: nobody has measured it over the sides of
        /// these vehicles.
        pub lee: f32 = 0.3, "wind behind things" [0.0..=1., unit::PERCENT, 0.05];
        /// How often what moves on a thing is worked out. More costs more, and what runs
        /// fast runs more evenly.
        pub looks: f32 = 30., "looks each second" [5.0..=240., "", 1.];
    }
}
/// Residual water after draining on vertical panels, distinct from the
/// amount at first runoff. See the coat measurements for the estimates on
/// paint, tyres, trim and metal. Wet clay adheres more strongly to rubber,
/// and dry sand slides on painted steel at friction coefficients 0.44–0.49,
/// sandy gravel on steel at 0.55, and sand on sheets of rubber at 0.63–0.82.
///
/// Of the sunlight, white paint takes a quarter and black nearly all, black rubber and trim
/// more than nine tenths, and tinted glass lets most through.
impl Base {
    const fn new(beads: f32, sticks: f32, rubs: f32, [warms, takes]: [f32; 2]) -> Self {
        Self {
            beads,
            sticks,
            rubs,
            warms,
            takes,
        }
    }
    pub const RUBBER: Self = Self::new(0.078, 1., 0.65, [9e3, 0.94]);
    pub const PAINT: Self = Self::new(0.055, 0.55, 0.45, [3.5e3, 0.6]);
    pub const STEEL: Self = Self::new(0.06, 0.55, 0.5, [1.1e4, 0.6]);
    pub const PLASTIC: Self = Self::new(0.065, 0.65, 0.5, [5e3, 0.92]);
    pub const GLASS: Self = Self::new(0.03, 0.55, 0.4, [8e3, 0.3]);
    pub const CLOTH: Self = Self::new(0.25, 1., 0.5, [2e3, 0.7]);
    pub const BARK: Self = Self::new(0.25, 1., 1., [1e4, 0.8]);
}

/// What lies on a piece of a surface.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stock {
    /// By [`Stuff`], kg/m².
    pub kg: [f32; STUFFS],
    /// Thickness of its grains and of its snow with their pores, m.
    pub soil: f32,
    pub snow: f32,
    /// Share of its fine grains that have been wet together. Mud that dried where it
    /// lay is a crust, dry dirt that fell there is only crumbs.
    pub set: f32,
}

/// How firmly a layer holds, and how much of it is loose water.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    /// All of it but the loose water, kg/m².
    pub mass: f32,
    /// Water that nothing holds, kg/m². It runs on top.
    pub free: f32,
    /// m, without that water.
    pub deep: f32,
    /// Shear stress that it bears without any load on it, Pa.
    pub stays: f32,
    /// Friction, for what presses it on.
    pub rubs: f32,
    /// Viscosity once it flows, Pa s. None for dry grains.
    pub thick: f32,
    /// Pull that lifts it off the surface, and that tears it apart, Pa.
    pub sticks: f32,
    pub tears: f32,
    /// Share of fines in it, some of which hold on by themselves. More than one where dust
    /// clings better than it was measured to.
    pub dust: f32,
}

/// Water per dry soil at which fines begin to be plastic and to flow, between the
/// first and the last soil of Yuan and others 2025, for the share of mud in them.
fn limits(mud: f32) -> [f32; 2] {
    [0.1961 + 0.0297 * mud, 0.2904 + 0.1244 * mud]
}
/// Fines take up water until they flow this much more easily than at the liquid
/// limit. What comes on top runs off as water.
const SLURRY: f32 = 3.;

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Shear strength of wet fines in Pa by how far they are from the plastic (0) to
/// the liquid limit (1) and beyond.
///
/// Remoulded clay has 1.7 kPa at the second and 34 times that at the first (Wroth and
/// Wood 1978, Vardanega and Haigh 2014 from 641 tests). Slurries of 0.9 to 2.5 follow
/// `781 i^-2.77` (Hotta and others 2024, six marine clays). The two meet between 1
/// and 1.5.
pub fn paste_pa(index: f32) -> f32 {
    // 2 to the power of 5.1 is 34.
    let firm = 1.7e3 * (5.1 * (1. - index.max(0.))).exp2();
    if index <= 1. {
        return firm;
    }
    let slurry = 781. * (-2.77 * index.log2()).exp2();
    let share = smooth(1., 1.5, index);
    if share >= 1. {
        return slurry;
    }
    firm.powf(1. - share) * slurry.powf(share)
}
/// Viscosity of wet fines, Pa s (Hotta and others 2024).
pub fn paste_viscosity(index: f32) -> f32 {
    (0.82 * (-2.35 * index.max(0.3).log2()).exp2()).max(VISCOSITY)
}
/// How much stronger a paste gets by the share of its volume that is coarse grains
/// (Mahaut, Chateau, Coussot and Ovarlez 2008).
fn stiffened(coarse: f32) -> f32 {
    if coarse <= 0. {
        return 1.;
    }
    let c = coarse.min(0.5);
    ((1. - c) * (1. - c / 0.57).powf(-1.425)).sqrt()
}

/// Calibration coupon from Yuan et al. (2025), Tables 1–2 and Fig. 6.
/// Clay, plastic limit, liquid limit and gravimetric water fractions are stored in
/// parts of 10 000; pull-off stresses are in Pa.
struct Coupon {
    clay: u16,
    plastic: u16,
    liquid: u16,
    curve: [(u16, u16); 6],
}

const COUPONS: [Coupon; 4] = [
    Coupon {
        clay: 1587,
        plastic: 1961,
        liquid: 2904,
        curve: [
            (1963, 2620),
            (2431, 10150),
            (2721, 12830),
            (2865, 14830),
            (3005, 18240),
            (3405, 10810),
        ],
    },
    Coupon {
        clay: 3181,
        plastic: 2521,
        liquid: 3537,
        curve: [
            (1903, 880),
            (2693, 3030),
            (3025, 4930),
            (3312, 14910),
            (3524, 23490),
            (3761, 15310),
        ],
    },
    Coupon {
        clay: 3679,
        plastic: 2433,
        liquid: 3695,
        curve: [
            (1945, 3120),
            (2718, 8980),
            (3185, 12740),
            (3556, 19310),
            (3756, 26410),
            (3951, 12740),
        ],
    },
    Coupon {
        clay: 4952,
        plastic: 2258,
        liquid: 4148,
        curve: [
            (1943, 2440),
            (3027, 9420),
            (3416, 14600),
            (3617, 20490),
            (4069, 34490),
            (4178, 17800),
        ],
    },
];

impl Coupon {
    fn frac(x: u16) -> f64 {
        f64::from(x) * 1e-4
    }
    fn stress(&self, water: f64) -> f64 {
        let (w0, p0) = (Self::frac(self.curve[0].0), f64::from(self.curve[0].1));
        if water <= 0. {
            return 0.;
        }
        if water < w0 {
            let ratio = water / w0;
            return p0 * ratio * ratio;
        }
        let (wl, pl) = (Self::frac(self.curve[5].0), f64::from(self.curve[5].1));
        if water >= wl {
            return pl * (wl / water).powi(3);
        }
        for i in 1..self.curve.len() {
            let (b, pb) = (Self::frac(self.curve[i].0), f64::from(self.curve[i].1));
            if water <= b {
                let (a, pa) = (
                    Self::frac(self.curve[i - 1].0),
                    f64::from(self.curve[i - 1].1),
                );
                return pa + (water - a) * (pb - pa) / (b - a);
            }
        }
        0.
    }
}

/// Static normal pull-off stress from rubber in Pa (Yuan et al. 2025, Tables 1–2 and Fig. 6).
/// Inputs are gravimetric fractions (clay, plastic limit, liquid limit, water per dry mass).
/// Dry and invalid samples return zero.
pub fn pull_off_soil_pa(clay: f64, plastic: f64, liquid: f64, water: f64) -> f64 {
    if water <= 0.
        || liquid <= plastic
        || ![clay, plastic, liquid, water].iter().all(|x| x.is_finite())
    {
        return 0.;
    }
    let hi = if clay <= Coupon::frac(COUPONS[1].clay) {
        1
    } else if clay <= Coupon::frac(COUPONS[2].clay) {
        2
    } else {
        3
    };
    let (a, b) = (&COUPONS[hi - 1], &COUPONS[hi]);
    let (ca, cb) = (Coupon::frac(a.clay), Coupon::frac(b.clay));
    let f = ((clay - ca) / (cb - ca)).clamp(0., 1.);
    let li = (water - plastic) / (liquid - plastic);
    let stress = |s: &Coupon| {
        let wp = Coupon::frac(s.plastic);
        let wl = Coupon::frac(s.liquid);
        s.stress(wp + li * (wl - wp))
    };
    let pa = stress(a);
    pa + f * (stress(b) - pa)
}

/// Pull-off stress of wet fines from rubber, Pa, by liquidity index and share of mud (0..=1).
/// After Yuan and others 2025, table 1 and figure 6: it grows up to the liquid limit and
/// falls beyond, and dry soil does not stick at all.
pub fn pull_off_pa(index: f32, mud: f32) -> f32 {
    let mud = f64::from(mud.clamp(0., 1.));
    let c0 = Coupon::frac(COUPONS[0].clay);
    let c3 = Coupon::frac(COUPONS[3].clay);
    let clay = c0 + (c3 - c0) * mud;
    let hi = if clay <= Coupon::frac(COUPONS[1].clay) {
        1
    } else if clay <= Coupon::frac(COUPONS[2].clay) {
        2
    } else {
        3
    };
    let (a, b) = (&COUPONS[hi - 1], &COUPONS[hi]);
    let (ca, cb) = (Coupon::frac(a.clay), Coupon::frac(b.clay));
    let f = ((clay - ca) / (cb - ca)).clamp(0., 1.);
    let wp = Coupon::frac(a.plastic) + f * (Coupon::frac(b.plastic) - Coupon::frac(a.plastic));
    let wl = Coupon::frac(a.liquid) + f * (Coupon::frac(b.liquid) - Coupon::frac(a.liquid));
    let water = wp + f64::from(index) * (wl - wp);
    pull_off_soil_pa(clay, wp, wl, water) as f32
}

/// Pull of the water between two grains of this width in Pa, by the share of the pores
/// that it fills. Dry grains have no water between them, drowned ones no surface.
fn bridges_pa(grain: f32, filled: f32) -> f32 {
    // Below ~1% pore saturation water stays adsorbed in asperities and forms no meniscus bridges.
    let menisci = smooth(0.01, 0.1, filled);
    4. * TENSION / grain * menisci * (4. * filled * (1. - filled)).max(0.)
}

impl Habits {
    /// Dry dust in kg/m² that clings to a thing at rest under this gravity, m/s².
    pub fn dusty(&self, gravity: f32) -> f32 {
        self.dust * clings(gravity)
    }
}
/// Capacity for liquid, alongside the limits used to compute its strength.
struct Space {
    pores: f32,
    in_soil: f32,
    total: f32,
    plastic: f32,
    liquid: f32,
}

impl Stock {
    pub fn mass(&self) -> f32 {
        self.kg.iter().sum()
    }
    /// The same layer, so many times as thick.
    pub fn scaled(&self, by: f32) -> Self {
        Self {
            kg: self.kg.map(|kg| kg * by),
            soil: self.soil * by,
            snow: self.snow * by,
            ..*self
        }
    }
    /// Area of its grains against the light on each m²: gravel, sand, dirt, mud and snow.
    /// What lies under it shows through by `exp` of less their sum.
    ///
    /// Each gram of dust on a m² of glass takes 4.1 % of the light (Boyle, Flinchpaugh and
    /// Hannigan 2015), as grains of 14 µm would.
    pub fn hides(&self) -> [f32; 5] {
        let of = |stuff: Stuff, wide: f32| self.kg[stuff as usize] * 1.5 / (stuff.density() * wide);
        [
            of(Stuff::Gravel, 4e-3),
            of(Stuff::Sand, 8.5e-4),
            of(Stuff::Dirt, 1.4e-5),
            of(Stuff::Mud, 1.4e-5),
            of(Stuff::Snow, 5e-4),
        ]
    }
    /// Area of soot grains against the light on each m². Carbon soot is much finer and darker
    /// than road dust, so a fraction of a gram visibly darkens white paint.
    pub fn hides_soot(&self) -> f32 {
        self.kg[Stuff::Soot as usize] * 2. / (Stuff::Soot.density() * Stuff::Soot.grain())
    }
    /// Water in the pores, in the paste and in the snow. The rest is loose.
    #[inline]
    fn space(&self) -> Space {
        let [gravel, sand, dirt, mud, snow, ..] = self.kg;
        let fines = dirt + mud;
        let pores = (self.soil - (gravel + sand + fines) / GRAIN).max(0.) * WATER;
        let share = if fines > 0. { mud / fines } else { 0. };
        let [plastic, liquid] = limits(share);
        let in_soil = pores.max(fines * (plastic + SLURRY * (liquid - plastic)));
        // Snow holds some 7% of its mass (Coléou and Lesaffre 1998).
        Space {
            pores,
            in_soil,
            total: in_soil + 0.07 * snow,
            plastic,
            liquid,
        }
    }
    /// Additional water in kg/m² needed for saturation. Wetting a
    /// deposit needs none of its strength or viscosity calculations.
    #[inline]
    pub fn soaks(&self) -> f32 {
        (self.space().total - self.kg[Stuff::Water as usize]).max(0.)
    }
    /// What it is like on this surface at this temperature in °C.
    pub fn state(&self, base: &Base, habits: &Habits, celsius: f32) -> State {
        let [gravel, sand, dirt, mud, snow, ice, water, soot] = self.kg;
        let (coarse, fines) = (gravel + sand, dirt + mud);
        let soil = coarse + fines;
        let dry = soil + snow + ice + soot;
        if dry <= 0. {
            return State {
                free: water,
                ..State::default()
            };
        }
        let solid = soil / GRAIN;
        let share = if fines > 0. { mud / fines } else { 0. };
        let Space {
            pores,
            in_soil,
            total,
            plastic,
            liquid,
        } = self.space();
        let held = water.min(total);
        let in_soil = held.min(in_soil);
        let free = water - held;
        let wet = in_soil / WATER;
        let soot_deep = soot / (SOOT * Stuff::Soot.loose());
        let deep = (self.soil).max(solid + wet) + self.snow + ice / ICE + soot_deep;
        let filled = if pores > 0. {
            (in_soil / pores).min(1.)
        } else {
            0.
        };

        // Shares of the layer: paste of fines, coarse grains, snow, ice and soot.
        let volume = (solid + wet + self.snow + ice / ICE + soot_deep).max(1e-12);
        let paste = if fines > 0. {
            (fines / GRAIN + wet * (fines / soil).max(filled.min(0.9))) / volume
        } else {
            0.
        };
        let grit = (coarse / GRAIN) / volume;
        let packed = self.snow / volume;
        let frozen = (ice / ICE) / volume;
        let carbon = soot_deep / volume;

        let index = if fines > 0. {
            (in_soil / fines - plastic) / (liquid - plastic)
        } else {
            0.
        };
        let grain = if coarse > 0. {
            coarse / (gravel / Stuff::Gravel.grain() + sand / Stuff::Sand.grain())
        } else {
            1.
        };
        let bridge = bridges_pa(grain, filled);
        let (snow_holds, snow_sticks) = if snow > 0. {
            snow_pa(snow / self.snow.max(1e-9), celsius)
        } else {
            (0., 0.)
        };
        // Crumbs that never were wet together only lean on each other.
        let joined = self.set.max(smooth(-0.3, 0.3, index));
        // Ice between grains cements them.
        let cement = 1e6 * frozen.min(1.);
        // Where the paste does not fill the room between the grains, only a part of it
        // carries.
        let fills = (paste / 0.43).min(1.) * (1. - packed - frozen).max(0.);
        let own = habits.firm
            * (fills * joined * paste_pa(index) * stiffened(grit) + grit * 0.4 * bridge)
            + packed * snow_holds;
        let peels = (PEELS_M / deep).powi(2).min(1.);
        let crust = joined * CRUST_PA * smooth(0.3, -0.6, index) * peels;
        let mud = (joined * base.sticks * pull_off_pa(index, share)).max(crust);
        let soot_holds = habits.soot * carbon * CRUST_PA;
        let stuck = habits.sticks * (paste * mud + 0.25 * base.sticks * grit * bridge)
            + habits.snow * packed * snow_sticks
            + soot_holds;
        let ices = if ice > 0. {
            ice_pa(celsius) * frozen.min(1.)
        } else {
            0.
        };
        // Water that cannot leave the pores carries what presses a soft paste.
        let floats = paste * smooth(0., 1., index);
        let flows = paste > 0.2 && index > 0. && frozen < 0.05;
        State {
            mass: dry + held,
            free,
            deep,
            stays: own + cement + soot_holds,
            rubs: base.rubs * (1. - floats).max(0.) * (1. - 0.4 * packed),
            thick: if flows {
                habits.thick * paste_viscosity(index)
            } else {
                0.
            },
            sticks: stuck + habits.ice * ices,
            tears: 2. * own + cement + soot_holds,
            dust: (habits.dust * fines + habits.soot * 10. * soot) / dry,
        }
    }
}

/// Hold of a thin crust of mud that dried where it lay, Pa. Nobody has measured it on
/// metal or rubber. Clay plaster on masonry has 50 kPa and more (Hegyi and others 2023),
/// and dried mud on steel plates under a car was still there after 256 km on dry roads
/// (Taylor and others 2012).
const CRUST_PA: f32 = 2e4;
/// Crusts thicker than this in m bend off their base as they dry (Style, Peppin and
/// Cocks 2011, for illite).
const PEELS_M: f32 = 3e-3;
/// Dust of less than 75 µm in kg/m² that holds on by itself: a third of one layer of
/// grains. Half of the grains of 50 µm leave painted metal at 180 m/s², and of 70 µm at
/// 130 (Perko 2002, figure 6.17), so the pull that they bear falls with their width.
fn clings(pull: f32) -> f32 {
    LAYER * (DUST_BEARS / pull.max(1.)).min(Stuff::Dirt.grain())
}
const LAYER: f32 = THIRD * GRAIN;
const THIRD: f32 = 0.33 * 0.667;
/// Crumbs of broken snow in kg/m² that freeze on to what they touch, which takes less than
/// a second (Szabo and Schneebeli 2007): as much of one layer of a quarter of a
/// millimetre. Nobody has measured how many there are.
pub const POWDER: f32 = THIRD * ICE * 0.25 * 1e-3;
const DUST_BEARS: f32 = 0.009;

/// Strength in Pa of snow within itself, by its density in kg/m³, and its hold on a
/// smooth surface.
///
/// Snow that has lain on steel holds with 0.15 to 0.6 kPa, most at -5 °C (Cao and
/// others 2024), and blocks that were just laid on it slide at 18 to 27 degrees, by
/// friction alone. What sticks to a thing that moves lies between the two.
fn snow_pa(density: f32, celsius: f32) -> (f32, f32) {
    let own = 1e3 * (density / 100.).powf(2.2);
    let warm = smooth(-15., -5., celsius) * (1. - 0.4 * smooth(-5., 0., celsius));
    (own, 60. + 250. * warm)
}
/// Hold of ice on steel, Pa: 105 to 130 kPa from -4 to -8 °C (Cao and others 2022).
/// Paint has more and rubber less. It melts at the skin near 0 °C.
fn ice_pa(celsius: f32) -> f32 {
    1.3e5 * smooth(0.5, -5., celsius)
}

impl State {
    /// Mean speed in m/s at which the layer creeps along the surface under a pull
    /// `along` it, while `press` pushes it on. Zero as long as it holds.
    ///
    /// A paste is a Bingham fluid that shears below and rides as a plug on top
    /// (Coussot 1994). Dry grains fall over each other, and what is firmer than its hold
    /// on the surface slides off whole. None gets faster than it would over a hand's
    /// breadth of free slide.
    pub fn creeps(&self, along: f32, press: f32) -> f32 {
        let excess = self.excess(along, press);
        if excess <= 0. || self.deep <= 0. {
            return 0.;
        }
        let falls = (2. * excess * 0.05).sqrt();
        if self.thick <= 0. || self.sticks < self.stays {
            return falls;
        }
        let h = self.deep;
        let shears = h * (excess / along).min(1.);
        let flows =
            self.mass / h * along * shears * shears * (3. * h - shears) / (6. * self.thick * h);
        flows * falls / (flows + falls)
    }
    /// Share of the layer that can go before the rest is thin enough to hold. Dry grains
    /// all go, but for the dust that clings.
    pub fn moves(&self, along: f32, press: f32) -> f32 {
        let pull = along - self.rubs * press.max(0.);
        if pull <= 0. || self.mass <= 0. {
            return 0.;
        }
        let holds = self.stays.min(self.sticks) / pull;
        (1. - holds.max(self.clings(along.hypot(press))) / self.mass).clamp(0., 1.)
    }
    /// What is left of a pull after strength and friction, m/s². Below zero it is how
    /// much more would be needed.
    pub fn excess(&self, along: f32, press: f32) -> f32 {
        if self.mass <= 0. {
            return -f32::INFINITY;
        }
        // Dust holds on by itself up to this pull.
        if self.mass <= self.clings(along.hypot(press)) {
            return along - self.dust_bears();
        }
        along - self.stays.min(self.sticks) / self.mass - self.rubs * press.max(0.)
    }
    /// Dry dust in kg/m² that holds on by itself under this pull.
    pub fn clings(&self, pull: f32) -> f32 {
        self.dust * clings(pull)
    }
    /// The pull in m/s² beyond which not even all of a dust as thin as this holds on.
    pub fn dust_bears(&self) -> f32 {
        let layer = self.mass / self.dust.max(1e-6);
        if layer > clings(0.) {
            0.
        } else {
            LAYER * DUST_BEARS / layer
        }
    }
    /// What of the layer stays on a surface that throws it off with the pull `out`,
    /// kg/m². The rest leaves in lumps. `along` helps to tear it off.
    pub fn keeps(&self, out: f32, along: f32) -> f32 {
        if out <= 0. || self.mass <= 0. {
            return self.mass;
        }
        let pull = (out * out + along * along).sqrt();
        let dust = self.clings(pull);
        let whole = if self.mass * pull > self.sticks {
            0.
        } else {
            self.mass
        };
        whole.min(self.tears / pull).max(dust).min(self.mass)
    }
}

/// Mean speed in m/s of loose water of so many kg/m² that runs under this pull, over a
/// skin of water. Laminar as Nusselt 1916 has it, and as rough as a smooth channel
/// when it is thick.
pub fn runs(film: f32, along: f32) -> f32 {
    if film <= 0. || along <= 0. {
        return 0.;
    }
    let h = film / WATER;
    let smooth = WATER * along * h * h / (3. * VISCOSITY);
    let rough = (2. * along * h / 0.02).sqrt();
    smooth * rough / (smooth + rough)
}
/// Water in kg/m² that stays on a surface which comes out of it at `speed` m/s (Landau and
/// Levich 1942) under this gravity, m/s². From half a millimetre on it falls back at once on
/// Earth, and the thickness of all films goes with the length over which tension holds water.
pub fn film(speed: f32, gravity: f32) -> f32 {
    let gravity = gravity.max(1e-3);
    let slow = VISCOSITY * speed.max(0.) / TENSION;
    let high = (TENSION / (WATER * gravity)).sqrt();
    (0.94 * slow.cbrt().powi(2) * high * WATER).min(0.5 * (STANDARD / gravity).sqrt())
}
/// Water in kg/m² that stays as drops on a surface under this pull along it. The
/// largest drop that holds is as wide as the root of tension over weight.
pub fn beads(base: &Base, along: f32) -> f32 {
    base.beads * (STANDARD / along.max(0.01)).sqrt()
}
/// Mass in kg of a drop that this pull tears off, and how much water in kg/m² hangs
/// on until then. Drops from a wide tip have a radius near 1.6 times the root of
/// tension over weight, and what falls from an edge has 20 to 50 µl (Harkins and Brown
/// 1919).
pub fn drips(out: f32) -> [f32; 2] {
    let width = (TENSION / (WATER * out.max(0.01))).sqrt();
    let radius = 0.8 * width;
    let kg = WATER * 4.19 * radius.powi(3);
    [kg, kg / (std::f32::consts::PI * (1.6 * width).powi(2))]
}

/// Water in kg/m² that a wet surface of this temperature loses in a second to air of
/// another temperature and humidity (0 to 1) that goes past at `wind` m/s.
///
/// What carries heat to the surface carries vapour away (Lewis). At 20 °C and half of
/// the vapour that the air can hold that is 0.15 mm in an hour at rest and 1.1 mm at
/// 10 m/s, as Blocken and Carmeliet 2015 have it for windows.
pub fn dries(celsius: f32, air: f32, humidity: f32, wind: f32) -> f32 {
    let vapour = |t: f32| 611. * (17.27 * t / (t + 237.3)).exp();
    let missing = (vapour(celsius) - humidity.clamp(0., 1.) * vapour(air)).max(0.);
    warms(wind) * missing / (66. * EVAPORATES)
}
/// Heat that a kg of water takes along as it dries, J.
pub const EVAPORATES: f32 = 2.46e6;

/// Heat in W/m² that a surface takes from air which is a degree warmer (Jürges 1924).
pub fn warms(wind: f32) -> f32 {
    if wind < 5. {
        5.8 + 3.9 * wind
    } else {
        7.1 * wind.powf(0.78)
    }
}

/// The part of all that lies between two surfaces that the first one keeps when they
/// come apart, by how firmly each holds it and how firmly it holds together, Pa.
///
/// It breaks at the weakest place. A layer that is weaker than its hold on both tears
/// in itself, near its middle, as paint does between two rollers. One that is stronger
/// goes with the surface that holds it better.
pub fn parts(first: f32, second: f32, itself: f32) -> f32 {
    let (a, b) = (first.max(0.) + 1e-3, second.max(0.) + 1e-3);
    let better = a.powi(4) / (a.powi(4) + b.powi(4));
    let tears = a.min(b) / (a.min(b) + itself.max(0.));
    // Nothing is all one way or the other until one side is twice as strong.
    let whole = 1. - smooth(0.4, 0.8, tears);
    0.5 + whole * (better - 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mud(index: f32) -> Stock {
        let [plastic, liquid] = limits(1.);
        let mut stock = Stock {
            soil: 0.01,
            set: 1.,
            ..Stock::default()
        };
        stock.kg[Stuff::Mud as usize] = 14.;
        stock.kg[Stuff::Water as usize] = 14. * (plastic + index * (liquid - plastic));
        stock
    }

    /// Clay that is stiff comes off clean, and what is soft leaves a layer behind
    /// (Zimnik and others 2000, Yuan and others 2025).
    #[test]
    fn stiff_mud_comes_off_clean_and_soft_mud_tears() {
        for (index, clean) in [(0., true), (0.2, true), (1.2, false), (2., false)] {
            let state = mud(index).state(&Base::RUBBER, &Habits::default(), 15.);
            assert_eq!(state.sticks < state.tears, clean, "{index}: {state:?}");
        }
    }
    /// Six marine clays had 38 Pa at 2.5 and 1.5 kPa at 0.87 (Hotta and others 2024).
    #[test]
    fn mud_weakens_with_water() {
        assert!((30.0..90.).contains(&paste_pa(2.5)));
        assert!((1300.0..3200.).contains(&paste_pa(0.87)));
        let all: Vec<f32> = (0..40).map(|i| paste_pa(0.1 * i as f32)).collect();
        assert!(all.windows(2).all(|w| w[1] < w[0]));
    }
    /// 10 litres an hour for each metre of its width run down a wall in a film of
    /// 0.13 mm (Beijer 1977), and Nusselt has 0.1 mm.
    #[test]
    fn films_run_as_on_a_wall() {
        let flows = |kg: f32| kg * runs(kg, STANDARD) * 3600.;
        assert!((flows(0.104) / 10. - 1.).abs() < 0.2, "{}", flows(0.104));
    }
    /// Blocken and Carmeliet 2015 for windows, mm/h.
    #[test]
    fn films_dry_as_on_windows() {
        for (wind, rate) in [(0., 0.18), (10., 1.17), (40., 4.15)] {
            let ours = 3600. * dries(20., 20., 0.5, wind);
            assert!(
                (ours / rate - 1.).abs() < 0.3,
                "{ours} and not {rate} at {wind} m/s"
            );
        }
    }
    #[test]
    fn drops_from_an_edge_are_as_large_as_measured() {
        let kg = drips(STANDARD)[0];
        assert!((2e-5..5e-5).contains(&kg), "{kg} kg");
    }
    /// All that tension holds up against gravity goes with the root of one over the other.
    #[test]
    fn drops_and_films_are_larger_on_the_moon() {
        const MOON: f32 = 1.62;
        let longer = (STANDARD / MOON).sqrt();
        let same = |a: f32, b: f32| assert!((a / b - 1.).abs() < 1e-3, "{a} and not {b}");
        same(beads(&Base::GLASS, MOON), longer * Base::GLASS.beads);
        same(drips(MOON)[0], longer.powi(3) * drips(STANDARD)[0]);
        same(drips(MOON)[1], longer * drips(STANDARD)[1]);
        for speed in [0.01, 10.] {
            same(film(speed, MOON), longer * film(speed, STANDARD));
        }
    }
    /// Stiff mud lets go of the surface before it flows, and soft mud runs.
    #[test]
    fn stiff_mud_slides_off_whole() {
        let speed = |index: f32| {
            let state = mud(index).state(&Base::PAINT, &Habits::default(), 15.);
            let gives = state.stays.min(state.sticks) / state.mass;
            state.creeps(1.2 * gives, 0.) / (0.2 * gives * 0.1).sqrt()
        };
        assert!((speed(-0.2) - 1.).abs() < 1e-3 && speed(1.) < 0.9);
    }
    #[test]
    fn a_layer_goes_with_who_holds_it_better() {
        assert!(parts(1e4, 1e3, 1e5) > 0.95);
        assert!(parts(1e3, 1e4, 1e5) < 0.05);
        assert!((parts(1e4, 2e3, 100.) - 0.5).abs() < 0.05);
    }
}
