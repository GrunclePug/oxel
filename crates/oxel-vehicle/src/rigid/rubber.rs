//! The rubber between a rim and a hard road. A tyre that rolls at an angle to the way it
//! goes bends sideways before its tread slides, and what holds it is that bend. So it
//! needs a slip angle to go round a bend, builds the force up over some decimetres of
//! way, and slides away by and by and not at once.
//!
//! A brush model after Fromm (Pacejka, Tire and Vehicle Dynamics, 2012, chapter 3): the
//! force over the greatest one is 1 - (1 - q)³, where q is the bend over that at which all
//! of the tread slides. The bend follows the slip with the relaxation length.
use crate::build::Tyre;

/// The rubber of one patch, for one step.
#[derive(Clone, Copy)]
pub(super) struct Rubber {
    /// How far it is bent along and across at the start, m.
    was: [f64; 2],
    now: [f64; 2],
    /// N/m along and across as far as nothing slides, for each N of load.
    stiff: [f64; 2],
    /// What is left of a bend after the step, as the tread leaves the ground behind it.
    keeps: f64,
    /// N per m/s for each N of load, once it rolls slower than walking pace.
    damps: [f64; 2],
    /// m/s across that a wheel which leans adds, as it rolls on a cone.
    cone: f64,
    /// Force over that of a bend without any sliding.
    share: f64,
}
impl Rubber {
    /// `rolls` is the speed of the tread around the axle, `lean` the part of the normal
    /// along the axle, and then come gravity and the step.
    pub fn new(tyre: &Tyre, was: [f64; 2], rolls: f64, lean: f64, [g, h]: [f64; 2]) -> Self {
        let stiff = [tyre.pulls, tyre.corners].map(|c| c / tyre.relaxes);
        let rolls = rolls.abs();
        let slow = 1. / (1. + rolls * rolls);
        let tilts = lean / (1. - lean * lean).max(1e-6).sqrt();
        Self {
            was,
            now: was,
            stiff,
            keeps: 1. / (1. + h * rolls / tyre.relaxes),
            damps: stiff.map(|k| slow * 2. * tyre.calms * (k / g.max(tyre.light)).sqrt()),
            cone: rolls * tyre.cambers / tyre.corners * tilts,
            share: 1.,
        }
    }
    /// What it adds to the push that a N s takes along and across, and to the slip, in
    /// m/s, when `load` N rest on it.
    pub fn gives(&self, load: f64, h: f64) -> [[f64; 2]; 2] {
        let load = load.max(1e-3);
        let cone = [0., self.cone];
        let mut out = [[0.; 2]; 2];
        for k in 0..2 {
            let spring = self.share * load * self.stiff[k] * self.keeps;
            let each = h * (h * spring + load * self.damps[k]);
            out[0][k] = 1. / each;
            out[1][k] = h * spring * (self.was[k] + h * cone[k]) / each;
        }
        out
    }
    /// The tread moves over the ground with this slip, and can hold `grip` of its load.
    pub fn bends(&mut self, slip: [f64; 2], grip: f64, h: f64) {
        let slip = [slip[0], slip[1] + self.cone];
        self.now = std::array::from_fn(|k| (self.was[k] + h * slip[k]) * self.keeps);
        let asks = (self.now[0] * self.stiff[0]).hypot(self.now[1] * self.stiff[1]);
        // All of it slides at three times what it would take to hold that much.
        let part = asks / (3. * grip.max(1e-6));
        if part > 1. {
            self.now = self.now.map(|x| x / part);
        }
        let q = part.min(1.);
        self.share = if part > 1e-6 {
            (1. - (1. - q).powi(3)) / (3. * part)
        } else {
            1.
        };
    }
    pub fn bent(&self) -> [f64; 2] {
        self.now
    }
    /// Invert the brush response along the direction of its bend.
    /// The stiffness for that direction turns this into a slip ratio.
    pub fn strain(holds: f64, grip: f64) -> f64 {
        let most = 3. * grip.max(1e-6);
        let left = (1. - 3. * holds.abs() / most).max(0.);
        most * (1. - left.cbrt()) * holds.signum()
    }

    /// The slip angle in rad at which a tyre holds this much of its load to one side, out
    /// of the `grip` there is, while it leans to that side with this slope.
    pub fn angle(tyre: &Tyre, holds: f64, leans: f64, grip: f64) -> f64 {
        (Self::strain(holds, grip) - tyre.cambers * leans) / tyre.corners
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_systems::GRAVITY;

    /// Force over load at a slip angle once it has settled.
    fn settles(tyre: &Tyre, angle: f64, lean: f64, grip: f64) -> f64 {
        let (h, speed) = (1. / 240., 15.);
        let slip = [0., speed * angle.tan()];
        let mut bent = [0.; 2];
        let mut force = 0.;
        for _ in 0..600 {
            let mut r = Rubber::new(tyre, bent, speed, lean, [GRAVITY, h]);
            for _ in 0..12 {
                r.bends(slip, grip, h);
            }
            // As the solver has it: what slides away is in `share`.
            force = r.share * (bent[1] + h * (slip[1] + r.cone)) * r.keeps * r.stiff[1];
            bent = r.bent();
        }
        force
    }
    #[test]
    fn it_needs_an_angle_to_hold_and_slides_beyond_it() {
        let tyre = Tyre::default();
        let at = |degrees: f64| settles(&tyre, degrees.to_radians(), 0., 0.9);
        assert!((at(1.) / (tyre.corners * 1_f64.to_radians()) - 1.).abs() < 0.1);
        assert!(at(4.) < 0.75 * 0.9 && at(8.) > at(4.));
        // Off-road tyres hold most at 10 to 18 degrees.
        assert!(at(9.) < 0.89 && at(18.) > 0.899);
    }
    #[test]
    fn a_rider_knows_the_angle_for_a_force() {
        let tyre = Tyre {
            cambers: 0.9,
            ..Tyre::default()
        };
        for (share, lean) in [(0.5, 0.), (0.7, 0.4), (-0.6, -0.5), (0.1, 0.3)] {
            let angle = Rubber::angle(&tyre, share, f64::tan(lean), 0.9);
            let holds = settles(&tyre, angle, f64::sin(lean), 0.9);
            assert!((holds - share).abs() < 0.03, "{share} {lean}: {holds}");
        }
    }
    #[test]
    fn a_wheel_that_leans_holds_without_an_angle() {
        let tyre = Tyre {
            cambers: 0.9,
            ..Tyre::default()
        };
        // It leans to the left and pushes the ground to the right.
        let force = settles(&tyre, 0., -(20_f64.to_radians().sin()), 1.2);
        assert!((-0.34..-0.25).contains(&force), "{force}");
    }
    #[test]
    fn the_force_builds_up_over_the_relaxation_length() {
        let tyre = Tyre::default();
        let (h, speed) = (1. / 240., 12.);
        let mut bent = [0.; 2];
        let steps = (tyre.relaxes / (h * speed)).round() as usize;
        for _ in 0..steps {
            let mut r = Rubber::new(&tyre, bent, speed, 0., [GRAVITY, h]);
            r.bends([0., 0.01 * speed], 0.9, h);
            bent = r.bent();
        }
        let share = bent[1] / (0.01 * tyre.relaxes);
        assert!((share - 0.63).abs() < 0.06, "{share}");
    }
}
