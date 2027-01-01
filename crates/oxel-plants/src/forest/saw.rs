//! The work stays in the stem. A request for one turn of the chain can only
//! extend the kerf which the bar is in. See data/FELLING.md for the measurements.
mod lay;
pub use lay::Lay;
mod section;
mod sweep;
use sweep::Sweep;
#[cfg(test)]
mod tests;

use super::{Bow, Cut, Cuts, looks};
use crate::{
    grove::{Name, Stem},
    math::*,
    species::Tree,
};
pub(crate) use section::Section;

/// Width of the slot normal to the chain, m.
pub const KERF: f64 = 0.009;
/// Nominal height of the horizontal cut over the high side of the collar, m.
pub const STUMP: f64 = 0.15;
/// Input at the saw, W. Specific work below includes chain and motor losses.
pub const POWER: f64 = 2100.;
/// Free length of the guide bar ahead of the housing, m.
pub const BAR: f64 = 0.44;
/// Full width of the two chain rails, including the teeth, m.
pub const GUIDE: f64 = 0.085;
/// Radius of the sprocket beyond the ends of the straight rails, m.
pub const NOSE: f64 = 0.038;

/// Which plane is being sawn. A crosscut uses Lower and Back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Lower,
    Upper,
    Back,
}

impl Cut {
    /// Entry point on the bark, before the yaw and lean of the stem.
    pub fn entry(self, tree: &Tree, bow: &Bow) -> DVec3 {
        let [x, z] = self.way;
        bow.at(false, self.height) + self.height * DVec3::Y
            - 0.5 * tree.diameter(self.height) * dvec3(x, 0., z)
    }
}

impl Cuts {
    fn at_mut(&mut self, face: Face) -> &mut Option<Cut> {
        match face {
            Face::Lower => &mut self.notch[0],
            Face::Upper => &mut self.notch[1],
            Face::Back => &mut self.back,
        }
    }

    fn at(&self, face: Face) -> Option<Cut> {
        match face {
            Face::Lower => self.notch[0],
            Face::Upper => self.notch[1],
            Face::Back => self.back,
        }
    }
}

/// One sweep from one side. A bore runs from the hinge towards the back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    pub face: Face,
    /// +1 enters from positive t in the cut frame, −1 from negative t.
    pub side: f64,
    pub cut: Cut,
    /// On a two-sided approach the bar stops at the centre line.
    pub half: bool,
    /// Distance already reached by the working edge, and where this sweep ends.
    pub at: f64,
    pub to: f64,
}

impl Pass {
    pub fn backwards(&self) -> bool {
        self.to < self.at
    }

    /// The two rails are GUIDE apart in the plane, which can be inclined
    /// along both s and t. Resolve that width perpendicular to the bar.
    fn pocket(c: Cut) -> f64 {
        c.depth - GUIDE * ((1. + c.bank.powi(2)) / (1. + c.bank.powi(2) + c.climbs.powi(2))).sqrt()
    }

    fn limits(&self, at: f64) -> [f64; 2] {
        if self.backwards() {
            [at, self.cut.depth]
        } else {
            [0., at]
        }
    }
}

/// Size-up of one particular stem, in metres, N and N m. Wind is the horizontal
/// air velocity at the crown. The offset includes crown mass and the actual bow
/// and lean of this tree, which the straight links of the solver do not include.
#[derive(Clone, Copy, Debug)]
pub struct Survey {
    height: f64,
    diameter: f64,
    mass: f64,
    centre: DVec3,
    moment: DVec3,
    weight: f64,
    thickness: f64,
    rupture: f64,
}

impl Survey {
    pub fn new(stem: &Stem, height: f64, wind: DVec3, gravity: f64) -> Self {
        let tree = stem.tree;
        let bow = Bow::new(&tree, looks(stem.seed));
        let axis = |z| stem.turn() * (bow.at(false, z) + z * DVec3::Y);
        let at = axis(height);
        let mass = tree.mass_between(height, tree.height);
        let dz = (tree.height - height) / 32.;
        let centre = (0..32)
            .map(|i| {
                let low = height + f64::from(i) * dz;
                tree.mass_between(low, low + dz) * (axis(low + 0.5 * dz) - at)
            })
            .sum::<DVec3>()
            / mass.max(1e-9);
        let weight = mass * gravity;
        let wind = wind.with_y(0.);
        let [force, high] = tree.wind(wind.length(), AIR);
        let moment =
            weight * centre.with_y(0.) + (high - height).max(0.) * force * wind.normalize_or_zero();
        Self {
            height,
            diameter: tree.diameter(height),
            mass,
            centre,
            moment,
            weight,
            thickness: (0.1 * tree.dbh).min(0.03),
            rupture: tree.kind.rupture * tree.sound(),
        }
    }

