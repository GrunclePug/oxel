//! When ground gives way and how what broke runs. Soil that sticks stands as
//! steep as it is until a slab of it or a wedge above the foot of a face weighs
//! more than its strength holds. Loose grains only ever have their friction.
use super::{FLOWING_SAND, G, Layer, Strata, contact::DAMP_REPOSE, pores, weighted};
use pores::WATER_DENSITY;

oxel_systems::params! {
    /// Strength and yield thresholds for cohesive soil banks and rubble slides.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct BankLaws {
        /// Below this cohesion [Pa] soil counts as loose grains (holds a 5 mm step).
        pub sticks_pa: f64 = 20., "cohesion stick threshold" [1.0..=200.0, "Pa", 1.0];
        /// Least yield stress [Pa] under which wet mud flows (Coussot 1994).
        pub mud_yield_pa: f64 = 20., "mud yield stress" [1.0..=200.0, "Pa", 1.0];
        /// Share of crumb cohesion kept while lumps roll.
        pub rolling_cohesion: f64 = 0.8, "rolling lump cohesion" [0.1..=1.0, "", 0.05];
        /// Critical compaction above which wet soil must dilate before shearing (Iverson et al. 2000).
        pub critical_compaction: f64 = 0.73, "critical state compaction" [0.3..=0.95, "", 0.01];
        /// Conductivity [m/s] above which dense soil drains fast enough to slide.
        pub drains_mps: f64 = 1e-3, "drainage slide conductivity" [1e-5..=0.05, "m/s", 1e-4];
    }
}

/// Below this cohesion [Pa] soil counts as loose grains. It holds a step of 5 mm.
pub(super) const STICKS: f64 = 20.;
/// How many times as steep as it came to lie a heap has to be before it slides again. Dry
/// sand starts at 34° and stops at 31°.
pub const STARTS: f64 = 1.1;

/// What keeps a layer from moving, as slopes: a force over its weight.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Grip {
    /// While it rests and while it runs, both with the water in it.
    pub rest: f64,
    pub flow: f64,
    /// Share of its weight that water carries.
    pub lift: f64,
    /// Slope of the water in it. Where the water lies level it only makes the
    /// soil lighter, and where it runs down along the slope it also pushes.
    pub fall: f64,
    /// Mean diameter of its grains, m. Fast grains in a thin layer rub harder.
    pub grain: f64,
    /// It is one with the ground below and does not give way by itself.
    pub stands: bool,
}
impl Grip {
    /// A layer without any water that could carry it.
    pub fn dry(layer: &Layer) -> Self {
        Self {
            rest: layer.rest_slope(),
            flow: layer.flowing(),
            grain: grain(layer.fractions()),
            ..Self::default()
        }
    }
    /// What holds it against a slope that drives it. Ground that stands takes its
    /// own weight whatever the slope, and has its friction left.
    #[inline]
    fn against(&self, own: f64, drive: f64) -> f64 {
        own + if self.stands {
            drive
        } else {
            self.lift * (drive - self.fall).max(0.)
        }
    }
    #[inline]
    pub(super) fn at_rest(&self, drive: f64) -> f64 {
        self.against(self.rest, drive)
    }
    /// The steepest slope on which it rests, where [`Self::at_rest`] takes just that.
    #[inline]
    pub fn repose(&self) -> f64 {
        if self.stands {
            f64::INFINITY
        } else if self.rest <= self.fall {
            self.rest
        } else {
            (self.rest - self.lift * self.fall) / (1. - self.lift).max(1e-9)
        }
    }
    /// Loire sand of 0.8 mm on a rough plane ran at a speed u over sqrt(g h) of
    /// -0.77 + 0.65 h/s, where s is the thickness at which it stops on that slope,
    /// and that follows from the friction (Forterre and Pouliquen 2003, table 1).
    /// This is the same turned round: what friction has on top at a speed.
    #[inline]
    pub(super) fn running(&self, drive: f64, speed: f64, depth: f64) -> f64 {
        const MORE: f64 = 0.95 - 0.51;
        const LAYER: f64 = 2.03;
        let layers = depth / (LAYER * self.grain);
        let faster = if self.grain > 0. && depth > 0. {
            MORE / (1. + 0.65 * layers / (speed / (G * depth).sqrt() + 0.77))
                - MORE / (1. + 0.65 * layers / 0.77)
        } else {
            0.
        };
        self.against(self.flow + faster * (1. - self.lift), drive)
    }
}

