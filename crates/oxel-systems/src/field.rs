//! What systems of different subjects meet at: the air, gravity, the bodies and
//! what pushes them.
use crate::{
    ANY, Blend, Body, Graph, Inbox, Keep, Location, Look, Port, Push, Tape, Time, Vec3, keep,
    pieces::Solids, shared::same, skin::Skins,
};
use std::sync::Arc;

/// A value at any place and time that is worked out there and then, such as the
/// air or gravity. Whoever knows it puts the law in the port. It costs nothing
/// where nobody asks.
///
/// A new law wakes those who read it. What the law itself says of time does not.
/// So as long as everything is still, give a law that stays still, and a new one
/// when that ends. A save does not hold the law either. Whoever gave it gives
/// it again.
pub struct Field<T>(Arc<Law<T>>);
type Law<T> = dyn Fn(Location, f64, Time) -> T + Send + Sync;
impl<T> Field<T> {
    pub fn new(law: impl Fn(Location, f64, Time) -> T + Send + Sync + 'static) -> Self {
        Self(Arc::new(law))
    }
    /// `above` is the height over the ground or the water there, in metres, as
    /// far as you know it. It slows the wind down. Without anything below, that
    /// is `f64::INFINITY`.
    pub fn at(&self, place: Location, above: f64, t: Time) -> T {
        (self.0)(place, above, t)
    }
}
impl<T> Clone for Field<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
/// The same law, and not only the same values.
impl<T> PartialEq for Field<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl<T: 'static> Keep for Field<T> {
    fn keep(&mut self, _: &mut Tape) {}
}

/// The air at a place, on any planet.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Air {
    /// Velocity in m/s, in the axes of this chart.
    pub axes: u32,
    pub wind: Vec3,
    /// Pa. 0 in space.
    pub pressure: f64,
    /// K.
    pub temperature: f64,
    /// kg of water vapour in a kg of air.
    pub humidity: f64,
    /// Gas constant of the dry air, J/(kg K).
    pub gas: f64,
    /// Heat capacity at constant pressure over that at constant volume.
    pub gamma: f64,
    /// Pa s.
    pub viscosity: f64,
}
/// A still, dry day at sea level on Earth.
impl Default for Air {
    fn default() -> Self {
        Self::earth(101325., 288.15, 0.)
    }
}
/// Gas constant of water vapour, J/(kg K).
const VAPOUR: f64 = 461.52;
impl Air {
    /// Still air of Earth. Viscosity after Sutherland, US Standard Atmosphere
    /// 1976, good from 100 to 1900 K.
    pub fn earth(pressure: f64, temperature: f64, humidity: f64) -> Self {
        let viscosity = 1.458e-6 * temperature.powf(1.5) / (temperature + 110.4);
        Self {
            axes: ANY,
            wind: [0.; 3],
            pressure,
            temperature,
            humidity,
            gas: 287.053,
            gamma: 1.4,
            viscosity,
        }
    }
    /// kg/m³. None in space, whatever its temperature.
    pub fn density(&self) -> f64 {
        if self.pressure == 0. {
            return 0.;
        }
        self.pressure / (self.temperature * (self.gas + self.humidity * (VAPOUR - self.gas)))
    }
    /// Speed of sound in m/s.
    pub fn sound(&self) -> f64 {
        (self.gamma * self.gas * self.temperature).sqrt()
    }
    /// Heat capacity of the dry air at constant pressure, J/(kg K).
    pub fn capacity(&self) -> f64 {
        self.gas * self.gamma / (self.gamma - 1.)
    }
    /// Heat conduction, W/(m K). 0.71 is the Prandtl number of Earth's air, that
    /// of carbon dioxide is 0.76.
    pub fn conducts(&self) -> f64 {
        self.viscosity * self.capacity() / 0.71
    }
    /// Mean free path, m. Infinite in space.
    pub fn free(&self) -> f64 {
        if self.pressure == 0. {
            return f64::INFINITY;
        }
        self.viscosity / self.pressure
            * (std::f64::consts::FRAC_PI_2 * self.gas * self.temperature).sqrt()
    }
}
impl Blend for Air {
    fn blend(&self, to: &Self, s: f64) -> Self {
        let mix = |a: f64, b: f64| a * (1. - s) + b * s;
        Self {
            axes: same(self.axes, to.axes),
            wind: std::array::from_fn(|i| mix(self.wind[i], to.wind[i])),
            pressure: mix(self.pressure, to.pressure),
            temperature: mix(self.temperature, to.temperature),
            humidity: mix(self.humidity, to.humidity),
            gas: mix(self.gas, to.gas),
            gamma: mix(self.gamma, to.gamma),
            viscosity: mix(self.viscosity, to.viscosity),
        }
    }
}
keep!(Air {
    axes,
    wind,
    pressure,
    temperature,
    humidity,
    gas,
    gamma,
    viscosity
});