    /// Distance from the centre to the middle of the holding wood.
    fn bearing(&self) -> f64 {
        0.3 * self.diameter - 0.5 * self.thickness
    }

    fn resistance(&self) -> f64 {
        self.rupture * 0.8 * self.diameter * self.thickness.powi(2) / 6.
    }

    /// Would a tool run out of lift or capacity before gravity takes over?
    /// Keep some transverse fibre strength in reserve for a gust.
    pub fn allows(&self, way: DVec3) -> bool {
        let side = self.moment.dot(way.cross(DVec3::Y)).abs();
        let across = self.rupture * self.thickness * (0.8 * self.diameter).powi(2) / 6.;
        let want = self.resistance() + self.weight * self.bearing() - self.moment.dot(way);
        let arm = self.bearing() + 0.5 * self.diameter;
        let (rise, torque) = leverage(self.diameter, arm);
        // Reserve three quarters of the lateral bearing for changing
        // wind and the progressive loss of fibres during rotation. A
        // lateral offset of 2.5% of the centre height is about a seventh
        // of the forward displacement at a 10° release.
        side <= (0.25 * across).min(0.025 * self.centre.y * self.weight)
            && want < 0.8 * torque
            && want < 0.8 * self.weight * self.centre.y * (rise / arm).min(0.5)
    }

    /// Nearest safe bearing to the requested one. On a tie, take the one with
    /// more help from the load. The caller checks the lay and the escape route.
    pub fn direction(&self, wanted: DVec3, clear: impl Fn(DVec3) -> bool) -> Option<DVec3> {
        let wanted = wanted.with_y(0.).normalize_or(DVec3::Z);
        let sign = if wanted.cross(self.moment).y < 0. {
            -1.
        } else {
            1.
        };
        (0..=90)
            .flat_map(|i| [i, -i])
            .map(|i| DQuat::from_rotation_y((2. * sign * f64::from(i)).to_radians()) * wanted)
            .find(|&way| self.allows(way) && clear(way))
    }

    /// Lay out a 75 degree open face. The two cuts meet along one horizontal
    /// chord even on a stem leaning across the intended line.
    pub fn lay(&self, stem: &Stem, way: DVec3) -> Sawing {
        let turn = stem.turn();
        let bow = Bow::new(&stem.tree, looks(stem.seed));
        let back = (turn.conjugate() * (way.cross(DVec3::Y)))
            .with_y(0.)
            .normalize()
            .cross(DVec3::Y)
            * -1.;
        let centre = bow.at(false, self.height) + self.height * DVec3::Y;
        let level = turn.conjugate() * way;
        let apex = centre + 0.3 * self.diameter * level;
        let rear = apex - self.thickness * level;
        let cut = |toward: DVec3, end: DVec3, angle: f64| {
            let across = toward.cross(DVec3::Y);
            let normal = turn.conjugate() * (DVec3::Y + angle.to_radians().tan() * way);
            let climbs = -normal.dot(toward) / normal.y;
            let bank = -normal.dot(across) / normal.y;
            // The nominal bark changes height with the slope of the face.
            // Intersect the plane through the apex with that tapered envelope.
            let bark = |z| bow.at(false, z) - 0.5 * stem.tree.diameter(z) * toward;
            let above = |z| z + (bark(z) - end).dot(normal) / normal.y > 0.;
            // On a steep face on a crooked stem, projecting back and
            // forth between the bark and the plane need not converge.
            let (mut low, mut high) = (0., stem.tree.height);
            for _ in 0..36 {
                let mid = 0.5 * (low + high);
                if above(mid) {
                    high = mid;
                } else {
                    low = mid;
                }
            }
            let height = 0.5 * (low + high);
            Cut {
                height,
                way: [toward.x, toward.z],
                climbs,
                bank,
                depth: (end - bark(height)).dot(toward),
                kerf: KERF,
                ..Cut::default()
            }
        };
        let lower = cut(-back, apex, 15.);
        let upper = cut(-back, apex, -60.);
        let behind = cut(back, rear, 0.);
        let moment = self.moment.dot(way) - self.weight * self.bearing();
        let strap = (0.15 * self.diameter).clamp(0.04, 0.08);
        let bore = self.diameter >= 0.17
            && Pass::pocket(behind) > strap
            && moment > 0.4 * self.resistance();
        let planes = [lower, upper, behind];
        Sawing {
            source: (stem.name, stem.seed),
            height: self.height,
            diameter: self.diameter,
            way,
            thickness: self.thickness,
            cuts: Cuts::default(),
            sweeps: planes.map(|c| Sweep::new(&stem.tree, &bow, c)),
            planes,
            mass: self.mass,
            offset: self.centre.with_y(0.),
            area_cost: specific_work(&stem.tree),
            strap: if bore { strap } else { 0. },
            support: !bore && self.diameter >= 0.15 && moment < self.resistance(),
            lift: 0.,
            operator: None,
        }
    }
}

