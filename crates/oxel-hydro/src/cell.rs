//! State of one water column and the friction of its bed.

/// Share of ρu² that pulls on the grains themselves and lifts them, in water of up to
/// 2 cm. The bumps of the bed hold the water back more than this, see [`bed_drag`].
pub const BED_DRAG_CF: f64 = 0.005;

/// Kinematic viscosity of water at 20 °C [m²/s] and its surface tension [N/m].
pub const VISCOSITY: f64 = 1e-6;
pub const SURFACE_TENSION: f64 = 0.0728;

/// Height at which a flow over stones reaches zero speed, over the width that 84 %
/// of them stay below. [`bed_drag`] is Ferguson's law with this in it.
pub const STONE_ROUGH: f64 = 0.117;

/// Stress of a steady flow on its bed over ρu², u its mean speed over the depth.
///
/// The speed grows with the logarithm of height and would reach zero at the
/// height `rough` above the bed, HR Wallingford TR 137, eq. 5. That ends where
/// the bumps come close to the surface. In water less than four stones deep it is
/// the law of Ferguson 2007, Water Resour. Res. 43, W05427, as quoted by Mendicino
/// and Colosimo 2019, Water Resour. Res. 55, 2019WR024819, eq. 13: u/u* is
/// 6.5 (h/D)^⅙ over stones far below the surface and 2.5 h/D between them, and both
/// resist. Both laws give the same drag where they meet. Without a fit it gives the
/// depths of 384 measured sheets of water, 3 to 20 mm over grains of 1.7 and 4 mm,
/// to within 18 %.
pub fn bed_drag(depth: f64, rough: f64) -> f64 {
    let bare = rough / depth;
    if bare < 0.0295 {
        return (0.4 / (-bare.ln() - 1.)).powi(2);
    }
    // Water a thousandth of the bumps deep stands between them anyway.
    let bare = (bare / STONE_ROUGH).min(1e4);
    bare.cbrt() / (6.5 * 6.5) + (bare / 2.5).powi(2)
}

/// Primitive water state in metres and seconds. Cargo is stored as extensive
/// volume per horizontal area, never concentration. The bed is fixed within
/// an advance. Caller-owned sources can move it between advances.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(bound(
    serialize = "[f64; K]: serde::Serialize",
    deserialize = "[f64; K]: serde::Deserialize<'de>"
))]
pub struct Cell<const K: usize> {
    pub bed: f64,
    pub depth: f64,
    pub vx: f64,
    pub vz: f64,
    pub cargo: [f64; K],
}

impl<const K: usize> Default for Cell<K> {
    fn default() -> Self {
        Self {
            bed: 0.,
            depth: 0.,
            vx: 0.,
            vz: 0.,
            cargo: [0.; K],
        }
    }
}

/// Slow a flow by its bed over `dt`, at constant depth and in its direction.
/// The rough bed takes Cf |u|u/h, and the toughness of water 3νu/h² as in a film.
/// This solves both together, so one long step does the same as many short ones.
pub fn bed_velocity_factor(h: f64, rough: f64, vx: f64, vz: f64, dt: f64) -> f64 {
    if h <= 0. {
        return 0.;
    }
    let film = 3. * VISCOSITY * dt / h / h;
    if film > 700. {
        return 0.;
    }
    let speed = (vx * vx + vz * vz).sqrt();
    // The film slows the flow, and so the rough bed has less to take.
    let mean = if film > 0. {
        -(-film).exp_m1() / film
    } else {
        1.
    };
    (-film).exp() / (1. + mean * dt / h * bed_drag(h, rough) * speed)
}

/// What the bed takes from a flow that speeds up or slows down by `change` m/s²,
/// beyond the steady drag.
///
/// Water that swings to and fro never builds the thick slow layer of a steady
/// flow. All of its speed lies close above the bed, which so takes far more of
/// a wave than of a current. TR 137, eq. 6 to 8, gives the stress ½ρ f U² with
/// f = 1.39 (A/z)^-0.52 for a swing of speed U and reach A. A power of -0.5
/// and 1.27 stay within 5 % of it from 10 to 1000 z. With A = u²/a the stress
/// needs only what a cell knows, and 0.88 takes as much from a swing as theirs.
pub fn wave_velocity_factor(h: f64, rough: f64, speed: f64, change: f64, dt: f64) -> f64 {
    if h <= 0. {
        return 0.;
    }
    let beyond = 0.88 * (rough * change).sqrt() - bed_drag(h, rough) * speed;
    (-dt / h * beyond.max(0.)).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swing_loses_what_soulsby_found() {
        let h = 0.08;
        for (rough, top, period) in [
            (5e-4, 0.02_f64, 4.),
            (5e-4, 0.05, 20.),
            (5e-4, 0.3, 5.),
            (3e-3, 0.2, 5.),
            (4e-5, 0.02, 1.),
        ] {
            let turn = std::f64::consts::TAU / period;
            let f = 1.39 * (top / turn / rough).powf(-0.52);
            // Mean power of the stress ½ρfU² cos|cos| on the speed U cos.
            let theirs = 0.5 * f * top.powi(3) * 4. / (3. * std::f64::consts::PI);
            let n = 4000;
            let ours: f64 = (0..n)
                .map(|i| {
                    let (s, c) =
                        (std::f64::consts::TAU * (f64::from(i) + 0.5) / f64::from(n)).sin_cos();
                    let (u, a, dt) = (top * c.abs(), top * turn * s.abs(), 1e-6);
                    let kept = bed_velocity_factor(h, rough, u, 0., dt)
                        * wave_velocity_factor(h, rough, u, a, dt);
                    h * u * u * (1. - kept) / dt / f64::from(n)
                })
                .sum();
            assert!(
                (0.9..1.25).contains(&(ours / theirs)),
                "{top} m/s in {period} s: {ours:e} W, {theirs:e}"
            );
        }
    }

    #[test]
    fn a_bed_takes_the_same_in_one_step_and_in_many() {
        for depth in [2e-4, 1e-3, 1e-2, 0.3] {
            for rough in [2.5e-5, 2e-3] {
                let run = |steps: i32| {
                    (0..steps).fold(1.5, |u, _| {
                        u * bed_velocity_factor(depth, rough, u, 0., 1. / f64::from(steps))
                    })
                };
                let (once, often) = (run(1), run(240));
                assert!((once / often - 1.).abs() < 1e-9, "{depth}: {once}, {often}");
            }
        }
    }

    #[test]
    fn the_two_laws_of_a_bed_meet() {
        let [deep, shallow] = [0.02949, 0.02951].map(|bare| bed_drag(1., bare));
        assert!((shallow / deep - 1.).abs() < 1e-3, "{deep}, {shallow}");
        for depth in [1e-300, 1e-9, 1e-3] {
            assert!(bed_velocity_factor(depth, 1e-2, 1., 0., 1.).is_finite());
            assert_eq!(bed_velocity_factor(depth, 0., 0., 0., 0.), 1.);
        }
    }

    #[test]
    fn a_steady_current_feels_only_the_steady_drag() {
        assert_eq!(wave_velocity_factor(0.08, 5e-4, 0.5, 0., 1.), 1.);
        assert_eq!(wave_velocity_factor(1., 5e-4, 1., 1e-2, 1.), 1.);
    }
}
