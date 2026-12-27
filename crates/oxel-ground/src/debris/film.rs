//! Water that has met the body of the truck. It is no parcel any more but a film: on each
//! side of a panel one wet patch, which has a thickness and a speed. What lands there feeds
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

/// Water as thin as this in m wets what it lies on and does not run or drip. What rain
/// leaves on smooth roofs is of this order, here one number for all sides of all panels.
pub const WETS_M: f64 = 1e-4;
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

/// Every side that water has reached.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Film {
    pub patches: Vec<Wet>,
    /// How fast the body went and turned at the end of the last tick.
    rode: Option<[Vec3; 2]>,
    /// All water that ever came, left as drops and dried, and the mud in it, m³.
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
    /// A number from 0 to 1.
    fn draw(&mut self) -> f64 {
        self.dice = self.dice.wrapping_mul(0x9e37_79b9).rotate_left(11) ^ 0x51f1_5e51;
        f64::from(self.dice >> 8) / 16_777_216.
    }

    /// The part of the side that this water wets when it arrives. It spreads at once until
    /// it is no thicker than a puddle.
    fn under(&self, p: &Pour) -> [[f64; 2]; 2] {
        let along = self.face.along();
        let ends = along.map(|k| [false, true].map(|up| self.face.end(k, up)));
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
        // What stands on the side ends it.
        let middle = wet.map(|[a, b]| 0.5 * (a + b));
        [0, 1].map(|m| {
            let [low, high] = [false, true].map(|up| self.face.beyond(m, up, middle).0);
            let [low, high] = [wet[m][0].max(low), wet[m][1].min(high)];
            // Something may have come to lie where another panel covers this one.
            if high - low < 1e-3 {
                [middle[m] - 5e-4, middle[m] + 5e-4]
            } else {
                [low, high]
            }
        })
    }
    fn take(&mut self, p: &Pour) {
        let more = self.under(p);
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
            let beyond = |share| self.face.beyond(k / 2, k % 2 == 1, self.on_edge(k, share));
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
        let pull = if self.face.axis() == 1 && self.face.up && open {
            DOME * press.max(0.)
        } else {
            0.
        };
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
        self.look_around();
        let face = self.face;
        let along = face.along().map(|k| shell.axis(k));
        let n = scale(shell.axis(face.axis()), face.sign());
        let middle = shell.turned(self.middle());
        let under = add(goes, cross(turns, middle));
        let (loose, size) = (self.loose(), self.size());
        let thick = self.thick().max(1e-7);
        let runs = (1. - WETS_M / thick).max(0.);

        // Air drags it along the side. The drag of the truck has the wind on wet sides as
        // well as on dry ones, so the momentum comes from there.
        let wind = sub(air.at(shell.origin, add(shell.centre(), middle)), under);
        let wind = sub(wind, scale(n, dot(wind, n)));
        let drags = 0.5 * AIR * SKIN_FRICTION * norm(wind) / (WATER_DENSITY * thick);
        let pulled = add(self.velocity, [0., -G * dt, 0.]);
        let slips = sub(add(pulled, scale(wind, drags * dt)), under);
        // How hard it lies on the panel, or hangs from it, m/s².
        let press = -dot(slips, n) / dt;
        let mut speed = along.map(|e| dot(slips, e));
        let slopes = along.map(|e| dot(add([0., -G, 0.], scale(wind, drags)), e));
        let still = 1. + dt * 3. * VISCOSITY / (thick * thick);
        let rubs = 2. * dt * FRICTION / thick * speed[0].hypot(speed[1]);
        let keeps = 2. / (still + (still * still + rubs).sqrt());
        speed = speed.map(|v| v * keeps);
        let spreads =
            (press.max(0.) * (thick - PUDDLE_M).max(0.)).sqrt() + self.sheds(thick, press);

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
            ways[found] = (hangs(thick, -press) * dt, DRIPS * PARTS, Next::Open);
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
    fn dries(&mut self, dt: f64) -> f64 {
        let gone = (DRIES * dt * self.area())
            .min(self.loose() - 2. * mud(&self.cargo))
            .max(0.);
        self.volume -= gone;
        gone
    }

    /// Let go of the drops that have gathered at the lips.
    fn lets_go(
        &mut self,
        shell: &Shell,
        sweep: &Sweep,
        air: &Air,
        dt: f64,
        throw: &mut impl FnMut(Spray),
    ) {
        let face = self.face;
        let middle = shell.turned(self.middle());
        let blows = norm(sub(
            self.velocity,
            air.at(shell.origin, add(shell.centre(), middle)),
        ));
        let runs = sub(self.velocity, shell.carries(middle));
        let across = face.along().map(|k| shell.axis(k));
        for lip in 0..self.due.len() {
            self.since[lip] += dt;
            let edge = lip < DRIPS;
            let d = if edge {
                torn(self.thick(), blows)
            } else {
                largest(blows)
            };
            if self.since[lip] < EVERY_S || self.due[lip] < ball(d) {
                continue;
            }
            // The places from which it can fall: a net along the edge or over the side.
            let mut size = self.size();
            if edge {
                size[lip / 2] = 0.;
            }
            let net = size.map(|s| (s / PIECE_M).ceil().max(1.));
            let places = (net[0] * net[1]) as usize;
            let drops = self.due[lip] / ball(d);
            let want = ((drops / DROPS).ceil() as usize).min(places).min(PIECES);
            // A few drops fall from anywhere, many from everywhere.
            let few = drops < 3. * want as f64;
            // What has left an edge since the last time lies between there and here.
            let over = if edge && !few {
                self.since[lip].min(dt.max(EVERY_S))
            } else {
                0.
            };
            let trail = scale(runs, over);
            let first = (self.draw() * places as f64) as usize;
            let mut spots = Vec::with_capacity(want);
            for k in 0..want {
                let place = (first + k * places / want) % places;
                let cell = [place % net[0] as usize, place / net[0] as usize];
                let mut at = [0, 1].map(|j| {
                    let inside = if few { self.draw() } else { 0.5 };
                    self.wet[j][0] + (cell[j] as f64 + inside) * size[j] / net[j]
                });
                if edge {
                    let (m, up) = (lip / 2, lip % 2 == 1);
                    at[m] = self.wet[m][lip % 2];
                    // Nothing leaves where another side goes on or the wall is thick.
                    let out = match face.beyond(m, up, at).1 {
                        Next::Open => Some(at[m]),
                        Next::Level(_) | Next::Covered => None,
                        Next::Corner(wall) => wall.through(),
                    };
                    let Some(out) = out else { continue };
                    at[m] = out + sign(up) * (0.5 * d + SKIN);
                }
                let lip = add(shell.centre(), shell.turned(face.at(at, 0.5 * d + SKIN)));
                let place = add(lip, scale(trail, 0.5));
                if holding(shell.inside(place)).next().is_none()
                    && !sweep.presses(shell, shell.origin, place)
                {
                    spots.push(place);
                }
            }
            if spots.is_empty() {
                continue;
            }
            self.since[lip] = 0.;
            let each = std::mem::take(&mut self.due[lip]) / spots.len() as f64;
            let [wide, long] =
                [0, 1].map(|j| scale(across[j], if few { 0. } else { size[j] / net[j] }));
            for position in spots {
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
                    // What tears flies apart, by assumption.
                    scatter_mps: 0.1 * norm(runs),
                    ..Spray::default()
                });
            }
        }
    }
}

