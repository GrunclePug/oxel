//! The way of a ship that touches nothing, worked out before time gets there.
use crate::{Sky, ode::*};
use glam::DVec3;
use oxel_systems::Time;
use std::{f64::consts::TAU, sync::Arc};

/// Allowed error of a step, as a share of distance and speed. In a low orbit
/// it adds up to 0.2 m in ten years.
pub const EXACT: f64 = 1e-11;

/// Where something is and how fast, from the centre of a planet in axes that do
/// not turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Free {
    /// The planet from which it is counted.
    pub about: usize,
    pub p: DVec3,
    pub v: DVec3,
}

/// Why a course goes no further.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// It comes into the air, where its shape matters.
    Air,
    /// It comes close to the ground.
    Ground,
}

/// A piece of the way that is counted from one planet.
#[derive(Clone, Debug)]
struct Leg {
    about: usize,
    path: Vec<Segment<6>>,
}

/// A coast that is made ahead of time and kept. The line on the map is the
/// flight itself: a ship reads its place from it, so it goes the same way to the
/// last bit at 1x and at 1,000,000x.
#[derive(Clone)]
pub struct Course {
    sky: Arc<Sky>,
    pub start: Time,
    legs: Vec<Leg>,
    ode: Ode<6>,
    end: Option<End>,
    /// How many times its weight the planet that it is counted from pulls.
    pull: f64,
}

/// The ground is this close when a course ends, m.
const CLOSE: f64 = 500.;

/// The pull of all planets on a ship, the one that it is counted from `by` times as strong
/// as it is. The planets themselves go on as before, see [`Sky::pull`].
pub(crate) fn pulled(sky: &Sky, about: usize, p: DVec3, t: Time, rest: f64, by: f64) -> DVec3 {
    let planet = sky.planet(about);
    sky.pull(about, p, t, rest) + planet.pull_with(p, planet.pole()) * (by - 1.)
}

