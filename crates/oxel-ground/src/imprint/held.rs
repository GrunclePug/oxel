//! What becomes of a print once nothing presses on it any more.
//!
//! A print remembers how much of its own material lay below it, as loose
//! mineral or as snow in metres of water. Packing and settling do not change
//! those amounts, so whatever is above them came later and covers the print,
//! and whatever is missing was cut away and took the print along. Nothing has
//! to follow a print while its ground rests.
use crate::ground::GroundCell;

/// Snow thinner than this carries no print of its own, metres.
pub(super) const SNOW_M: f64 = 0.004;
/// Change of the amount below a print that is rounding, metres.
const ROUNDING_M: f64 = 1e-4;
/// Material cut away (m) that leaves 1/e of the print of a tyre. An estimate,
/// about half the height of a lug. What is deeper takes as much more.
const CUT_M: f64 = 0.01;
/// Way (m) that sliding grains go before 1/e of such a print is left. An
/// estimate: a third of the distance between two lugs.
const SLIDE_M: f64 = 0.03;
/// How falling snow evens out relief: a layer D thick blurs it by a Gaussian
/// with a variance of 2 * EVEN_M * D. Fitted to ridges 156 mm apart, Filhol and
/// Sturm 2019, fig. 7d, under more snow than they are high. Under less they last
/// a little longer. No such measurement was found for poured sand or soil, which
/// are taken to be the same.
pub(super) const EVEN_M: f64 = 6e-3;
/// Cover (m) under which nothing is left to see even of a wheel's width.
const BURIED_M: f64 = 0.45;
/// Fresh cover (m) that hides 63 % of the darker, smoother face of a print.
/// Estimates: a few grains of soil, and a few flakes.
const HIDE_SOIL_M: f64 = 1.5e-3;
const HIDE_SNOW_M: f64 = 5e-3;
/// Rain reaches a print through no more cover than this, metres.
const SHELTER_M: f64 = 2e-3;
/// Clay in gravel, sand, dirt and mud, as in the grains that water carries.
const CLAY: [f64; 4] = [0., 0.01, 0.2, 0.4];
/// Seconds after which saturated mud has closed a print to 1/e. On the shore
/// of Lake Turkana deep mud lost the fine detail of footprints "in minutes to
/// hours", Roach et al. 2016, fig. 3. Wet loam stands: two trays of it kept all
/// their clods through 85 and 195 mm of rain, Vidal Vázquez et al. 2008.
const CLOSE_S: f64 = 1200.;

/// The material a print was pressed into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Host {
    Ground,
    Snow,
}

impl Host {
    pub(super) fn of(c: &GroundCell) -> Self {
        if c.env.snow_depth > SNOW_M {
            Self::Snow
        } else {
            Self::Ground
        }
    }

    /// Thickness in metres to the surface that cannot take this print.
    pub(super) fn press_depth(self, c: &GroundCell) -> f64 {
        match self {
            Self::Ground => c.layer.depth(),
            Self::Snow => c.env.snow_depth,
        }
    }
}

/// How a print shows at the surface above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Veil {
    /// Share of its height that its own layer has kept, 255 for all.
    pub relief: u8,
    /// Width of the blur by more of its own material, in steps of [`BLUR_M`].
    pub blur: u8,
    /// The same by snow on a print in the ground.
    pub over: u8,
    /// Share of its darker face that shows, 255 for all.
    pub mark: u8,
}
/// Metres per step of a blur. A step is a sixteenth of a texel.
pub(super) const BLUR_M: f64 = 5e-4;

impl Veil {
    pub const NONE: Self = Self {
        relief: 255,
        blur: 0,
        over: 0,
        mark: 255,
    };
    /// How much of a lug is left to see, to choose between two prints.
    pub fn strength(self) -> f64 {
        const LUG: f64 = std::f64::consts::TAU / 0.1;
        f64::from(self.relief) * (-0.5 * (LUG * self.sigma()).powi(2)).exp()
    }
    /// Standard deviation (m) of the whole blur.
    pub fn sigma(self) -> f64 {
        0.5 * BLUR_M * f64::from(self.blur).hypot(self.over.into())
    }
}

/// The part of a print in one cell, without its shape.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Held {
    pub host: Host,
    /// Its own material below it: loose mineral, or snow as water (m).
    level: f32,
    /// Thickness of the snow below it when it was pressed (m).
    thick: f32,
    /// Rain that has hit it (m).
    rain: f32,
    /// Share that cutting, sliding and flowing have left.
    keep: f32,
}

/// How soon to look at a print again although its ground was not touched.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub(super) enum Rest {
    Moving,
    Closing,
    Still,
}

impl Held {
    #[cfg(feature = "store")]
    pub fn valid(self) -> bool {
        [self.level, self.thick, self.rain]
            .into_iter()
            .all(|x| x.is_finite() && x >= 0.)
            && (0.0..=1.).contains(&self.keep)
    }

    /// A print made now in the uppermost material of a cell.
    pub fn new(c: &GroundCell) -> Self {
        let mut held = Self {
            host: Host::of(c),
            level: 0.,
            thick: 0.,
            rain: 0.,
            keep: 1.,
        };
        held.settle_on(c);
        held
    }
    /// Upper bound from the legacy print record. Ground was stored as
    /// loose-equivalent depth, which is at least as thick as the packed layer.
    pub(super) fn recorded_depth(self) -> f32 {
        match self.host {
            Host::Ground => self.level,
            Host::Snow => self.thick,
        }
    }