impl Film {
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
        self.pour(&Pour {
            face,
            over,
            volume: s.volume,
            cargo: s.cargo,
            velocity: s.velocity,
        });
    }
    fn pour(&mut self, p: &Pour) {
        if let Some(patch) = self.patches.iter_mut().find(|q| q.face == p.face) {
            return patch.take(p);
        }
        let mut patch = Wet::new(p.face);
        patch.take(p);
        self.patches.push(patch);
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
            let mut sides: Vec<_> = self
                .patches
                .iter_mut()
                .map(|p| (p, ([0.; 3], [0.; 3], false), Vec::new()))
                .collect();
            crate::workers::each(&mut sides, 2, |_, (patch, out, pours)| {
                let arm = shell.turned(patch.middle());
                let (push, moved) = patch.flow(shell, rides, air, dt / steps, pours);
                *out = (push, cross(arm, push), moved);
            });
            for (_, (push, turn, moved), over) in sides {
                linear = add(linear, push);
                couple = add(couple, turn);
                moves |= moved;
                pours.extend(over);
            }
            for p in pours.drain(..) {
                self.pour(&p);
            }
        }
        let left = &mut self.left;
        let mut sides: Vec<_> = self
            .patches
            .iter_mut()
            .map(|p| (p, 0., Vec::new()))
            .collect();
        crate::workers::each(&mut sides, 2, |_, (patch, gone, drops)| {
            *gone = patch.dries(dt);
            patch.lets_go(shell, sweep, air, dt, &mut |s| drops.push(s));
        });
        for (_, gone, drops) in sides {
            dried += gone;
            for s in drops {
                *left = [left[0] + s.volume, left[1] + mud(&s.cargo)];
                throw(s);
            }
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
    fn drops_fall_from_the_floor_until_it_is_only_wet() {
        let mut s = Stand::new();
        s.wet(BELOW, [0.5, 0.1], 0.4, [0.; 3]);
        s.runs(60., 60.);
        let thin = s.film.water() / s.film.patches.iter().map(Wet::area).sum::<f64>();
        assert!((0.8..1.3).contains(&(thin / WETS_M)), "{thin} m thick");
        // First many, then fewer and fewer, each as large as a drop that hangs can be.
        let fell = |from: f64, to: f64| {
            s.fell
                .iter()
                .filter(|(t, _)| (from..to).contains(t))
                .map(|(_, s)| s.volume)
                .sum::<f64>()
        };
        let [early, later, late] = [fell(0., 1.), fell(5., 6.), fell(20., 21.)];
        assert!(
            early > 5. * later && later > late && fell(10., 20.) > 0.,
            "{early} {later} {late}"
        );
        assert!(
            s.fell
                .iter()
                .all(|(_, s)| s.diameter == tread_diameter(0., 0.) && s.volume >= ball(s.diameter))
        );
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
        assert!((5. ..20.).contains(&hangs(5e-4, G)) && (0.05..0.2).contains(&hangs(WETS_M, G)));
    }
}
