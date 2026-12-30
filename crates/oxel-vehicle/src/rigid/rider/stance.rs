//! From a peg to a foothold. The choice of leg survives braking and a
//! change in spring load. The sole that bears is also the one drawn.
use super::*;
use oxel_systems::person::{
    ANKLE, BALL, HIP, PELVIS, Stature,
    boot::{self, Part, Soles},
};

/// The ball of a boot in the frame of the motorcycle. Interpolate from
/// the peg as the leg reaches out. The last few millimetres take load.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Foot {
    pub out: f64,
    pub pitch: f64,
    pub normal: Vec3,
    pub forward: Vec3,
}
impl Default for Foot {
    fn default() -> Self {
        Self {
            out: 0.,
            pitch: 0.,
            normal: Y,
            forward: Z,
        }
    }
}

/// Only a motorcycle needs this. The positions of the soles in a saved
/// rig let a rider take up the same stance on return.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stance {
    pub person: Stature,
    pub feet: [Foot; 2],
    /// Hips to the left on the seat, m.
    pub shift: f64,
    side: f64,
    rest: f64,
    level: f64,
    slope: f64,
    clear: f64,
    /// Travel to and from the pegs before easing the two ends.
    travel: [f64; 2],
    fitted: Option<Arc<Soles>>,
}

fn ease(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (1. + 2. * (1. - t))
}

fn ready(out: f64) -> f64 {
    ease(1. - (1. - out) * 0.5 / (2. * boot::LUG))
}

const SIDES: [f64; 2] = [1., -1.];
const BALL_AHEAD: f64 = BALL[2] - ANKLE[2];
/// The ankle sits this far behind the middle of the sole.
const BEHIND: f64 = boot::BEHIND;

/// Road and posture state passed into [`Stance::lean_on`].
pub(super) struct Support {
    pub speed: f64,
    pub steer: f64,
    pub lean: f64,
    pub falling: f64,
    pub slope: f64,
    pub level: f64,
    pub clear: f64,
}

impl Stance {
    fn fit(&mut self, r: &Rider) {
        let size = [r.sole, r.boot];
        self.fitted = (size != boot::SOLE).then(|| Arc::new(Soles::new(size)));
    }

    pub(super) fn stow(&mut self) {
        self.feet = [Foot::default(); 2];
        self.shift = 0.;
        self.side = 0.;
        self.rest = 0.;
        self.slope = 0.;
        self.travel = [0.; 2];
    }

    pub(super) fn braced(&self) -> f64 {
        ready(self.feet[0].out).max(ready(self.feet[1].out))
    }

    /// How much shorter the rider's leg is than the seat height demands.
    fn shortage(&self, r: &Rider, side: f64) -> f64 {
        let lift = if self.clear > 0. {
            (self.clear + r.foot[1]).max(0.)
        } else {
            0.
        };
        let drop = (side * r.foot[0] * self.slope.sin()).max(0.);
        (Stature::default().leg() - self.person.leg() + lift + drop).max(0.)
    }

    /// A shorter rider slides a hip towards the support side. The other
    /// thigh stays over the seat, keeping the machine between the legs.
    fn across(&self, r: &Rider, side: f64) -> f64 {
        (0.5 * r.boot + self.shortage(r, side)).min(HIP[0] + 0.5 * r.boot)
    }

    /// Plant near the peg with a short leg. A long one reaches farther
    /// forward and can stand farther out from the bike.
    fn place(&self, r: &Rider, side: f64) -> [f64; 2] {
        let short = self.shortage(r, side);
        [
            r.foot[0] - short.min(0.5 * r.boot),
            r.foot[2] - short.min(0.5 * r.sole),
        ]
    }