    /// Its layer is still being pressed into place.
    pub fn settle_on(&mut self, c: &GroundCell) {
        self.level = amount(self.host, c) as f32;
        self.thick = c.env.snow_depth as f32;
    }

    /// Loss rates from motion and closing. Only these terms in
    /// `follow` depend on how many seconds elapsed between looks.
    pub fn wear(&self, c: &GroundCell, larger: f64) -> [f64; 2] {
        let e = &c.env;
        let snow = self.host == Host::Snow;
        let velocity = if snow {
            e.snow_velocity
        } else {
            c.layer.velocity
        };
        let mut speed = velocity[0].hypot(velocity[1]) / (SLIDE_M * larger);
        let mut closing = 0.;
        if !snow {
            if e.water.depth > 0.005 {
                // Flowing water rounds a print off. An estimate.
                speed += 0.1 * e.water.vx.hypot(e.water.vz);
            }
            let f = c.layer.fractions();
            let full = ((c.layer.moisture - 0.44) / 0.56).clamp(0., 1.);
            closing = f[3] * full * full * (3. - 2. * full) / CLOSE_S;
        }
        [speed, closing]
    }

    /// Follow the ground for some seconds and metres of rain. The shape is
    /// `deep` metres deep.
    pub fn follow(&mut self, c: &GroundCell, seconds: f64, rain: f64, deep: f64) -> (Veil, Rest) {
        let larger = (deep / CUT_M).max(1.);
        let e = &c.env;
        let snow = self.host == Host::Snow;
        let now = amount(self.host, c);
        let level = f64::from(self.level);
        // Metres of today's layer per metre of its amount.
        let bulk = if now <= 0. {
            1.
        } else if snow {
            e.snow_depth / now
        } else {
            c.layer.depth() / now
        };
        let mut lost = 0.;
        if level - now > ROUNDING_M {
            lost += (level - now) * bulk / (CUT_M * larger);
            self.thick *= (now / level) as f32;
            self.level = now as f32;
            if snow && now <= 0. {
                lost = f64::INFINITY;
            }
        }
        let [speed, closing] = self.wear(c, larger);
        // A slide lasts for moments. Do not stretch what it does now over
        // the time that nobody looked.
        lost += speed * seconds.min(1.) + closing * seconds;
        self.keep *= (-lost).exp() as f32;

        let level = f64::from(self.level);
        let mut own = if now - level > ROUNDING_M {
            (now - level) * bulk
        } else {
            0.
        };
        let mut settled = 1.;
        if snow && self.thick > 0. {
            // Fresh snow is lighter than what was driven on. Its thickness is
            // what the pack has gained, as long as that has not settled.
            if own > 0. {
                own = own.max(e.snow_depth - f64::from(self.thick));
            }
            settled = ((e.snow_depth - own) / f64::from(self.thick)).clamp(0., 1.);
        }
        let over = if snow { 0. } else { e.snow_depth };
        let cover = own + over;
        if cover < SHELTER_M {
            self.rain += rain as f32;
        }
        let washed = if snow {
            1.
        } else {
            after_rain(c.layer.fractions(), f64::from(self.rain))
        };
        if f64::from(self.keep) * washed < 0.01 {
            self.keep = 0.;
        }
        let kept = f64::from(self.keep) * settled * washed;
        let deep = (3. * cover / BURIED_M - 2.).clamp(0., 1.);
        let hide = if snow { HIDE_SNOW_M } else { HIDE_SOIL_M };
        let part = |v: f64| (255. * v).round() as u8;
        let wide = |cover: f64| {
            (2. * (2. * EVEN_M * cover).sqrt() / BLUR_M)
                .round()
                .min(255.) as u8
        };
        let veil = Veil {
            relief: part(kept * (1. - deep * deep * (3. - 2. * deep))),
            blur: wide(own),
            over: wide(over),
            mark: part(kept * (-own / hide).exp()),
        };
        let rest = if speed > 0. {
            Rest::Moving
        } else if closing > 0. {
            Rest::Closing
        } else {
            Rest::Still
        };
        (veil, rest)
    }
    /// Too faint to ever show again, whatever is dug off it.
    pub fn is_gone(&self) -> bool {
        self.keep == 0.
    }
}

fn amount(host: Host, c: &GroundCell) -> f64 {
    match host {
        Host::Ground => c.layer.loose_depth(),
        Host::Snow => c.env.snow_swe,
    }
}

/// Share of centimetre relief that rain leaves standing, WEPP (1995), eq. 7.5.2
/// and 7.5.4 after Potter 1990, for bare soil with 2 % of organic matter. The
/// report gives the rain in metres, but its coefficient only makes sense for
/// millimetres. The relief there is clods, 10 to 40 mm of it.
fn after_rain(minerals: [f64; 4], rain: f64) -> f64 {
    if rain <= 0. {
        return 1.;
    }
    let clay: f64 = minerals.iter().zip(CLAY).map(|(f, c)| f * c).sum();
    let scale = 63. + 1570. * clay - 2500. * clay * clay;
    (-(1000. * rain / scale).powf(0.6)).exp()
}
