//! The diary of a sky: what fell, shone and blew over a place, so that ground
//! that nobody looked at can make up for it later in a few steps. The older a
//! page is, the more time it covers, up to half an hour.
use crate::light::Light;
use crate::place::{MOIST, Site, flakes};
use crate::plot::Gas;
use std::collections::VecDeque;

/// A page covers at most this share of its age.
const COARSE: f64 = 1. / 16.;
const LONGEST: f64 = 1800.;
/// Pages older than this are thrown away, s.
const FORGETS: f64 = 400. * 86_400.;

/// Means over some time of weather.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Page {
    /// Time of the planet, s.
    pub from: f64,
    pub to: f64,
    /// Sunbeam in W/m2 times its direction towards the sun, in the axes of the
    /// map. So a slope gets the product with its normal, while the sun moves.
    pub beam: [f64; 3],
    /// Sunlight out of the rest of the sky, and infrared, W/m2.
    pub sky: f64,
    pub glow: f64,
    /// Air 1.5 m above open ground: K, kg/kg, m/s and Pa.
    pub t: f64,
    pub q: f64,
    pub speed: f64,
    pub pressure: f64,
    /// kg/(m2 s) and K.
    pub rain: f64,
    pub snow: f64,
    pub t_fall: f64,
}
impl Page {
    pub fn seconds(&self) -> f64 {
        self.to - self.from
    }
    pub(crate) fn light(mut self, site: &Site, light: &Light) -> Self {
        let up = if light.sun[1] > 0. { light.beam } else { 0. };
        self.beam = site.axes(light.sun).map(|k| k * up);
        (self.sky, self.glow) = (light.sky, light.glow);
        self
    }
    /// The same weather so many metres further up a mountain.
    pub fn up(&self, air: &Gas, height: f64) -> Self {
        if height == 0. {
            return *self;
        }
        let (falls, colder) = (self.rain + self.snow, air.lapse * height);
        let t_fall = self.t_fall - colder;
        let snow = falls * flakes(t_fall);
        let thinner = (-air.gravity * height / (air.gas * self.t)).exp();
        Self {
            t: self.t - colder,
            t_fall,
            q: self.q * (-height / MOIST).exp(),
            pressure: self.pressure * thinner,
            rain: falls - snow,
            snow,
            ..*self
        }
    }
    /// Both, as one page. The second one follows the first.
    fn join(&self, next: &Self) -> Self {
        let (a, b) = (self.seconds(), next.seconds());
        let share = b / (a + b).max(1e-9);
        let mix = |a: f64, b: f64| a + (b - a) * share;
        // What falls is as warm as most of it.
        let (fell, falls) = (a * (self.rain + self.snow), b * (next.rain + next.snow));
        let t_fall = if fell + falls > 0. {
            (fell * self.t_fall + falls * next.t_fall) / (fell + falls)
        } else {
            next.t_fall
        };
        Self {
            from: self.from,
            to: next.to,
            beam: std::array::from_fn(|k| mix(self.beam[k], next.beam[k])),
            sky: mix(self.sky, next.sky),
            glow: mix(self.glow, next.glow),
            t: mix(self.t, next.t),
            q: mix(self.q, next.q),
            speed: mix(self.speed, next.speed),
            pressure: mix(self.pressure, next.pressure),
            rain: mix(self.rain, next.rain),
            snow: mix(self.snow, next.snow),
            t_fall,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Past(VecDeque<Page>);

impl Past {
    pub fn write(&mut self, page: Page) {
        let now = page.to;
        self.0.push_back(page);
        // Two neighbours become one where both together are old enough.
        let mut i = self.0.len() - 1;
        while i > 0 {
            let both = self.0[i].to - self.0[i - 1].from;
            let age = now - self.0[i].to;
            if both <= (age * COARSE).min(LONGEST) {
                self.0[i - 1] = self.0[i - 1].join(&self.0[i]);
                self.0.remove(i);
            }
            i -= 1;
            if age * COARSE > 2. * LONGEST {
                break;
            }
        }
        while self.0.front().is_some_and(|p| p.to < now - FORGETS) {
            self.0.pop_front();
        }
    }
    /// The time that it covers.
    pub fn from(&self) -> f64 {
        self.0.front().map_or(0., |p| p.from)
    }
    pub fn until(&self) -> f64 {
        self.0.back().map_or(0., |p| p.to)
    }
    /// The pages from one time to another. The first and the last are cut there.
    pub fn read(&self, from: f64, to: f64) -> impl Iterator<Item = Page> + '_ {
        let first = self.0.partition_point(|p| p.to <= from);
        let pages = self.0.range(first..).take_while(move |p| p.from < to);
        pages.map(move |p| Page {
            from: p.from.max(from),
            to: p.to.min(to),
            ..*p
        })
    }
    /// One page for all of it.
    pub fn mean(&self, from: f64, to: f64) -> Option<Page> {
        self.read(from, to).reduce(|a, b| a.join(&b))
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
