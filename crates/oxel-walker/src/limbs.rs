//! Trunk, arms, hands and head of somebody on foot. They do what people in motion
//! capture do over a stride, and hang on the body as real ones: what the chest goes
//! through, a start, a stop, a landing or a push, swings them out, and muscles bring
//! them back. Nothing here moves the body, it only shows.
use crate::{
    person::*,
    stride::{GAITS, Mix},
};
use oxel_systems::{math::*, params, params::unit};
use std::f64::consts::{PI, TAU};

params! {
    /// How loose and how lively the upper body is.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct Manner {
        /// Pace at which muscles bring an arm back.
        pub hold: f64 = 7.5, "arms are held" [3.0..=25., "rad/s", 0.5];
        /// How much of a full stop the muscles put to the swing of an arm.
        pub damp: f64 = 0.42, "arms calm down" [0.1..=1.5, unit::PERCENT, 0.02];
        /// From the shoulder to where an arm swings as if it were a point.
        pub arm: f64 = 0.45, "arm swings as if" [0.2..=1.5, unit::CENTIMETRE, 0.01];
        /// How much wider the arms of a walker swing than those in the capture, who walked
        /// through a studio. On the street a shoulder swings over 30 degrees (Murray et
        /// al. 1967).
        pub swing: f64 = 2., "arm swing, walk" [0.0..=4., "", 0.1];
        /// The same for a runner.
        pub swing_run: f64 = 1., "arm swing, run" [0.0..=2., "", 0.05];
        /// How much wider the arms swing for each m/s beyond the speed of the capture.
        pub wider: f64 = 0.55, "swing grows, walk" [0.0..=1.5, "s/m", 0.05];
        /// The same for a runner.
        pub wider_run: f64 = 0.12, "swing grows, run" [0.0..=0.5, "s/m", 0.02];
        /// Time to go over from one way of going to another.
        pub change: f64 = 0.16, "changes gait in" [0.03..=1., "s", 0.01];
        /// Time to go over from one posture of the arms to another.
        pub quick: f64 = 0.11, "changes posture in" [0.02..=0.6, "s", 0.01];
        /// Time to go down into a crouch and to come up again.
        pub stoop: f64 = 0.2, "crouches in" [0.05..=1., "s", 0.01];
        /// How far the hips go to the side of the leg that stands, in a walk.
        pub rocks: f64 = 0.02, "hips sway, walk" [0.0..=0.08, unit::CENTIMETRE, 0.002];
        /// The same in a run.
        pub rocks_run: f64 = 0.008, "hips sway, run" [0.0..=0.05, unit::CENTIMETRE, 0.002];
        /// Room that clothes take under the arms.
        pub clothes: f64 = 0.04, "arms out" [0.0..=0.6, unit::DEGREE, 0.01];
        /// Time for the head to turn.
        pub glance: f64 = 0.2, "looks around in" [0.05..=1., "s", 0.01];
        /// How far the head turns against the body.
        pub neck: f64 = 1.05, "head turns" [0.2..=1.4, unit::DEGREE, 0.05];
        /// Share of a look up or down that the eyes take, and not the neck.
        pub eyes: f64 = 0.4, "eyes nod for the head" [0.0..=0.6, unit::PERCENT, 0.05];
        /// How far up somebody looks who watches the way.
        pub down: f64 = -0.1, "looks up on the way" [-0.6..=0.4, unit::DEGREE, 0.02];
        /// Bend of the fingers at rest, all joints of a finger together.
        pub grip: f64 = 0.7, "fingers bent" [0.0..=2.5, unit::DEGREE, 0.05];
        /// The same in a run.
        pub fist: f64 = 2.4, "fingers bent, run" [0.0..=3.5, unit::DEGREE, 0.05];
    }
}

/// An arm: the upper arm forward and outward from hanging down along the chest, the
/// bend of the elbow, and how far that turns the hand inward. Radians.
pub(crate) type Arm = [f64; 4];

