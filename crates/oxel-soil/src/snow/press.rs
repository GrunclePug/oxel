//! How snow gives way under a plate, a boot or a wheel.
//!
//! Snow gets denser under a load and goes nowhere: below 450 kg/m³ the snow under
//! a plate sinks straight down and the snow beside it does not move (Abele 1970,
//! CRREL Research Report 273, and Richmond and Blaisdell 1981, Special Report
//! 81-17). So one column is one test piece.
use super::{ICE, Snow, bonds::SnowBondParams};

oxel_systems::params! {
    /// Snow compaction and lateral squeeze parameters (Abele & Gow 1975; Richmond et al. 1990).
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct SnowPressParams {
        /// Reference compaction pressure (Abele & Gow 1975), Pa.
        pub packs_pa: f64 = 130e3, "snow packing pressure" [20e3..=500e3, "Pa", 5e3];
        /// Pressure-compaction exponent (Abele & Gow 1975).
        pub bends: f64 = 0.43, "snow packing exponent" [0.15..=0.8, "", 0.01];
        /// Multi-pass kneading exponent (Kragelskii 1945 / Abele 1990).
        pub kneads: f64 = 0.255, "snow kneading exponent" [0.05..=0.6, "", 0.01];
        /// Elastic dent depth on bonded 300 kg/m³ snow before rupture (Abele 1970), m.
        pub dents_m: f64 = 0.017, "bonded snow dent" [0.002..=0.05, "m", 0.001];
        /// Density exponent of bonded snow pre-rupture stiffness.
        pub stiffens: f64 = 2.2, "snow dent stiffness power" [0.5..=4.0, "", 0.1];
        /// Shear strength of freshly packed snow squeezed beneath a tyre (Richmond et al. 1990), Pa.
        pub squeezes_pa: f64 = 19e3, "snow squeeze strength" [5e3..=60e3, "Pa", 1e3];
        /// Exponential squeeze rate per tyre pass.
        pub flows: f64 = 3., "snow squeeze rate" [0.5..=10.0, "", 0.2];
    }
}

/// A pass that adds less than this share of one is over.
const NOTHING: f64 = 1e-3;

/// A load on snow during one step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Press {
    pub pascals: f64,
    /// Share of the area that it rests on.
    pub covered: f64,
    /// Its shorter side in m. Zero is a piston in a cylinder, whose load goes all the
    /// way down.
    pub width: f64,
    /// Passes of a rolling load during the step: its way over the length of its
    /// contact. A load that stands makes none.
    pub passes: f64,
    pub dt: f64,
}

/// How far a pressure packs snow, without a unit. Zero is loose, infinity is ice.
fn effort(pascals: f64, p: &SnowPressParams) -> f64 {
    (pascals / p.packs_pa).powf(p.bends)
}
fn pressure(effort: f64, p: &SnowPressParams) -> f64 {
    p.packs_pa * effort.max(0.).powf(1. / p.bends)
}
/// Thickness in m of packed snow that stays under a tyre of this width in m. More of it
/// goes aside.
fn stays(pascals: f64, width: f64, p: &SnowPressParams) -> f64 {
    let over = pascals / p.squeezes_pa - std::f64::consts::PI;
    if over > 0. && width > 0. {
        0.5 * width / over
    } else {
        f64::INFINITY
    }
}