impl Course {
    pub fn new(sky: Arc<Sky>, start: Time, at: Free) -> Self {
        Self::under(sky, start, at, 1.)
    }
    /// The same where the planet that it is counted from pulls `pull` times as strongly as
    /// it does.
    pub fn under(sky: Arc<Sky>, start: Time, at: Free, pull: f64) -> Self {
        let mut y = [0.; 6];
        y[..3].copy_from_slice(&at.p.to_array());
        y[3..].copy_from_slice(&at.v.to_array());
        let about = sky.ruler(at.about, at.p, start, 0.);
        let mut course = Self {
            sky,
            start,
            legs: vec![],
            ode: Ode::new(0., y, 1.),
            end: None,
            pull,
        };
        course.count_from(at.about, about);
        course
    }
    /// Starts a leg that is counted from another planet. The path of that planet
    /// is subtracted, and no force changes.
    fn count_from(&mut self, old: usize, new: usize) {
        if old != new {
            let (p, v) = self.sky.between(old, new, self.start, self.ode.t);
            for (y, d) in self
                .ode
                .y
                .iter_mut()
                .zip(p.to_array().into_iter().chain(v.to_array()))
            {
                *y -= d;
            }
        }
        self.legs.push(Leg {
            about: new,
            path: vec![],
        });
    }
    /// How many times its weight the planet pulls on this way.
    pub fn pull(&self) -> f64 {
        self.pull
    }
    /// Seconds after its start at which the sky ends, and with it every way.
    fn last(&self) -> f64 {
        Time(Sky::end().0.saturating_sub(self.start.0).max(0)).seconds()
    }
    /// Lets go of the way before `t` seconds after its start. From then on nobody may ask
    /// for that. It drops half of what it holds or nothing, so to call it in each frame
    /// costs nothing, and a coast of any length holds little more than what lies ahead.
    pub fn forget(&mut self, t: f64) {
        let over = |l: &Leg| l.path.last().is_some_and(|s| s.end() < t);
        let legs = self.legs.partition_point(over).min(self.legs.len() - 1);
        self.legs.drain(..legs);
        let path = &mut self.legs[0].path;
        let passed = path.partition_point(|s| s.end() < t);
        if 2 * passed > path.len() {
            path.drain(..passed);
        }
    }
    /// How many steps of the way it holds.
    pub fn held(&self) -> usize {
        self.legs.iter().map(|l| l.path.len()).sum()
    }
    /// How far it is worked out, seconds after its start.
    pub fn known(&self) -> f64 {
        self.ode.t
    }
    /// Where it ends, if it does within what is known.
    pub fn end(&self) -> Option<(f64, End)> {
        self.end.map(|e| (self.ode.t, e))
    }
    /// Works out the way for `t` seconds after its start, or to its end. A step
    /// is never cut at `t`, so how far one asks at a time changes nothing. Nobody knows
    /// the way after the last moment of the sky.
    pub fn reach(&mut self, t: f64) {
        let t = t.min(self.last());
        while self.ode.t < t && self.end.is_none() {
            self.step();
        }
    }
    /// The same, but at most so many steps of it now.
    pub fn work(&mut self, t: f64, steps: usize) {
        let t = t.min(self.last());
        for _ in 0..steps {
            if self.ode.t >= t || self.end.is_some() {
                break;
            }
            self.step();
        }
    }
    fn step(&mut self) {
        let sky = self.sky.clone();
        let (about, start, by) = (
            self.legs.last().expect("a course has a leg").about,
            self.start,
            self.pull,
        );
        let rate = |t: f64, y: &[f64; 6]| {
            let a = pulled(&sky, about, DVec3::from_slice(y), start, t, by);
            [y[3], y[4], y[5], a.x, a.y, a.z]
        };
        let scale = |y: &[f64; 6]| {
            let [r, v] = [0, 3].map(|i| DVec3::from_slice(&y[i..]).length().max(1.) * EXACT);
            [r, r, r, v, v, v]
        };
        let end = self.last();
        let segment = self
            .ode
            .step(&rate, &scale, end, true)
            .expect("asked for it");
        if let Some((t, why)) = self.meets(about, &segment) {
            self.ode.t = t;
            self.ode.y = segment.at(t);
            self.end = Some(why);
        }
        self.legs
            .last_mut()
            .expect("a course has a leg")
            .path
            .push(segment);
        let ruler = self
            .sky
            .ruler(about, DVec3::from_slice(&self.ode.y), start, self.ode.t);
        if ruler != about && self.end.is_none() {
            self.count_from(about, ruler);
        }
    }
    /// The first moment within a step at which it gets too low.
    fn meets(&self, about: usize, s: &Segment<6>) -> Option<(f64, End)> {
        let planet = self.sky.planet(about);
        let shape = planet.shape();
        let highest = planet.relief.as_ref().map_or(0., |r| r.highest()) + CLOSE;
        let floor = planet.air.as_ref().map_or(highest, |a| a.top.max(highest));
        // Most steps lie on an orbit that never comes low, or far out on one
        // that does. Others pull too little to change that within a step.
        let clear = [s.t, s.end()].iter().all(|&t| {
            let y = s.at(t);
            let (p, v) = (DVec3::from_slice(&y), DVec3::from_slice(&y[3..]));
            lowest(planet.gm * self.pull, p, v) > shape.radius + floor + 20e3
                || p.length() - v.length() * 2. * s.h.abs() > shape.radius + floor
        });
        if clear {
            return None;
        }
        let low = |t: f64| -> Option<End> {
            let p = DVec3::from_slice(&s.at(t));
            if p.length() > shape.radius + floor {
                return None;
            }
            let fixed = planet.turn(self.start, t).inverse() * p;
            let (up, height) = shape.normal(fixed);
            if planet.air.as_ref().is_some_and(|a| height < a.top) {
                return Some(End::Air);
            }
            let ground = if height < highest {
                planet.land(up, height, 30.)
            } else {
                f64::NEG_INFINITY
            };
            (height < ground + CLOSE).then_some(End::Ground)
        };
        let parts = (s.h / 5.).ceil().clamp(8., 256.);
        let mut before = s.t;
        for i in 0..=parts as usize {
            let t = s.t + s.h * i as f64 / parts;
            if low(t).is_none() {
                before = t;
                continue;
            }
            let mut after = t;
            for _ in 0..40 {
                let mid = 0.5 * (before + after);
                if low(mid).is_some() {
                    after = mid
                } else {
                    before = mid
                }
            }
            return low(after).map(|why| (after, why));
        }
        None
    }
    /// The state `t` seconds after its start.
    ///
    /// # Panics
    /// Where the course is not worked out yet, or was let go of by [`Self::forget`].
    pub fn at(&self, t: f64) -> Free {
        assert!(t <= self.ode.t, "ask `reach` first");
        let first = self.legs[0].path.first().map_or(self.ode.t, |s| s.t);
        assert!(t.max(0.) >= first, "that part of the way is forgotten");
        let ends = |l: &Leg| l.path.last().is_none_or(|s| s.end() < t);
        let leg = &self.legs[self.legs.partition_point(ends).min(self.legs.len() - 1)];
        let y = if leg.path.is_empty() {
            self.ode.y
        } else {
            read(&leg.path, t)
        };
        Free {
            about: leg.about,
            p: DVec3::from_slice(&y),
            v: DVec3::from_slice(&y[3..]),
        }
    }
    /// Points for a line on a map, all counted from `about`, which stands where
    /// it does at the time of each point. One for each step, and more where a
    /// step is long.
    pub fn line(&self, about: usize) -> impl Iterator<Item = (f64, DVec3)> + '_ {
        self.legs.iter().flat_map(move |leg| {
            leg.path.iter().flat_map(move |s| {
                let end = s.end().min(self.ode.t);
                (0..4).map(move |i| {
                    let t = s.t + (end - s.t) * f64::from(i) / 4.;
                    let p = DVec3::from_slice(&s.at(t));
                    (
                        t,
                        if leg.about == about {
                            p
                        } else {
                            p - self.sky.between(leg.about, about, self.start, t).0
                        },
                    )
                })
            })
        })
    }
}