/// A short lever for saplings, a wedge or a mechanical wedge. Available lift
/// beyond the kerf (m) and peak moment (N m) at the rear of the stump.
fn leverage(diameter: f64, arm: f64) -> (f64, f64) {
    if diameter < 0.15 {
        (0.035, 440.)
    } else if diameter < 0.4 {
        (0.05, 32_000. * arm)
    } else {
        (0.09, 150_000. * arm)
    }
}

/// Forest-owned record. A cancelled operation has no driving force. The wood
/// removed, the opening held by the wedge and the bearing stay where they are.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Sawing {
    source: (Name, u64),
    sweeps: [Sweep; 3],
    height: f64,
    diameter: f64,
    way: DVec3,
    thickness: f64,
    pub cuts: Cuts,
    planes: [Cut; 3],
    mass: f64,
    offset: DVec3,
    area_cost: f64,
    strap: f64,
    support: bool,
    /// Opening held at the rear, including the kerf, m.
    pub lift: f64,
    /// Most recent operator. A new hand continues on exactly the same planes.
    pub operator: Option<u64>,
}

impl Sawing {
    /// Height along the stem at the cut, m.
    pub fn height(&self) -> f64 {
        self.height
    }

    /// Diameter at that height, m.
    pub fn diameter(&self) -> f64 {
        self.diameter
    }

    /// Announced direction in world coordinates.
    pub fn way(&self) -> DVec3 {
        self.way
    }

    /// Only a layout may come from outside the forest. Never accept another
    /// stem's layout, or a caller's version of how far this one was sawn.
    pub(super) fn fresh(&self) -> Self {
        Self {
            cuts: Cuts::default(),
            operator: None,
            lift: 0.,
            ..*self
        }
    }

    /// Reconstruct every mass, cost, dimension and cut plane from the
    /// actual tree at admission. Wind can affect the choice of a bore or
    /// a wedge between size-up and arrival, but never the section itself.
    pub(super) fn fits(&self, stem: &Stem) -> bool {
        if !self.way.is_normalized()
            || self.way.y.abs() > 1e-8
            || !(0.0..stem.tree.height).contains(&self.height)
        {
            return false;
        }
        let survey = Survey::new(stem, self.height, DVec3::ZERO, STANDARD_GRAVITY);
        let actual = survey.lay(stem, self.way);
        actual.reach_with_bar(2)
            && Self {
                strap: self.strap,
                support: self.support,
                ..actual
            } == self.fresh()
    }

    /// Nominal depth, measured along the diameter at the hinge. This is a
    /// different coordinate from depth on the tapered bark at the top cut.
    fn reach(&self, face: Face) -> f64 {
        match face {
            Face::Back => 0.8 * self.diameter - self.thickness,
            _ => 0.2 * self.diameter,
        }
    }

    fn plane(&self, face: Face) -> Cut {
        self.planes[face as usize]
    }

    fn reach_with_bar(&self, passes: u8) -> bool {
        self.planes
            .iter()
            .zip(self.sweeps)
            .all(|(&cut, sweep)| 2. * sweep.reach(cut) <= f64::from(passes) * BAR)
    }

    pub fn wide(&self) -> bool {
        !self.reach_with_bar(1)
    }

