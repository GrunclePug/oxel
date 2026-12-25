//! The air of a planet as a ship meets it: that of `terrain-sky`, up to a height
//! at which it ends.
use terrain_sky::{Profile, body::nose_constant};
use terrain_systems::Air;

/// Nothing at all. `Air::default` is a mild day on Earth.
pub const VACUUM: Air = Air {
    axes: terrain_systems::ANY,
    wind: [0.; 3],
    pressure: 0.,
    temperature: 2.7,
    humidity: 0.,
    gas: 287.05,
    gamma: 1.4,
    viscosity: 0.,
};

#[derive(Clone, Debug)]
pub struct AirColumn {
    still: Profile,
    /// Above this no ship feels any air, m.
    pub top: f64,
    /// Heat into a cold nose of 1 m radius is this times the root of density
    /// times the cube of the speed.
    pub nose: f64,
}

impl AirColumn {
    /// The air of a planet up to `top` metres. `gases` are the shares of its mass
    /// and what Sutton and Graves (1971) give for each.
    ///
    /// # Panics
    /// If the planet has none.
    pub fn new(planet: &terrain_sky::Planet, top: f64, gases: &[(f64, f64)]) -> Self {
        Self {
            still: Profile::of(planet).expect("a planet with air"),
            top,
            nose: nose_constant(gases),
        }
    }
    /// US Standard Atmosphere 1976. Above 200 km its drag would lower an orbit
    /// within days, which a player on a long flight would only curse, so the air
    /// ends there.
    pub fn earth() -> Self {
        Self::new(
            &terrain_sky::Planet::earth(),
            200e3,
            &[(0.755, 0.1112), (0.232, 0.1201), (0.013, 0.1495)],
        )
    }
    /// Pressure and temperature of the mean ground.
    pub fn mars() -> Self {
        Self::new(
            &terrain_sky::Planet::mars(610., 215.),
            150e3,
            &[(1., 0.1210)],
        )
    }
    pub fn venus() -> Self {
        Self::new(&terrain_sky::Planet::venus(), 200e3, &[(1., 0.1210)])
    }
    /// Air `z` metres above the ellipsoid. None is left above the top.
    pub fn at(&self, z: f64) -> Air {
        if z >= self.top {
            VACUUM
        } else {
            self.still.at(z)
        }
    }
}