/// The upper body for one picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Hold {
    /// Pelvis and chest: to the left, and with the left side up. Then the trunk forward.
    pub hips: f64,
    pub tip: f64,
    pub breast: f64,
    pub lean: f64,
    pub bow: f64,
    pub arms: [Arm; 2],
    /// Where the head looks: to the left of the body, and up.
    pub look: [f64; 2],
    /// Bend of each finger of both hands from the thumb on.
    pub grips: [[f64; 5]; 2],
}
impl Hold {
    pub fn blend(&self, to: &Self, s: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * s;
        Self {
            hips: mix(self.hips, to.hips),
            tip: mix(self.tip, to.tip),
            breast: mix(self.breast, to.breast),
            lean: mix(self.lean, to.lean),
            bow: mix(self.bow, to.bow),
            arms: std::array::from_fn(|i| {
                std::array::from_fn(|k| mix(self.arms[i][k], to.arms[i][k]))
            }),
            look: [mix(self.look[0], to.look[0]), mix(self.look[1], to.look[1])],
            grips: std::array::from_fn(|i| {
                std::array::from_fn(|k| mix(self.grips[i][k], to.grips[i][k]))
            }),
        }
    }
}

/// The last two slots in old snapshots held the landing and fall.
const POSTURES: usize = 5;
const POSED: [Arm; 3] = [
    // A jump from the stand swings both arms back and then up in front (Lees, Vanrenterghem
    // and De Clercq 2004). Those who do not jump for a record stop at the chest.
    [-0.95, 0.16, 0.4, 0.1],
    [0.95, 0.2, 1.05, 0.25],
    [0.12, 0.3, 0.6, 0.15],
];
/// The arms of somebody who crouches.
const CROUCHED: Arm = [0.45, 0.14, 0.75, 0.3];

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub(crate) struct Limbs {
    pub mix: Mix,
    /// Where in the stride arms and trunk are. It follows the feet without a jump.
    phase: f64,
    /// Share of each posture, and how fast it changes.
    postures: [[f64; 2]; POSTURES],
    /// How deep they crouch, 0 to 1, and how fast that changes.
    pub stoop: [f64; 2],
    /// How far each arm is off from what it should do, and how fast it goes there: ahead,
    /// out, elbow.
    off: [[[f64; 2]; 3]; 2],
    /// Velocity of the chest in the last tick.
    pub(crate) was: Vec3,
    look: [[f64; 2]; 2],
    /// Reserved for compatibility with earlier WALK files.
    landed: f64,
}
impl Default for Limbs {
    fn default() -> Self {
        Self {
            mix: [0.; 5],
            phase: 0.,
            postures: [[0.; 2]; POSTURES],
            stoop: [0.; 2],
            off: [[[0.; 2]; 3]; 2],
            was: [0.; 3],
            look: [[0.; 2]; 2],
            landed: 9.,
        }
    }
}

