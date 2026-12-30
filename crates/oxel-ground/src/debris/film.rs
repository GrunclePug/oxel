//! Water that has met the body of the truck. It is no parcel any more but a film: on each
//! side of a panel wet patches, each with a thickness and a speed. What lands there feeds
//! it, its weight and the way the truck moves drive it, and friction holds it back. It runs
//! on over the next panel, or leaves as drops: over an edge, from under a floor, or through
//! the gap below a thin wall. What is as thin as [`WETS_M`] stays and dries.
//!
//! All of it is on the truck, so the truck carries its weight and feels what stops it.
use super::*;
use crate::{
    Diagnostics,
    panels::{Face, Next, holding, sign},
};
use haze::AIR;
use oxel_hydro::{SURFACE_TENSION, VISCOSITY, WATER_DENSITY, tread_diameter, whole_drop};
use oxel_systems::math::*;
use oxel_vehicle::Vehicle;

/// What stays pinned after the excess has run off. 60 g/m² is representative of
/// sprayed smooth polymers. Individual finishes live on the finer surface mesh.
pub const WETS_M: f64 = 60e-6;
/// A thinning sheet breaks into narrow tracks. The width of the tracks contracts
/// with the excess volume, so their depth still drives appreciable flow, in m.
const TRACK_M: f64 = 0.6e-3;
/// A rolled bottom edge can hold a few tenths of a millilitre after the sheet
/// has passed. Feed one pendant drop at a time as the supply dwindles.
const IN_LIP: f64 = 0.75e-6;
const DRAIN_S: f64 = 14.;
/// Water on a level panel draws together until it is this thick in m: twice the capillary
/// length times the sine of half the angle at which it meets paint, some 60 degrees (de
/// Gennes, Brochard-Wyart and Quéré 2004, eq. 2.7).
const PUDDLE_M: f64 = 2.7e-3;
/// Roofs and bonnets are round where the hull has flat boxes. Of the pickup's model half of
/// both slopes as much as this or more, and a tenth of it a third as much. Its bed is flat.
const DOME: f64 = 0.06;
/// Of a turbulent film: Blasius for smooth walls at a Reynolds number of 10 000, which half
/// a millimetre has at 5 m/s.
const FRICTION: f64 = 0.008;
/// Of the air on a side of the truck: 0.074 Re^-1/5 for a smooth plate (Schlichting) of 2 m
/// at 20 m/s.
const SKIN_FRICTION: f64 = 0.004;
/// A mild day takes 0.3 mm in an hour, as from wet ground, m/s.
const DRIES: f64 = 0.3e-3 / 3600.;
/// Bubbles go as fast as in shallow water, s.
const BURSTS: f64 = 0.55;

/// A thick film falls off a ceiling within some hundredths of a second, so it takes steps
/// that are no longer than this, s.
const STEP_S: f64 = 1. / 240.;
/// At most this often a second an edge lets go of a row of drops, of which each covers so
/// many metres of it and holds about so many drops, unless there are no more places. Only
/// the picture and the count of parcels depend on them.
const EVERY_S: f64 = 1. / 30.;
const PIECE_M: f64 = 0.35;
const DROPS: f64 = 8.;
const PIECES: usize = 6;
/// Drops start this far from the metal, m.
const SKIN: f64 = 1e-3;

/// Parts of an edge that may lie before different things.
const PARTS: usize = 4;
/// What ends the side beyond one edge of a patch.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Rim {
    end: f64,
    next: [Next; PARTS],
}

/// The wet patch of one side of a panel of the truck.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct Wet {
    face: Face,
    /// From its lower to its upper corner along the two axes of the side, m.
    wet: [[f64; 2]; 2],
    /// Beyond the edges, in the order lower and upper of the first axis and then of the
    /// second, and of which patch.
    rims: [Rim; 4],
    seen: [[f64; 2]; 2],
    /// All that is on it, with what has gathered at the lips, m³.
    volume: f64,
    cargo: [f64; 16],
    /// Of the water in the world, m/s.
    velocity: Vec3,
    /// What is about to leave over each edge and by dripping, m³. The seconds since some of
    /// it has left there.
    due: [f64; 5],
    since: [f64; 5],
    dice: u32,
}
const DRIPS: usize = 4;

/// Water on its way to a side: how much, how fast, and the box in the frame of the body
/// that it wets.
#[derive(Clone, Copy)]
struct Pour {
    face: Face,
    over: [Vec3; 2],
    volume: f64,
    cargo: [f64; 16],
    velocity: Vec3,
}

/// A collision during this step. Its water is in the hull patch until the
/// finer, optional surface has claimed what stays at the point of impact.
#[derive(Clone, Copy)]
struct Impact {
    patch: usize,
    at: Vec3,
    half: [f32; 2],
    volume: f64,
}

/// Every side that water has reached.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Film {
    pub patches: Vec<Wet>,
    #[serde(skip)]
    hits: Vec<Impact>,
    /// Indices plus one of the streams on each side, rebuilt at the
    /// start of a step. Most incoming spray hits a side already wet.
    #[serde(skip)]
    sides: Vec<[u32; PIECES]>,
    /// How fast the body went and turned at the end of the last tick.
    rode: Option<[Vec3; 2]>,
    /// Water that came, left for drops or the surface mesh, and dried, and its mud, m³.
    pub came: [f64; 2],
    pub left: [f64; 2],
    pub dried: f64,
}
fn mud(cargo: &[f64; 16]) -> f64 {
    cargo[4..].iter().sum()
}

/// How fast the drops under a hanging film grow out of it, 1/s. Thin films are held back by
/// friction (Fermigier and others 1992) and thick ones by their own mass (Taylor 1950).
fn hangs(thick: f64, pull: f64) -> f64 {
    let weight = WATER_DENSITY * pull;
    let thin =
        weight * weight * thick.powi(3) / (12. * VISCOSITY * WATER_DENSITY * SURFACE_TENSION);
    let deep = (2. / 3. * pull * (weight / (3. * SURFACE_TENSION)).sqrt()).sqrt();
    thin * deep / (thin + deep).max(f64::MIN_POSITIVE)
}
/// The largest drop that surface tension holds together, at an edge and in air that passes
/// it at so many m/s, m.
fn largest(speed: f64) -> f64 {
    tread_diameter(0., 0.).min(whole_drop(speed))
}
/// Drops of a sheet that leaves an edge. The air tears it into threads and these into drops
/// (Dombrowski and Johns 1963), m.
fn torn(thick: f64, speed: f64) -> f64 {
    let sheet = 1.88 * (8. * SURFACE_TENSION * thick / AIR).sqrt() / speed.max(1e-9);
    sheet.min(largest(speed))
}
fn ball(diameter: f64) -> f64 {
    PI / 6. * diameter.powi(3)
}

impl Wet {
    /// Its corners in the frame of the body, where the hull has its boxes. They lie on the
    /// panel, so along one axis they agree.
    pub fn corners(&self) -> [Vec3; 2] {
        [0, 1].map(|end| self.face.at(self.wet.map(|w| w[end]), 0.))
    }
    /// Out of the panel, in the frame of the body.
    pub fn normal(&self) -> Vec3 {
        std::array::from_fn(|k| {
            if k == self.face.axis() {
                self.face.sign()
            } else {
                0.
            }
        })
    }
    /// How thick the water stands on it, m. Up to [`WETS_M`] it is only wet.
    pub fn thick(&self) -> f64 {
        self.loose() / self.area()
    }
    fn new(face: Face) -> Self {
        Self {
            face,
            wet: [[0.; 2]; 2],
            rims: [Rim {
                end: 0.,
                next: [Next::Open; PARTS],
            }; 4],
            seen: [[f64::NAN; 2]; 2],
            volume: 0.,
            cargo: [0.; 16],
            velocity: [0.; 3],
            due: [0.; 5],
            since: [EVERY_S; 5],
            dice: u32::from(face.number()).wrapping_mul(0x9e37_79b9),
        }
    }
    fn size(&self) -> [f64; 2] {
        self.wet.map(|[a, b]| b - a)
    }
    fn area(&self) -> f64 {
        self.size().iter().product()
    }
    /// The middle of it in the frame of the body.
    fn middle(&self) -> Vec3 {
        self.face.at(self.wet.map(|[a, b]| 0.5 * (a + b)), 0.)
    }
    /// What has not gathered at a lip, m³.
    fn loose(&self) -> f64 {
        (self.volume - self.due.iter().sum::<f64>()).max(0.)
    }
    /// Choose a new neck width after a row of drops has left.
    fn draw(&mut self) {
        self.dice = self.dice.wrapping_mul(0x9e37_79b9).rotate_left(11) ^ 0x51f1_5e51;
    }