/// Mean diameter of gravel, sand, dirt and mud together, m.
#[inline]
fn grain(parts: [f64; 4]) -> f64 {
    weighted(parts, [10e-3, 0.5e-3, 0.05e-3, 0.005e-3])
}

#[inline]
fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// One column of a bank.
#[derive(Clone, Copy, Debug, Default)]
pub struct Slice {
    /// Height of its surface, and how deep its soil is, m.
    pub top: f64,
    pub depth: f64,
    /// What presses on it, Pa.
    pub load: f64,
    /// A slope of the plane up to which it does not push, whatever is below. 0 will do,
    /// and more spares the question.
    pub stands: f64,
}

/// The part of a bank that breaks off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wedge {
    /// Its strength over its weight along the plane below it.
    pub safety: f64,
    /// Slope of that plane, which starts at the foot. It stays on the rock
    /// where it meets it.
    pub slope: f64,
    /// Columns above it, from the foot inwards.
    pub count: usize,
}
impl Wedge {
    /// Height of the plane below a column.
    pub fn under(&self, slices: &[Slice], foot: f64, width: f64, k: usize) -> f64 {
        plane(&slices[k], foot, self.slope, width, k)
    }
}

#[inline]
fn plane(slice: &Slice, foot: f64, slope: f64, width: f64, k: usize) -> f64 {
    (foot + (k as f64 + 0.5) * width * slope).max(slice.top - slice.depth)
}

/// The plane through a bank on which it slides most easily (Culmann, with the
/// slip surface along the rock where that is higher). Slices go inwards from the
/// foot, which has a height and may lie under water. Weak ends of the strip do not
/// help, but a load is held by both sides of the strip that it stands on. `ground`
/// tells what is below a column, and is asked only about those that count.
pub fn wedge(
    slices: &[Slice],
    mut ground: impl FnMut(usize) -> Strata,
    foot: f64,
    pond: f64,
    width: f64,
) -> Option<Wedge> {
    const SLOPES: [f64; 10] = [0., 0.2, 0.35, 0.5, 0.7, 1., 1.5, 1.8, 2.2, 3.5];
    let mut worst: Option<Wedge> = None;
    for slope in SLOPES {
        // How steep the plane is below each column that lies on it.
        let steep = |k: usize, base: f64, last: f64| {
            let (from, run) = if k == 0 {
                (foot, 0.5 * width)
            } else {
                (last, width)
            };
            ((base - from) / run).max(0.)
        };
        let mut last = foot;
        let planes = slices
            .iter()
            .enumerate()
            .map(|(k, s)| (k, s, plane(s, foot, slope, width, k)));
        let pushed = planes
            .take_while(|(_, s, base)| s.top - base > 0.)
            .any(|(k, s, base)| steep(k, base, std::mem::replace(&mut last, base)) > s.stands);
        if !pushed {
            continue;
        }
        let (mut pushes, mut holds, mut last) = (0., 0., foot);
        for (k, slice) in slices.iter().enumerate() {
            let base = plane(slice, foot, slope, width, k);
            let deep = slice.top - base;
            let done = deep <= 0.;
            if !done {
                let ground = ground(k);
                let tan = steep(k, base, last);
                let cos = 1. / (1. + tan * tan).sqrt();
                let sin = tan * cos;
                let at = ground.at(deep);
                let drowned = (slice.top.min(pond) - base).max(0.);
                let weight = ground.weight(deep) - WATER_DENSITY * G * drowned;
                let table = slice.top - ground.table();
                let water = WATER_DENSITY * G * (table - base.max(pond)).max(0.) * ground.yields();
                // Each side of the strip holds with its cohesion.
                let load = (slice.load - 2. * at.cohesion * deep / width / sin.max(0.1)).max(0.);
                pushes += (weight + load) * sin;
                holds +=
                    at.cohesion / cos + ((weight + load) * cos - water / cos).max(0.) * at.friction;
                // On the rock a scarp can open behind any column.
                let scarp = base > foot + (k as f64 + 0.5) * width * slope;
                if scarp && pushes > 0. {
                    let safety = (holds + at.cohesion * deep / width) / pushes;
                    if worst.is_none_or(|w| safety < w.safety) {
                        worst = Some(Wedge {
                            safety,
                            slope,
                            count: k + 1,
                        });
                    }
                }
                last = base;
            }
            if done {
                if pushes > 0. {
                    let safety = holds / pushes;
                    if worst.is_none_or(|w| safety < w.safety) {
                        worst = Some(Wedge {
                            safety,
                            slope,
                            count: k,
                        });
                    }
                }
                break;
            }
        }
    }
    worst
}