    /// The next place where there is still wood to remove. For a bore, make
    /// both halves of the hinge before releasing any of the rear strap.
    pub fn pass(&self) -> Option<Pass> {
        for face in [Face::Upper, Face::Lower, Face::Back] {
            let cut = self.plane(face);
            let bore = face == Face::Back && self.strap > 0.;
            let made = self.cuts.at(face);
            for release in [false, true] {
                if release && !bore {
                    continue;
                }
                // Finish the back cut on the side with the escape route.
                let first = if self.wide() && face == Face::Back {
                    -1.
                } else {
                    1.
                };
                for side in [first, -first] {
                    if side < 0. && !self.wide() {
                        continue;
                    }
                    let (at, to) = if bore {
                        let at = made.map_or(cut.depth, |c| c.limits(side)[0]);
                        let to = if release { 0. } else { self.strap };
                        if at <= to {
                            continue;
                        }
                        (at, to)
                    } else {
                        let at = made.map_or(0., |c| c.limits(side)[1]);
                        if at >= cut.depth {
                            continue;
                        }
                        (at, cut.depth)
                    };
                    return Some(Pass {
                        face,
                        side,
                        cut,
                        half: self.wide(),
                        at,
                        to,
                    });
                }
            }
        }
        None
    }

    /// The tapered lip is 8 mm thick, rising another 23 mm over 17 cm.
    /// A mechanical wedge takes over the lift once its shoe is seated.
    pub fn insertion(&self) -> f64 {
        ((self.lift - 0.008) * 0.17 / 0.023).clamp(0., 0.12)
    }

    /// Seat a wedge before the kerf can close. Lift the tree only once the
    /// hinge is isolated and the saw is out.
    pub fn needs_lift(&self) -> bool {
        self.pass().is_none()
            || (self.support
                && self.lift < KERF
                && self.cuts.back.is_some_and(|c| {
                    // A returning bar needs 85 mm behind the working
                    // edge, plus the 7.4 mm lip and room for vibration.
                    c.depth.min(c.limits(-1.)[1]) >= 0.10
                }))
    }

    pub fn leverage(&self) -> (f64, f64) {
        leverage(self.diameter, self.reach(Face::Back))
    }

    /// Work put into the wedge. A driven wedge takes up the clearance at the
    /// sliding resistance, then does work against the actual bearing load.
    pub(crate) fn raise(&mut self, section: &Section, angle: f64, joules: f64) {
        let (limit, _) = self.leverage();
        let stop = if self.pass().is_none() {
            KERF + limit
        } else {
            KERF
        };
        let travel = section.travel(angle, joules);
        self.lift = (self.lift + travel).min(stop);
    }

    /// Advance from the swept area. There is no set duration for a stroke.
    /// The chain cannot feed faster than its teeth can take a bite even on
    /// the first sliver of bark.
    pub(super) fn feed(&mut self, pass: Pass, watts: f64, seconds: f64) -> f64 {
        if !(watts > 0. && seconds > 0.) || self.pass() != Some(pass) {
            return 0.;
        }
        let cut = pass.cut;
        let sweep = self.sweeps[pass.face as usize];
        let slope = (1. + cut.climbs.powi(2) + cut.bank.powi(2)).sqrt();
        let factor = self.area_cost * slope;
        let swept = |s| sweep.area(s, pass.half, pass.side);
        let start = swept(pass.at);
        let work = |s| (swept(s) - start).abs() * factor;
        let (mut from, mut to) = (pass.at, pass.to);
        // About 20 m/s chain speed, 0.4 mm take per 32 mm between cutters.
        let max = 0.25 * seconds / slope;
        to = from + (to - from).clamp(-max, max);
        let available = watts * seconds;
        if work(to) > available {
            for _ in 0..24 {
                let mid = 0.5 * (from + to);
                if work(mid) <= available {
                    from = mid;
                } else {
                    to = mid;
                }
            }
            to = from;
        }
        if (to - pass.to).abs() < 1e-10 {
            to = pass.to;
        }
        let wide = self.wide();
        let done = self.cuts.at_mut(pass.face).get_or_insert_with(|| {
            let [strap, depth] = pass.limits(pass.at);
            Cut {
                strap,
                depth,
                other: wide.then_some([strap, depth]),
                ..cut
            }
        });
        if pass.side < 0. {
            done.other = Some(pass.limits(to));
        } else {
            [done.strap, done.depth] = pass.limits(to);
        }
        if pass.face == Face::Lower && to == pass.to && (!wide || pass.side < 0.) {
            self.cuts.open = true;
        }
        work(to)
    }
}

