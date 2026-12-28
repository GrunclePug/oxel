//! Species as few numbers, and a tree of any size from them.
use crate::{math::*, shape::smooth};

#[derive(Debug)]
pub struct Species {
    pub name: &'static str,
    /// Which of the stored shapes it takes.
    pub shape: &'static str,
    /// Stem as it stands, and dry mass over green volume, kg/m³.
    pub green: f64,
    pub basic: f64,
    /// Of a live stem with its knots, Pa.
    pub rupture: f64,
    pub stiffness: f64,
    /// Green crown over green stem mass.
    pub crown: f64,
    /// Crown width over DBH and crown length over height, metres: a + b x.
    pub width: [f64; 2],
    pub length: [f64; 2],
    /// Thickness of a limb over the one at which it buckles under its own
    /// weight. That one grows with the length to the power 1.5, so limbs of all
    /// sizes look alike (McMahon and Kronauer 1976). 0 is a single leader.
    pub limb: f64,
    /// Drag coefficient `C v^-n` on the crown in still air, from 10 m/s up.
    pub drag: [f64; 2],
    /// Shares of the roots that leave sideways, go down under the plate, and
    /// go down in one taproot.
    pub roots: [f64; 3],
    /// `h = 1.3 + d / (a + b d)`.
    pub height: [f64; 2],
    /// Largest DBH, years, shape: `d = D (1 - exp(-(t / T)^s))`.
    pub growth: [f64; 3],
    /// Thickness falls with this power of the distance to the top.
    pub taper: f64,
    /// Metres a year of a palm, whose stem does not thicken. 0 for others.
    pub palm: f64,
    /// How far a green stem folds after it broke until its last fibres part, degrees.
    /// By eye, from the order of the grain: long straight fibres of conifers splinter far,
    /// birch hangs on by its bark, the ring pores of oak let go soon.
    pub folds: f64,
}

/// Fitted to the sway of 8 ash and 4 sycamore at Wytham (Jackson et al. 2019).
pub const LIMB: f64 = 1.9;

/// Wood and crowns from the parameter file of ForestGALES (fgr), basic density
/// from the Wood Handbook, heights and ages of conifers fitted to Forestry Commission
/// Booklet 34 (Hamilton and Christie 1971), of birch to Hynynen et al. 2010 (22 cm at 50
/// years, 35 at 100), of oak to the same booklet and to Pretzsch et al. 2015 (height over
/// thickness of 50 to 70 in a stand, 0.45 m at 100 years, 0.85 at 200), drag after Mayhead and
/// Vollsinger as used in fgr. Stiffness was measured on whole live stems: Lundström 2008 (spruce), Krišāns 2022 (birch),
/// DeSalvo (pine), Dargahi 2020 (Sitka). Wind models use half of that.
///
/// The rupture stress of spruce is not that of ForestGALES (32.4 and 34 MPa),
/// which lies below what whole green stems bear when they are winched: about 45 MPa.
pub const SPRUCE: Species = Species {
    name: "Norway spruce",
    shape: "spruce",
    green: 850.,
    basic: 385.,
    rupture: 45e6,
    stiffness: 12.7e9,
    crown: 0.40,
    width: [0.852, 11.5],
    length: [0.421, 0.4368],
    limb: 0.,
    drag: [2.35, 0.51],
    roots: [0.75, 0.25, 0.],
    height: [0.0105, 0.0117],
    growth: [0.48, 64., 1.45],
    taper: 0.75,
    palm: 0.,
    folds: 45.,
};
pub const SITKA: Species = Species {
    name: "Sitka spruce",
    basic: 370.,
    rupture: 47e6,
    stiffness: 7.5e9,
    width: [0.642, 13.46],
    length: [2.468, 0.3667],
    ..SPRUCE
};
pub const PINE: Species = Species {
    name: "Scots pine",
    shape: "pine",
    green: 850.,
    basic: 420.,
    rupture: 39.1e6,
    stiffness: 8.6e9,
    crown: 0.30,
    width: [0.701, 11.98],
    length: [1.342, 0.3156],
    limb: 0.,
    drag: [3.07, 0.75],
    roots: [0.40, 0.15, 0.45],
    height: [0.0097, 0.0192],
    growth: [0.55, 68.4, 1.4],
    taper: 0.75,
    palm: 0.,
    folds: 45.,
};
pub const BIRCH: Species = Species {
    name: "birch",
    shape: "birch",
    green: 900.,
    basic: 485.,
    rupture: 58e6,
    stiffness: 14e9,
    crown: 0.30,
    width: [0.88, 17.],
    length: [1.97, 0.40],
    limb: LIMB,
    drag: [1.963, 0.881],
    roots: [0.5, 0.5, 0.],
    height: [0.0074, 0.0316],
    growth: [0.42, 62., 1.3],
    taper: 0.75,
    palm: 0.,
    folds: 60.,
};
pub const OAK: Species = Species {
    name: "oak",
    shape: "oak",
    green: 1100.,
    basic: 570.,
    rupture: 59e6,
    stiffness: 8.3e9,
    crown: 0.32,
    width: [0.36, 19.],
    length: [1.41, 0.40],
    limb: LIMB,
    drag: [2.658, 0.846],
    roots: [0.5, 0.4, 0.1],
    height: [0.0098, 0.0344],
    growth: [1.3, 192., 1.25],
    taper: 0.75,
    palm: 0.,
    folds: 30.,
};

