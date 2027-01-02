//! A piece of ground under a sky: how it lies, what it is made of, and until
//! when it knows the weather. It is not stepped along with the sky. Whoever
//! wants to see it lets it catch up, in steps that grow with their age, so a
//! night takes some twenty of them and a tile that nobody sees none.
use crate::ground::{Crossed, Down, Ground, Lowest};
use crate::near::{LEVELS, Rough};
use crate::past::{Page, Past};

/// A step covers this share of its age, and never more than so many seconds.
const COARSE: f64 = 0.125;
const LONGEST: f64 = 3. * 3600.;
/// Nor does it have to be shorter than this, s.
const SHORTEST: f64 = 16.;
/// Directions in which the land around may hide the sun.
pub const SIDES: usize = 16;

/// How a piece of ground lies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lie {
    /// Away from the ground, of length one, in the axes of the map.
    pub normal: [f64; 3],
    /// Sine of the height of the land around, from +Z towards +X.
    pub skyline: [f32; SIDES],
    /// Share of the sky that it sees.
    pub open: f64,
    /// Sunlight that the land around sends back, 0 to 1.
    pub around: f64,
    /// m above the open ground that the sky was worked out for.
    pub height: f64,
    pub rough: Rough,
}
impl Default for Lie {
    /// Flat and open.
    fn default() -> Self {
        Self {
            normal: [0., 1., 0.],
            skyline: [0.; SIDES],
            open: 1.,
            around: 0.2,
            height: 0.,
            rough: Rough::default(),
        }
    }
}
impl Lie {
    /// Open ground that rises so many metres for each metre towards +X and +Z.
    pub fn slope([x, z]: [f64; 2]) -> Self {
        let up = 1. / (1. + x * x + z * z).sqrt();
        Self {
            normal: [-x * up, up, -z * up],
            open: 0.5 * (1. + up),
            ..Self::default()
        }
    }
    /// Sunlight on it, W/m2 of level map. A slope has more ground than its map
    /// shows, and everything here counts per area of the map.
    pub(crate) fn sunlit(&self, page: &Page) -> f64 {
        let ([x, y, z], n) = (page.beam, &self.normal);
        let faces = x * n[0] + y * n[1] + z * n[2];
        let level = y.max(0.) + page.sky;
        let sky = self.open * page.sky + (1. - self.open) * self.around * level;
        let lit = y > 0. && faces > 0. && y > self.edge(x, z) * (x * x + y * y + z * z).sqrt();
        sky + if lit { faces / n[1].max(0.2) } else { 0. }
    }
    /// Sine of the height of the land in a direction.
    fn edge(&self, x: f64, z: f64) -> f64 {
        let turn = x.atan2(z).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU;
        let at = turn * SIDES as f64;
        let i = at as usize % SIDES;
        let [a, b] = [i, (i + 1) % SIDES].map(|i| f64::from(self.skyline[i]));
        a + (b - a) * at.fract()
    }
}

/// What the air is made of, for grounds of all kinds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gas {
    pub gravity: f64,
    /// Heat capacity, J/(kg K), and gas constant.
    pub cp: f64,
    pub gas: f64,
    /// Pa s
    pub viscosity: f64,
    /// Colder by so much for each metre up, K/m.
    pub lapse: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plot {
    pub ground: Ground,
    pub lie: Lie,
    /// Time of the planet until which it knows the weather, s.
    pub since: f64,
    /// K
    pub surface: f64,
}

impl Plot {
    pub fn new(ground: Ground, lie: Lie, since: f64) -> Self {
        let surface = ground.slabs[0].t();
        Self {
            ground,
            lie,
            since,
            surface,
        }
    }
    /// Takes in the weather up to `now` and says what crossed the surface since.
    pub fn catch_up(&mut self, past: &Past, air: &Gas, now: f64) -> Crossed {
        let mut all = Crossed {
            surface: self.surface,
            ..Crossed::default()
        };
        self.since = self.since.max(past.from());
        while now - self.since > 1e-6 {
            // `step` before now, its age is the time from its end to now.
            let left = now - self.since;
            let step = (left * COARSE / (1. + COARSE)).clamp(SHORTEST, LONGEST);
            let to = if left < 1.5 * step {
                now
            } else {
                self.since + step
            };
            let Some(page) = past.mean(self.since, to) else {
                break;
            };
            let page = page.up(air, self.lie.height);
            let sun = past
                .read(self.since, to)
                .map(|p| p.seconds() * self.lie.sunlit(&p));
            let sun = sun.sum::<f64>() / page.seconds();
            all = all.then(&self.step(&page, sun, air));
            self.since = to;
        }
        all
    }
    /// One step of any length under `sun`, W/m2 of level map.
    pub(crate) fn step(&mut self, page: &Page, sun: f64, air: &Gas) -> Crossed {
        let t = page.t;
        let low = if page.pressure > 1. {
            let rho = page.pressure / (air.gas * t);
            let warm = t + air.gravity / air.cp * LEVELS[0];
            let warmer = warm - self.surface;
            let nu = air.viscosity / rho;
            let rub = self
                .lie
                .rough
                .rub(LEVELS[0], page.speed, warmer, air.gravity / t, nu);
            Lowest {
                t: warm,
                q: page.q,
                exchange: rho * rub[1],
                cp: air.cp,
                p: page.pressure,
                ..Lowest::NONE
            }
        } else {
            Lowest::NONE
        };
        let open = self.lie.open;
        let own = self.ground.emits * crate::air::SIGMA * self.surface.powi(4);
        let down = Down {
            sun,
            glow: open * page.glow + (1. - open) * own,
            rain: page.rain,
            snow: page.snow,
            t_fall: page.t_fall,
            breeze: self.lie.rough.breeze(page.speed),
        };
        self.ground.gravity = air.gravity;
        let crossed = self.ground.step(&down, &low, page.seconds());
        self.surface = crossed.surface;
        crossed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::{
        ground::{Matter, Slab, Soil, ZERO},
        planet::STANDARD_GRAVITY,
    };

    fn snow(kg: f64, celsius: f64) -> Ground {
        let mut slabs = Ground::soil(8, 0.02, 1.6, Soil::new(1.3e6, 0.9), 100., ZERO - 0.5).slabs;
        slabs.insert(0, Slab::at(Matter::Snow, kg / 250., kg, ZERO + celsius));
        Ground::new(slabs)
    }

    /// Snow below other snow settles, and less where that weighs less.
    #[test]
    fn snow_lies_looser_on_the_moon() {
        let after = |gravity: f64| {
            let mut ground = snow(150., -8.);
            ground.gravity = gravity;
            ground.slabs.insert(0, ground.slabs[0]);
            for _ in 0..10 * 24 {
                ground.step(&Down::default(), &Lowest::NONE, 3600.);
            }
            ground.pack()
        };
        let ((weighs, earth), (same, moon)) = (after(STANDARD_GRAVITY), after(1.62));
        assert!(
            (weighs - same).abs() < 1e-6 * weighs,
            "{weighs} {same} kg/m2"
        );
        // `oxel-soil` still gives each slab the weight that it has of itself on Earth.
        assert!(moon > 1.005 * earth, "{moon} against {earth} m");
    }
}