impl Snow {
    /// Depth that this snow would have if nothing had ever pressed it, m.
    pub fn loose_depth(&self) -> f64 {
        self.depth + self.pressed.max(0.)
    }
    /// Its effort when it is this deep, m.
    fn packed_at(&self, depth: f64) -> f64 {
        let ice = self.swe * 1000. / ICE;
        let loose = (ice / self.loose_depth()).ln();
        (loose / (ice / depth).ln() - 1.).max(0.)
    }
    fn depth_at(&self, effort: f64) -> f64 {
        let ice = self.swe * 1000. / ICE;
        ice * (self.loose_depth() / ice).powf(1. / (1. + effort))
    }
    fn packs(&self) -> bool {
        self.swe > 0. && self.depth * ICE > 1000. * self.swe * (1. + 1e-9)
    }
    /// Share of the depth that breaks down under a load. What lies deeper carries it,
    /// because it spreads by half a width per width to every side. An 18 cm plate with
    /// 358 kPa on 340 kg/m³ packed the upper 32 cm (Wuori 1962, in Abele 1990, fig. 42).
    fn reach(&self, pascals: f64, width: f64, bonds: &SnowBondParams) -> f64 {
        if width <= 0. {
            return 1.;
        }
        let below = self.breaks_at_with(1000. * self.swe / self.loose_depth(), bonds);
        let deep = width * ((pascals / below).sqrt() - 1.);
        (deep / self.loose_depth()).clamp(1e-3, 1.)
    }
    /// Pressure in Pa that the part of this snow carries which the same load has pressed
    /// before. Loose snow beside it in the cell does not make that softer.
    pub fn carries(&self, covered: f64) -> f64 {
        self.carries_with(
            covered,
            &SnowPressParams::default(),
            &SnowBondParams::default(),
        )
    }
    /// Bearing pressure of the pressed share using caller-supplied press and bond parameters, Pa.
    pub fn carries_with(&self, covered: f64, p: &SnowPressParams, bonds: &SnowBondParams) -> f64 {
        if !self.packs() {
            return self.breaks_at_with(self.density(), bonds);
        }
        let ice = 1000. * self.swe / ICE;
        let under =
            (self.loose_depth() - self.pressed.max(0.) / covered.clamp(1e-9, 1.)).max(1.001 * ice);
        self.breaks_at_with(ICE * ice / under, bonds)
            .max(pressure(self.packed_at(under), p))
    }

    /// The same of the share of the column that something has sunk into.
    pub fn carries_under(&self, covered: f64) -> f64 {
        self.carries_under_with(
            covered,
            &SnowPressParams::default(),
            &SnowBondParams::default(),
        )
    }
    /// Bearing pressure under a sunk share using caller-supplied press and bond parameters, Pa.
    pub fn carries_under_with(
        &self,
        covered: f64,
        p: &SnowPressParams,
        bonds: &SnowBondParams,
    ) -> f64 {
        let whole = self.breaks_at_with(self.density(), bonds);
        if !self.packs() {
            return f64::INFINITY;
        }
        let under = self.loose_depth() - self.pressed.max(0.) / covered.clamp(1e-3, 1.);
        if under * ICE <= 1000. * self.swe {
            return f64::INFINITY;
        }
        whole.max(pressure(self.packed_at(under), p))
    }
    /// Something sinks into a share of this snow and takes `way` m off the mean
    /// depth, down to ice at most. Returns what it took.
    pub fn sink(&mut self, way: f64, covered: f64) -> f64 {
        self.sink_with(way, covered, &SnowBondParams::default())
    }
    /// Sink into a share of this snow using caller-supplied bond parameters, m.
    pub fn sink_with(&mut self, way: f64, covered: f64, bonds: &SnowBondParams) -> f64 {
        let covered = covered.clamp(1e-3, 1.);
        let under = self.loose_depth() - self.pressed.max(0.) / covered;
        let left = covered * (under - 1000. * self.swe / ICE);
        let way = way.min(left).max(0.);
        if way > 0. && self.packs() {
            self.depth -= way;
            self.pressed = self.pressed.max(0.) + way;
            self.break_bonds_with((way / under).min(covered), bonds);
            return way;
        }
        0.
    }