/// Coconut. Stem after Killmann and Fink, green density after UNIDO. Drag and
/// roots are guesses: no palm was found that somebody pulled over.
pub const PALM: Species = Species {
    name: "coconut palm",
    shape: "palm",
    green: 1080.,
    basic: 500.,
    rupture: 53e6,
    stiffness: 6.9e9,
    crown: 0.15,
    width: [8.5, 0.],
    length: [5., 0.],
    limb: 0.,
    drag: [1.0, 0.5],
    roots: [0.35, 0.65, 0.],
    height: [0.015, 0.],
    growth: [0.30, 4., 1.],
    taper: 0.15,
    palm: 0.45,
    folds: 60.,
};
/// A hazel of some twenty stems, as one stem of the same wood section that
/// forks at the ground. Mass after Pajtik 2025: 26 kg dry at 5 m.
pub const HAZEL: Species = Species {
    name: "hazel",
    shape: "hazel",
    green: 900.,
    basic: 520.,
    rupture: 55e6,
    stiffness: 9e9,
    crown: 0.35,
    width: [0.5, 20.],
    length: [0., 0.95],
    limb: 3.0,
    drag: [2.0, 0.85],
    roots: [0.7, 0.3, 0.],
    height: [0.03, 0.10],
    growth: [0.25, 12., 1.2],
    taper: 0.75,
    palm: 0.,
    folds: 60.,
};

#[derive(Clone, Copy, Debug)]
pub struct Tree {
    pub kind: &'static Species,
    pub dbh: f64,
    pub height: f64,
    /// Years since it died. 0 is alive.
    pub dead: f64,
    /// How much light its sides had while it grew: 0 in a full stand, 1 without neighbours,
    /// where the crown is wide and reaches nearly to the ground.
    pub open: f64,
}
/// A tall coconut grows a rosette first. The crown fills before there is much
/// bare trunk. Leaf lengths are measured along the rib, in metres. See data/GROWTH.md.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fronds {
    pub count: usize,
    pub length: f64,
    pub years: f64,
}
/// At the end of the rosette stage, m to the growing point.
const BUD: f64 = 0.92;
const ROSETTE: f64 = 0.12;