    /// Drop the hip through the angle required by the leg and seat heights.
    /// Allow part of the shortage to be taken up by raising the heel.
    pub(super) fn lean_on(&mut self, r: &Rider, s: Support, falls: &Topples, seat: Vec3) -> f64 {
        self.level = s.level;
        self.slope = s.slope;
        self.clear = s.clear;
        let near = ease(2. * (1. - s.speed / r.stands));
        if near == 0. {
            self.side = 0.;
            self.rest = 0.;
            return 0.;
        }
        // Explicit bar input can change sides. With the bars near centre
        // keep the chosen foot, favouring the uphill side on first approach.
        if s.steer.abs() > r.tips {
            self.side = s.steer.signum();
        } else if self.side == 0. {
            let off = s.lean - s.level;
            let lead = off + 0.25 * s.falling;
            self.side = if lead.abs() > r.leans_on || s.slope * lead > 0. {
                lead.signum()
            } else if s.slope.abs() > r.leans_on {
                -s.slope.signum()
            } else {
                1.
            };
        } else if self.side * (s.lean - s.level) < -r.tips {
            self.side = -self.side;
        }
        let scale = self.person.scale();
        let width = self.across(r, self.side) + HIP[0] * scale;
        let height = seat[1] + s.clear + (HIP[1] - PELVIS[1]) * scale;
        let [x, z] = self.place(r, self.side);
        let ahead = z - BALL_AHEAD - seat[2];
        let leg = self.person.leg();
        let span = (leg * leg - (x - width).powi(2) - ahead * ahead)
            .max(0.)
            .sqrt();
        let drop = height + self.side * x * s.slope.sin() - span - ANKLE[1];
        let lift = drop.min(BALL_AHEAD.hypot(ANKLE[1]) - ANKLE[1]);
        let down = (height - (drop - lift).max(0.)) / height.hypot(width);
        let angle = down.clamp(-1., 1.).acos() - width.atan2(height);
        let ask = angle.max(r.leans_on).min(0.25 * r.falls);
        let holdable = ((1. - 0.25) * r.leg * (x + ask.sin() * falls.high) / falls.weight.max(1.))
            .clamp(0., 1.)
            .asin();
        self.rest = near * self.side * ask.min(holdable);
        self.rest
    }

    fn move_feet(&mut self, r: &Rider, speed: f64, tips: f64, walking: bool, dt: f64) {
        let tip_gate = if self.side == 0. { r.tips } else { 2. * r.tips };
        for (i, side) in SIDES.into_iter().enumerate() {
            let catch = speed < r.dabs && side * tips > tip_gate;
            let target = if catch || side == self.side || walking {
                1.
            } else {
                0.
            };
            let t = &mut self.travel[i];
            // About a quarter second to clear the peg and set a foot down.
            let step = dt / 0.25;
            *t += (target - *t).clamp(-step, step);
            self.feet[i].out = ease(*t);
        }
        let balance = self.feet[0].out - self.feet[1].out;
        self.shift = self.across(r, balance) * balance;
    }
}

/// In the plane of the ground, from the ankle towards the ball.
struct Landing {
    at: Vec3,
    up: Vec3,
    way: Vec3,
    pitch: f64,
    bed: Surface,
    // How far the ground can give before the leg can no longer bear.
    spare: f64,
    hip: Vec3,
    leg: f64,
}
impl Landing {
    /// Let the knee fold to take up spare reach. Otherwise extend it
    /// and rock forwards round the ball of the boot. The ankle turns
    /// on a circle about the ball. Project the hip onto its plane and
    /// intersect it with the end of the straight leg.
    fn lean(&mut self) {
        let arm = sub(sub(self.hip, self.at), scale(self.up, BALL[1]));
        let rise = ANKLE[1] - BALL[1];
        let (height, along) = (dot(arm, self.up), dot(arm, self.way));
        let a = height * rise - along * BALL_AHEAD;
        let b = height * BALL_AHEAD + along * rise;
        let radius = rise.hypot(BALL_AHEAD);
        let d = dot(arm, arm) + radius * radius;
        let h = a.hypot(b);
        self.spare = self.leg - (d - 2. * h).max(0.).sqrt();
        self.pitch = if d - 2. * a <= self.leg * self.leg {
            0.
        } else {
            let cosine =
                ((d - self.leg * self.leg) / (2. * h.max(f64::MIN_POSITIVE))).clamp(-1., 1.);
            (b.atan2(a) - cosine.acos()).max(0.)
        };
    }

