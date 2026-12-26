//! The wedge of water that carries a fast tyre.
use super::*;

/// Pressure of the tyres in Pa, as the placard of a 2018 half-ton pickup asks for,
/// NHTSA NCAP-TRC-18-002, data sheet 1.
const INFLATION: f64 = 2.4e5;
/// Deepest water in m in which the drag of a planing tyre was measured. We let no more
/// than that get beneath one, by assumption.
const MEASURED: f64 = 0.0254;

/// Drag of the wedge of water under a tyre over the load it carries. In 9.5 mm of
/// water a free tyre under 4826 N had 311 N more drag than in 0.5 mm, the same from
/// 16 to 27 m/s (Gallaway et al. 1979, FHWA-RD-79-31, fig. 29 and 30). At the higher
/// speeds the water carried it all.
///
/// The same share of the water gets beneath the tyre and is no longer in its way.
/// Together with what it still ploughs through that gives the drag of a gear with
/// four aircraft tyres in 25 mm of slush and water, at 10 to 51 m/s and 172 to
/// 517 kPa, to 37 % (TN D-2056, fig. 17a), which set no number here.
pub const SLIDE: f64 = 0.064;

/// Share of the load on a tyre that the water under it carries, 0 to 1. The road
/// gets the whole load all the same, that share through the water, but the rubber
/// grips it only with the rest.
///
/// `depth` is that of the water in front, `groove` how much of it fits into the open
/// tread, both in m. `inflation` is the pressure of the tyre in Pa.
///
/// Water that hits the tyre at `speed` pushes back with ½ρ times its square and
/// lifts the tyre where that comes to about its pressure. What fits into the grooves
/// or gets out in time does not. The four numbers are fitted together to the grip
/// left on wet roads and to the start of planing, relative to a road that is only
/// wet:
///
/// - peak grip in 0.5 to 3 mm, 190 kPa, 17 to 39 m/s (Günter 1992, Period. Polytech.
///   Transp. Eng. 20, 181, fig. 8 and 13), within 0.12 of the load,
/// - peak braking in 5 and 8 mm, 276 kPa, with and without tread (Horne and Dreher
///   1963, NASA TN D-2056, fig. 22 and 24), within 0.08,
/// - speeds at which a free wheel turns 10 % too slowly, taken as 0.85 of the load,
///   124 to 248 kPa, 5 to 18 mm (Stocker, Dotson and Ivey 1974, TTI 147-3F),
///   within 0.07.
///
/// Those tyres were 11 to 20 cm wide with up to 9 mm of tread. Their share of grooves
/// is not given and is taken as the 0.28 of our road tyre. The load itself changed
/// the speed by 2 to 4 % and so is not in here. `water/planing` in the rigs lists
/// what the law misses. Nobody measured it on soft ground.
pub fn planing(speed: f64, depth: f64, groove: f64, inflation: f64) -> f64 {
    let rise = 0.73 * (2. * inflation / 1000.).sqrt();
    let drained = (-(5.3e-3 + 1.2 * groove) / depth).exp();
    -(-(speed / rise).powf(3.9) * drained).exp_m1()
}

/// [`planing`] of a wheel in the water it is about to run into, and the share of that
/// water that gets beneath it.
pub(super) fn ride(q: Immersion, g: &mut (impl Road + ?Sized)) -> [f64; 2] {
    let flat = q.velocity[0].hypot(q.velocity[2]);
    // Slower than this it carries less than a hundredth.
    if flat * flat < 0.08 * INFLATION / 1000. {
        return [0.; 2];
    }
    let [depth, speed] = g.oncoming_water(q);
    if depth <= 0. {
        return [0.; 2];
    }
    let open = q.lug_height * q.void_fraction * (1. - q.coverage).clamp(0., 1.);
    let afloat = planing(speed, depth, open, INFLATION);
    [afloat, afloat * (MEASURED / depth).min(1.)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_lifts_worn_and_soft_tyres_first() {
        let new = planing(22., 8e-3, 2.2e-3, 2.4e5);
        assert!((0.3..0.8).contains(&new), "{new}");
        assert!(planing(22., 8e-3, 0., 2.4e5) > new);
        assert!(planing(22., 8e-3, 2.2e-3, 1.8e5) > new);
        assert!(planing(22., 2e-3, 2.2e-3, 2.4e5) < 0.1);
        assert_eq!(planing(60., 1e-300, 0., 2.4e5), 0.);
        assert!((0.99..=1.).contains(&planing(60., 0.1, 0., 2.4e5)));
    }

    /// Water of one depth over pavement.
    struct Lake(f64);
    impl Ground for Lake {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface::default()
        }
    }
    impl Road for Lake {
        fn oncoming_water(&mut self, q: Immersion) -> [f64; 2] {
            [self.0, q.velocity[0].hypot(q.velocity[2])]
        }
    }

    #[test]
    fn a_tyre_ploughs_through_deep_water() {
        let q = Immersion {
            velocity: [0., 0., 25.],
            ..Immersion::default()
        };
        let [afloat, beneath] = ride(q, &mut Lake(0.02));
        assert_eq!(afloat, beneath);
        let [afloat, beneath] = ride(q, &mut Lake(0.5));
        assert!(afloat > 0.9 && beneath < 0.06, "{afloat}, {beneath}");
    }

    #[test]
    fn the_grip_lost_is_the_load_afloat() {
        // A wheel locked at 22 m/s, dry and in the lake.
        let pull = |deep: f64| {
            let ground = &mut Lake(deep);
            let held = Carriage::held(4000., 22., 0.);
            let mut v = Vehicle::on_carriage(0., 0., held, ground);
            for _ in 0..1200 {
                v.step(1. / 240., Controls::default(), ground);
            }
            (v.carriage.unwrap().pull, v.wheels[0])
        };
        let ((dry, _), (wet, wheel)) = (pull(0.), pull(8e-3));
        assert!((0.1..0.9).contains(&wheel.afloat), "{}", wheel.afloat);
        // The road still carries all of it.
        let load = wheel.normal_load;
        assert!((load / 4000. - 1.).abs() < 0.01, "{load}");
        let left = wet / dry;
        assert!((left - (1. - wheel.afloat)).abs() < 0.02, "{left}");
    }
}
