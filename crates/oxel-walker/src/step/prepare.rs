//! Where the first step goes, which way to turn and how hard to brake, both soles still down.
use super::limit;
use crate::person::{Person, between, dot2, heading, len, mixes, nears, smooth};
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
    /// Side of the last quick change of direction, until the filtered heading has caught up.
    #[serde(skip)]
    pub swing: f64,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy)]
pub(crate) struct Start {
    pub foot: usize,
    pub phase: f64,
}

impl Start {
    // At first the pressure moves *towards* the foot about to swing (J Physiol 437, 1991).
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

    /// Keep looking round the chosen shoulder even if the stick crosses from -π to π.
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
    /// Start with the weight on both boots, for somebody who has just got up.
    pub(crate) fn sets_off(&mut self) {
        if self.wish != [0.; 2] {
            let gap = between(self.yaw, self.aim);
            if self.intent.face.is_none() && gap.abs() > BEHIND {
                self.prep.pivot = gap.signum();
            }
            self.first_step();
        }
    }
    fn first_step(&mut self) {
        let foot = self.opens();
        self.prep.first = Some(Start { foot, phase: 0. });
    }
    /// The foot of the first step. Whoever has to turn round opens the turn with the inner foot.
    fn opens(&self) -> usize {
        let gap = between(self.yaw, self.aim);
        if self.intent.face.is_some() || gap.abs() < 0.5 * PI {
            return self.behind();
        }
        let pivot = self.prep.pivot;
        usize::from(if pivot == 0. { gap } else { pivot } < 0.)
    }
    pub(super) fn choose(&mut self, was: [f64; 2]) {
        // Whoever has the boots under them again walks while the arms still settle.
        let falls = self.fall.as_ref().is_some_and(|f| !f.supported());
        if self.floating || falls {
            self.prep = Preparation::default();
            return;
        }
        let want = len(self.wish);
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
            // Left or right wins. Straight back, turn over the foot that lands next.
            let [a, b] = self.feet;
            let right = if a.down == b.down {
                b.time > a.time
            } else {
                a.down
            };
            self.prep.pivot = if gap.abs() < PI - 0.075 {
                gap.signum()
            } else if right {
                1.
            } else {
                -1.
            };
        }
        let both = self.feet.iter().all(|f| f.down);
        if want < 0.05 || self.intent.jump || self.spring.is_some() || !both {
            self.prep.first = None;
        } else if len(was) < 0.05 && self.speed_over_ground() < 0.18 {
            self.first_step();
        }
    }

    pub(super) fn prepare(&mut self, rel: [f64; 2], speed: f64, h: f64) {
        self.prep.since += h;
        let tracked = self.prep.aimed.get_or_insert(self.aim);
        *tracked = between(0., *tracked + between(*tracked, self.aim) * nears(h, 0.06));
        if let Some(s) = &mut self.prep.first {
            // A short double support. The force already acts during it.
            s.phase = (s.phase + h / if self.run { 0.095 } else { 0.19 }).min(1.);
        }
        if !self.run || !self.grounded() || self.prep.braking > 0.1 || self.wish == [0.; 2] {
            self.prep.launch = 0.;
        }
        let error = [0, 1].map(|k| self.wish[k] - rel[k]);
        let against = -dot2(error, rel) / speed.max(1e-6);
        let brake = smooth((speed - 0.4) / 2.2) * smooth(against / 1.7);
        self.prep.braking += (brake - self.prep.braking) * nears(h, 0.082);
        // A posture to push from: the acceleration still has to come through the boots.
        let grip = self.habit.margin * self.hold.max(0.) * self.gravity;
        let strength = self.build.drive * self.build.mass / self.mass();
        let ask = limit(error.map(|d| d / 0.15), strength.min(grip));
        self.prep.push = mixes(self.prep.push, ask, nears(h, 0.04));
    }

    /// Fraction of the load to put on the heel in addition to its half.
    pub(super) fn heel(&self, yaw: f64) -> f64 {
        let Some(start) = self.prep.first else {
            return 0.;
        };
        0.31 * start.back() * dot2(heading(yaw), self.wish) / len(self.wish).max(1e-6)
    }

    /// With the goal behind, stop on the new line, or the turn ends in a wide arc.
    pub(super) fn brake_to_turn(&self, rel: [f64; 2], speed: f64, normal: [f64; 2]) -> [f64; 2] {
        let want = len(self.wish);
        if speed < 0.1 || want < 0.1 {
            return normal;
        }
        let facing = self.wish.map(|w| w / want);
        let into = -dot2(rel, facing);
        let square = smooth((into / speed - 0.65) / 0.22);
        if square <= 0. {
            return normal;
        }
        // Commit strongly to the braking steps before pushing off the other way.
        let brake = 1.06 * self.stops(speed);
        let need = brake.min((want + into) / 0.12);
        let (blow, wade, _) = self.around();
        let mass = self.mass();
        let ask = [0, 1].map(|k| {
            let aside = rel[k] + into * facing[k];
            need * facing[k] - aside / 0.16 - (blow[2 * k] + wade[2 * k]) / mass
        });
        mixes(normal, limit(ask, brake.min(self.build.drive)), square)
    }
}