    /// A heel lifts clear as soon as a row of lugs separates from the ground.
    fn press(&self, r: &Rider, soles: &Soles) -> (Part, f64) {
        let fore = if self.pitch > 0.5 {
            Part::Toes
        } else {
            Part::Ball
        };
        let heel = soles.area(Part::Heel) * ease(1. - self.pitch.sin() * r.sole * 0.5 / boot::LUG);
        (fore, heel / (heel + soles.area(fore)))
    }

    fn half(&self, part: Part, r: &Rider) -> Vec3 {
        let [centre, _] = part.patch(r.sole);
        let ball = (BALL_AHEAD - BEHIND) * r.sole / boot::SOLE[0];
        add(self.at, scale(self.way, centre - ball))
    }
}

impl Vehicle {
    pub(crate) fn fit_rider(&mut self) {
        let Some(r) = self.build.rider else {
            self.stance = None;
            return;
        };
        // A live tuning change must not finish a foot's stroke. Only
        // infer a stance from the saved contacts when there is none.
        if let Some(stance) = &mut self.stance {
            stance.fit(&r);
            return;
        }
        let mut stance = Box::<Stance>::default();
        stance.fit(&r);
        if self.velocity[0].hypot(self.velocity[2]) < r.stands {
            for (i, foot) in self.feels.soles.iter().enumerate() {
                if foot.is_some() {
                    stance.travel[i] = 1.;
                    stance.feet[i].out = 1.;
                }
            }
            stance.side = stance.travel[0] - stance.travel[1];
            stance.shift = stance.across(&r, stance.side) * stance.side;
        }
        self.stance = Some(stance);
    }

    /// From the foot peg to the ground, with no second decision in the artist's rig.
    pub fn feet(&self) -> [f64; 2] {
        self.stance
            .as_ref()
            .filter(|_| !self.fallen)
            .map_or([0.; 2], |s| s.feet.map(|f| f.out))
    }

    /// How far the heel has to rise before hip, knee, ankle and the
    /// contact under the ball can all be in the same place.
    fn landing(&self, r: &Rider, side: f64, step: f64, ground: &impl Road) -> Option<Landing> {
        let stance = self.stance.as_deref()?;
        let left = unit_or(cross(Y, self.forward()), X);
        let direction = cross(left, Y);
        let [x, z] = stance.place(r, side);
        let size = stance.person.scale();
        let offset = [
            stance.shift + side * HIP[0] * size,
            (HIP[1] - PELVIS[1]) * size,
            0.,
        ];
        let hip = add(
            self.position,
            rotate(self.orientation, add(crate::fleet::MOTORCYCLE_SEAT, offset)),
        );
        let leg = stance.person.leg();

        // While pushing, reach forward only as far as the leg allows.
        // Keep the knee a little bent for movement of the suspension.
        let point = |distance| {
            add(
                self.position,
                add(scale(left, side * x), scale(direction, z + distance)),
            )
        };
        let mut at = point(step);
        let mut bed = ground.sample(at[0], at[2]);
        if step > 0. {
            let arm = sub(hip, at);
            let reach = leg - 2. * boot::LUG;
            let high = hip[1] - bed.height - ANKLE[1];
            let ahead = (reach * reach - dot(arm, left).powi(2) - high * high)
                .max(0.)
                .sqrt()
                + BALL_AHEAD;
            let short = (-dot(arm, direction) - ahead).clamp(0., step);
            if short > 0. {
                at = point(step - short);
                bed = ground.sample(at[0], at[2]);
            }
        }
        if bed.height < at[1] + r.foot[1] - r.reach {
            return None;
        }
        at[1] = bed.height;
        let up = normal(bed);
        let way = unit_or(cross(left, up), direction);
        let mut land = Landing {
            at,
            up,
            way,
            bed,
            hip,
            leg,
            pitch: 0.,
            spare: 0.,
        };
        land.lean();
        Some(land)
    }
    /// A remote machine has its pose and velocity from the host. Its
    /// lean tells which foot came down. Nothing presses the ground here.
    pub fn follow_rider(&mut self, ground: &impl Road, dt: f64) {
        let Some(r) = self.build.rider else {
            return;
        };
        let speed = self.velocity[0].hypot(self.velocity[2]);
        let [lean, _] = self.lean();
        let Some(stance) = self.stance.as_deref_mut() else {
            return;
        };
        stance.level = 0.;
        stance.slope = 0.;
        if speed >= r.stands || lean.abs() > r.falls {
            stance.side = 0.;
        } else if lean.abs() > 0.5 * r.leans_on {
            stance.side = lean.signum();
        } else if stance.side == 0. {
            stance.side = 1.;
        }
        stance.move_feet(&r, speed, 0., false, dt);
        for (foot, side) in SIDES.into_iter().enumerate() {
            if self.feet()[foot] == 0. {
                self.feels.soles[foot] = None;
            } else if let Some(land) = self.landing(&r, side, 0., ground) {
                self.aim_boot(foot, &land);
            } else {
                self.feels.soles[foot] = None;
            }
        }
    }