/// Move a value towards a goal as a spring that does not swing over, exactly for any step.
fn follow([x, v]: &mut [f64; 2], goal: f64, time: f64, h: f64) {
    let w = 2. / time;
    let (off, fade) = (*x - goal, (-w * h).exp());
    let push = (*v + w * off) * h;
    *x = goal + (off + push) * fade;
    *v = (*v - w * push) * fade;
}
fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Person {
    /// The ways of going that there are now, by the speed over the ground.
    fn goes(&self) -> Mix {
        let [x, z] = [0, 2].map(|k| self.velocity[k] - self.carried[k]);
        let ([fx, fz], [lx, lz]) = (heading(self.yaw), side(self.yaw, 0));
        let (ahead, left) = (x * fx + z * fz, x * lx + z * lz);
        let speed = ahead.hypot(left);
        if speed < 1e-3 {
            return [0.; 5];
        }
        let moves = smooth(speed / 0.5);
        let (cos, sin) = (ahead / speed, left / speed);
        let front = moves * cos.max(0.).powi(2);
        let brisk = smooth((speed - 0.75) / 0.4);
        if self.run {
            return [
                0.,
                0.,
                front,
                moves * cos.min(0.).powi(2),
                moves * sin * sin,
            ];
        }
        [
            front * (1. - brisk),
            front * brisk,
            0.,
            moves * cos.min(0.).powi(2),
            moves * sin * sin,
        ]
    }

    /// How far the hips are over the foot that stands, m to the left (Orendurff et al. 2004).
    pub(crate) fn rocks(&self) -> f64 {
        let l = &self.limbs;
        let [slow, brisk, run, back, _] = l.mix;
        let (walks, runs) = (self.manner.rocks, self.manner.rocks_run);
        // The middle of a stand comes that long after the landing.
        let sways = (slow + brisk + back) * walks * (TAU * (l.phase - 0.3)).cos()
            + run * runs * (TAU * (l.phase - 0.13)).cos();
        if self.floating || self.fall.is_some() {
            0.
        } else {
            sways
        }
    }

    /// Let trunk, arms and head go on for `h` seconds.
    pub(crate) fn loosen(&mut self, h: f64) {
        let manner = self.manner;
        let goes = self.goes();
        let grounded = self.grounded();
        let l = &mut self.limbs;
        let share = -(-h / manner.change).exp_m1();
        for (now, goal) in l.mix.iter_mut().zip(goes) {
            *now += (goal - *now) * share;
        }
        // The arms keep their own time and follow that of the feet.
        let late = between(l.phase * TAU, self.phase * TAU) / TAU;
        l.phase = (l.phase + late * -(-h / 0.05).exp_m1()).rem_euclid(1.);

        self.airborne = !grounded && !self.floating && self.fall.is_none();
        let jump = self.spring.map(|s| usize::from(s.speed > 0.));
        let flies = self.airborne && !self.run;
        let goal: [f64; POSTURES] = [
            f64::from(u8::from(jump == Some(0) && !self.run)),
            f64::from(u8::from(jump == Some(1) && !self.run)),
            f64::from(u8::from(flies)),
            0.,
            0.,
        ];
        for (now, goal) in l.postures.iter_mut().zip(goal) {
            follow(now, goal, manner.quick, h);
        }
        let low = f64::from(u8::from(self.intent.crouch && !self.floating)).max(if self.floating {
            0.
        } else {
            self.roof
        });
        let (low, time) = match self.heave.filter(|_| !self.floating) {
            Some([down, _]) => (down / SQUAT, 0.7 * manner.stoop),
            None => (low, manner.stoop),
        };
        follow(&mut l.stoop, low, time, h);
        let [share, bow] = &mut self.heaves;
        follow(
            share,
            f64::from(u8::from(self.heave.is_some())),
            manner.stoop,
            h,
        );
        if let Some([_, back]) = self.heave {
            // From a posture that is not theirs yet it does not have to come.
            if share[0] < 0.02 {
                *bow = [back, 0.];
            }
            follow(bow, back, 0.7 * manner.stoop, h);
        }

        // What the chest goes through, along itself.
        let v = self.velocity;
        let felt = scale(sub(v, l.was), 1. / h);
        l.was = v;
        let ([fx, fz], [lx, lz]) = (heading(self.yaw), side(self.yaw, 0));
        let limit = |a: f64| a.clamp(-40., 40.);
        let (ahead, left, up) = (
            limit(felt[0] * fx + felt[2] * fz),
            limit(felt[0] * lx + felt[2] * lz),
            limit(felt[1]),
        );
        let runs = l.mix[2];
        let hold = manner.hold * (1. + 0.8 * runs + 0.7 * self.prep.braking);
        let calm = [hold * hold, 2. * manner.damp * hold];
        let arms = l.arms(&manner, [0.; 5]);
        for i in 0..2 {
            let out = if i == 0 { 1. } else { -1. };
            let [pitch, away, elbow, _] = arms[i];
            // An arm is a pendulum on the shoulder and lags behind it. One that is up feels
            // the ground come: a landing pulls it down, a fall lets it rise.
            let forces = [
                -(ahead * pitch.cos() + up * pitch.sin()) / manner.arm,
                -(out * left * away.cos() + up * away.sin()) / manner.arm,
                -0.6 * (up * (pitch + elbow).sin() + ahead * (pitch + elbow).cos()) / manner.arm,
            ];
            for ([x, v], force) in l.off[i].iter_mut().zip(forces) {
                *v = (*v + h * (force - calm[0] * *x)) / (1. + h * calm[1]);
                *x += h * *v;
                if x.abs() > 0.9 {
                    *x = x.clamp(-0.9, 0.9);
                    *v = 0.;
                }
            }
        }

        // The eyes go first, the body follows them. Who only looks out of a camera behind
        // the person tells nobody where to look.
        let goal = match self.intent.face {
            Some(_) => [
                between(self.yaw, self.aim),
                (1. - manner.eyes) * self.intent.gaze,
            ],
            None => {
                let t = self.idle + 7. * self.prints as f64;
                // Now and then somebody who stands looks around.
                let around = (2.2 * (TAU * t / 11.).sin() * (TAU * t / 6.3).sin()).tanh();
                let ahead = self.wish != [0.; 2];
                let slope = (self.way.grade.atan() * 0.7).clamp(-0.5, 0.5);
                [
                    self.prep.angle(self.yaw, self.aim)
                        + if ahead { 0. } else { 0.55 * self.rest * around },
                    manner.down * if ahead { 1. } else { 1. - self.rest } + slope,
                ]
            }
        };
        let far = [manner.neck, 1.2];
        let glance = if self.wish == [0.; 2] {
            manner.glance
        } else {
            manner.glance.min(0.07)
        };
        for ((now, goal), far) in l.look.iter_mut().zip(goal).zip(far) {
            follow(now, goal.clamp(-far, far), glance, h);
        }
        if !self.floating && self.fall.is_none() {
            follow(&mut self.prep.shoulders, 0.55 * l.look[0][0], 0.05, h);
        }
    }

    /// How much a full run drives the limbs beyond the captured jog.
    pub(crate) fn sprint(&self) -> f64 {
        self.limbs.mix[2] * smooth((self.speed_over_ground() - 2.8) / 3.)
    }

    pub(crate) fn holds(&self) -> Hold {
        let (l, manner) = (&self.limbs, &self.manner);
        let size = l.sizes(manner, self.speed_over_ground());
        let sum = |of: &dyn Fn(usize) -> f64| -> f64 {
            let goes = (0..GAITS.len()).filter(|&i| l.mix[i] > 0.);
            goes.map(|i| l.mix[i] * of(i)).sum()
        };
        let turn = |wave: fn(&crate::stride::Gait) -> &crate::stride::Wave| {
            sum(&|i| wave(GAITS[i]).at(l.phase, size[i]))
        };
        let still = self.rest;
        let breath = self.exertion.breath();
        let work = self.wind_left.intensity(&self.effort).min(1.5);
        let tired = 1. - self.stamina();
        let sprint = self.sprint();
        let runs = l.mix[2];
        let mut arms = l.arms(manner, size);
        for (i, (arm, off)) in arms.iter_mut().zip(&l.off).enumerate() {
            // Set off with the arm opposite the swinging leg. On a cut,
            // open the elbows for balance without throwing the hands out.
            if let Some(start) = self.prep.first {
                let shift = (PI * start.phase).sin();
                arm[0] += if start.foot == i {
                    -0.19 * shift
                } else {
                    0.19 * shift
                };
                arm[2] += 0.17 * shift;
            }
            // A stronger backswing opens the elbow behind the hip. On
            // the way forward the elbow folds and the fist comes up.
            let drive = (arm[0] + 0.396) * sprint;
            arm[0] += 0.58 * drive + 0.13 * sprint - 0.09 * tired;
            arm[1] += 0.12 * self.prep.braking + 0.06 * sprint;
            arm[2] += 0.38 * drive - 0.19 * sprint - 0.32 * tired * runs;
            arm[3] -= 0.10 * sprint;
            for (angle, [more, _]) in arm.iter_mut().zip(off) {
                *angle += more;
            }
            arm[0] = arm[0].clamp(-1.1, 2.4);
            arm[1] = arm[1].clamp(0.06, 1.8);
            arm[2] = arm[2].clamp(0.08, 2.45);
        }
        let (idle, fist) = (manner.grip, manner.fist);
        let open = l.postures[2][0].clamp(0., 1.);
        let mut look = l.look.map(|[x, _]| x);
        let nod = (2. * TAU * l.phase).sin();
        look[1] += (0.009 * runs + 0.024 * sprint + 0.022 * tired * runs) * nod
            - 0.05 * sprint
            - 0.14 * tired;
        Hold {
            hips: turn(|g| &g.hips),
            tip: turn(|g| &g.tip),
            breast: turn(|g| &g.breast) * (1. + 0.12 * sprint) + self.prep.shoulders[0],
            lean: turn(|g| &g.lean),
            // The lean of the trunk comes from the forces. Only its nod is taken from here.
            bow: sum(&|i| GAITS[i].bow.at(l.phase, size[i]) - GAITS[i].bow.at(l.phase, 0.))
                + (0.012 * still + 0.017 * work + 0.020 * tired) * breath
                + 0.12 * tired
                + 0.021 * sprint * nod,
            arms,
            look,
            grips: std::array::from_fn(|i| {
                std::array::from_fn(|finger| {
                    let own = finger as f64 + 5. * i as f64;
                    let alive = 0.07 * (TAU * self.idle / (5.3 + 0.7 * own) + own).sin();
                    let curl = idle * (0.72 + 0.14 * finger as f64) + alive;
                    let curl = curl + (fist - curl) * runs;
                    curl + (0.35 - curl) * 0.7 * open
                })
            }),
        }
    }
    /// Speed along the surface, discounting the motion of a moving deck.
    pub fn speed_over_ground(&self) -> f64 {
        (self.velocity[0] - self.carried[0]).hypot(self.velocity[2] - self.carried[2])
    }
}

