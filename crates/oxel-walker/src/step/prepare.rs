//! Where the first step will go, which way to turn and how hard to brake.
//! The weight can shift while both soles are still on the ground.
use super::{limit, smooth};
use crate::person::{Person, between, heading};
use std::f64::consts::{PI, TAU};

/// From here on the goal is behind the back, rad.
const BEHIND: f64 = 0.75 * PI;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default)]
pub(crate) struct Preparation {
    pub first: Option<Start>,
    /// Sign of a turn started with the goal behind the back.
    pub pivot: f64,
    /// Seconds since choosing a new heading.
    pub since: f64,
    /// How hard to sit into a stop or a cut.
    pub braking: f64,
    /// Active first push-off step of a standing run start, 0 to 1.
    pub launch: f64,
    /// The pull they expect at the next footfall, m/s².
    pub push: [f64; 2],
    /// Yaw of the shoulders relative to the hips and its rate of change.
    pub shoulders: [f64; 2],
    /// Time-filtered heading used to detect rapid direction changes at any tick rate.
    pub aimed: Option<f64>,
    /// Side of the last quick change of direction, until the filtered heading
    /// has caught up with it. A steady turn is one change and not many.
    #[serde(skip)]
    pub swing: f64,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy)]
pub(crate) struct Start {
    pub foot: usize,
    pub phase: f64,
}

impl Start {
    // At first the pressure moves *towards* the foot about to swing and
    // backwards, then across to the other foot (J Physiol 437, 1991).
    fn back(self) -> f64 {
        (PI * self.phase.clamp(0., 1.)).sin()
    }
    pub fn shares(self, run: bool) -> [f64; 2] {
        let (gain, peak, span) = if run {
            (0.18, 0.28, 0.58)
        } else {
            (0.16, 0.31, 0.69)
        };
        let swing =
            (0.5 + gain * smooth(self.phase / peak)) * (1. - smooth((self.phase - peak) / span));
        let mut both = [1. - swing; 2];
        both[self.foot] = swing;
        both
    }
}

impl Preparation {
    pub(crate) fn valid(&self) -> bool {
        self.first
            .is_none_or(|s| s.foot < 2 && (0.0..=1.).contains(&s.phase))
            && [-1., 0., 1.].contains(&self.pivot)
            && [-1., 0., 1.].contains(&self.swing)
            && self.since.is_finite()
            && self.since >= 0.
            && (0.0..=1.).contains(&self.braking)
            && (0.0..=1.).contains(&self.launch)
            && self
                .push
                .into_iter()
                .chain(self.shoulders)
                .all(f64::is_finite)
            && self.aimed.is_none_or(f64::is_finite)
    }

    /// Keep looking round the chosen shoulder even if the stick crosses
    /// the line between -π and π while the hips are still facing ahead.
    pub fn angle(&self, from: f64, to: f64) -> f64 {
        let a = between(from, to);
        if a.abs() > 0.78 * PI && self.pivot * a < 0. {
            a + self.pivot * TAU
        } else {
            a
        }
    }
}

impl Person {
    /// Start a walk with the weight on both boots, for somebody who has just got up and
    /// already wants to go on.
    pub(crate) fn sets_off(&mut self) {
        if self.wish != [0.; 2] {
            let gap = between(self.yaw, self.aim);
            if self.intent.face.is_none() && gap.abs() > BEHIND {
                self.prep.pivot = gap.signum();
            }
            self.prep.first = Some(Start {
                foot: self.opens(),
                phase: 0.,
            });
        }
    }
    /// The foot of the first step. Whoever has to turn round for it opens the turn with the
    /// inner foot. The outer one would have to go round the leg that they stand on.
    fn opens(&self) -> usize {
        let gap = between(self.yaw, self.aim);
        if self.intent.face.is_some() || gap.abs() < 0.5 * PI {
            return self.behind();
        }
        let turn = if self.prep.pivot == 0. {
            gap
        } else {
            self.prep.pivot
        };
        usize::from(turn < 0.)
    }
    pub(super) fn choose(&mut self, was: [f64; 2]) {
        // Whoever has the boots under them again walks while the arms still settle.
        let falls = self.fall.as_ref().is_some_and(|f| !f.supported());
        if self.floating || falls {
            self.prep = Preparation::default();
            return;
        }
        let want = self.wish[0].hypot(self.wish[1]);
        let gap = between(self.yaw, self.aim);
        let tracked = *self.prep.aimed.get_or_insert(self.aim);
        let lag = between(tracked, self.aim);
        if lag.abs() < 0.2 {
            self.prep.swing = 0.;
        } else if lag.abs() > 0.45 && self.prep.swing != lag.signum() {
            self.prep.since = 0.;
            self.prep.pivot = 0.;
            self.prep.swing = lag.signum();
        }
        if self.intent.face.is_some() || gap.abs() < 0.4 || want < 0.05 {
            self.prep.pivot = 0.;
        } else if self.prep.pivot == 0. && gap.abs() > BEHIND {
            // A definite left or right command wins. Straight back, turn
            // over the outside foot, the one that will land next.
            let [a, b] = self.feet;
            let right_next = if a.down == b.down {
                b.time > a.time
            } else {
                a.down
            };
            self.prep.pivot = if gap.abs() < PI - 0.075 {
                gap.signum()
            } else if right_next {
                1.
            } else {
                -1.
            };
        }
        if want < 0.05
            || self.intent.jump
            || self.spring.is_some()
            || !self.feet.iter().all(|f| f.down)
        {
            self.prep.first = None;
        } else if was[0].hypot(was[1]) < 0.05 && self.speed_over_ground() < 0.18 {
            self.prep.first = Some(Start {
                foot: self.opens(),
                phase: 0.,
            });
        }
    }