/// Area of a round stem on one side of a chord, m².
fn segment(diameter: f64, depth: f64) -> f64 {
    let r = diameter * 0.5;
    let x = (depth - r).clamp(-r, r);
    x * (r * r - x * x).max(0.).sqrt() + r * r * ((x / r).asin() + 0.5 * PI)
}

/// J/m² of cut face, including chain losses (see data/FELLING.md).
fn specific_work(tree: &Tree) -> f64 {
    let per_cm = match tree.kind.shape {
        "spruce" => 69.8,
        "pine" => 87.6,
        "oak" => 80.1,
        _ => {
            69.8 + (80.1 - 69.8)
                * ((tree.kind.basic - 385.) / (crate::species::OAK.basic - 385.)).clamp(0., 1.)
        }
    };
    1e4 * per_cm
}

/// What the operator can see and feel on the tree now.
#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub work: Sawing,
    pub angle: f64,
    pub pinched: bool,
    pub yielding: bool,
}

/// Where to place the guide bar, in the axes of the mesh. The chain travels
/// towards the tip on the upper rail and towards the drive on the lower rail.
#[derive(Clone, Copy, Debug)]
pub struct Chain {
    pub centre: DVec3,
    pub turn: DQuat,
    pub rail: f64,
    pub radius: f64,
    /// Distance along the bar from the centre line to the near bark.
    pub near: f64,
    pub end: DVec3,
    /// Chain travel where the chips actually emerge from the bark.
    pub out: DVec3,
}

impl Pass {
    pub fn chain(&self, tree: &Tree, bow: &Bow) -> Chain {
        let c = self.cut;
        let [x, z] = c.way;
        let along = dvec3(x, 0., z);
        let tangent = along.cross(DVec3::Y);
        let normal = (DVec3::Y - c.climbs * along - c.bank * tangent).normalize();
        let nose = -self.side * (tangent + c.bank * DVec3::Y).normalize();
        let across = nose.cross(normal);
        let forward = along + c.climbs * DVec3::Y;
        let rail = forward.dot(across).signum() * if self.backwards() { -1. } else { 1. };
        let at = self.at;
        let centre = c.entry(tree, bow) + at * forward;
        let slope = (1. + c.bank.powi(2)).sqrt();
        let sweep = Sweep::new(tree, bow, c);
        // Pull the whole guide out before turning it. On the wider rear
        // chord the trailing rail can still be buried when the edge is free.
        let other =
            at + (c.depth - Self::pocket(c)).copysign(if self.backwards() { 1. } else { -1. });
        let drift = (c.bank * c.climbs * (at - other) / slope).abs();
        let mut near = sweep.widest(at.min(other), at.max(other), self.side) * slope + drift;
        // The section used for power follows the secant through the
        // cut. On a crooked stem its bark can curve out over that line.
        // At both rails and across the nose, project the actual bow and
        // taper onto the withdrawal line, following the bank along it.
        for j in 0..=4 {
            let edge = centre - across * (rail * GUIDE * f64::from(j) / 4.);
            for _ in 0..3 {
                let height = edge.y - nose.y * near;
                let axis = bow.at(false, height) - edge;
                let r = tree.diameter(height) * 0.5;
                let span = (r * r - axis.dot(along).powi(2)).max(0.).sqrt();
                let until = slope * (span + self.side * axis.dot(tangent));
                if until <= near {
                    break;
                }
                near = until;
            }
        }
        // A buried nose takes the chips round the sprocket. They leave
        // on the returning rail at the near bark, not inside the stem.
        let buried = self.half;
        let out = if buried { -1. } else { rail };
        let exit = if buried && rail > 0. {
            other.max(0.)
        } else {
            at
        };
        let distance = sweep.chord(exit, -out * self.side) * slope;
        Chain {
            centre,
            rail,
            radius: sweep.reach(c),
            near,
            turn: DQuat::from_mat3(&DMat3::from_cols(normal, across, nose)),
            end: c.entry(tree, bow) + exit * forward + distance * out * nose,
            out: out * nose,
        }
    }
}

