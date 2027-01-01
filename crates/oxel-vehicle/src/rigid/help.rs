//! The choice belongs to the driver. Only the pedal history belongs to the vehicle.
use super::Controls;
use crate::build::{Aids, Equipment};

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrivingHelp {
    /// Direct steering and pedals, with the usual mechanical limits.
    Off,
    /// Only systems fitted to this build.
    Some,
    /// Also let a driver manage slip and steering. Motorcycles always use a rider.
    #[default]
    Full,
}
impl DrivingHelp {
    pub(super) fn abs(self, aids: &Aids) -> bool {
        self == Self::Full || self == Self::Some && aids.fitted != Equipment::Mechanical
    }
    pub(super) fn traction(self, aids: &Aids) -> bool {
        self == Self::Full || self == Self::Some && aids.fitted == Equipment::Traction
    }
    /// The share of the pedal by which the gears change. A foot says itself how much it wants.
    pub(super) fn shifts(self, keys: bool, aids: &Aids) -> f64 {
        if self == Self::Full && keys {
            aids.unhurried
        } else {
            1.
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Pedal {
    left: f64,
    pressed: bool,
    override_held: bool,
}
impl Pedal {
    /// Count edges in simulation time, never repeats from the keyboard. A second
    /// press lasts until the driver comes off the floor, even past the tap window.
    pub(super) fn read(&mut self, c: &mut Controls, aids: &Aids, dt: f64) {
        if c.throttle < 0. || c.help == DrivingHelp::Off {
            *self = Self::default();
        } else {
            self.left = (self.left - dt).max(0.);
            if c.throttle <= aids.lifted {
                self.pressed = false;
            }
            if c.throttle < aids.floor {
                self.override_held = false;
            } else if !self.pressed {
                self.pressed = true;
                self.override_held = self.left > 0.;
                self.left = if self.override_held {
                    0.
                } else {
                    aids.double_tap
                };
            }
        }
        if self.override_held || c.handbrake {
            c.help = DrivingHelp::Off;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DrivingHelp::*, *};

    #[test]
    fn two_distinct_full_presses_give_control_until_lift() {
        let mut pedal = Pedal::default();
        let mut read = |dt, throttle| {
            let mut c = Controls {
                throttle,
                ..Controls::default()
            };
            pedal.read(&mut c, &Aids::default(), dt);
            c.help
        };
        assert_eq!(read(0.01, 1.), Full);
        assert_eq!(read(0.04, 0.9), Full);
        assert_eq!(read(0.04, 1.), Full);
        assert_eq!(read(0.06, 0.), Full);
        assert_eq!(read(0.06, 1.), Off);
        assert_eq!(read(1., 1.), Off);
        assert_eq!(read(0.01, 0.8), Full);
        assert_eq!(read(0.01, 0.), Full);
        assert_eq!(read(0.01, 1.), Full);
        assert_eq!(read(0.01, 0.), Full);
        assert_eq!(read(0.5, 1.), Full);
    }

    #[test]
    fn a_second_press_outlasts_either_brake() {
        for rear in [true, false] {
            let mut pedal = Pedal::default();
            for (throttle, braking, expected) in [
                (1., false, Full),
                (0., false, Full),
                (1., false, Off),
                (1., true, Off),
                (1., false, Off),
                (0.5, false, Full),
            ] {
                let mut c = Controls {
                    throttle,
                    brake: braking && !rear,
                    handbrake: braking && rear,
                    ..Controls::default()
                };
                pedal.read(&mut c, &Aids::default(), 0.05);
                assert_eq!(c.help, expected);
            }
        }
    }

    #[test]
    fn some_keeps_only_factory_brakes_and_traction() {
        use crate::fleet;
        for (build, abs, traction) in [
            (fleet::buggy(), false, false),
            (fleet::rally(), false, false),
            (fleet::sixwheeler(), false, false),
            (fleet::motorcycle(), true, false),
            (fleet::pickup(), true, true),
            (fleet::sedan(), true, true),
        ] {
            assert_eq!(Some.abs(&build.aids), abs);
            assert_eq!(Some.traction(&build.aids), traction);
            assert!(!Off.abs(&build.aids) && !Off.traction(&build.aids));
            assert!(Full.abs(&build.aids) && Full.traction(&build.aids));
        }
    }
}