/// Earth's gravity, m/s², where nobody says otherwise. It is 9.780 at the equator and
/// 9.832 at the poles. A law does not take this one but asks its place: whoever meets the
/// ground by [`Ground::gravity`](crate::ground::Ground::gravity), and a system by
/// [`Ports::gravity`].
pub const GRAVITY: f64 = 9.81;
/// One g by definition, m/s² (third General Conference on Weights and Measures, 1901). For
/// what people count in it, such as a load in g or a specific impulse in seconds, and to read
/// what somebody measured on Earth. Nothing falls by it.
pub const STANDARD_GRAVITY: f64 = 9.80665;

/// What pulls at everything, in m/s² along the axes of the place.
impl Field<Vec3> {
    /// How strongly it pulls down, m/s², for laws that know only up and down. At least a
    /// millimetre per second squared, so that they can divide by it.
    pub fn down(&self, at: Location, t: Time) -> f64 {
        (-self.at(at, 0., t)[1]).max(1e-3)
    }
    /// The same place with this many times the gravity.
    pub fn times(&self, by: f64) -> Self {
        let law = self.clone();
        Self::new(move |at, above, t| law.at(at, above, t).map(|x| by * x))
    }
}

/// The ports that every place has. A crate that adds systems takes them by
/// reference, so it needs to know neither the ground nor the other crates.
#[derive(Clone)]
pub struct Ports {
    /// Read by whatever flies, dries or cools. Written by the weather.
    pub air: Port<Field<Air>>,
    /// What pulls at everything, m/s², in the axes of the place. It may change between two
    /// ticks. Written by whoever knows the planet when the place begins. After that a game may
    /// write it with a factor of the player, [`Field::times`].
    pub gravity: Port<Field<Vec3>>,
    /// One entry per body, under its slot. Written by whoever moves it.
    pub bodies: Port<Look<Body>>,
    /// Impulses on them, about the centre of mass. Taken by whoever moves it.
    pub pushes: Port<Inbox<Push>>,
    /// The shapes of those that let the media push them, under the same slots.
    pub skins: Port<Skins>,
    /// What of each body is solid, under the same slots. Written by whoever moves it.
    pub pieces: Port<Solids>,
}
impl Ports {
    /// The ports of a place without a ground, with a still day on Earth.
    pub fn new(place: &mut Graph) -> Self {
        Self {
            air: place.port("air", "", Field::new(|_, _, _| Air::default())),
            gravity: place.port("gravity", "m/s²", Field::new(|_, _, _| [0., -GRAVITY, 0.])),
            bodies: place.port("bodies", "", Look::default()),
            pushes: place.port("pushes", "N s, N m s", Inbox::default()),
            skins: place.port("skins", "", Skins::default()),
            pieces: place.port("pieces", "", Solids::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gravity_pulls_down_and_nobody_divides_by_zero() {
        let mut place = Graph::new(Time(0));
        let ports = Ports::new(&mut place);
        let earth = place.look(&ports.gravity).clone();
        let here = |law: &Field<Vec3>| law.down(Location::ZERO, Time(0));
        assert_eq!(here(&earth), GRAVITY);
        assert_eq!(here(&earth.times(1. / 6.)), GRAVITY / 6.);
        // Turned twice, it is always turned from what the planet has.
        assert_eq!(here(&earth.times(3.).times(0.5)), 1.5 * GRAVITY);
        let still = Field::new(|_, _, _| [0.; 3]);
        assert!(here(&still) > 0. && here(&still) < 0.01);
    }
    /// US Standard Atmosphere 1976 at 0 and 11 km, and moist air at 30 °C from
    /// the BIPM formula CIPM-2007 (1.1459 kg/m³ at 100 % and 101325 Pa).
    #[test]
    fn air_is_as_dense_as_in_the_tables() {
        let near = |a: f64, b: f64, by: f64| assert!((a / b - 1.).abs() < by, "{a}, expected {b}");
        let day = Air::default();
        near(day.density(), 1.225, 1e-3);
        near(day.sound(), 340.29, 1e-3);
        near(day.viscosity, 1.7894e-5, 1e-3);
        near(day.conducts(), 0.025326, 0.01);
        // From the viscosity, as Jennings 1988, J. Aerosol Sci. 19, 159. The table of
        // the Standard Atmosphere takes hard balls instead and has 4 % more.
        near(day.free(), 6.382e-8, 1e-2);
        let high = Air::earth(22632., 216.65, 0.);
        near(high.density(), 0.36391, 1e-3);
        near(high.sound(), 295.07, 1e-3);
        near(high.viscosity, 1.4216e-5, 1e-3);
        for space in [
            Air {
                pressure: 0.,
                ..day
            },
            Air::earth(0., 0., 0.),
        ] {
            assert_eq!((space.density(), space.free()), (0., f64::INFINITY));
        }
    }
}