impl Strata {
    /// Whether it sticks at all. A skin that has dried does not count.
    pub fn sticks(&self) -> bool {
        self.stickiest() > STICKS
    }
    /// The slope at which a layer of it as deep as this stands on a plane that
    /// goes far in both directions, when its water lies level. Infinite if its
    /// cohesion holds it on any.
    pub fn steepest(&self) -> f64 {
        self.beds()
            .map(|d| {
                let at = self.at(d);
                let c = at.cohesion / at.stress.max(1.);
                let root = 1. - 4. * c * (at.friction + c);
                if root < 0. {
                    f64::INFINITY
                } else {
                    2. * (at.friction + c) / (1. + root.sqrt())
                }
            })
            .fold(f64::INFINITY, f64::min)
    }
    /// The depth at which a slab slides off a long slope most easily, if one does.
    /// `lean` gives the slope of the ground and of the water in it for a slab of a
    /// thickness.
    pub fn slab(&self, lean: impl Fn(f64) -> [f64; 2]) -> Option<f64> {
        let mut worst = (1., None);
        for d in self.beds() {
            let [slope, fall] = lean(d);
            if slope <= 0. {
                continue;
            }
            let at = self.at(d);
            let weight = self.weight(d);
            let water = self.water(d) * self.yields();
            let level = water * (1. - (fall / slope).min(1.));
            let holds = at.cohesion * (1. + slope * slope) + (weight - water).max(0.) * at.friction;
            let safety = holds / ((weight - level) * slope);
            if safety < worst.0 {
                worst = (safety, Some(d));
            }
        }
        worst.1
    }
    /// How a layer holds on that has come loose, down to a depth.
    pub fn grip(&self, layer: &Layer, depth: f64) -> Grip {
        let parts = layer.fractions();
        let weight = self.weight(depth).max(1e-9);
        // Where it is full, water that was on its way down counts as well.
        let lift = (self.squeezed(depth) / weight).min(1.) * self.yields();
        let rubs = weighted(parts, [0.65, FLOWING_SAND, 0.55, 0.40]).min(self.friction);
        // Lumps that stick to each other still roll as lumps. However thin the layer, a heap
        // of them is no steeper than heaps of damp soil are.
        let steeper = (weighted(parts, DAMP_REPOSE) - self.friction).max(0.);
        let sticks = (self.crumbs(depth) / weight).min(steeper);
        let rest = self.friction * (1. - lift) + sticks;
        // Fines take up the water once they are stirred, and flatten out the more of it they
        // hold. Between sand grains the water changes nothing as long as it lies level.
        let fines = parts[2] + parts[3];
        let rest = rest + (layer.rest_slope() * (1. - lift) - rest).min(0.) * fines;
        let laws = BankLaws::default();
        let most = weighted(parts, DAMP_REPOSE) * (1. - lift) - rest;
        let holds = (laws.mud_yield_pa * parts[3] / weight).min(most.max(0.));
        let rest = rest + holds;
        Grip {
            rest,
            flow: (rubs * (1. - lift) + laws.rolling_cohesion * sticks + holds).min(rest / STARTS),
            lift,
            fall: 0.,
            grain: grain(parts),
            stands: false,
        }
    }
}

/// Share of the pressure in its pores that stays when a soil starts to slide.
/// Dense soil swells then and sucks at its water, and unless more can come in
/// fast, it only creeps, by less than a millimetre in a second.
pub(super) fn yields(layer: &Layer) -> f64 {
    let laws = BankLaws::default();
    if layer.compaction <= laws.critical_compaction
        || pores::conductivity(layer.fractions()) > laws.drains_mps
    {
        1.
    } else {
        1. - smooth((layer.compaction - laws.critical_compaction) / 0.1)
    }
}