    /// Press this snow down. Returns how much shorter it got in m. The covered part
    /// alone gives way, so many short touches of the same part add up to one.
    pub fn press(&mut self, load: Press) -> f64 {
        self.press_with(
            load,
            &SnowPressParams::default(),
            &SnowBondParams::default(),
        )
    }
    /// Press this snow down using caller-supplied press and bond parameters, m.
    pub fn press_with(&mut self, load: Press, p: &SnowPressParams, bonds: &SnowBondParams) -> f64 {
        let covered = load.covered.min(1.);
        let sound = [load.pascals, load.covered, load.dt]
            .iter()
            .all(|v| v.is_finite() && *v > 0.);
        if !sound || !self.packs() {
            return 0.;
        }
        let (loose, pressed) = (self.loose_depth(), self.pressed.max(0.));
        let holds = load.pascals / self.breaks_at_with(self.density(), bonds);
        let part = if holds > 1. {
            covered * self.reach(load.pascals, load.width, bonds)
        } else {
            covered
        };
        // Depth of the pressed part as if all of the column were like it.
        let under = loose - pressed / part;
        if under * ICE <= 1000. * self.swe {
            return 0.;
        }
        // Snow has to be set in motion, so it falls at `sqrt(pull * way)`.
        let pull = covered * covered * load.pascals / (part * 1000. * self.swe);
        let once = effort(load.pascals, p);
        let first = self.depth_at(once);
        let mut kneads = 0.;
        let end = if holds > 1. {
            let before = (self.packed_at(under) / once).powf(1. / p.kneads).max(1.);
            let falls = 2. * (part * (under - first).max(0.) / pull).sqrt();
            kneads = load.passes.max(0.) * (1. - falls / load.dt).max(0.);
            if under <= first && kneads <= NOTHING * before {
                return 0.;
            }
            self.depth_at(once * (before + kneads).powf(p.kneads))
        } else {
            loose - self.dent(holds, p)
        };
        let way = part * (under - end);
        if way <= 0. {
            return 0.;
        }
        let left = (way.sqrt() - 0.5 * pull.sqrt() * load.dt).max(0.);
        let sinks = way - left * left;
        self.depth -= sinks;
        self.pressed = pressed + sinks;
        // Below the reach of the load the bonds are whole, and what lies above is hard
        // enough by its density. The first fall breaks those of the covered part as it
        // goes, and a pass over packed snow breaks what grew back.
        if holds > 1. && part >= covered {
            let fallen = |pressed: f64| (pressed / (part * (loose - first))).clamp(0., 1.);
            let whole = 1. - covered * fallen(pressed);
            let stays = if whole > 0. {
                (1. - covered * fallen(self.pressed)) / whole
            } else {
                1.
            };
            self.break_bonds_with(1. - stays * (-covered * kneads).exp(), bonds);
        }
        sinks
    }
    /// Let go of what a rolling load squeezes out to its sides after it packed the snow.
    /// Returns that ice in m of water and its density in kg/m³. Water stays.
    pub fn squeeze(&mut self, load: Press) -> [f64; 2] {
        self.squeeze_with(
            load,
            &SnowPressParams::default(),
            &SnowBondParams::default(),
        )
    }
    /// Squeeze packed snow out using caller-supplied press and bond parameters.
    pub fn squeeze_with(
        &mut self,
        load: Press,
        p: &SnowPressParams,
        bonds: &SnowBondParams,
    ) -> [f64; 2] {
        let covered = load.covered.min(1.);
        let left = stays(load.pascals, load.width, p);
        if !(left.is_finite() && covered > 0. && load.passes > 0.) || !self.packs() {
            return [0.; 2];
        }
        let loose = self.loose_depth();
        let under = loose - self.pressed.max(0.) / covered;
        // Snow that still falls, or lies on some that carries it, stays where it is.
        if under <= left
            || under > 1.01 * self.depth_at(effort(load.pascals, p))
            || self.reach(load.pascals, load.width, bonds) < 1.
        {
            return [0.; 2];
        }
        let density = 1000. * self.swe / under;
        let share = (1. - left / under) * -(-p.flows * load.passes).exp_m1();
        // A cell knows one mass, so the part beside a tyre that covers it halfway gives
        // some of its own. This form comes out alike in one step and in many.
        let keeps = (1. - share).powf(covered);
        let ice = self.swe * (1. - keeps);
        self.swe -= ice;
        let loose = loose * keeps;
        self.pressed = covered * (loose - under * (1. - share));
        self.depth = loose - self.pressed;
        [ice, density]
    }
    /// How far bonded snow yields under this share of the load that breaks it, m.
    fn dent(&self, share: f64, p: &SnowPressParams) -> f64 {
        let loose = 1000. * self.swe / self.loose_depth();
        share * (p.dents_m * (300. / loose).powf(p.stiffens)).min(0.05 * self.loose_depth())
    }