    fn aim_boot(&mut self, foot: usize, land: &Landing) {
        let pose = &mut self.stance.as_mut().expect("the rider is mounted").feet[foot];
        pose.normal = inverse(self.orientation, land.up);
        pose.forward = inverse(self.orientation, land.way);
        pose.pitch = land.pitch;
        self.feels.soles[foot] = Some(inverse(self.orientation, sub(land.at, self.position)));
    }

    pub(in crate::rigid) fn stands_by<const W: usize>(
        &mut self,
        r: &Rider,
        m: &mut Motion<W>,
        gas: f64,
        ground: &mut impl Road,
        dt: f64,
    ) {
        let speed = self.velocity[0].hypot(self.velocity[2]);
        let walks = self.feels.walks;
        let [lean, falling] = self.lean();
        if self.fallen
            || self.feels.down > 0.
            || lean.abs() > r.falls
            || (speed >= r.dabs.max(r.stands) && walks == 0. && self.feet() == [0.; 2])
        {
            return;
        }
        let tips = self.catch(lean);
        let ahead = dot(self.velocity, self.forward());
        let walking = gas < 0. || (gas > 0. && ahead < r.stands);
        let Some(stance) = self.stance.as_deref_mut() else {
            return;
        };
        stance.move_feet(r, speed, tips, walking, dt);
        let level = stance.level;
        let fitted = stance.fitted.clone();
        if stance.travel == [0.; 2] {
            self.feels.soles = [None; 2];
            return;
        }
        let soles = fitted.as_deref().unwrap_or(&boot::STOCK);
        let g = self.gravity;
        let falls = self.topples(g);
        let stiff = r.holds * falls.weight;
        let slows = 2. * (stiff * self.mass() * falls.high * falls.slow).sqrt();
        let near = ease(1. - speed / r.stands);
        let slow = ease(1. - speed / r.dabs);
        let walk = (2. - speed / r.crawls).clamp(0., 1.);
        let stands = near.max(walk)
            * (stiff * (lean - self.feels.wanted)
                + falls.weight * (lean - level).sin()
                + slows * falling);
        let beyond = tips - r.tips * tips.signum();
        // A short leg deliberately leans farther down than the threshold
        // for a dab. At a stand only the chosen rest angle matters.
        let dabs = (1. - near) * slow * (stiff * beyond + slows * falling);
        let couple = if tips.abs() > r.tips && dabs * tips > 0. && dabs.abs() > stands.abs() {
            dabs
        } else {
            stands
        };
        // The bearing line is under the tyres, not below the leaning
        // rider. A foot on the inside of a lean has the longer arm.
        let arm = r.foot[0] + (couple.signum() * lean.sin() * falls.high).max(0.);
        let supported = self.build.body.mass * g;
        let leg = r.leg.min(supported);
        let difference = (couple / arm).clamp(-leg, leg);
        let direction = if gas < 0. { -1. } else { 1. };
        let speed = dot(self.velocity, self.forward()) * direction;
        let pace = if gas < 0. { r.backs } else { r.pace };
        let effort = (gas.abs() / r.effort).min(1.) * (1. - speed / pace).clamp(0., 1.);
        let push = r.paddles * effort;
        let weight = self.carries(r) * g;
        let lift = (weight + push).min(r.lift * supported);
        let total = (walks * lift).clamp(difference.abs(), 2. * r.leg - difference.abs());
        for (foot, side) in SIDES.into_iter().enumerate() {
            let out = self.feet()[foot];
            if out == 0. {
                self.feels.soles[foot] = None;
                continue;
            }
            let Some(mut land) = self.landing(r, side, r.stride * walks, ground) else {
                // The ground is out of reach, so the boot has nowhere to stay.
                self.feels.soles[foot] = None;
                continue;
            };
            // The target is useful to the artist even where the boot
            // hangs over a drop. Load starts in the last two lug heights
            // of travel, and only where a straight leg actually reaches.
            self.aim_boot(foot, &land);
            let ready = ready(out) * ease((land.spare - 0.5 * boot::LUG) / (2. * boot::LUG));
            let load = 0.5 * (total + side * difference) * ready;
            if load <= 0. {
                continue;
            }
            // Paddling uses static grip along the stride; any sideways slide
            // or coasting contact drags and wears the ground.
            let propulsion = direction * walks * push * load / total;
            let force = add(scale(Y, load), scale(land.way, propulsion));
            let bears = dot(force, land.up).max(0.);
            let arm = sub(land.at, self.position);
            let v = add(
                self.velocity,
                cross(scale(Y, self.angular_velocity[1]), arm),
            );
            let velocity = sub(v, scale(land.up, dot(v, land.up)));
            let speed = norm(velocity);
            let planted = if walks > 0. {
                direction * (direction * dot(velocity, land.way)).clamp(0., pace)
            } else {
                0.
            };
            let slip = sub(velocity, scale(land.way, planted));
            let (fore, heel) = land.press(r, soles);
            let pressure = (1. - heel) * bears / soles.area(fore);
            let [x, _, z] = land.at;
            let sink = boot::sink(ground, land.bed, x, z, pressure, r.boot).min(land.spare);
            if sink > 0. {
                land.at[1] -= sink;
                land.lean();
                self.aim_boot(foot, &land);
            }
            let (fore, heel) = land.press(r, soles);
            let [grip, _] = holds(
                &self.build.grips,
                TyreKind::OffRoad,
                &self.wheels[0].mount.tyre,
                &land.bed,
                0.,
            );
            let drag = scale(slip, -grip * bears / norm(slip).max(r.crawls));
            let across = add(sub(force, scale(land.up, bears)), drag);
            let share = (grip * bears / norm(across).max(f64::MIN_POSITIVE)).min(1.);
            let j = scale(add(scale(land.up, bears), scale(across, share)), dt);
            let work = (-dot(slip, j)).max(0.);
            for (part, portion) in [(fore, 1. - heel), (Part::Heel, heel)] {
                if portion <= 0. {
                    continue;
                }
                let point = land.half(part, r);
                let impulse = scale(j, portion);
                let turn = cross(sub(point, self.position), impulse);
                m.impulse(&body_row(
                    inverse(self.orientation, impulse),
                    inverse(self.orientation, turn),
                ));
                let [_, length] = part.patch(r.sole);
                let contact = Contact {
                    // As on foot, keep the heel and forefoot distinct from each
                    // other and from the bike's own tyres.
                    wheel: self.first.checked_add(
                        self.wheels.len() + 2 * foot + usize::from(part != Part::Heel),
                    ),
                    point,
                    normal: land.up,
                    forward: land.way,
                    impulse: scale(impulse, -1.),
                    moment: [0.; 3],
                    normal_load: bears * portion,
                    pressure: bears * portion / soles.area(part),
                    length,
                    width: r.boot,
                    slip_speed: dot(slip, land.way),
                    lateral_speed: dot(slip, cross(land.up, land.way)),
                    hub_speed: speed,
                    sinkage: sink,
                    target_sinkage: None,
                    work: work * portion,
                    dt,
                };
                ground.apply_shape(contact, soles.get(foot == 0, part));
            }
        }
    }
}
