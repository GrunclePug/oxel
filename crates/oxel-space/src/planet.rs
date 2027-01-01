//! A star, planet or moon: its shape, its pull, how it turns, what it is made of.
use crate::{
    AirColumn, Chart, Globe, Relief, Shape,
    sky::{DAY, SECOND},
};
use glam::{DQuat, DVec3};
use oxel_systems::{Location, Time};
use std::{f64::consts::TAU, sync::Arc};

/// How a planet turns, in the axes of the sky: ICRF for the solar system.
#[derive(Clone, Copy, Debug)]
pub struct Turning {
    /// Planet-fixed to sky axes at the start of time.
    start: DQuat,
    /// Whole turns in a unit of [`Time`].
    rate: f64,
}

impl Turning {
    /// Right ascension and declination of the north pole and the angle of the
    /// prime meridian at the start in degrees, then degrees a day. The numbers
    /// of the IAU have this form.
    pub fn new(ascension: f64, declination: f64, prime: f64, a_day: f64) -> Self {
        let z = |a: f64| DQuat::from_rotation_z(a.to_radians());
        let tilt = DQuat::from_rotation_x((90. - declination).to_radians());
        Self {
            start: (z(ascension + 90.) * tilt * z(prime)).normalize(),
            rate: a_day / 360. / DAY as f64,
        }
    }
    /// Turn rate in rad/s about the north pole.
    pub fn spin(&self) -> f64 {
        self.rate * SECOND as f64 * TAU
    }
    /// The turn after `t` and `rest` seconds. Counts whole turns without
    /// rounding, so it is as exact after a century as on the first day.
    fn at(&self, t: Time, rest: f64) -> DQuat {
        let steps = t.0 as f64;
        let turns = steps * self.rate;
        let lost = steps.mul_add(self.rate, -turns);
        self.start
            * DQuat::from_rotation_z(
                (turns.fract() + lost + rest * SECOND as f64 * self.rate) * TAU,
            )
    }
}

/// Waves of the land that every planet knows by heart, m. `oxel_space::terrain` lays
/// out its plates in cells of 9.8 km.
const BROAD: f64 = 10e3;

#[derive(Clone)]
pub struct Planet {
    pub name: &'static str,
    pub globe: Globe,
    /// Gravity times mass, m3/s2.
    pub gm: f64,
    /// How much its bulge pulls.
    pub j2: f64,
    pub turning: Turning,
    pub air: Option<Arc<AirColumn>>,
    /// Ground without which nobody lands: the Sun and the gas giants have none.
    pub relief: Option<Arc<dyn Relief>>,
}

impl std::fmt::Debug for Planet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}

impl Planet {
    /// The attraction of a planet whose seas are level: the bulge of its pull
    /// follows from its shape and its day. For an invented one.
    pub fn level_j2(shape: Shape, gm: f64, spin: f64) -> f64 {
        let f = shape.flat;
        let m = spin * spin * shape.radius.powi(3) * (1. - f) / gm;
        2. / 3. * f - m / 3. - f * f / 3. + 2. / 21. * f * m
    }
    /// Height of the land or the sea below somebody at this `height`, as the beam
    /// of a radar sees it: waves shorter than a tenth of the way down are left
    /// out, and those shorter than `finest`. A planet from a seed works out its
    /// hills where somebody comes close. From an orbit nobody may ask for them.
    pub fn land(&self, up: DVec3, height: f64, finest: f64) -> f64 {
        let Some(relief) = &self.relief else {
            return 0.;
        };
        let first = relief.height(up, BROAD);
        // Whoever flies high enough may ask for even broader ones.
        let waves = ((height - first) / 10.).min(BROAD).max(finest);
        relief
            .height(up, waves)
            .max(relief.sea().unwrap_or(f64::NEG_INFINITY))
    }
    pub fn shape(&self) -> Shape {
        self.globe.shape
    }
    /// Attraction at a point from the centre, in axes where the north pole is `pole`.
    pub fn pull_with(&self, p: DVec3, pole: DVec3) -> DVec3 {
        let r2 = p.length_squared();
        let k = 1.5 * self.j2 * self.globe.shape.radius * self.globe.shape.radius / r2;
        let z = p.dot(pole);
        let s = 1. - 5. * z * z / r2;
        -self.gm / (r2 * r2.sqrt()) * (p * (1. + k * s) + pole * (2. * k * z))
    }
    /// The same in planet-fixed axes.
    pub fn pull(&self, p: DVec3) -> DVec3 {
        self.pull_with(p, DVec3::Z)
    }
    /// What a scale on the ground feels, planet-fixed axes.
    pub fn weight(&self, p: DVec3) -> DVec3 {
        let w = self.turning.spin();
        self.pull(p) + w * w * DVec3::new(p.x, p.y, 0.)
    }
    /// Turn of the planet in rad/s, planet-fixed axes.
    pub fn spin(&self) -> DVec3 {
        DVec3::Z * self.turning.spin()
    }
    /// Turns planet-fixed axes into those of the sky.
    pub fn turn(&self, t: Time, rest: f64) -> DQuat {
        self.turning.at(t, rest)
    }
    /// North pole in the axes of the sky.
    pub fn pole(&self) -> DVec3 {
        self.turning.start * DVec3::Z
    }
    /// From the turning ground to axes that stand still, both from the centre.
    /// The speed gains that of the ground.
    pub fn to_free(&self, turn: DQuat, p: DVec3, v: DVec3) -> (DVec3, DVec3) {
        (turn * p, turn * (v + self.spin().cross(p)))
    }
    pub fn to_ground(&self, turn: DQuat, p: DVec3, v: DVec3) -> (DVec3, DVec3) {
        let back = turn.inverse();
        let p = back * p;
        (p, back * v - self.spin().cross(p))
    }
}

/// Axes that stand still on the ground around an anchor: x, up and z of the
/// lattice there. Whatever touches the ground or may soon touch it lives here,
/// and knows its distance to the anchor and not to the planet.
#[derive(Clone, Copy, Debug)]
pub struct Stand {
    pub chart: Chart,
    pub anchor: Location,
    /// The anchor and the axes there, planet-fixed.
    pub origin: DVec3,
    pub axes: DQuat,
}

impl Stand {
    pub fn new(chart: Chart, anchor: Location) -> Self {
        Self {
            chart,
            anchor,
            origin: chart.point(anchor),
            axes: chart.axes(anchor),
        }
    }
    /// Straight below a planet-fixed point at sea level, on a given chart.
    pub fn below(chart: Chart, point: DVec3) -> Self {
        let mut anchor = chart.place(point);
        anchor.local[1] = 0.;
        Self::new(chart, anchor)
    }
    pub fn out(&self, p: DVec3) -> DVec3 {
        self.origin + self.axes * p
    }
    pub fn inside(&self, point: DVec3) -> DVec3 {
        self.axes.inverse() * (point - self.origin)
    }
    /// The place of a point given from the anchor. Height follows the curve of
    /// the globe: 8 cm at 1 km on the Earth.
    pub fn place(&self, p: DVec3) -> Location {
        self.chart.place(self.out(p))
    }
    /// Position, speed, attitude and spin of something here, as another stand
    /// on the same planet sees them.
    pub fn hand_over(
        &self,
        to: &Self,
        p: DVec3,
        v: DVec3,
        q: DQuat,
        w: DVec3,
    ) -> (DVec3, DVec3, DQuat, DVec3) {
        let turn = (to.axes.inverse() * self.axes).normalize();
        (
            to.inside(self.out(p)),
            turn * v,
            (turn * q).normalize(),
            turn * w,
        )
    }
}