impl Limbs {
    /// How much somebody hangs in the air of a jump, and how deep they crouch, 0 to 1.
    pub fn flies(&self) -> f64 {
        self.postures[2][0].clamp(0., 1.)
    }
    pub fn crouches(&self) -> f64 {
        self.stoop[0].clamp(0., 1.)
    }
    /// How wide each gait swings at a speed.
    fn sizes(&self, manner: &Manner, speed: f64) -> [f64; 5] {
        std::array::from_fn(|i| {
            let more = speed - GAITS[i].speed;
            let wider = if i == 2 {
                manner.wider_run
            } else {
                manner.wider
            };
            (1. + wider * more).clamp(0.6, 1.5)
        })
    }
    /// Both arms without what swings them out, each gait as wide as `size` says.
    fn arms(&self, manner: &Manner, size: [f64; 5]) -> [Arm; 2] {
        // Hanging at ease.
        const EASE: Arm = [0.02, 0.1, 0.3, 0.1];
        let whole: f64 = self.mix.iter().sum();
        std::array::from_fn(|i| {
            let phase = self.phase + 0.5 * i as f64;
            let mut arm = EASE.map(|x| x * (1. - whole).max(0.));
            for (k, (gait, share)) in GAITS.iter().zip(self.mix).enumerate() {
                if share <= 0. {
                    continue;
                }
                let swing = size[k]
                    * if k == 2 {
                        manner.swing_run
                    } else {
                        manner.swing
                    };
                let waves = [&gait.pitch, &gait.out, &gait.elbow, &gait.inward];
                for (x, (wave, size)) in arm
                    .iter_mut()
                    .zip(waves.into_iter().zip([swing, size[k], size[k], size[k]]))
                {
                    *x += share * wave.at(phase, size);
                }
            }
            arm[1] += manner.clothes;
            let postures = POSED.iter().zip(self.postures);
            for (posture, [share, _]) in postures.chain([(&CROUCHED, [0.8 * self.stoop[0], 0.])]) {
                let share = share.clamp(0., 1.);
                for (x, goal) in arm.iter_mut().zip(posture) {
                    *x += (goal - *x) * share;
                }
            }
            arm
        })
    }
}