    /// The part of the side that this water wets when it arrives. It spreads at once until
    /// it is no thicker than a puddle.
    fn footprint(face: Face, p: &Pour) -> [[f64; 2]; 2] {
        let along = face.along();
        let ends = along.map(|k| [false, true].map(|up| face.end(k, up)));
        let mut wet =
            [0, 1].map(|m| [0, 1].map(|end| p.over[end][along[m]].clamp(ends[m][0], ends[m][1])));
        // Both sides grow by as much, `more`, so that (a + more) (b + more) = area.
        let [a, b] = wet.map(|[a, b]| b - a);
        let half = 0.5 * (a + b);
        let more = (half * half - a * b + p.volume / PUDDLE_M).max(0.).sqrt() - half;
        let by = 0.5 * more.max(0.) + 1e-3;
        for m in 0..2 {
            wet[m] = [
                (wet[m][0] - by).max(ends[m][0]),
                (wet[m][1] + by).min(ends[m][1]),
            ];
        }
        wet
    }

    /// A wide splash can straddle a seam or be assigned to a face
    /// inside the union of the boxes. Clip it to an exposed part of that
    /// face, or follow its normal to the box that covers it. The buried
    /// side has no outlets and must never hold the water.
    fn under(p: &Pour) -> (Face, [[f64; 2]; 2]) {
        let mut face = p.face;
        loop {
            let wet = Self::footprint(face, p);
            let middle = wet.map(|[lo, hi]| 0.5 * (lo + hi));
            let clip = |at| {
                let part = [0, 1].map(|m| {
                    let [low, high] = [false, true].map(|up| face.beyond(m, up, at).0);
                    [wet[m][0].max(low), wet[m][1].min(high)]
                });
                part.iter().all(|[a, b]| b - a >= 1e-6).then_some(part)
            };
            if let Some(part) = clip(middle) {
                return (face, part);
            }
            let mut cover = face.covering(middle);
            for corner in 0..4 {
                let at = [0, 1].map(|m| {
                    let [a, b] = wet[m];
                    a + (b - a) * if corner & (1 << m) == 0 { 0.025 } else { 0.975 }
                });
                if let Some(other) = face.covering(at) {
                    cover = cover.or(Some(other));
                } else if let Some(part) = clip(at) {
                    return (face, part);
                }
            }
            let Some(next) = cover else {
                // A narrow open edge between coplanar panels.
                return (face, wet);
            };
            face = next;
        }
    }
    fn take(&mut self, p: &Pour, more: [[f64; 2]; 2]) {
        for (wet, new) in self.wet.iter_mut().zip(more) {
            *wet = if self.volume > 0. {
                [wet[0].min(new[0]), wet[1].max(new[1])]
            } else {
                new
            };
        }
        self.volume += p.volume;
        let share = p.volume / self.volume;
        self.velocity = add(scale(self.velocity, 1. - share), scale(p.velocity, share));
        self.cargo
            .iter_mut()
            .zip(p.cargo)
            .for_each(|(sum, more)| *sum += more);
    }
    /// When streams meet, an area cannot pin two layers or support
    /// two sets of drops. Avoid spanning dry corners between oblique runs.
    fn joins(&mut self, other: &Self) -> bool {
        if self.volume <= 0. || other.volume <= 0. {
            return false;
        }
        let ends = [0, 1].map(|k| {
            [
                self.wet[k][0].min(other.wet[k][0]),
                self.wet[k][1].max(other.wet[k][1]),
            ]
        });
        let area = |wet: [[f64; 2]; 2]| wet.into_iter().map(|[a, b]| b - a).product::<f64>();
        if area(ends) > self.area() + other.area()
            || (0..2)
                .any(|k| self.wet[k][1] <= other.wet[k][0] || other.wet[k][1] <= self.wet[k][0])
        {
            return false;
        }
        let pour = Pour {
            face: self.face,
            over: other.corners(),
            volume: other.volume,
            cargo: other.cargo,
            velocity: other.velocity,
        };
        self.take(&pour, other.wet);
        for k in 0..=DRIPS {
            if other.due[k] > self.due[k] {
                self.since[k] = other.since[k];
            }
            self.due[k] += other.due[k];
        }
        true
    }
    /// Take some of the water out, with its share of all that it carries.
    fn part(&mut self, volume: f64) -> [f64; 16] {
        let share = (volume / self.volume).min(1.);
        self.volume -= volume;
        let gone = self.cargo.map(|c| share * c);
        self.cargo
            .iter_mut()
            .zip(gone)
            .for_each(|(c, gone)| *c -= gone);
        gone
    }

    /// A place on one of its edges, by the share of the way along it.
    fn on_edge(&self, k: usize, share: f64) -> [f64; 2] {
        let mut p = self.wet.map(|[a, b]| a + share * (b - a));
        p[k / 2] = self.wet[k / 2][k % 2];
        p
    }
    fn look_around(&mut self) {
        if self.seen == self.wet {
            return;
        }
        self.seen = self.wet;
        self.rims = std::array::from_fn(|k| {
            let beyond = |share| {
                let (m, up) = (k / 2, k % 2 == 1);
                let mut at = self.on_edge(k, share);
                let end = self.face.beyond(m, up, at);
                if end.1 == Next::Covered {
                    // After two streams meet, a rectangular patch can
                    // extend past a step on just part of its width. Find
                    // the ledge from the exposed side of that same strip.
                    at[m] = 0.5 * (self.wet[m][0] + self.wet[m][1]);
                    let step = self.face.beyond(m, up, at);
                    if matches!(step.1, Next::Corner(_)) {
                        return step;
                    }
                }
                end
            };
            let parts: [_; PARTS] =
                std::array::from_fn(|part| beyond((part as f64 + 0.5) / PARTS as f64));
            // Where two parts of a side lie apart, as in the wheel arches, one stands for both.
            let end = std::iter::once(beyond(0.5))
                .chain(parts)
                .find(|p| p.1 != Next::Covered);
            Rim {
                end: end.map_or(self.wet[k / 2][k % 2], |p| p.0),
                next: parts.map(|p| p.1),
            }
        });
    }

    /// How fast it runs to all edges of a side that is round, against both frictions, m/s.
    fn sheds(&self, thick: f64, press: f64) -> f64 {
        let open = self.rims.iter().any(|rim| rim.next.contains(&Next::Open));
        if self.face.axis() != 1 || !self.face.up {
            return 0.;
        }
        // A shallow fall to drain slots also carries a puddle across the
        // nominally flat floor, even if the patch does not yet touch a wall.
        let slope = if open {
            DOME
        } else if self
            .rims
            .iter()
            .flat_map(|rim| rim.next)
            .any(|n| matches!(n,Next::Corner(wall) if wall.through().is_some()))
        {
            0.015
        } else {
            return 0.;
        };
        let pull = slope * press.max(0.);
        let (slow, fast) = (
            pull * thick * thick / (3. * VISCOSITY),
            pull * thick / FRICTION,
        );
        2. * slow / (1. + (1. + 4. * slow * slow / fast.max(1e-12)).sqrt())
    }