/// Energy put into the section and the volume of the kerf swept out in this
/// tick. Both the spray and the engine load come from this accepted work.
#[derive(Clone, Copy, Debug)]
pub struct Cutting {
    pub slot: oxel_systems::Slot,
    pub chain: Chain,
    pub volume: f64,
    pub load: f64,
}

impl Sawing {
    pub(super) fn cutting(
        &self,
        slot: oxel_systems::Slot,
        chain: Chain,
        work: f64,
        dt: f64,
    ) -> Cutting {
        Cutting {
            slot,
            chain,
            volume: KERF * work / self.area_cost,
            load: (work / (POWER * dt)).clamp(0., 1.),
        }
    }
}

impl Cuts {
    pub(super) fn valid(&self, tree: &Tree) -> bool {
        if self.open && self.notch.iter().any(Option::is_none) {
            return false;
        }
        self.notch
            .into_iter()
            .chain([self.back])
            .flatten()
            .all(|c| {
                let [x, z] = c.way;
                c.tip.is_none_or(|[side, t]| {
                    side.abs() == 1. && t.abs() <= BAR && (c.other.is_none() || side * t >= 0.)
                }) && (x.hypot(z) - 1.).abs() < 1e-6
                    && (0.0..tree.height).contains(&c.height)
                    && c.climbs.is_finite()
                    && c.bank.is_finite()
                    && c.kerf == KERF
                    && [1., -1.].into_iter().all(|s| {
                        let [a, b] = c.limits(s);
                        (0.0..=b).contains(&a) && b <= 2. * tree.diameter(c.height)
                    })
            })
    }
}

impl Sawing {
    /// A lower face cannot precede the upper face. The piece between
    /// them leaves only after the last half of both reaches the apex.
    fn in_order(&self) -> bool {
        let complete = |face| {
            self.cuts.at(face).is_some_and(|c| {
                [1., -1.]
                    .into_iter()
                    .all(|side| c.limits(side) == [0., self.plane(face).depth])
            })
        };
        self.cuts.notch[Face::Upper as usize].is_some()
            && (self.cuts.notch[Face::Lower as usize].is_none() || complete(Face::Upper))
            && self.cuts.open == complete(Face::Lower)
            && (self.cuts.back.is_none() || self.cuts.open)
    }
    pub(super) fn valid(&self, stem: &Stem) -> bool {
        let t = &stem.tree;
        self.fits(stem)
            && (0.0..t.height).contains(&self.height)
            && self.way.is_normalized()
            && self.operator.is_some()
            && self.offset.is_finite()
            && (0.0..=KERF + self.leverage().0).contains(&self.lift)
            && self.area_cost == specific_work(t)
            && self.mass.is_finite()
            && self.mass >= 0.
            && self.thickness == (0.1 * t.dbh).min(0.03)
            && (0.0..=0.08).contains(&self.strap)
            && self.in_order()
            && self.cuts.valid(t)
            && (self.lift == 0. || self.cuts.back.is_some())
            && (self.strap == 0.
                || !self.support && self.strap == (0.15 * self.diameter).clamp(0.04, 0.08))
            && [Face::Lower, Face::Upper, Face::Back].into_iter().all(|f| {
                let plane = self.plane(f);
                let d = t.diameter(plane.height);
                (0.0..t.height).contains(&plane.height)
                    && (0.0..=2. * d).contains(&plane.depth)
                    && plane.depth > 0.
                    && plane.climbs.is_finite()
                    && plane.bank.is_finite()
                    && self.cuts.at(f).is_none_or(|c| {
                        let base = Cut {
                            depth: plane.depth,
                            strap: 0.,
                            other: None,
                            tip: None,
                            ..c
                        };
                        c.tip.is_none_or(|[side, t]| {
                            f == Face::Back
                                && self.strap > 0.
                                && c.limits(side) == [Pass::pocket(plane), plane.depth]
                                && side * t
                                    <= self.sweeps[f as usize].widest(
                                        Pass::pocket(plane),
                                        plane.depth,
                                        side,
                                    )
                        }) && base == plane
                            && c.other.is_some() == self.wide()
                            && [1., -1.].into_iter().all(|s| {
                                let [a, b] = c.limits(s);
                                b <= plane.depth
                                    && (a == 0.
                                        || f == Face::Back && self.strap > 0. && b == plane.depth)
                            })
                    })
            })
    }
}
