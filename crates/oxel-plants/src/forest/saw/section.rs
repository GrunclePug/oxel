//! One weakened joint in the tree's existing implicit beam. A strap far from
//! the hinge can carry a large moment even when its area is small.
use super::{Face, KERF, Sawing};
use crate::{math::*, species::Tree};

/// Integrals over wood that still joins the two sides. x points to the notch,
/// z runs along the hinge. Integrate the two half discs separately so that a
/// half-finished pass from the far side is not mistaken for a complete cut.
#[derive(Default)]
struct Wood {
    area: f64,
    first: [f64; 2],
    second: [f64; 2],
    limits: [f64; 2],
}

impl Wood {
    fn add(&mut self, r: f64, side: f64, low: f64, high: f64) {
        if high <= low {
            return;
        }
        // Antiderivatives of y, x*y, y²/2, x²*y and y³/3 for y = sqrt(r²-x²).
        for (x, sign) in [(high, 1.), (low, -1.)] {
            let x = x.clamp(-r, r);
            let y = (r * r - x * x).max(0.).sqrt();
            let arc = (x / r).asin();
            let a = 0.5 * (x * y + r * r * arc);
            let ix = (x * y * (2. * x * x - r * r) + r.powi(4) * arc) / 8.;
            self.area += sign * a;
            self.first[0] -= sign * y.powi(3) / 3.;
            self.first[1] += side * sign * x * (r * r - x * x / 3.) / 2.;
            self.second[0] += sign * ix;
            self.second[1] += sign * (r * r * a - ix) / 3.;
        }
        self.limits[0] = self.limits[0].min(low);
        self.limits[1] = self.limits[1].max(high);
    }
}

#[derive(Clone, Copy, Debug)]
struct Bearing {
    /// First mass moment missing from a body whose upright links are on axis.
    eccentric: DVec3,
    /// Springs and elastic bending limits about and across the hinge.
    spring: [f64; 2],
    strength: [f64; 2],
    area: f64,
    width: f64,
    arm: f64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Section {
    pub height: f64,
    /// The positive rotation takes the vertical into the notch.
    pub axis: DVec3,
    hinge: Bearing,
    /// A real rear tie carries tension until its outer fibres pull out.
    tied: Option<Bearing>,
    pub parts: f64,
    pub split: bool,
    arm: f64,
    lift: f64,
    capacity: f64,
}

impl Sawing {
    /// Depth at the hinge, allowing for the different radius at the mouth.
    fn band(&self, face: Face, side: f64) -> [f64; 2] {
        let Some(cut) = self.cuts.at(face) else {
            return [0.; 2];
        };
        let [low, high] = cut.limits(side);
        if low >= high {
            return [0.; 2];
        }
        let scale = self.reach(face) / self.plane(face).depth;
        [low * scale, high * scale]
    }

    fn wood(&self, include_tie: bool) -> Wood {
        let r = self.diameter * 0.5;
        let mut wood = Wood {
            limits: [r, -r],
            ..Wood::default()
        };
        for side in [1., -1.] {
            // Looking from the notch reverses the sides.
            let front = self.band(Face::Upper, -side)[1].max(self.band(Face::Lower, -side)[1]);
            let [strap, behind] = self.band(Face::Back, side);
            if include_tie {
                wood.add(r, side, -r, strap - r);
            }
            wood.add(r, side, behind - r, r - front);
        }
        wood
    }

    fn bearing(&self, tree: &Tree, tough: f64, include_tie: bool) -> Bearing {
        let wood = self.wood(include_tie);
        let r = self.diameter * 0.5;
        let [x, z] = wood.first.map(|q| q / wood.area.max(1e-12));
        let [low, high] = wood.limits;
        let width = (high - low).max(1e-6);
        let reach = [(x - low).max(high - x).max(1e-6), r + z.abs()];
        let second = [0, 1].map(|i| (wood.second[i] - wood.first[i] * [x, z][i]).max(0.));
        let rupture = tough * tree.kind.rupture * tree.sound();
        let strength = [0, 1].map(|i| rupture * second[i] / reach[i]);
        // Curvature is confined to a short length of crushed and stretching
        // fibres around the kerf. Five thicknesses gives ~2° to first yield.
        let length = (5. * width).min(self.diameter);
        let spring = second.map(|i| tree.kind.stiffness * i / length);
        let centre = x * self.way + z * self.way.cross(DVec3::Y);
        Bearing {
            eccentric: self.mass * (self.offset - centre),
            spring,
            strength,
            area: wood.area,
            width,
            arm: (r + x).max(1e-6),
        }
    }