/// Crown width of a tree in the open over one in a stand, and crown length over
/// height. Norway spruce of 0.30 m is 6.5 m wide in the open (Hasenauer 1997,
/// quoted from memory) and 4.3 m in a stand. Used for every species.
const OPEN: [f64; 2] = [1.5, 0.9];
/// Height of a tree in the open over one of its thickness in a stand (Hasenauer 1997:
/// spruce of 45 to 60 diameters against 75 to 90).
const SHORT: f64 = 0.7;
/// A dead tree that has less than this share of the height that goes with its thickness has
/// lost its top.
const BROKEN: f64 = 0.62;
/// Years in which dead roots and the foot of a dead stem lose half their
/// strength. A guess: spruces stand 16 to 21 years after death (Storaunet and
/// Rolstad 2004), and no strength against years was found.
const ROTS: f64 = 8.;
/// Where the thickness of a tree is measured, m: at half of its height if it is small.
fn breast(height: f64) -> f64 {
    1.3f64.min(0.5 * height)
}
impl Tree {
    pub fn new(kind: &'static Species, dbh: f64, height: f64) -> Self {
        Self {
            kind,
            dbh,
            height,
            dead: 0.,
            open: 0.,
        }
    }
    /// The same tree with a crown as if it had grown alone.
    pub fn in_the_open(self) -> Self {
        Self { open: 1., ..self }
    }
    /// A tree of an age that had so much light, see [`Tree::open`].
    pub fn lit(kind: &'static Species, years: f64, open: f64) -> Self {
        let mut tree = Self::aged(kind, years);
        if kind.palm == 0. {
            tree.height *= 1. - (1. - SHORT) * open;
        }
        Self { open, ..tree }
    }
    /// One of a thickness that grew without neighbours, which is wide and short.
    pub fn alone(kind: &'static Species, dbh: f64) -> Self {
        let tree = Self::thick(kind, dbh);
        Self {
            height: SHORT * tree.height,
            open: 1.,
            ..tree
        }
    }
    /// What is left of a dead tree when its top has come down.
    pub fn snapped(self, share: f64) -> Self {
        Self {
            height: share.min(0.75 * BROKEN) * Self::thick(self.kind, self.dbh).height,
            ..self
        }
    }
    /// Its height before it lost its top.
    pub fn grew(&self) -> f64 {
        let whole = Self::thick(self.kind, self.dbh).height;
        if self.dead > 0. && self.kind.palm == 0. && self.height < BROKEN * whole {
            whole
        } else {
            self.height
        }
    }
    pub fn is_broken(&self) -> bool {
        self.grew() > self.height
    }
    /// The same before its top came down.
    pub(crate) fn whole(&self) -> Self {
        Self {
            height: self.grew(),
            ..*self
        }
    }
    /// The slope of one that rests on a neighbour, 11 degrees.
    pub(crate) const RESTS: f64 = 0.2;
    /// Whether its roots have given way and it leans on another. It does years after its
    /// death, if its top has not come down before.
    pub fn rests(&self) -> bool {
        self.dead > 10.5 && !self.is_broken()
    }
    /// Whether chance can make it a forked or a crooked one: palms have one bud, shrubs many
    /// stems, and with small trees nobody sees it.
    pub(crate) fn may_be_odd(&self) -> bool {
        self.kind.palm == 0. && self.kind.shape != "hazel" && self.grew() >= 6.
    }
    /// How far its stem folds after it broke until both parts are free, rad. Dry wood snaps
    /// like a carrot.
    pub fn folds(&self) -> f64 {
        let green = if self.dead > 0. { 0.1 } else { 1. };
        green * self.kind.folds.to_radians()
    }
    /// How far a break splits a stem of a thickness along its grain, m.
    pub fn splits(&self, thick: f64) -> f64 {
        2.3 * self.folds() * thick
    }
    /// The same tree some years after its death.
    pub fn died(self, years: f64) -> Self {
        Self {
            dead: years,
            ..self
        }
    }
    /// Strength of its roots and foot over that of a live tree.
    pub fn sound(&self) -> f64 {
        0.5f64.powf(self.dead / ROTS)
    }
    pub fn aged(kind: &'static Species, years: f64) -> Self {
        let [most, slow, shape] = kind.growth;
        if kind.palm > 0. {
            // The leaf bases overlap at ground level before the trunk emerges.
            let bud = ROSETTE + (BUD - ROSETTE) * (years / slow).clamp(0., 1.);
            return Self::new(
                kind,
                most,
                (bud + kind.palm * (years - slow).max(0.)).min(25.),
            );
        }
        let tree = Self::thick(kind, most * -(-(years / slow).powf(shape)).exp_m1());
        // Seedlings take some years to reach the height at which one measures a trunk: 0.7 m
        // at 4 years, 2 at 8, 4 at 12. Broadleaves are faster.
        let fast = if kind.limb > 0. { 1.5 } else { 1. };
        let height = tree.height.min(fast * 0.12 * years * (1. + years / 6.));
        Self { height, ..tree }
    }
    /// The palm shared by a standing tree, its distant record and frond
    /// contacts. Their stems are full width even in the shortest height class.
    /// Snap to the centimetres of a stand record before choosing a class.
    pub fn palm_form(&self, looks: u32) -> (Self, u32) {
        let height = (self.height * 100.).round().max(1.) * 0.01;
        let step = 0.12;
        let high = ((height.ln() / step).round() * step).exp();
        let tree = Self::new(self.kind, self.kind.growth[0], (high * 100.).round() * 0.01);
        (tree, looks % 2)
    }
    /// Count of attached leaves and length of a full frond at this age of a palm.
    /// Use height to recover age so a compact stand and a live tree agree.
    pub(crate) fn fronds(&self) -> Fronds {
        let early = self.kind.growth[1];
        let years = if self.height < BUD {
            early * ((self.height - ROSETTE) / (BUD - ROSETTE)).max(0.)
        } else {
            early + (self.height - BUD) / self.kind.palm
        };
        let count = (3. + 5. * years.min(4.) + 8. * ((years - 4.) / 2.5).clamp(0., 1.)).round();
        let length = 0.45
            + 0.65 * years.min(1.)
            + 1.15 * (years - 1.).clamp(0., 3.)
            + 0.55 * ((years - 4.) / 3.).clamp(0., 1.);
        Fronds {
            count: count as usize,
            length,
            years,
        }
    }
    pub fn thick(kind: &'static Species, dbh: f64) -> Self {
        let [a, b] = kind.height;
        Self::new(kind, dbh, 1.3 + dbh / (a + b * dbh))
    }
    /// Diameter at a height. An exponent of 0.75 gives a stem of 0.43 d² h.
    pub fn diameter(&self, z: f64) -> f64 {
        let h = self.grew();
        self.dbh * ((h - z) / (h - breast(h))).max(0.).powf(self.kind.taper)
    }
    /// Share of the stem that a whole tree has above a height.
    fn stem_above(&self, z: f64) -> f64 {
        (1. - z / self.grew())
            .max(0.)
            .powf(2. * self.kind.taper + 1.)
    }
    /// Share of the crown that a whole tree has above a height. It is a cone, widest at
    /// its base.
    fn above(&self, z: f64) -> f64 {
        let (base, h) = (self.crown_base(), self.grew());
        (1. - (z - base).max(0.) / (h - base).max(1e-6))
            .max(0.)
            .powi(2)
    }
    pub fn stem_volume(&self) -> f64 {
        // Integral of the taper above.
        let h = self.grew();
        let more = 2. * self.kind.taper;
        let whole = PI / 4. * self.dbh.powi(2) * (h / (h - breast(h))).powf(more) * h / (more + 1.);
        whole * (1. - self.stem_above(self.height))
    }
    pub fn stem_mass(&self) -> f64 {
        // A dead stem dries to 12 % water where it stands.
        let density = if self.dead > 0. {
            1.12 * self.kind.basic
        } else {
            self.kind.green
        };
        density * self.stem_volume()
    }
    pub fn crown_mass(&self) -> f64 {
        if self.is_broken() {
            return self.whole().crown_mass() * (1. - self.above(self.height));
        }
        // Without leaves and thin twigs (Repola 2009, dead branches apart).
        let bare = if self.dead > 0. { 0.5 } else { 1. };
        // As many twigs per area seen from the side, in the open as in a stand.
        let shut = Self { open: 0., ..*self };
        let more = self.wider() * self.crown_length() / shut.crown_length();
        bare * more * self.kind.crown * self.stem_mass()
    }
    pub fn mass(&self) -> f64 {
        self.stem_mass() + self.crown_mass()
    }
    /// Height at which the crown starts.
    pub fn crown_base(&self) -> f64 {
        let h = self.grew();
        let [a, b] = self.kind.length;
        let shut = a + b * h;
        // Young trees have not lost their lower limbs yet.
        let lit = self.open.max(self.young());
        let long = shut + lit * (OPEN[1] * h - shut).max(0.);
        h - long.min(0.95 * h)
    }
    /// 1 up to a height of 3 m, 0 from 9 m on.
    fn young(&self) -> f64 {
        if self.kind.palm > 0. {
            return 0.;
        }
        1. - smooth(3., 9., self.grew())
    }
    fn wider(&self) -> f64 {
        if self.kind.palm > 0. {
            return 1.;
        }
        1. + (OPEN[0] - 1.) * self.open
    }
    pub fn crown_length(&self) -> f64 {
        // Of one that lost all of its crown a little is left, stubs.
        (self.height - self.crown_base()).max(0.1 * self.height)
    }
    /// Overall height used for visibility. The stem of a palm stops at
    /// the growing point. Upright, unfolding leaves project above it.
    pub fn crown_top(&self) -> f64 {
        if self.kind.palm > 0. {
            self.height + 0.87 * self.fronds().length
        } else {
            self.height
        }
    }
    pub fn crown_width(&self) -> f64 {
        if self.kind.palm > 0. {
            return self.kind.width[0] * self.fronds().length / 5.1;
        }
        // The intercept of a fit to breast-height diameters cannot describe
        // a seedling. Allow the many canes of a stool to spread farther.
        let full = 1. + 0.35 * self.young();
        let width = full * self.wider() * (self.kind.width[0] + self.kind.width[1] * self.dbh);
        let spread = if self.kind.shape == "hazel" { 1.6 } else { 1.1 };
        width.min(spread * self.grew())
    }
    /// Limbs that stand side by side above the first fork.
    pub fn limbs(&self) -> f64 {
        if self.kind.limb == 0. {
            return 1.;
        }
        let long = self.crown_length();
        // Greenhill 1881 for a uniform rod.
        // It grew on Earth, and stays as it grew.
        let least = 1.274
            * (self.kind.green * STANDARD_GRAVITY / self.kind.stiffness).sqrt()
            * long.powf(1.5);
        let thick = self.kind.limb * least;
        (self.diameter(self.height - long) / thick).powi(2).max(1.)
    }
    /// Stem and crown mass between two heights.
    pub fn mass_between(&self, low: f64, high: f64) -> f64 {
        let [low, high] = [low, high].map(|z| z.min(self.height));
        let part = self.stem_above(low) - self.stem_above(high);
        let all = 1. - self.stem_above(self.height);
        self.stem_mass() * part / all + self.crown_between(low, high)
    }
    pub fn crown_between(&self, low: f64, high: f64) -> f64 {
        let [low, high] = [low, high].map(|z| z.min(self.height));
        let all = 1. - self.above(self.height);
        if all <= 0. {
            return 0.;
        }
        self.crown_mass() * (self.above(low) - self.above(high)) / all
    }
    /// Height of the centre of the mass above a height.
    pub fn centre_above(&self, low: f64) -> f64 {
        let n = 200;
        let dz = (self.height - low) / n as f64;
        (0..n)
            .map(|i| low + i as f64 * dz)
            .map(|z| self.mass_between(z, z + dz) * (z + 0.5 * dz))
            .sum::<f64>()
            / self.mass_between(low, self.height)
    }
    pub fn centre(&self) -> f64 {
        self.centre_above(0.)
    }
    /// Moment that breaks the stem, or its limbs together, at a height.
    pub fn breaks_at(&self, z: f64) -> f64 {
        let split = if z > self.height - self.crown_length() {
            self.limbs()
        } else {
            1.
        };
        PI / 32. * self.kind.rupture * self.sound() * self.diameter(z).powi(3) / split.sqrt()
    }
    /// Reach for waking and finding guests. Fronds rise and fall from a
    /// short collar at the top. A cone ending at the bud misses them.
    pub(crate) fn frond_reach(&self, high: f64) -> f64 {
        if self.kind.palm > 0. && high >= self.height - 0.55 {
            1.12 * self.fronds().length + 0.15
        } else {
            0.
        }
    }
    /// How far its limbs reach at a height. The crown is a cone.
    pub fn crown_radius(&self, z: f64) -> f64 {
        let long = self.crown_length();
        if z < self.height - long {
            return 0.;
        }
        0.5 * self.crown_width() * (self.height - z).max(0.) / long
    }
    /// Area of the crown between two heights, seen from the side.
    pub fn crown_side(&self, low: f64, high: f64) -> f64 {
        let long = self.crown_length();
        let above = |z: f64| (self.height - z).clamp(0., long).powi(2);
        0.5 * self.crown_width() / long * (above(low) - above(high))
    }
    /// Drag coefficient of the crown in a fluid. Twigs fold with the pressure on
    /// them, so water does to them at 0.35 m/s what air does at 10.
    pub fn drag(&self, speed: f64, density: f64) -> f64 {
        let [c, n] = self.kind.drag;
        // Bare trees keep 0.2 of their area (HWIND, birch in winter).
        let bare = if self.dead > 0. { 0.2 } else { 1. };
        bare * c * (speed * (density / AIR).sqrt()).max(10.).powf(-n)
    }
    /// Wind force on the crown and the height at which it acts.
    pub fn wind(&self, speed: f64, air: f64) -> [f64; 2] {
        let area = 0.5 * self.crown_length() * self.crown_width();
        [
            0.5 * air * self.drag(speed, air) * area * speed * speed,
            self.height - self.crown_length() * 2. / 3.,
        ]
    }
}
