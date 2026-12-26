//! What a turning wheel feels of the water around it, and how far it stands out.
//!
//! A drum that turns in still water drags a layer along. Its torque was measured
//! for smooth drums and for drums covered with sand (Theodorsen and Regier 1944,
//! NACA TR 793). Lugs hold the water like sand of a certain size.
//!
//! Alone in deep water a wheel only gets a torque. What pushes below is undone
//! above. Under a car it also gets a thrust, because the arch stops the water
//! that turns along over the tyre: a jeep pulled on its tyres alone as hard with
//! their tops 12 cm under as with 8 cm of them out (Ehrlich and Nuttall 1969,
//! Davidson Laboratory SIT-DL-69-1419).
use crate::{
    spatial::{dot, V},
    VISCOSITY,
};

/// How much more an arch lets the lower half of a tyre hold on to the water than
/// a tyre alone, and the upper half less. Fitted to the pull of that jeep with its
/// axles 0.41 and 0.51 m deep, on tyres of 0.77 m with bars 9.5 mm high.
pub(crate) const ARCH: f64 = 0.46;
/// Share of its hold that a tyre loses to the air it takes under once it stands
/// out of the water. Fitted to the pull of the same jeep with its axles 0.30 m
/// deep.
pub(crate) const AIRED: f64 = 0.28;
/// Thickness of the layer that a rough wall drags along over the drag on the wall
/// along its way, for a speed that falls with the fourth root of the distance.
const LAYER: f64 = 3.75;

/// Diameter in m of the sand that holds the water as these lugs do, from their
/// height and from what they turn against the water in m² for each m² of tread
/// (Lettau 1969, with a grain of 30 times his length).
pub fn lug_roughness(height: f64, front: f64) -> f64 {
    15. * height * front
}

/// Shear stress on a drum over half the density times the square of its speed.
/// `rough` is a diameter of sand in m.
pub fn drum_friction(radius: f64, speed: f64, rough: f64) -> f64 {
    let reynolds = radius * speed.abs() / VISCOSITY;
    if reynolds < 1. {
        return 4. / reynolds.max(1e-9);
    }
    // Eq. 19 there, for a smooth drum, settles within some rounds.
    let mut root: f64 = 15.;
    for _ in 0..6 {
        root = (4.07 * (reynolds / root).log10() - 0.6).max(1.);
    }
    let smooth = root.powi(-2).max(4. / reynolds);
    if rough <= 0. {
        return smooth;
    }
    // Their sand was finer than a twentieth of the drum. Half of the radius is the
    // most that paddles reach here.
    let grains = (2.12 + 4.07 * (radius / rough.min(0.5 * radius)).log10()).powi(-2);
    smooth.max(grains)
}

/// How much of what happens at a free surface happens at a wheel whose hub is
/// `under` metres below it and `radius` below its own top: 0 while the layer it drags along closes over its top,
/// 1 once it stands out by the thickness of that layer.
pub fn stands_out(radius: f64, under: f64, friction: f64) -> f64 {
    let out = radius - under;
    if out <= 0. {
        return 0.;
    }
    let arc = 2. * radius * (-under / radius).clamp(-1., 1.).acos();
    let layer = (LAYER * friction * arc).max(1e-6);
    let t = (out / layer).min(1.);
    t * t * (3. - 2. * t)
}

/// Whether a place on the tyre lies under the arch, for a body that is upright
/// along `up`.
pub(crate) fn arched(normal: V, up: V) -> bool {
    dot(normal, up) > 0.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smooth_drum_has_the_measured_friction() {
        // Fig. 6 there: 0.0035 at a Reynolds number of 3e5 and 0.0024 at 3e6.
        for (reynolds, friction) in [(3e5, 0.0035), (3e6, 0.0024)] {
            let got = drum_friction(1., reynolds * VISCOSITY, 0.);
            assert!((got / friction - 1.).abs() < 0.08, "{reynolds}: {got}");
        }
        assert!((drum_friction(0.1, 1e-4, 0.) - 0.4).abs() < 1e-9);
    }

    #[test]
    fn a_wheel_comes_out_of_the_water_smoothly() {
        let friction = drum_friction(0.44, 14., 0.035);
        let all: Vec<_> = (0..=100)
            .map(|i| stands_out(0.44, 0.5 - 0.01 * f64::from(i), friction))
            .collect();
        assert_eq!((all[0], all[6], all[100]), (0., 0., 1.));
        assert!(
            all.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 0.12),
            "{all:?}"
        );
    }
}