/// Distance from the centre at the lowest point of an orbit.
fn lowest(gm: f64, p: DVec3, v: DVec3) -> f64 {
    let spin = p.cross(v).length_squared();
    let bend = 2. / p.length() - v.length_squared() / gm;
    spin / gm / (1. + (1. - spin * bend / gm).max(0.).sqrt())
}

/// The ellipse that a ship would follow if its planet were a point and alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    /// Half its long axis, m. Negative when it never comes back.
    pub axis: f64,
    pub round: f64,
    /// Lowest and highest distance from the centre, m.
    pub low: f64,
    pub high: f64,
    /// Seconds for one turn, and until the lowest and the highest point.
    pub period: f64,
    pub to_low: f64,
    pub to_high: f64,
    /// Angle to the equator, rad.
    pub tilt: f64,
}

impl Orbit {
    pub fn of(sky: &Sky, at: Free) -> Self {
        Self::under(sky, at, 1.)
    }
    /// The same around a planet that pulls `pull` times as strongly as it does.
    pub fn under(sky: &Sky, at: Free, pull: f64) -> Self {
        let planet = sky.planet(at.about);
        let (r, v2, gm) = (at.p.length(), at.v.length_squared(), planet.gm * pull);
        let spin = at.p.cross(at.v);
        let bend = 2. / r - v2 / gm;
        let axis = 1. / bend;
        // Straight up or down it lies in no plane.
        let tilt = if spin.length_squared() < 1e-18 {
            0.
        } else {
            spin.angle_between(planet.pole())
        };
        let out = at.p.dot(at.v);
        // Just fast enough to leave, it follows a parabola, whose time from the
        // lowest point is Barker's equation.
        if !axis.is_finite() || bend.abs() < 1e-14 {
            let turns = spin.length_squared();
            return Self {
                axis: f64::NEG_INFINITY,
                round: 1.,
                low: turns / (2. * gm),
                high: f64::INFINITY,
                period: f64::INFINITY,
                to_low: -(turns * out + out.powi(3) / 3.) / (2. * gm * gm),
                to_high: f64::INFINITY,
                tilt,
            };
        }
        let round = (1. - spin.length_squared() / (gm * axis)).max(0.).sqrt();
        let rate = (gm / axis.abs().powi(3)).sqrt();
        if axis > 0. {
            // Kepler's equation from the angle on the circle around the ellipse.
            let e = (out / (gm * axis).sqrt()).atan2(1. - r / axis);
            let since = (e - round * e.sin()) / rate;
            let period = TAU / rate;
            Self {
                axis,
                round,
                low: axis * (1. - round),
                high: axis * (1. + round),
                period,
                to_low: (-since).rem_euclid(period),
                to_high: (0.5 * period - since).rem_euclid(period),
                tilt,
            }
        } else {
            let e = (out / (gm * -axis).sqrt() / round).asinh();
            let since = (round * e.sinh() - e) / rate;
            Self {
                axis,
                round,
                low: axis * (1. - round),
                high: f64::INFINITY,
                period: f64::INFINITY,
                to_low: -since,
                to_high: f64::INFINITY,
                tilt,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_orbit_has_a_number_that_is_none() {
        let sky = Sky::solar();
        let about = sky.find("Earth").expect("the sky has an Earth");
        let gm = sky.planet(about).gm;
        let r = 7e6;
        let leaves = (2. * gm / r).sqrt();
        let ways = [DVec3::X, DVec3::Y, DVec3::NEG_X, DVec3::new(-0.6, 0.8, 0.)];
        for share in [0., 0.5, 0.5_f64.sqrt(), 1. - 1e-15, 1., 1. + 1e-15, 1.3] {
            for way in ways {
                let o = Orbit::of(
                    &sky,
                    Free {
                        about,
                        p: DVec3::X * r,
                        v: way * leaves * share,
                    },
                );
                let all = [
                    o.axis, o.round, o.low, o.high, o.period, o.to_low, o.to_high, o.tilt,
                ];
                assert!(!all.iter().any(|x| x.is_nan()), "{share} {way}: {o:?}");
                assert!(o.low.is_finite() && o.to_low.is_finite(), "{o:?}");
            }
        }
    }
    fn low(sky: &Sky) -> Free {
        let about = sky.find("Earth").expect("the sky has an Earth");
        Free {
            about,
            p: DVec3::X * 7e6,
            v: DVec3::Y * (sky.planet(about).gm / 7e6).sqrt(),
        }
    }
    /// It kept every step that it had ever made, and a coast of years filled the memory.
    #[test]
    fn a_course_forgets_what_lies_behind() {
        let sky = Arc::new(Sky::solar());
        let at = low(&sky);
        let [mut all, mut kept] = [0; 2].map(|_| Course::new(sky.clone(), Time(0), at));
        let mut most = 0;
        for i in 0..2000 {
            let t = f64::from(i) * 600.;
            for c in [&mut all, &mut kept] {
                c.reach(t + 6000.);
            }
            kept.forget(t);
            most = most.max(kept.held());
            // The way is the same to the last bit.
            assert_eq!(all.at(t), kept.at(t));
        }
        assert!(all.held() > 20 * most, "{most} of {}", all.held());
    }
    /// Also where it has gone from one planet to another.
    #[test]
    fn a_course_forgets_the_planet_it_came_from() {
        let sky = Arc::new(Sky::solar());
        let mut at = low(&sky);
        at.v *= 1.5;
        let mut c = Course::new(sky, Time(0), at);
        c.reach(20. * 86400.);
        assert!(c.legs.len() > 1, "it did not get away");
        let (end, held) = (c.known(), c.held());
        let there = c.at(end);
        c.forget(end);
        assert!(c.legs.len() == 1 && c.held() < held && c.at(end) == there);
    }
    /// After the last moment of the sky it looked for the rest of its way for ever.
    #[test]
    fn a_course_ends_with_the_sky() {
        // Paths of planets for 359 years take seconds, so this one has a lone star.
        let star = Sky::solar().planet(0).clone();
        let start = crate::Start {
            parent: None,
            position: DVec3::ZERO,
            velocity: DVec3::ZERO,
        };
        let sky = Arc::new(Sky::new(vec![(star, start)]));
        let r = 1.5e11;
        let at = Free {
            about: 0,
            p: DVec3::X * r,
            v: DVec3::Y * (sky.planet(0).gm / r).sqrt(),
        };
        let mut c = Course::new(sky.clone(), Time(Sky::end().0 - 100 * Time::SECOND), at);
        c.reach(1e9);
        c.work(1e9, 10);
        assert!((c.known() - 100.).abs() < 1e-6 && c.end().is_none());
        // From a clock that is past it already, too.
        for late in [Sky::end(), Time(i64::MAX)] {
            let mut c = Course::new(sky.clone(), late, at);
            c.reach(10.);
            assert_eq!(c.known(), 0.);
        }
        let last = sky.path(0, Sky::end(), 0.);
        assert_eq!(sky.path(0, Time(i64::MAX), 1e6), last);
    }
    /// With a sixth of the pull a round orbit needs less speed by the root of that.
    #[test]
    fn a_course_follows_the_pull_that_it_is_given() {
        let sky = Arc::new(Sky::solar());
        let pull = 0.17_f64;
        let mut at = low(&sky);
        at.v *= pull.sqrt();
        let o = Orbit::under(&sky, at, pull);
        assert!(o.round < 1e-6 && Orbit::of(&sky, at).round > 0.8);
        let mut c = Course::under(sky, Time(0), at, pull);
        c.reach(o.period);
        for i in 0..100 {
            let r = c.at(o.period * f64::from(i) / 100.).p.length();
            assert!((r / 7e6 - 1.).abs() < 5e-3, "{r} m");
        }
        assert!(c.end().is_none());
    }
    /// A little slower or faster than a parabola, the way to the lowest point is the same.
    #[test]
    fn a_parabola_lies_between_an_ellipse_and_a_hyperbola() {
        let sky = Sky::solar();
        let about = sky.find("Earth").expect("the sky has an Earth");
        let r = 7e6;
        let leaves = (2. * sky.planet(about).gm / r).sqrt();
        let [slow, same, fast] = [1. - 1e-5, 1., 1. + 1e-5].map(|share| {
            let v = DVec3::new(-0.6, 0.8, 0.) * leaves * share;
            let o = Orbit::of(
                &sky,
                Free {
                    about,
                    p: DVec3::X * r,
                    v,
                },
            );
            [o.low, o.to_low]
        });
        for k in 0..2 {
            let mean = 0.5 * (slow[k] + fast[k]);
            assert!(
                (same[k] / mean - 1.).abs() < 1e-3,
                "{slow:?} {same:?} {fast:?}"
            );
        }
    }
}