    /// Flow for `dt` seconds on a body that goes and turns so fast. Returns the momentum in
    /// N s that the body gets, and whether anything has moved. What runs on over other sides
    /// goes into `pours`.
    fn flow(
        &mut self,
        shell: &Shell,
        [goes, turns]: [Vec3; 2],
        air: &Air,
        dt: f64,
        pours: &mut Vec<Pour>,
    ) -> (Vec3, bool) {
        let face = self.face;
        let along = face.along().map(|k| shell.axis(k));
        let n = scale(shell.axis(face.axis()), face.sign());
        let middle = shell.turned(self.middle());
        let under = add(goes, cross(turns, middle));
        let (loose, size) = (self.loose(), self.size());
        let thick = loose / (size[0] * size[1]);
        let pulled = add(self.velocity, [0., -G * dt, 0.]);
        if thick <= WETS_M {
            self.velocity = under;
            self.cargo[0] *= (-dt / BURSTS).exp();
            return (
                scale(sub(pulled, under), WATER_DENSITY * self.volume),
                false,
            );
        }
        self.look_around();
        let runs = 1. - WETS_M / thick;
        let track = thick.max(TRACK_M);

        // Air drags it along the side. The drag of the truck has the wind on wet sides as
        // well as on dry ones, so the momentum comes from there.
        let wind = sub(air.at(shell.origin, add(shell.centre(), middle)), under);
        let wind = sub(wind, scale(n, dot(wind, n)));
        let drags = 0.5 * AIR * SKIN_FRICTION * norm(wind) / (WATER_DENSITY * track);
        let slips = sub(add(pulled, scale(wind, drags * dt)), under);
        // How hard it lies on the panel, or hangs from it, m/s².
        let press = -dot(slips, n) / dt;
        let mut speed = along.map(|e| dot(slips, e));
        let slopes = along.map(|e| dot(add([0., -G, 0.], scale(wind, drags)), e));
        let still = 1. + dt * 3. * VISCOSITY / (track * track);
        let rubs = 2. * dt * FRICTION / track * speed[0].hypot(speed[1]);
        let keeps = 2. / (still + (still * still + rubs).sqrt());
        speed = speed.map(|v| v * keeps);
        let spreads =
            (press.max(0.) * (thick - PUDDLE_M).max(0.)).sqrt() + self.sheds(track, press);

        // Every way out: the share of the loose water that would take it, and what is there.
        let mut ways = [(0., 0, Next::Open); 4 * PARTS + 1];
        let mut found = 0;
        for k in 0..4 {
            let (m, side) = (k / 2, sign(k % 2 == 1));
            let ahead = side * speed[m] + spreads;
            let room = (side * (self.rims[k].end - self.wet[m][k % 2])).max(0.);
            let mut left = dt;
            if room > 1e-9 {
                let front = (ahead * runs).max(0.);
                left = if front * dt > room {
                    dt - room / front
                } else {
                    0.
                };
                let most = size[m] * (thick / WETS_M - 1.).max(0.);
                self.wet[m][k % 2] += side * (front * dt).min(room).min(most);
            }
            let mut stops = 0.;
            for (part, next) in self.rims[k].next.into_iter().enumerate() {
                // It goes over to a side on which it lies, as from a wall to the floor.
                let floor = |to: Face| shell.axis(to.axis())[1] * to.sign() > n[1] + 0.3;
                let gap = match next {
                    Next::Corner(to) if !floor(to) => Some(to.through()),
                    Next::Covered => Some(None),
                    _ => None,
                };
                if let Some(gap) = gap {
                    stops += 1. / PARTS as f64;
                    if room <= 1e-9 && press > 0. && gap.is_some() {
                        // A slope of one in fifty takes all of it to the lower side.
                        let low = (0.5 + 25. * side * slopes[m] / press).clamp(0., 1.);
                        ways[found] = (
                            low * dt / (RUNS_OFF * PARTS as f64),
                            k * PARTS + part,
                            Next::Open,
                        );
                        found += 1;
                    }
                } else if ahead > 0. && left > 0. {
                    ways[found] = (
                        ahead * left / (size[m] * PARTS as f64),
                        k * PARTS + part,
                        next,
                    );
                    found += 1;
                }
            }
            if room <= 1e-9 && side * speed[m] > 0. {
                speed[m] *= if stops == 1. {
                    0.
                } else {
                    (-stops * ahead * dt / size[m]).exp()
                };
            }
        }
        if press < 0. {
            ways[found] = (hangs(track, -press) * dt, DRIPS * PARTS, Next::Open);
            found += 1;
        }
        let slides = add(scale(along[0], speed[0]), scale(along[1], speed[1]));
        self.velocity = add(under, slides);
        let push = scale(sub(pulled, self.velocity), WATER_DENSITY * self.volume);

        let free = (loose - WETS_M * self.area()).max(0.);
        let all: f64 = ways[..found].iter().map(|w| w.0).sum();
        let gone = free * -(-all).exp_m1();
        for &(share, way, next) in &ways[..found] {
            let volume = gone * share / all.max(f64::MIN_POSITIVE);
            if volume <= 0. {
                continue;
            }
            let (Next::Level(to) | Next::Corner(to)) = next else {
                self.due[way / PARTS] += volume;
                continue;
            };
            // It wets a strip along the edge.
            const WIDE: f64 = 0.02;
            let ends = [0., 1.].map(|end| {
                let share = ((way % PARTS) as f64 + end) / PARTS as f64;
                face.at(self.on_edge(way / PARTS, share), 0.)
                    .map(|v| v + (2. * end - 1.) * WIDE)
            });
            let cargo = self.part(volume);
            pours.push(Pour {
                face: to,
                over: ends,
                volume,
                cargo,
                velocity: self.velocity,
            });
        }
        self.cargo[0] *= (-dt / BURSTS).exp();
        // A drop in a second, or a millimetre.
        (push, gone > 1e-7 * dt || runs * norm(slides) > 1e-3)
    }

    /// Take away what dries, m³. Mud stays, with some water in it.
    fn dries(&mut self, dt: f64, wind: f64) -> f64 {
        let loose = self.loose();
        let gone = (DRIES * dt * (1. + 0.35 * wind.sqrt()) * self.area())
            .min(self.volume - 2. * mud(&self.cargo))
            .max(0.);
        if gone > loose {
            // Remnants too small to detach evaporate at the lip too.
            let fraction = (self.volume - gone) / (self.volume - loose);
            self.due.iter_mut().for_each(|d| *d *= fraction);
        }
        self.volume -= gone;
        gone
    }

    /// A place clear of panels and tyres. The flow may have reached just
    /// part of the edge, as when it meets a wheel arch or a rail.
    fn outlet(
        &self,
        shell: &Shell,
        sweep: &Sweep,
        lip: usize,
        fractions: [f64; 2],
        offset: f64,
        trail: Vec3,
    ) -> Option<Vec3> {
        let mut at = [0, 1].map(|j| {
            let [a, b] = self.wet[j];
            a + fractions[j] * (b - a)
        });
        if lip != DRIPS {
            let (m, up) = (lip / 2, lip % 2 == 1);
            at[m] = self.wet[m][lip % 2];
            let out = match self.face.beyond(m, up, at).1 {
                Next::Open => at[m],
                Next::Level(_) | Next::Covered => return None,
                Next::Corner(wall) => wall.through()?,
            };
            at[m] = out + sign(up) * offset;
        }
        let start = add(shell.centre(), shell.turned(self.face.at(at, offset)));
        let place = add(start, scale(trail, 0.5));
        (holding(shell.inside(place)).next().is_none()
            && !sweep.presses(shell, shell.origin, place))
        .then_some(place)
    }