    pub(super) fn prepare(&mut self, rel: [f64; 2], speed: f64, h: f64) {
        self.prep.since += h;
        let tracked = self.prep.aimed.get_or_insert(self.aim);
        *tracked = between(
            0.,
            *tracked + between(*tracked, self.aim) * -(-h / 0.06).exp_m1(),
        );
        if let Some(s) = &mut self.prep.first {
            // A short double support. The force already acts during it.
            s.phase = (s.phase + h / if self.run { 0.095 } else { 0.19 }).min(1.);
        }
        if !self.run || !self.grounded() || self.prep.braking > 0.1 || self.wish == [0.; 2] {
            self.prep.launch = 0.;
        }
        let error = [0, 1].map(|k| self.wish[k] - rel[k]);
        let against = -(error[0] * rel[0] + error[1] * rel[1]) / speed.max(1e-6);
        let brake = smooth((speed - 0.4) / 2.2) * smooth(against / 1.7);
        self.prep.braking += (brake - self.prep.braking) * -(-h / 0.082).exp_m1();
        // Prepare to push before landing. This is a posture, the real
        // acceleration still has to come through the boots.
        let grip = self.habit.margin * self.hold.max(0.) * self.gravity;
        let strength = self.build.drive * self.build.mass / self.mass();
        let ask = limit(error.map(|d| d / 0.15), strength.min(grip));
        let share = -(-h / 0.04).exp_m1();
        for (now, goal) in self.prep.push.iter_mut().zip(ask) {
            *now += (goal - *now) * share;
        }
    }

    /// Fraction of the load to put on the heel in addition to its half.
    pub(super) fn heel(&self, yaw: f64) -> f64 {
        let Some(start) = self.prep.first else {
            return 0.;
        };
        let [x, z] = heading(yaw);
        let [a, b] = self.wish;
        0.31 * start.back() * (x * a + z * b) / a.hypot(b).max(1e-6)
    }

    /// With the goal behind, braking along the travel direction alone
    /// would leave even a tiny sideways error steering us in a wide arc.
    /// Stop on the new line and damp the speed across it.
    pub(super) fn brake_to_turn(&self, rel: [f64; 2], speed: f64, normal: [f64; 2]) -> [f64; 2] {
        let [x, z] = self.wish;
        let want = x.hypot(z);
        if speed < 0.1 || want < 0.1 {
            return normal;
        }
        let facing = self.wish.map(|w| w / want);
        let into = -(rel[0] * facing[0] + rel[1] * facing[1]);
        let square = smooth((into / speed - 0.65) / 0.22);
        if square <= 0. {
            return normal;
        }
        // Commit strongly to the braking steps before pushing off the other way.
        let brake = 1.06 * self.stops(speed);
        let need = brake.min((want + into) / 0.12);
        let (blow, wade, _) = self.around();
        let mass = self.mass();
        let along = [0, 1].map(|k| {
            let aside = rel[k] + into * facing[k];
            need * facing[k] - aside / 0.16 - (blow[2 * k] + wade[2 * k]) / mass
        });
        let at = limit(along, brake.min(self.build.drive));
        [0, 1].map(|k| normal[k] + square * (at[k] - normal[k]))
    }
}