    pub(crate) fn section(&self, tree: &Tree, tough: f64) -> Section {
        let hinge = self.bearing(tree, tough, false);
        let rear = [1., -1.].map(|side| self.band(Face::Back, side));
        let held = rear.iter().any(|&[strap, _]| strap > 0.);
        let tied = held.then(|| self.bearing(tree, tough, true));
        let bears = rear.iter().any(|&[strap, depth]| strap == 0. && depth > 0.);
        // Outside fibres in 30 mm spruce give way at about ten degrees.
        // On a bore the tie is a separate member from the holding wood.
        let stretch = if tree.kind.shape == "birch" {
            0.012
        } else {
            0.00524
        };
        let parts = (stretch / hinge.width).clamp(0.035, 75f64.to_radians());
        Section {
            height: self.height,
            axis: DVec3::Y.cross(self.way),
            hinge,
            tied,
            parts,
            split: !self.cuts.open || hinge.width > 1.3 * self.thickness,
            arm: if bears { tied.unwrap_or(hinge).arm } else { 0. },
            lift: self.lift - KERF,
            capacity: self.leverage().1,
        }
    }
}

impl Section {
    /// At the same opening a rear tie stretches farther than the hinge.
    /// Damage records the greatest angle, so a broken tie cannot grow back.
    fn holding(&self, damage: f64) -> Bearing {
        self.remaining(damage).tied.unwrap_or(self.hinge)
    }

    /// The rear bearing disappears with the tie. Both the resisting
    /// wood and the distance to the tool then refer to the hinge.
    pub fn remaining(mut self, damage: f64) -> Self {
        if self.tied.is_some() && damage * self.hinge.arm >= self.hinge.width {
            self.tied = None;
            self.arm = self.hinge.arm;
        }
        self
    }

    pub fn area(&self, damage: f64) -> f64 {
        self.holding(damage).area
    }

    /// At negative openings the two faces of the kerf touch. A wedge changes
    /// where contact begins. A hand can raise it only against the load there.
    fn bearing(&self, angle: f64) -> (f64, f64) {
        if self.arm == 0. {
            return (0., 0.);
        }
        let compression = self.lift - angle * self.arm;
        if compression <= 0. {
            return (0., 0.);
        }
        // At rated load the wedge beds one millimetre into green wood.
        let stiffness = self.capacity / 0.001;
        let moment = stiffness * compression;
        if moment > self.capacity && self.lift > -KERF {
            return (self.capacity, 0.);
        }
        (moment, stiffness * self.arm)
    }

    pub fn travel(&self, angle: f64, joules: f64) -> f64 {
        if self.arm <= 0. {
            return 0.;
        }
        // Free travel takes up the slot against sliding friction. Once the
        // wedge bears, pay F·x + k·x²/2 for the compression added this step.
        const SLIDE: f64 = 1_200.;
        let gap = (angle * self.arm - self.lift).max(0.);
        let free = gap.min(joules / SLIDE);
        let left = (joules - SLIDE * free).max(0.);
        let load = self.bearing(angle).0;
        if load >= self.capacity {
            return free;
        }
        let force = SLIDE + load / self.arm;
        let rate = self.capacity / (0.001 * self.arm);
        free + 2. * left / (force + (force * force + 2. * rate * left).sqrt())
    }

    /// The rotating tree has opened daylight above the tool. Stopping
    /// while the wedge is still carrying the tree can leave it balanced.
    pub fn off_wedge(&self, angle: f64) -> bool {
        self.arm == 0. || angle * self.arm > self.lift + 0.0005
    }

    pub fn pinched(&self, angle: f64) -> bool {
        self.arm * angle < -(KERF - 0.006)
    }

    /// Signed moment and restoring stiffness about each axis. Clamp by
    /// section modulus before applying the moment, not after the solve.
    pub fn answer(
        &self,
        bend: DVec3,
        spin: DVec3,
        lag: f64,
        damage: f64,
        gravity: f64,
    ) -> (DVec3, DMat3) {
        let axis = self.axis;
        let turn = bend.dot(axis);
        let future = bend + lag * spin;
        let strains = [future.dot(axis) * axis, future - future.dot(axis) * axis];
        let bearing = self.holding(damage);
        let mut moment = bearing.eccentric.cross(-gravity * DVec3::Y) * turn.cos();
        let mut stiffness = DMat3::ZERO;
        for (i, strain) in strains.into_iter().enumerate() {
            let axes = if i == 0 {
                outer(axis)
            } else {
                DMat3::IDENTITY - outer(axis)
            };
            let k = bearing.spring[i];
            let limit = bearing.strength[i] * (1. - damage);
            let by = k.min(limit / strain.length().max(1e-12));
            moment -= by * strain;
            stiffness += if by < k {
                by * (axes - outer(strain.normalize_or_zero()))
            } else {
                k * axes
            };
        }
        let (support, rate) = self.remaining(damage).bearing(turn);
        (moment + support * axis, stiffness + rate * outer(axis))
    }

    pub fn yields(&self, bend: DVec3) -> bool {
        let forward = bend.dot(self.axis);
        let across = (bend - forward * self.axis).length();
        let bearing = self.holding(0.);
        forward.abs() * bearing.spring[0] > bearing.strength[0]
            || across * bearing.spring[1] > bearing.strength[1]
    }
}