    /// Let go of the drops that have gathered at the lips.
    fn lets_go(
        &mut self,
        shell: &Shell,
        sweep: &Sweep,
        wind: f64,
        dt: f64,
        lowest: f64,
        throw: &mut impl FnMut(Spray),
    ) {
        let middle = shell.turned(self.middle());
        let runs = sub(self.velocity, shell.carries(middle));
        let across = self.face.along().map(|k| shell.axis(k));
        for lip in 0..self.due.len() {
            self.since[lip] += dt;
            let due = self.due[lip];
            if self.since[lip] < EVERY_S || due <= 0. {
                continue;
            }
            let edge = lip < DRIPS;
            // The width at the neck varies with local roughness. Surface tension
            // gives an upper bound, even for a slowly growing drop.
            let limit = if edge {
                torn(self.thick().max(WETS_M), wind)
            } else {
                largest(wind)
            };
            let d = limit * (0.54 + 0.44 * f64::from(self.dice >> 8) / 16_777_216.);
            let bulb = ball(d);
            if due < bulb {
                continue;
            }
            let low = if edge {
                sign(lip % 2 == 1) * across[lip / 2][1] < -0.65
            } else {
                shell.axis(self.face.axis())[1] * self.face.sign() < -0.65
            };
            // A last pendant drop needs an exposed bottom seam. A
            // short splash on an upper panel drains with the main sheet.
            let low_corner = [0, 1].map(|j| self.wet[j][usize::from(across[j][1] < 0.)]);
            let bottom = shell.turned(self.face.at(low_corner, 0.))[1];
            let seam = low && bottom < lowest + 0.08 && self.area() > 0.02;
            let held = if seam { IN_LIP } else { 0. };
            let (emit, wait) = if due > held + bulb {
                (due - held, EVERY_S)
            } else {
                (bulb, DRAIN_S * bulb / due)
            };
            if self.since[lip] < wait {
                continue;
            }
            let mut size = self.size();
            if edge {
                size[lip / 2] = 0.;
            }
            let net = size.map(|s| (s / PIECE_M).ceil().max(1.));
            let places = (net[0] * net[1]) as usize;
            let drops = emit / bulb;
            let few = drops < DROPS;
            let want = ((drops / DROPS).ceil() as usize).min(places).min(PIECES);
            let over = if edge && !few {
                self.since[lip].min(dt.max(EVERY_S))
            } else {
                0.
            };
            let trail = scale(runs, over);
            let mut spots = [[0.; 3]; PIECES];
            let mut count = 0;
            // Sheets cover the lip. A last trickle follows one persistent low
            // seam, trying the next one only if metal or a tyre obstructs it.
            let start = self.dice as usize % places;
            if !few {
                for k in 0..places {
                    let n = k % want;
                    let pass = k / want;
                    let place = (start + (n * places / want + pass) % places) % places;
                    let cell = [place % net[0] as usize, place / net[0] as usize];
                    let at = [0, 1].map(|j| (cell[j] as f64 + 0.5) / net[j]);
                    if let Some(position) =
                        self.outlet(shell, sweep, lip, at, 0.5 * d + SKIN, trail)
                    {
                        spots[count] = position;
                        count += 1;
                        if count == want {
                            break;
                        }
                    }
                }
            }
            let narrow = count == 0;
            if narrow {
                // A sill can hide the whole centre of a lip, even in a flood.
                // Sample near the ends too, starting with the lowest corner.
                for k in 0..if edge { PARTS } else { PARTS * PARTS } {
                    let at = [0, 1].map(|j| {
                        let lane = if edge || j == 0 { k % PARTS } else { k / PARTS };
                        let v = [0.025, 0.31, 0.65, 0.975][lane];
                        if across[j][1] < -0.002 { 1. - v } else { v }
                    });
                    if let Some(position) =
                        self.outlet(shell, sweep, lip, at, 0.5 * d + SKIN, trail)
                    {
                        spots[0] = position;
                        count = 1;
                        break;
                    }
                }
            }
            if count == 0 {
                // A tyre can move in front of an outlet, or a widening
                // stream can reach the next panel. Let gravity and shear
                // route the impounded water again on the next step.
                self.due[lip] = 0.;
                self.since[lip] = 0.;
                continue;
            }
            self.draw();
            self.since[lip] = (self.since[lip] - wait).min(dt);
            self.due[lip] -= emit;
            let each = emit / count as f64;
            let [wide, long] =
                [0, 1].map(|j| scale(across[j], if narrow { 0. } else { size[j] / net[j] }));
            for &position in &spots[..count] {
                let cargo = self.part(each);
                throw(Spray {
                    position,
                    velocity: self.velocity,
                    volume: each,
                    cargo,
                    diameter: d,
                    spray_strip: if edge { add(wide, long) } else { wide },
                    spray_arc: if edge { scale(trail, -1.) } else { long },
                    emission_s: over,
                    scatter_mps: 0.1 * norm(runs),
                    ..Spray::default()
                });
            }
        }
    }
}

impl Film {
    pub(super) fn begin(&mut self) {
        self.hits.clear();
        if self.patches.is_empty() {
            return;
        }
        self.sides.fill([0; PIECES]);
        let mut n = 0;
        for k in 0..self.patches.len() {
            if self.patches[k].volume <= 0. && mud(&self.patches[k].cargo) <= 0. {
                continue;
            }
            let face = usize::from(self.patches[k].face.number());
            if self.sides.len() <= face {
                self.sides.resize(face + 1, [0; PIECES]);
            }
            let (before, rest) = self.patches.split_at_mut(k);
            let merged = self.sides[face]
                .iter()
                .take_while(|&&i| i > 0)
                .any(|&i| before[i as usize - 1].joins(&rest[0]));
            if merged {
                continue;
            }
            if n != k {
                self.patches[n] = self.patches[k];
            }
            n += 1;
            if let Some(index) = self.sides[face].iter_mut().find(|i| **i == 0) {
                *index = n as u32;
            }
        }
        self.patches.truncate(n);
    }

