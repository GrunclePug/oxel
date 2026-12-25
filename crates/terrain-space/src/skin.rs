//! What air does to the skin of a ship: it presses, by the laws of
//! `terrain-sky`, and it heats.
use crate::Skin;
use glam::DVec3;
use std::f64::consts::PI;
use terrain_sky::{
    air::SIGMA,
    body::{Meets, Patch, stopped, thin},
};
use terrain_systems::Air;

/// The air that a ship flies through at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Stream {
    air: Air,
    meets: Meets,
    stopped: f64,
    /// Heat in W/m² that a piece facing the stream takes when it is cold.
    nose: f64,
    /// K of the stream once it has stopped.
    stop: f64,
}

impl Stream {
    /// `None` where there is nothing to feel. `width` is that of the ship and
    /// `nose` the constant of [`crate::AirColumn`].
    pub fn new(air: Air, speed: f64, width: f64, nose: f64) -> Option<Self> {
        let rho = air.density();
        if rho <= 0. || speed < 1e-3 {
            return None;
        }
        // Mean way between two hits, from the viscosity.
        let free = air.viscosity / air.pressure * (PI * air.gas * air.temperature / 2.).sqrt();
        let meets = Meets {
            wind: [0.; 3],
            mach: speed / air.sound(),
            gamma: air.gamma,
            thin: thin(free / width),
        };
        // A flat face of width w takes the heat of a ball of about that radius.
        // Never more than all the energy that comes.
        let nose = (nose * (rho / width).sqrt() * speed.powi(3)).min(0.5 * rho * speed.powi(3));
        let capacity = air.gas * air.gamma / (air.gamma - 1.);
        Some(Self {
            air,
            meets,
            stopped: stopped(meets.mach, air.gamma),
            nose,
            stop: air.temperature + speed * speed / 2. / capacity,
        })
    }
    /// Force in N on a piece past which the air moves with `wind`, and how
    /// squarely it meets it.
    pub fn push(&self, piece: &Skin, wind: DVec3) -> (DVec3, f64) {
        let speed2 = wind.length_squared();
        if speed2 < 1e-9 {
            return (DVec3::ZERO, 0.);
        }
        let way = wind / speed2.sqrt();
        let patch = Patch {
            at: piece.at.to_array(),
            normal: piece.normal.to_array(),
            area: piece.area,
        };
        let push = Meets {
            wind: way.to_array(),
            ..self.meets
        }
        .push(self.stopped, &patch);
        (
            DVec3::from_array(push) * (0.5 * self.air.density() * speed2),
            -piece.normal.dot(way),
        )
    }
    /// The temperature of a piece after `dt`. The heat that comes in falls as the
    /// skin nears the temperature of the stopped air, and the skin glows. The
    /// share that sides and lee take, 5 %, has no measurement of this shape
    /// behind it.
    pub fn warm(&self, piece: &Skin, facing: f64, t: f64, dt: f64) -> f64 {
        let share = facing.max(0.) + 0.05 * (1. - facing.max(0.));
        let rate = share * self.nose / (self.stop - 300.).max(1.);
        // Gentle air also takes heat away, some 4 W/(m² K) at sea level.
        relax(
            piece,
            t,
            dt,
            rate + 3.9 * (self.air.density() / 1.2).powf(0.8),
            self.stop,
        )
    }
}

/// A skin that takes `rate` W/(m² K) from gas of temperature `from`, and glows.
fn relax(piece: &Skin, t: f64, dt: f64, rate: f64, from: f64) -> f64 {
    let c = piece.cover;
    let glow = c.dark * SIGMA;
    // Newton's steps for the end of the time step. They cannot overshoot.
    let mut x = t;
    for _ in 0..4 {
        let f = c.holds * (x - t) / dt - rate * (from - x) + glow * (x.powi(4) - 250_f64.powi(4));
        let slope = c.holds / dt + rate + 4. * glow * x.powi(3);
        x = (x - f / slope).max(3.);
    }
    x
}
/// The same without air.
pub fn cool(piece: &Skin, t: f64, dt: f64) -> f64 {
    relax(piece, t, dt, 0., 0.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AirColumn, Cover};

    #[test]
    fn a_tile_settles_where_it_gives_off_what_it_takes() {
        // 100 kW/m² is given off at 1200 K by a skin that gives off 0.85.
        let piece = Skin {
            part: 0,
            at: DVec3::ZERO,
            normal: DVec3::Y,
            area: 1.,
            under: None,
            cover: Cover::TILE,
        };
        let (mut t, from) = (300., 1e5);
        for _ in 0..40_000 {
            t = relax(&piece, t, 1. / 60., 1., from);
        }
        assert!((t - 1200.).abs() < 25., "{t} K");
    }
    #[test]
    fn a_plate_across_the_wind_feels_its_drag() {
        let plate = |normal| Skin {
            part: 0,
            at: DVec3::ZERO,
            normal,
            area: 1.,
            under: None,
            cover: Cover::STEEL,
        };
        let column = AirColumn::earth();
        let (air, wind) = (column.at(0.), DVec3::X * 50.);
        let s = Stream::new(air, 50., 1., column.nose).unwrap();
        let force = s.push(&plate(DVec3::NEG_X), wind).0 + s.push(&plate(DVec3::X), wind).0;
        let cd = force.x / (0.5 * air.density() * 2500.);
        // Hoerner: 1.17 for a square plate. This law gives 1.3.
        assert!((1.05..1.4).contains(&cd), "{cd}");
    }
}
