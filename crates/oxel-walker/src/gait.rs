//! How people step: length, pace and share of time on the ground against speed
//! and weight. Speeds in m/s, times in s, `weight` is gravity over that of the
//! Earth.
use oxel_systems::GRAVITY;

/// Speed at which people change from a walk to a run: 2.06 m/s on Earth
/// (Hreljac 1993), and less where they weigh less (Kram, Domingo and Ferris
/// 1997, fit of Carr and McGee 2009).
pub fn walk_to_run(weight: f64) -> f64 {
    2.05 * weight.max(0.02).powf(0.29)
}

/// The slowest walk that the fit below holds for, m/s.
const SLOWEST: f64 = 0.25;

/// Metres from one step to the next of somebody who goes at `pace`, in a hurry or not.
pub(crate) fn covers(pace: f64, weight: f64, hurry: bool) -> f64 {
    let v = pace.max(SLOWEST);
    let gait = if v > walk_to_run(weight) {
        Gait::run(v, weight, hurry)
    } else {
        Gait::walk(v, weight)
    };
    v * gait.step
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gait {
    pub run: bool,
    /// From one foot landing to the other landing.
    pub step: f64,
    /// How long a foot stays on the ground.
    pub contact: f64,
}

impl Gait {
    /// Brake over the foot in front for part of what would have been
    /// a flight. The time between successive steps is unchanged.
    pub(crate) fn braking(mut self, share: f64) -> Self {
        self.contact += 0.47 * share * (self.step - self.contact);
        self
    }

    /// Step length over steps a minute stays the same (Sekiya and Nagasaki
    /// 1998). Share of the stride on the ground, and both against weight:
    /// Donelan and Kram 1997, 0.25 to 1.9 m/s and a quarter to all of the weight.
    pub fn walk(speed: f64, weight: f64) -> Self {
        let v = speed.clamp(SLOWEST, 2.6);
        let w = weight.clamp(0.1, 1.5);
        let step = 0.625 * w.powf(0.09) / v.sqrt();
        let share = (0.60 + 0.052 / v.max(0.3) - 0.07 * (1. - w)).clamp(0.53, 0.77);
        Self {
            run: false,
            step,
            contact: 2. * share * step,
        }
    }
    /// Contact and flight: between the 47 runners of Ekizos, Santuz and
    /// Arampatzis 2021, 2.5 to 5 m/s, and the 115 of Patoz et al. 2022, 2.5 to
    /// 3.6 m/s. Against weight: Donelan and Kram 2000.
    ///
    /// Where they weigh little, people who are not in a hurry lope: they leap
    /// higher and take fewer, longer steps (Hewes, Spady and Harris 1966).
    pub fn run(speed: f64, weight: f64, hurry: bool) -> Self {
        let v = speed.clamp(1.2, 9.);
        let w = weight.clamp(0.03, 1.5);
        let contact = (0.52 * v.powf(-0.623)).min(0.36) * w.powf(0.085);
        let mut flight = (0.135 - 0.5 * (-v / 1.15).exp()).max(0.03) * w.powf(-0.35);
        let loose = ((0.5 - w) / 0.25).clamp(0., 1.);
        if !hurry && loose > 0. {
            let rise = 0.015 + 0.025 * v;
            let lope = (8. * rise / (GRAVITY * w)).sqrt();
            flight = flight.max(loose * lope);
        }
        Self {
            run: true,
            step: contact + flight,
            contact,
        }
    }
    /// Speed upwards at which a runner leaves the ground.
    pub fn leap(self, gravity: f64) -> f64 {
        0.5 * gravity * (self.step - self.contact).max(0.)
    }
}