    /// Transfer the pinned layer to exposed paint at actual contacts. The
    /// bounding rectangle used to route runoff does not mark the surface.
    /// Anything missed or rounded down stays on the hull, as does the silt.
    pub(super) fn coat(&mut self, coat: &mut oxel_coat::Coat) {
        if self.hits.is_empty() {
            return;
        }
        let surface = coat.surface().clone();
        let unit = surface.unit() / WATER_DENSITY;
        let pitch = surface.pitch as f32;
        // Drop hits whose patch has no loose water left before sorting, then coalesce
        // overlapping drop impacts landing within the same 3-texel cell of a hull patch.
        self.hits.retain(|h| {
            let patch = &self.patches[h.patch];
            h.volume.min(patch.loose() - 2. * mud(&patch.cargo)) >= unit
        });
        if self.hits.is_empty() {
            return;
        }
        let min_r = 0.8 * pitch;
        let max_r = 3. * pitch;
        if self.hits.len() > 1 {
            // Group equal or nearly equal footprints by key (0.1-pitch grid in centre and clamped
            // radii) so distinct axial or diagonal drops never merge and merging stays O(N log N).
            let inv = 1. / (0.1 * f64::from(pitch));
            let key = |h: &Impact, patches: &[Wet]| {
                let [u, v] = patches[h.patch].face.along();
                let r = h.half.map(|x| x.clamp(min_r, max_r));
                (
                    h.patch,
                    (h.at[u] * inv).floor() as i32,
                    (h.at[v] * inv).floor() as i32,
                    (f64::from(r[0]) * inv).floor() as i32,
                    (f64::from(r[1]) * inv).floor() as i32,
                )
            };
            let patches = &self.patches;
            self.hits.sort_unstable_by_key(|h| key(h, patches));
            let mut merged = 0usize;
            let mut prev_key = key(&self.hits[0], patches);
            for i in 1..self.hits.len() {
                let b = self.hits[i];
                let k = key(&b, patches);
                let mut did_merge = false;
                if k == prev_key {
                    let face = patches[b.patch].face;
                    let [u, v] = face.along();
                    let a = &mut self.hits[merged];
                    let ra = a.half.map(|x| x.clamp(min_r, max_r));
                    let rb = b.half.map(|x| x.clamp(min_r, max_r));
                    let sum = a.volume + b.volume;
                    let w = if sum > 0. { b.volume / sum } else { 0.5 };
                    let c = std::array::from_fn::<f64, 3, _>(|n| a.at[n] + (b.at[n] - a.at[n]) * w);
                    // Scale each semi-axis by 1 + normalised centre shift so the merged ellipse
                    // strictly covers both original ellipses by the triangle inequality.
                    let ta = ((c[u] - a.at[u]) / f64::from(ra[0]))
                        .hypot((c[v] - a.at[v]) / f64::from(ra[1]));
                    let tb = ((c[u] - b.at[u]) / f64::from(rb[0]))
                        .hypot((c[v] - b.at[v]) / f64::from(rb[1]));
                    let new_r = [0, 1].map(|n| {
                        (f64::from(ra[n]) * (1. + ta)).max(f64::from(rb[n]) * (1. + tb)) as f32
                    });
                    if new_r[0] <= max_r && new_r[1] <= max_r {
                        a.at = c;
                        a.volume = sum;
                        a.half = new_r;
                        did_merge = true;
                    }
                }
                if !did_merge {
                    merged += 1;
                    self.hits[merged] = b;
                    prev_key = k;
                }
            }
            self.hits.truncate(merged + 1);
        }
        for hit in self.hits.drain(..) {
            let patch = &mut self.patches[hit.patch];
            let available = hit.volume.min(patch.loose() - 2. * mud(&patch.cargo));
            let mut units = (available / unit) as u64;
            if units == 0 {
                continue;
            }
            let way = oxel_coat::way(patch.normal().map(|v| v as f32));
            let face = patch.face;
            // Resolve the shell against the skin within a few texels. Each
            // parcel samples a local footprint of its own fan. Only a surface
            // directly visible from that side can receive it.
            let radius = hit.half.map(|r| r.clamp(min_r, max_r));
            let center = hit.at.map(|v| v as f32);
            let reach = radius[0].hypot(radius[1]).hypot(2.5 * pitch);
            for id in surface.within(hit.at, f64::from(reach)) {
                if coat.is_spot_beaded(id) {
                    continue;
                }
                let k = id as usize;
                let spot = surface.spots[k];
                if surface.open[k] & way == 0 || spot.out[face.axis()] * (face.sign() as f32) < 0.2
                {
                    continue;
                }
                let [u, v] = face.along();
                let dx = (spot.at[u] - center[u]) / radius[0];
                let dy = (spot.at[v] - center[v]) / radius[1];
                if dx * dx + dy * dy > 1.
                    || (spot.at[face.axis()] - center[face.axis()]).abs() > 2.5 * pitch
                {
                    continue;
                }
                let taken = coat.wet_pinned(id, units);
                if taken == 0 {
                    continue;
                }
                let volume = f64::from(taken) * unit;
                patch.volume -= volume;
                self.left[0] += volume;
                units -= u64::from(taken);
                if units == 0 {
                    break;
                }
            }
        }
    }
    pub fn is_empty(&self) -> bool {
        self.patches.is_empty()
    }
    /// All water on the truck, m³.
    pub fn water(&self) -> f64 {
        self.patches.iter().map(|p| p.volume).sum()
    }
    /// What lies on every wet side, m³.
    #[cfg(test)]
    pub fn sides(&self) -> impl Iterator<Item = (Face, f64)> + '_ {
        self.patches.iter().map(|p| (p.face, p.volume))
    }
    pub fn cargo(&self) -> impl Iterator<Item = &[f64; 16]> {
        self.patches.iter().map(|p| &p.cargo)
    }
    /// Take a parcel that has met a side, with what fans it out.
    pub fn take(&mut self, shell: &Shell, face: Face, origin: Location, s: &Spray, fan: Vec3) {
        // Drops flatten to four times their width where they hit.
        let least = 2. * s.drop_diameter() + s.scatter_m;
        let edges = [s.spray_strip, s.spray_arc, fan].map(|e| shell.along(e));
        let half: Vec3 =
            std::array::from_fn(|k| least + 0.5 * edges.iter().map(|e| e[k].abs()).sum::<f64>());
        let at = shell.inside(add(s.position, origin.relative_to(shell.origin)));
        let over = [sub(at, half), add(at, half)];
        self.came = [self.came[0] + s.volume, self.came[1] + mud(&s.cargo)];
        let patch = self.pour(&Pour {
            face,
            over,
            volume: s.volume,
            cargo: s.cargo,
            velocity: s.velocity,
        });
        self.hits.push(Impact {
            patch,
            at,
            half: face.along().map(|k| half[k] as f32),
            volume: s.volume,
        });
    }
    fn pour(&mut self, p: &Pour) -> usize {
        let (side, more) = Wet::under(p);
        let mut nearest = (f64::INFINITY, 0);
        let mut patches = 0;
        let face = usize::from(side.number());
        if self.sides.len() <= face {
            self.sides.resize(face + 1, [0; PIECES]);
        }
        for &id in self.sides[face].iter().take_while(|&&i| i > 0) {
            let k = id as usize - 1;
            let patch = &mut self.patches[k];
            let gaps = [0, 1].map(|m| {
                (patch.wet[m][0] - more[m][1])
                    .max(more[m][0] - patch.wet[m][1])
                    .max(0.)
            });
            let squared = gaps[0] * gaps[0] + gaps[1] * gaps[1];
            if squared <= 1e-4 {
                patch.take(p, more);
                return k;
            }
            patches += 1;
            if squared < nearest.0 {
                nearest = (squared, k);
            }
        }
        // A dense spray is represented by a few adjoining streams on the
        // collision hull. The visible paint still receives the individual hits.
        if patches >= PIECES {
            self.patches[nearest.1].take(p, more);
            return nearest.1;
        }
        let mut patch = Wet::new(side);
        patch.take(p, more);
        self.patches.push(patch);
        self.sides[face][patches] = self.patches.len() as u32;
        self.patches.len() - 1
    }
    /// One step of all of it. Drops go to `throw`, in the chart of the shell. Returns what
    /// has dried, m³.
    #[expect(
        clippy::too_many_arguments,
        reason = "film step takes shell, sweep, air, vehicle, diagnostics and drop sink directly"
    )]
    pub fn step(
        &mut self,
        shell: &Shell,
        sweep: &Sweep,
        air: &Air,
        dt: f64,
        truck: &mut Vehicle,
        trace: &mut Diagnostics,
        mut throw: impl FnMut(Spray),
    ) -> f64 {
        let (mut linear, mut couple) = ([0.; 3], [0.; 3]);
        let (mut moves, mut dried) = (false, 0.);
        let mut pours = Vec::new();
        let steps = (dt / STEP_S - 1e-6).ceil().max(1.);
        let now = shell.moves();
        let old = self.rode.replace(now).unwrap_or(now);
        for step in 1..=steps as usize {
            // The body has changed its pace little by little.
            let late = step as f64 / steps;
            let rides = [0, 1].map(|k| add(scale(old[k], 1. - late), scale(now[k], late)));
            for patch in &mut self.patches {
                let arm = shell.turned(patch.middle());
                let (push, moved) = patch.flow(shell, rides, air, dt / steps, &mut pours);
                linear = add(linear, push);
                couple = add(couple, cross(arm, push));
                moves |= moved;
            }
            for p in pours.drain(..) {
                self.pour(&p);
            }
        }
        // Height of the lowest corner of the chassis in the current pose.
        let up = [0, 1, 2].map(|j| shell.axis(j)[1]);
        let lowest = oxel_vehicle::rigid::HULL_BOXES
            .iter()
            .map(|ends| {
                let corner = [0, 1, 2].map(|j| ends[usize::from(up[j] < 0.)][j]);
                dot(corner, up)
            })
            .fold(f64::INFINITY, f64::min);
        let left = &mut self.left;
        for patch in &mut self.patches {
            let wind = norm(sub(
                patch.velocity,
                air.at(
                    shell.origin,
                    add(shell.centre(), shell.turned(patch.middle())),
                ),
            ));
            dried += patch.dries(dt, wind);
            patch.lets_go(shell, sweep, wind, dt, lowest, &mut |s| {
                *left = [left[0] + s.volume, left[1] + mud(&s.cargo)];
                throw(s);
            });
        }
        self.dried += dried;
        // Wet paint does not wake a truck that is parked. The ground bears both.
        if moves || truck.velocity != [0.; 3] || truck.angular_velocity != [0.; 3] {
            truck.apply_wrench(linear, couple);
            trace.spray_impulse_ns = add(trace.spray_impulse_ns, linear);
        }
        dried
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_vehicle::rigid::HULL_BOXES;

    const BELOW: Face = Face {
        panel: 2,
        axis: 1,
        up: false,
    };
    const BED: Face = Face {
        panel: 0,
        axis: 1,
        up: true,
    };
    const ROOF: Face = Face {
        panel: 7,
        axis: 1,
        up: true,
    };
    const DOOR: Face = Face {
        panel: 3,
        axis: 0,
        up: true,
    };

    /// A truck that nothing moves but its own speed, and what is on it.
    struct Stand {
        truck: Vehicle,
        flow: Flow,
        film: Film,
        fell: Vec<(f64, Spray)>,
        dried: f64,
        time: f64,
        given: Vec3,
    }
    impl Stand {
        fn new() -> Self {
            let truck = Vehicle {
                position: [3., 1., -2.],
                ..Vehicle::default()
            };
            Self {
                truck,
                flow: Flow::default(),
                film: Film::default(),
                fell: vec![],
                dried: 0.,
                time: 0.,
                given: [0.; 3],
            }
        }
        fn shell(&self, dt: f64) -> Shell {
            Shell::new(&self.truck, Location::ZERO, dt)
        }
        /// Litres on a side at a place, at a speed against the panel.
        fn wet(&mut self, face: Face, at: [f64; 2], litres: f64, against: Vec3) {
            let shell = self.shell(1.);
            let arm = shell.turned(face.at(at, 0.));
            let mut s = Spray {
                position: add(self.truck.position, arm),
                velocity: add(shell.carries(arm), shell.turned(against)),
                volume: 1e-3 * litres,
                diameter: 0.002,
                ..Spray::default()
            };
            s.cargo[4] = 0.02 * s.volume;
            self.film.take(&shell, face, Location::ZERO, &s, [0.; 3]);
        }
        fn runs(&mut self, seconds: f64, hz: f64) {
            let dt = 1. / hz;
            for _ in 0..(seconds * hz).round() as usize {
                let (shell, mut body, mut trace) =
                    (self.shell(dt), self.truck.clone(), Diagnostics::default());
                let air = Air::of(&self.flow, Location::ZERO, &self.truck, &[]);
                self.time += dt;
                let (now, fell) = (self.time, &mut self.fell);
                self.dried += self.film.step(
                    &shell,
                    &Sweep::new(&self.truck),
                    &air,
                    dt,
                    &mut body,
                    &mut trace,
                    |s| fell.push((now, s)),
                );
                self.given = add(self.given, trace.spray_impulse_ns);
            }
        }
        fn fallen(&self) -> f64 {
            self.fell.iter().map(|(_, s)| s.volume).sum()
        }
        fn momentum(&self) -> Vec3 {
            let film = self.film.patches.iter().map(|p| (p.volume, p.velocity));
            film.chain(self.fell.iter().map(|(_, s)| (s.volume, s.velocity)))
                .fold([0.; 3], |sum, (v, u)| add(sum, scale(u, v * WATER_DENSITY)))
        }
    }

    #[test]
    fn nothing_gets_lost_between_the_panel_and_the_drops() {
        let mut s = Stand::new();
        s.truck.velocity = [0., 0., 7.];
        s.truck.angular_velocity = [0.2, -0.4, 0.1];
        s.truck.orientation = turn(unit_or([0.3, 0.1, 0.2], [1., 0., 0.]), 0.2);
        s.wet(BELOW, [0.5, 0.1], 2., [0.5, 0., -5.]);
        s.wet(BED, [-1.2, 0.2], 3., [-1., 0., 0.5]);
        s.wet(DOOR, [0.2, 0.3], 0.5, [0., 0.4, -2.]);
        let (water, before) = (s.film.water(), s.momentum());
        assert!((water - 5.5e-3).abs() < 1e-15);
        let mut weight = 0.;
        for _ in 0..240 {
            weight += s.film.water() * WATER_DENSITY * G / 60.;
            s.runs(1. / 60., 60.);
        }
        assert!((s.film.water() + s.fallen() + s.dried - water).abs() < 1e-15);
        let mud = s.film.cargo().map(|c| c[4]).sum::<f64>()
            + s.fell.iter().map(|(_, s)| s.cargo[4]).sum::<f64>();
        assert!((mud - 0.02 * water).abs() < 1e-17);
        // Drops have the colour of the water that they come from. Drying makes it darker.
        assert!(
            s.fell
                .iter()
                .all(|(_, s)| (s.cargo[4] / s.volume - 0.02).abs() < 1e-3)
        );
        let off = sub(sub(add(before, [0., -weight, 0.]), s.given), s.momentum());
        // The air has what has dried.
        assert!(
            norm(off) < 10. * s.dried * WATER_DENSITY + 1e-9,
            "{off:?} N s of {:?}",
            s.given
        );
        assert!(
            s.fallen() > 0.7 * water,
            "{} l of {} have left",
            1e3 * s.fallen(),
            1e3 * water
        );
    }

    /// Litres still on it after some times.
    #[test]
    fn water_leaves_as_fast_at_every_rate() {
        for (face, at, litres, against) in [
            (BELOW, [0.5, 0.1], 2., [0., 0., -5.]),
            (BED, [-1.2, 0.2], 3., [0.; 3]),
            (DOOR, [0.2, 0.3], 0.5, [0.; 3]),
        ] {
            let left = [15., 60., 240.].map(|hz| {
                let mut s = Stand::new();
                s.wet(face, at, litres, against);
                [0.2, 0.8, 3., 8.].map(|seconds| {
                    s.runs(seconds, hz);
                    1e3 * s.film.water()
                })
            });
            eprintln!("{face:?}: {left:?} l");
            for one in &left[..2] {
                for (a, b) in one.iter().zip(left[2]) {
                    assert!(
                        (a - b).abs() < 0.12 * b + 0.01 * litres,
                        "{face:?}: {left:?} l"
                    );
                }
            }
        }
    }

    #[test]
    fn a_real_impact_pays_for_the_wet_paint_only_once() {
        use oxel_coat::{Base, Coat, Stuff, Surface, shapes::Mesh};
        let mut truck = Stand::new();
        let hit = ROOF.at([0., 0.], 0.);
        truck.wet(ROOF, [0., 0.], 0.001, [0.; 3]);
        let mut panel = Mesh::block([0.6, 0.025, 0.6], 0.1);
        for p in &mut panel.corners {
            p[1] += hit[1] as f32 - 0.0125;
        }
        let surface = Surface::new(&panel.corners, &panel.triangles, 0.02);
        let mut coat = Coat::new(std::sync::Arc::new(surface), Base::PAINT);
        let before = truck.film.water();
        truck.film.coat(&mut coat);
        let kg = coat.kg();
        assert!(kg > 1e-6);
        for (i, s) in coat.surface().spots.iter().enumerate() {
            if coat.stock(i as u32).kg[Stuff::Water as usize] > 0. {
                assert!(s.out[1] > 0.9 && s.at[0].hypot(s.at[2]) < 0.05);
            }
        }
        assert!((kg / WATER_DENSITY + truck.film.water() - before).abs() < 1e-14);
        truck.film.coat(&mut coat);
        assert_eq!(coat.kg(), kg);
        assert_eq!(truck.film.cargo().map(mud).sum::<f64>(), before * 0.02);
    }

    #[test]
    fn two_splashes_leave_the_dry_paint_between_them() {
        let mut s = Stand::new();
        for at in [[-0.35, -0.4], [0.18, 0.45]] {
            s.wet(ROOF, at, 0.0001, [0.; 3]);
        }
        let area = s.film.patches.iter().map(Wet::area).sum::<f64>();
        assert!(
            area < 0.001,
            "{area} m² wetted by two tenths of a millilitre"
        );
        assert!((s.film.water() - 2e-7).abs() < 1e-14);
    }

    /// A narrow strip at the outside of the rear arch has a clear path
    /// down. The centre of the wetted patch is inside the sill.
    #[test]
    fn a_stream_cornered_behind_the_wheel_can_run_down_the_side() {
        for hz in [30., 60., 144.] {
            let mut s = Stand::new();
            // The rear sill ends at the wheel arch. Water reached its
            // edge as the pickup pitched in the ford, then the tyre
            // came up and closed that outlet.
            let mut patch = Wet::new(Face::numbered(0));
            patch.wet = [[-0.18, 0.057], [-1.82, -0.80]];
            patch.volume = 0.000393;
            patch.due[2] = 0.000378;
            s.film.patches.push(patch);
            s.runs(8., hz);
            let left = s.film.water();
            println!(
                "{hz} Hz covered side kept {:.2} ml out of 393 ml",
                left * 1e6
            );
            assert!(left < 0.00006);
            assert!((s.fallen() + s.dried + left - 0.000393).abs() < 1e-12);
        }
    }

    /// A wide stream on the tailgate can run farther down beside the
    /// bumper than above it. The water in the middle drains onto the step.
    #[test]
    fn the_tailgate_drains_onto_the_bumper() {
        for hz in [15., 30., 60., 144.] {
            let mut s = Stand::new();
            let mut patch = Wet::new(Face {
                panel: 28,
                axis: 2,
                up: false,
            });
            patch.wet = [[-0.982, -0.106], [-0.034, 0.56]];
            patch.volume = 308e-6;
            s.film.patches.push(patch);
            s.runs(12., hz);
            let thick = s.film.patches.iter().map(Wet::thick).fold(0., f64::max);
            assert!(thick < 4. * WETS_M, "{hz} Hz: {thick} m behind the bumper");
            assert!((s.fallen() + s.dried + s.film.water() - 308e-6).abs() < 1e-12);
        }
    }

    /// A stream that reaches the overlapping boxes of the chassis and
    /// the cab cannot stay between their inner faces.
    #[test]
    fn a_stream_at_the_overlap_finds_the_outer_panel() {
        for hz in [30., 60., 144.] {
            let mut s = Stand::new();
            let inside = Face {
                panel: 2,
                axis: 0,
                up: true,
            };
            s.wet(inside, [-0.10, 0.44], 0.01, [0.; 3]);
            s.runs(10., hz);
            let depth = s.film.patches.iter().map(Wet::thick).fold(0., f64::max);
            assert!(depth < 4. * WETS_M, "{hz} Hz: {depth} m on the hidden side");
            assert!((s.fallen() + s.dried + s.film.water() - 1e-5).abs() < 1e-12);
            let cargo = s.film.cargo().map(mud).sum::<f64>();
            assert!((s.film.left[1] + cargo - 2e-7).abs() < 1e-12);
        }
    }

    #[test]
    fn meeting_streams_have_one_wet_area_and_one_lip() {
        let mut s = Stand::new();
        for (k, (a, b)) in [(-0.5, 0.5), (-0.2, 0.5), (0., 0.4)]
            .into_iter()
            .enumerate()
        {
            let mut patch = Wet::new(BELOW);
            patch.wet = [[0.1, 0.6], [a, b]];
            patch.volume = 0.00005;
            patch.cargo[4] = 0.01 * patch.volume;
            patch.velocity = [k as f64, 0., 0.];
            patch.due[DRIPS] = 1e-6;
            s.film.patches.push(patch);
        }
        s.film.begin();
        assert_eq!(s.film.patches.len(), 1);
        let one = s.film.patches[0];
        assert_eq!(one.area(), 0.5);
        assert!((one.volume - 0.00015).abs() < 1e-12);
        assert!((one.cargo[4] - 1.5e-6).abs() < 1e-12);
        assert!((one.velocity[0] - 1.).abs() < 1e-12);
        assert!((one.due[DRIPS] - 3e-6).abs() < 1e-12);
    }

    #[test]
    fn a_lip_with_a_blocked_centre_uses_its_clear_end() {
        let mut s = Stand::new();
        let mut patch = Wet::new(Face {
            panel: 18,
            axis: 1,
            up: false,
        });
        patch.wet = [[-2.19, -1.82], [-1., -0.916]];
        patch.volume = 0.001;
        patch.due[DRIPS] = patch.volume;
        s.film.patches.push(patch);
        s.runs(0.2, 60.);
        assert!(s.fallen() > 0.00099);
        assert!(
            s.fell
                .iter()
                .all(|(_, drop)| holding(s.shell(1.).inside(drop.position)).next().is_none())
        );
    }

    #[test]
    fn water_soon_leaves_the_floor_at_a_few_low_points() {
        let mut samples = vec![];
        for hz in [30., 60., 144.] {
            let mut s = Stand::new();
            s.truck.orientation = turn([0., 0., 1.], 0.06);
            s.wet(BELOW, [0.5, 0.1], 0.4, [0.; 3]);
            s.runs(5., hz);
            let early = s.fallen();
            s.runs(65., hz);
            let mut outlets = std::collections::BTreeSet::new();
            let mut late = 0.;
            let mut last = 0.;
            for &(at, drop) in &s.fell {
                if at <= 5. {
                    continue;
                }
                late += drop.volume;
                last = at;
                let place = s.shell(1.).inside(drop.position);
                outlets.insert([0, 2].map(|i| (place[i] / 0.05).round() as i32));
            }
            println!(
                "{hz} Hz floor at 5s {:.2} ml shed, {:.3} ml later at {} outlets until {last:.2}s",
                early * 1e6,
                late * 1e6,
                outlets.len()
            );
            assert!((s.film.water() + s.fallen() + s.dried - 0.0004).abs() < 1e-12);
            assert!(early > 0.00036 && late < 0.00001);
            assert!((10. ..65.).contains(&last) && outlets.len() <= 4);
            samples.push(early);
        }
        assert!(samples.iter().all(|v| (v / samples[0] - 1.).abs() < 0.02));
    }

    #[test]
    fn drops_fall_from_the_floor_until_it_is_only_wet() {
        let mut s = Stand::new();
        s.wet(BELOW, [0.5, 0.1], 0.4, [0.; 3]);
        s.runs(60., 60.);
        let thin = s.film.water() / s.film.patches.iter().map(Wet::area).sum::<f64>();
        assert!((0.8..1.3).contains(&(thin / WETS_M)), "{thin} m thick");
        // The flow turns to single drops of varying size, bounded by surface tension.
        let fell = |from: f64, to: f64| {
            s.fell
                .iter()
                .filter(|(t, _)| (from..to).contains(t))
                .map(|(_, s)| s.volume)
                .sum::<f64>()
        };
        // Count several seconds of the tail, as a single drop can take
        // longer than a second to detach from the lip.
        let [early, later, late] = [fell(0., 1.), fell(5., 15.), fell(20., 30.)];
        assert!(
            early > 5. * later && later > late && fell(10., 20.) > 0.,
            "{early} {later} {late}"
        );
        assert!(s.fell.iter().all(
            |(_, s)| (0.002..=tread_diameter(0., 0.)).contains(&s.diameter)
                && s.volume >= ball(s.diameter)
        ));
        assert!(s.fell.iter().any(|(_, s)| s.diameter < 0.0035));
        assert!(s.fell.iter().any(|(_, s)| s.diameter > 0.0045));
        // Nothing moves any more, so a parked truck may sleep.
        s.given = [0.; 3];
        s.runs(1., 60.);
        assert_eq!(s.given, [0.; 3]);
    }

    #[test]
    fn what_shoots_along_the_floor_leaves_it_behind() {
        let mut s = Stand::new();
        s.truck.velocity = [0., 0., 7.];
        // Fifty litres in a second, behind the front wheels.
        for _ in 0..60 {
            s.wet(BELOW, [0.9, 0.3], 50. / 60., [0., 0., -8.]);
            s.runs(1. / 60., 60.);
        }
        assert!(
            s.film.water() < 0.025,
            "{} l are on it",
            1e3 * s.film.water()
        );
        let back = s
            .fell
            .iter()
            .filter(|(_, d)| d.velocity[2] < 4.)
            .map(|(_, d)| d.volume)
            .sum::<f64>();
        assert!(
            back > 0.7 * s.fallen(),
            "{back} m3 of {} fly back",
            s.fallen()
        );
        // A few parcels, of which none starts in the metal.
        assert!(s.fell.len() < 1500, "{} parcels", s.fell.len());
        for (_, d) in &s.fell {
            let p = sub(d.position, s.truck.position);
            let inside = |b: &[[f64; 3]; 2]| (0..3).all(|k| b[0][k] < p[k] && p[k] < b[1][k]);
            assert!(!HULL_BOXES.iter().any(inside), "a drop starts at {p:?}");
        }
    }

    #[test]
    fn the_bed_empties_through_its_gaps_and_a_door_over_its_sill() {
        let mut s = Stand::new();
        s.wet(BED, [-1.2, 0.2], 10., [0.; 3]);
        s.runs(6., 60.);
        assert!(
            s.film.water() < 0.1 * 0.01,
            "{} l lie in the bed",
            1e3 * s.film.water()
        );
        let out = |d: &Spray| d.position[2] + 2. < -2.278 || (d.position[0] - 3.).abs() > 0.645;
        assert!(s.fell.iter().all(|(_, d)| out(d)), "it falls into the bed");
        let mut s = Stand::new();
        s.wet(DOOR, [0.2, 0.3], 0.5, [0.; 3]);
        s.runs(6., 60.);
        assert!(
            s.film.water() < 0.5 * 0.5e-3,
            "{} l hang on the door",
            1e3 * s.film.water()
        );
        assert!(
            s.fell
                .iter()
                .all(|(_, d)| d.position[1] < 1. - 0.3 && d.position[0] > 3.9)
        );
    }

    /// The roof of the model is round, and the bed has gaps below its walls.
    #[test]
    fn nothing_but_wetness_stays_on_a_level_roof_or_bed_for_a_minute() {
        for (face, at) in [(ROOF, [-0.1, 0.]), (BED, [-1.2, 0.2])] {
            let mut s = Stand::new();
            s.wet(face, at, 6., [0.; 3]);
            s.runs(60., 60.);
            let on = s
                .film
                .patches
                .iter()
                .find(|p| p.face == face)
                .unwrap()
                .thick()
                / WETS_M;
            assert!(
                (0.5..1.5).contains(&on),
                "{on} times its wetness stands on {face:?}"
            );
        }
    }

    /// On a roof that lies level it runs where the wind drives it, and on a tilted one down
    /// the slope, whichever way the truck looks.
    #[test]
    fn wind_and_tilt_say_where_it_leaves() {
        let fell = |velocity: Vec3, tilt: Vec3| {
            let mut s = Stand::new();
            s.truck.velocity = velocity;
            s.truck.orientation = turn(unit_or(tilt, [0., 1., 0.]), norm(tilt));
            s.wet(ROOF, [-0.1, 0.], 1., [0.; 3]);
            s.runs(20., 60.);
            let sum = s.fell.iter().fold([0.; 3], |sum, (_, d)| {
                add(sum, scale(sub(d.position, s.truck.position), d.volume))
            });
            scale(sum, 1. / s.fallen())
        };
        let behind = fell([0., 0., 25.], [0.; 3]);
        assert!(
            behind[2] < -0.35 && behind[0].abs() < 0.2,
            "in the wind of 25 m/s it falls at {behind:?}"
        );
        let left = fell([0.; 3], [0., 0., -0.1]);
        assert!(
            left[0] > 0.4,
            "from a roof that leans to +X it falls at {left:?}"
        );
        let front = fell([0.; 3], [0.1, 0., 0.]);
        assert!(
            front[2] > 0.3,
            "from a roof that leans to +Z it falls at {front:?}"
        );
    }

    #[test]
    fn thick_and_slow_makes_large_drops_and_thin_and_fast_small_ones() {
        assert!((torn(1e-3, 1.) - 5.4e-3).abs() < 1e-4);
        assert!(torn(2e-4, 10.) < 2e-3 && torn(2e-4, 10.) > 1e-3);
        assert!(torn(2e-4, 10.) < torn(4e-4, 10.) && torn(2e-4, 10.) > torn(2e-4, 14.));
        assert!(largest(20.) < 2e-3);
        // A film of half a millimetre lets go in a blink, and one of a tenth in ten seconds.
        assert!((5. ..20.).contains(&hangs(5e-4, G)) && (0.05..0.2).contains(&hangs(1e-4, G)));
    }

    #[test]
    fn disjoint_hits_in_same_bin_wet_their_own_spots_not_the_gap() {
        let pitch = 0.02f32;
        let mesh = oxel_coat::shapes::Mesh::block([0.20, 0.02, 0.20], 0.04);
        let surface = std::sync::Arc::new(oxel_coat::Surface::new(
            &mesh.corners,
            &mesh.triangles,
            f64::from(pitch),
        ));
        let p = f64::from(pitch);
        let spot_at = |u_p: f32, v_p: f32| -> u32 {
            let (id, s) = surface
                .spots
                .iter()
                .enumerate()
                .filter(|(_, s)| s.area > 0. && s.out[1] > 0.9)
                .min_by(|(_, a), (_, b)| {
                    let da = (a.at[0] - u_p * pitch).hypot(a.at[2] - v_p * pitch);
                    let db = (b.at[0] - u_p * pitch).hypot(b.at[2] - v_p * pitch);
                    da.total_cmp(&db)
                })
                .expect("top spot");
            let err = (s.at[0] - u_p * pitch).hypot(s.at[2] - v_p * pitch);
            assert!(
                err < 0.25 * pitch,
                "expected real top spot near ({u_p}, {v_p}) pitches, nearest was ({:.2}, {:.2})",
                s.at[0] / pitch,
                s.at[2] / pitch,
            );
            id as u32
        };

        let mut coat = oxel_coat::Coat::new(surface.clone(), oxel_coat::Base::PAINT);
        let mut film = Film::default();
        let mut patch = Wet::new(Face {
            panel: 0,
            axis: 1,
            up: true,
        });
        patch.wet = [[-0.1, 0.1], [-0.1, 0.1]];
        patch.volume = 1e-4;
        film.patches.push(patch);
        for u in [0.5 * p, 3.5 * p] {
            film.hits.push(Impact {
                patch: 0,
                at: [u, 0.01, 0.5 * p],
                half: [0.8 * pitch, 0.8 * pitch],
                volume: 1e-5,
            });
        }
        film.coat(&mut coat);
        assert!(
            coat.water(spot_at(0.5, 0.5)) > 0.,
            "first axial drop must wet (0.5, 0.5)"
        );
        assert!(
            coat.water(spot_at(3.5, 0.5)) > 0.,
            "second axial drop must wet (3.5, 0.5)"
        );
        assert_eq!(
            coat.water(spot_at(1.5, 0.5)),
            0.,
            "axial gap spot (1.5, 0.5) must stay dry"
        );
        assert_eq!(
            coat.water(spot_at(2.5, 0.5)),
            0.,
            "axial gap spot (2.5, 0.5) must stay dry"
        );

        let mut diag_coat = oxel_coat::Coat::new(surface.clone(), oxel_coat::Base::PAINT);
        let mut diag_film = Film::default();
        diag_film.patches.push(patch);
        for q in [0.9 * p, 2.1 * p] {
            diag_film.hits.push(Impact {
                patch: 0,
                at: [q, 0.01, q],
                half: [0.8 * pitch, 0.8 * pitch],
                volume: 1e-5,
            });
        }
        diag_film.coat(&mut diag_coat);
        assert!(
            diag_coat.water(spot_at(0.5, 0.5)) > 0.,
            "diagonal drop at (0.9, 0.9) must wet real spot (0.5, 0.5)"
        );
        assert!(
            diag_coat.water(spot_at(2.5, 2.5)) > 0.,
            "diagonal drop at (2.1, 2.1) must wet real spot (2.5, 2.5)"
        );
        assert_eq!(
            diag_coat.water(spot_at(1.5, 1.5)),
            0.,
            "dry gap spot (1.5, 1.5) between diagonal drops must stay dry"
        );
    }
}