    /// How far a rolling load of this pressure in Pa and width in m will sink in m, without
    /// what it squeezes out. As work that would hold a wheel back three to five times as
    /// much as measured on 22 to 31 cm of snow (`snow/rolling-resistance`).
    pub fn sinks(&self, pascals: f64, width: f64) -> f64 {
        self.sinks_with(
            pascals,
            width,
            &SnowPressParams::default(),
            &SnowBondParams::default(),
        )
    }
    /// Predicted rolling sinkage using caller-supplied press and bond parameters, m.
    pub fn sinks_with(
        &self,
        pascals: f64,
        width: f64,
        p: &SnowPressParams,
        bonds: &SnowBondParams,
    ) -> f64 {
        self.way(pascals, width, p, bonds)
            .map_or(0., |w| w.part * w.long)
    }
    /// The same, and the work in J/m² that takes. That work holds a wheel back.
    pub fn gives(&self, pascals: f64, width: f64) -> [f64; 2] {
        self.gives_with(
            pascals,
            width,
            &SnowPressParams::default(),
            &SnowBondParams::default(),
        )
    }
    /// Predicted rolling sinkage and compaction work using caller-supplied press and bond parameters.
    pub fn gives_with(
        &self,
        pascals: f64,
        width: f64,
        p: &SnowPressParams,
        bonds: &SnowBondParams,
    ) -> [f64; 2] {
        let Some(Way {
            part,
            long,
            under,
            hard,
        }) = self.way(pascals, width, p, bonds)
        else {
            return [0.; 2];
        };
        // Gauss points of the pressure over the way.
        const POINTS: [(f64, f64); 4] = [
            (0.069_432, 0.173_927),
            (0.330_009, 0.326_073),
            (0.669_991, 0.326_073),
            (0.930_568, 0.173_927),
        ];
        let work = |(at, weight): (f64, f64)| {
            weight * long * pressure(self.packed_at(under - at * long), p).clamp(hard, pascals)
        };
        [
            part * long,
            part * POINTS.into_iter().map(work).sum::<f64>(),
        ]
    }
    #[expect(
        clippy::neg_cmp_op_on_partial_ord,
        reason = "rejects NaN as well as pressures at or below hard"
    )]
    fn way(
        &self,
        pascals: f64,
        width: f64,
        p: &SnowPressParams,
        bonds: &SnowBondParams,
    ) -> Option<Way> {
        let hard = self.breaks_at_with(self.density(), bonds);
        if !(pascals > hard) || !self.packs() {
            return None;
        }
        let part = self.reach(pascals, width, bonds);
        let (loose, pressed) = (self.loose_depth(), self.pressed.max(0.));
        let under = loose - pressed / part;
        let end = self.depth_at(effort(pascals, p) * 2f64.powf(p.kneads));
        let long = under - end;
        (long > 0. && under * ICE > 1000. * self.swe).then_some(Way {
            part,
            long,
            under,
            hard,
        })
    }
}

/// What a rolling load still has to press down.
struct Way {
    /// Share of the depth that breaks.
    part: f64,
    /// Length in m by which that would shorten if all of the snow were like it.
    long: f64,
    /// Its depth before, m.
    under: f64,
    /// Pressure in Pa at which it starts.
    hard: f64,
}
