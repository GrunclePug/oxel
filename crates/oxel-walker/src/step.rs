//! One tick on foot. Everything that moves the body is a force from the ground,
//! a deck, water, air or weight, and the other side gets the same back.
mod prepare;
use crate::{
    effort::{self, Way},
    footing::{self, AREA, Bed, SOLE},
    gait::{Gait, covers, walk_to_run},
    person::*,
    stride,
    swim::{Breaks, Edge, Swim},
    water,
};
use oxel_ground::{Contact, Ground, Jet, Location, Underside};
use oxel_systems::{GRAVITY, math::*};
pub(crate) use prepare::Preparation;
#[cfg(test)]
pub(crate) use prepare::Start;
use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};
use std::sync::LazyLock;

/// Height to the ankle. Present the sole to vertical motion and the
/// toe of the boot to the current (Hoerner 1965).
const HIGH: f64 = 0.1;
fn boot_area(velocity: Vec3) -> f64 {
    const TIP: f64 = HIGH * SOLE[1];
    let ahead = velocity[0].hypot(velocity[2]);
    (TIP * ahead + 2. * AREA * velocity[1].abs()) / norm(velocity).max(1e-9)
}

/// Water in which somebody who stands swims, up to the neck, m, and how deep the hips
/// of a swimmer are under its surface at first.
const SWIMS: f64 = 1.32;
const AFLOAT: f64 = 0.35;
/// The number of the first sheet of water that people throw. Tyres and hulls have
/// lower ones.
const LIPS: u32 = 1 << 24;
/// Length and width of the part of them that bears on the ground, m, and how much higher
/// than its middle its edge is.
const BACK: [f64; 2] = [0.5, 0.4];
const ROUND: f64 = 0.05;
/// The lower side of that part. Without it they would leave a print with four corners.
static BACK_SIDE: LazyLock<Underside> = LazyLock::new(|| {
    Underside::new(BACK.map(|s| [-0.5 * s, 0.5 * s]), |ahead, aside| {
        let far = (2. * ahead / BACK[0]).powi(2) + (2. * aside / BACK[1]).powi(2);
        (far <= 1.).then_some([ROUND * far, 0.])
    })
});

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn limit([x, z]: [f64; 2], most: f64) -> [f64; 2] {
    let d = x.hypot(z);
    if d <= most || d == 0. {
        [x, z]
    } else {
        [x * most / d, z * most / d]
    }
}

impl oxel_ground::Guest for Person {
    fn at(&self) -> Location {
        Person::at(self)
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        Person::meet(self, ground, origin, dt);
    }
}

impl Person {
    /// One tick on this ground, whose places are metres from `origin`. Loads go
    /// back to the ground and to the decks before it returns.
    pub fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        self.rebase(origin);
        self.remember_stride();
        self.boot_water = [None; 6];
        self.ease(dt);
        if !std::mem::replace(&mut self.placed, true) {
            let [x, y, z] = self.hip;
            let bed = self.under(ground, x, y + 2., z, 0.).1;
            let floor = if self.clear(ground, [x, z], &bed, 0.) {
                bed.floor()
            } else {
                // Not on the edge of a crate, nor in its side.
                let to = self.room(ground, y - STAND, 0.);
                (self.hip[0], self.hip[2]) = (to[0], to[2]);
                to[1]
            };
            self.hip[1] = floor + STAND;
            self.level = floor;
            self.plant();
            self.settle(ground, 0.);
            // They see what they stand on.
            let half = 0.5 * self.mass() * self.gravity.max(0.1);
            let holds = self.feet.map(|f| match f.deck {
                Some((d, _)) => self.decks[d].grip,
                None => footing::grip(ground, f.at[0], f.at[2], half, f.sink) / half,
            });
            self.hold = holds[0].min(holds[1]);
            // Over deep water they start at its surface and not on the bed.
            let s = ground.sample(self.hip[0], self.hip[2]);
            if s.height + s.water_depth > floor + SWIMS {
                self.hip[1] = s.height + s.water_depth - AFLOAT;
            }
        }
        self.span = dt;
        self.down = if self.lies() { self.down + dt } else { 0. };
        self.roof = self.headroom();
        if self.heave.is_some() || self.stance.is_some() {
            self.still = 0.;
        }
        if self.fall.is_some() || self.floating {
            self.mount = None;
        }
        let wish = self.wish;
        self.notice(ground, dt);
        self.choose(wish);
        if self.rests() {
            self.grasp(dt, 0.);
            self.loosen(dt);
            self.tire(0., dt);
            return;
        }
        let steps = (dt * 240.).ceil().max(1.) as usize;
        let h = dt / steps as f64;
        let from = self.hip;
        self.washed = Default::default();
        self.breaks = self.breaks.map(Breaks::next);
        self.body_entry = self.body_entry.next();
        self.plunge = [0.; 3];
        self.ticks = self.ticks.wrapping_add(1);
        for k in 0..steps {
            let ahead = k as f64 * h;
            if let Some(last) = &mut self.last {
                last.elapsed = ahead + h;
            }
            if self.fall.is_some() {
                self.tumble(ground, ahead, h);
            } else if self.floating {
                self.swim(ground, ahead, h);
            } else {
                self.legs(ground, ahead, h);
            }
            let swims = f64::from(u8::from(self.swims()));
            self.afloat += (swims - self.afloat) * (h / 0.2).min(1.);
            self.grasp(h, ahead);
            self.loosen(h);
        }
        let moved = sub(sub(self.hip, from), scale(self.carried, dt));
        let speed = (moved[0].hypot(moved[2]) / dt).min(10.);
        self.tire(if self.lies() { 0. } else { speed }, dt);
        self.press(ground, dt);
        self.leant = 0.;
        self.heave = None;
        self.stance = None;
    }

    /// Go over into standing and out of it, never at once.
    fn ease(&mut self, dt: f64) {
        let halts = self.intent.go == [0.; 2] && !self.floating;
        let slow = norm(sub(self.velocity, self.carried)) < self.habit.stands;
        let stands =
            halts && slow && self.grounded() && self.fall.is_none() && self.spring.is_none();
        self.halts = (self.halts + if halts { dt / 0.12 } else { -dt / 0.12 }).clamp(0., 1.);
        self.rest = (self.rest + if stands { dt / 2. } else { -dt / 0.4 }).clamp(0., 1.);
        self.idle += dt;
    }

    pub(crate) fn rebase(&mut self, origin: Location) {
        let by = self.origin.relative_to(origin);
        if self.origin != origin {
            self.hip = add(self.hip, by);
            self.level += by[1];
            self.kept = self.kept.map(|y| y + by[1]);
            for f in &mut self.feet {
                f.at = add(f.at, by);
                f.from = add(f.from, by);
                f.bed.top += by[1];
                f.seen += by[1];
            }
            self.origin = origin;
        }
    }

    /// The highest thing at or below `y` that a sole can stand on, and the deck
    /// that it belongs to.
    pub(crate) fn under(
        &self,
        ground: &dyn Ground,
        x: f64,
        y: f64,
        z: f64,
        ahead: f64,
    ) -> (Option<usize>, Bed) {
        let mut best = (None, Bed::under(ground, x, z, self.mass() * self.gravity));
        for (i, d) in self.decks.iter().enumerate() {
            if let Some((top, normal)) = d.top([x, y, z], self.origin, ahead)
                && top > best.1.top
            {
                best = (Some(i), Bed::deck(top, normal));
            }
        }
        best
    }
    /// Stand on what is under the feet, as deep as it lets them.
    pub(crate) fn settle(&mut self, ground: &dyn Ground, ahead: f64) {
        let weight = 0.25 * self.mass() * self.gravity;
        for i in 0..2 {
            let at = self.feet[i].at;
            let (deck, bed) = self.under(ground, at[0], at[1] + self.habit.step_up, at[2], ahead);
            let f = &mut self.feet[i];
            (f.bed, f.seen) = (bed, bed.top);
            f.sink = bed.depth(weight);
            f.at[1] = bed.top - f.sink;
            f.normal = bed.normal;
            f.deck = deck.map(|d| (d, self.decks[d].local(f.at, self.origin, ahead)));
        }
    }

    /// Look at the water, the way ahead and what the player wants.
    fn notice(&mut self, ground: &dyn Ground, dt: f64) {
        let [x, _, z] = self.hip;
        let s = ground.sample(x, z);
        self.wet = water::surface(ground, &s, x, z);
        self.way.rough = if s.snow_depth > 0.004 { 0.3 } else { 0. };
        let deck = if self.fall.is_some() {
            let (deck, floor, _) = self.under_hips(ground, 0.);
            deck.map(|_| floor)
        } else {
            self.feet
                .iter()
                .filter(|f| f.down && f.deck.is_some())
                .map(|f| f.at[1])
                .reduce(f64::min)
        };
        if let Some(floor) = deck {
            // Water below the planks neither slows a walker on top nor carries who lies there.
            self.wet.depth = self.wet.depth.min((self.wet.top - floor).max(0.));
        }
        // Who wants to go somewhere swims once the water is at their chest, where
        // legs hardly hold them any more. Who stands waits until it is at the neck.
        // Nobody has measured where people change over.
        let was = self.floating;
        let deep = match (was, self.intent.go != [0.; 2]) {
            (false, true) => 1.10,
            (true, true) => 0.95,
            (false, false) => SWIMS,
            (true, false) => 1.22,
        };
        // Whoever fell into it rights themselves with arms and legs, and gets their feet down
        // once all of them goes along with that.
        let deep = if self.fall.is_some() {
            deep.min(0.95)
        } else {
            deep
        };
        // Somebody who lies in the water has the hips at its surface.
        let sunk = self.wet.top - self.hip[1]
            > if was || self.fall.is_some() {
                -0.4
            } else {
                deep - 0.1 - STAND
            };
        // Who loses their balance there falls first.
        let falls = !was && self.sway[0].hypot(self.sway[1]) > self.habit.lost;
        let carries = match deck {
            Some(_) => self.fall.is_some() && self.wet.depth > deep,
            None => s.water_depth > deep,
        };
        self.floating = carries && sunk && !falls;
        if self.fall.is_none() {
            if self.floating && !was {
                self.mount = None;
                self.prep = Default::default();
                self.roof = 0.;
                self.swim = Swim::default();
                self.breaks = Default::default();
            } else if was && !self.floating {
                self.level = s.height;
                self.plant();
                self.settle(ground, 0.);
            }
        }
        for i in 0..2 {
            let f = self.feet[i];
            if !f.down || f.deck.is_some() {
                continue;
            }
            // The surface sinks with the sole. Look again where the sole went on,
            // or where the ground went from under it.
            let height = ground.height(f.at[0], f.at[2]);
            if (height - f.seen).abs() > 0.004 {
                self.still = 0.;
            }
            self.feet[i].seen = height;
            if norm(f.slip) > 0.05 || height < f.at[1] - 0.004 {
                let bed = Bed::under(ground, f.at[0], f.at[2], self.mass() * self.gravity);
                (self.feet[i].bed, self.feet[i].sink) = (bed, f.sink.min(bed.deep));
            }
        }
        if self.intent != self.heard {
            self.still = 0.;
            self.heard = self.intent;
        }

        let weight = self.gravity / GRAVITY;
        let go = limit(self.intent.go, 1.);
        let want = go[0].hypot(go[1]);
        let facing = self.intent.face.unwrap_or_else(|| {
            if want > 0.05 {
                go[0].atan2(go[1])
            } else {
                self.yaw
            }
        });
        self.aim = facing;
        if want < 0.02 {
            self.choose_pace([0.; 2]);
            self.way = Way {
                grade: 0.,
                load: (self.build.load + self.coat_kg) / self.build.mass,
                weight,
                ..self.way
            };
            return;
        }
        let dir = [go[0] / want, go[1] / want];
        // The slope over one stride, from what the feet would find.
        let height = |s: f64| {
            let (x, z) = (x + s * dir[0], z + s * dir[1]);
            self.under(ground, x, self.hip[1], z, 0.).1.floor()
        };
        let [back, here, on] = [-0.35, 0.2, 0.75].map(height);
        let halves = [here - back, on - here].map(|rise| rise / 0.55);
        // The edge of something high is no slope. They step off it or onto it.
        let edge = (halves[0] - halves[1]).abs() * 0.55 > self.habit.step_up;
        let grade = if edge {
            halves[usize::from(halves[1].abs() < halves[0].abs())]
        } else {
            0.5 * (halves[0] + halves[1])
        };
        self.way.grade += (grade - self.way.grade) * -(-dt / 0.35).exp_m1();
        self.way.load = (self.build.load + self.coat_kg) / self.build.mass;
        self.way.weight = weight;
        // Nobody runs where every step goes in up to the knee, nor into that.
        let far = 0.75 + 0.6 * norm(self.velocity);
        let (x, z) = (x + far * dir[0], z + far * dir[1]);
        let next = self.under(ground, x, self.hip[1], z, 0.).1.deep;
        let deep = self
            .feet
            .iter()
            .fold(next, |d, f| d.max(f.bed.deep).max(f.sink));
        self.wades = deep > if self.wades { 0.2 } else { 0.3 };
        // Backwards or sideways people walk at two thirds of the pace.
        let along = dir[0] * facing.sin() + dir[1] * facing.cos();
        let turned = 0.65 + 0.35 * along.max(0.);
        let fast = self.build.run * weight.powf(0.25).min(1.);
        let speed = if self.intent.crouch || self.roof > 0.5 {
            self.stroll(0.8 * want)
        } else if self.intent.run {
            // Use the ground under this step, including the first one in or
            // out of deep mud. Both peers still have the full stick here.
            let fast = if self.run_mode() == effort::Run::Distance && !self.wades && !self.floating
            {
                fast * ((self.effort.critical() + 0.07) / self.build.run).min(1.)
            } else {
                fast
            };
            let most = fast * want * if along < 0.5 { 0.5 } else { 1. };
            let walks = self.stroll(most.min(self.build.walk * want));
            if self.wades {
                walks
            } else {
                let runs = self.finds_pace(most.max(0.5), |v, way| {
                    self.wind_left.run_with(v, way, &self.effort)
                });
                walks.max(runs * self.exertion.endurance(&self.effort.tires))
            }
        } else {
            // Short steps push less along the ground. People take them where
            // it is slippery, unless they are in a hurry: 0.46 m at 0.65 m/s
            // with a friction of 0.12 (Hsu et al. 2016). Steps grow with the
            // friction, and the pace with their square.
            let careful = 0.36 + 21. * self.hold * self.hold;
            self.stroll((self.build.walk * want).min(careful))
        };
        // Nobody wades faster than they can lean against the water. What flows along with
        // them does not count: they stir that themselves.
        let against = (dir[0] * self.wet.flow[0] + dir[1] * self.wet.flow[1]).min(0.);
        let wades = water::wade_with(
            self.build.mass,
            self.mass(),
            self.wet.depth,
            self.gravity,
            &self.water_body,
        ) + against;
        self.choose_pace(dir.map(|d| d * (speed * turned).min(wades.max(0.2))));
    }

    /// What the ground takes belongs to a step, and `way` has it per metre at the pace they chose.
    fn choose_pace(&mut self, wish: [f64; 2]) {
        let [was, now] = [self.wish, wish].map(|v| self.covers(v[0].hypot(v[1])));
        self.way.drag *= was / now;
        self.wish = wish;
    }

    fn covers(&self, pace: f64) -> f64 {
        covers(pace, self.way.weight, self.intent.run)
    }

    /// The fastest of the paces up to `most` that `fits` still allows for what the last steps
    /// took. Longer steps spread that over more metres.
    fn finds_pace(&self, most: f64, fits: impl Fn(f64, Way) -> f64) -> f64 {
        let chose = self.wish[0].hypot(self.wish[1]);
        let step = self.way.drag * self.covers(chose);
        let mut pace = most;
        for _ in 0..12 {
            let drag = step / self.covers(pace) + self.wading / self.build.mass;
            let next = fits(most, Way { drag, ..self.way });
            if next > pace - 0.005 {
                break;
            }
            pace = next;
        }
        pace
    }

    fn stroll(&self, most: f64) -> f64 {
        self.finds_pace(most, |v, way| effort::stroll_with(v, way, &self.effort))
    }

    /// Standing still costs nothing once the ground has settled under the feet.
    fn rests(&self) -> bool {
        self.still > 0.5
            && self.rest >= 1.
            && self.wet.depth < 0.05
            && norm(self.wind) < 8.
            && self.feet.iter().all(|f| f.deck.is_none())
    }

    pub(crate) fn legs(&mut self, ground: &mut dyn Ground, ahead: f64, h: f64) {
        let (g, m) = (self.gravity, self.mass());
        let weight = g / GRAVITY;
        self.stand_on_decks(ahead);
        let carrier = self.carrier(ahead);
        let rel = [self.velocity[0] - carrier[0], self.velocity[2] - carrier[2]];
        let speed = rel[0].hypot(rel[1]);
        let want = self.wish[0].hypot(self.wish[1]);
        let quick = speed.max(want);
        let from = if self.run { 0.9 } else { 1.05 };
        // Whoever still comes along too fast for a walk keeps running until they are slower.
        let slows = (self.wades || self.intent.crouch || self.roof > 0.5)
            && speed < 1.3 * walk_to_run(weight);
        self.run = quick > walk_to_run(weight) * from && !slows;
        // Something is in the way of whoever wants to go on and does not.
        let on = (rel[0] * self.wish[0] + rel[1] * self.wish[1]) / want.max(1e-9);
        // Running the other way is a deliberate brake. Keep landing ahead
        // of the hips until that speed is gone.
        self.prepare(rel, speed, h);
        let held = want > 0.3 && on >= -0.1 && speed < 0.35 * want;
        self.held = (self.held + if held { h } else { -2. * h }).clamp(0., 0.6);
        let gait = if self.run {
            Gait::run(speed.max(want.min(2.)), weight, self.intent.run).braking(self.prep.braking)
        } else {
            Gait::walk(
                (0.5 * (speed + want)).max(if want > 0.02 { 0.25 } else { 0.9 }),
                weight,
            )
        };
        self.turn(speed, h);

        for f in &mut self.feet {
            f.time += h;
        }
        self.jump(ahead, h);
        let walks = want > 0.02 || speed > self.habit.stands;
        self.lift(gait, walks);
        let was = self.feet.map(|f| (f.at, f.gone));
        self.swing(ground, gait, rel, ahead, h);
        self.wet_feet(ground, was, ahead, h);

        // Push: how hard, and how the two feet share it.
        let down = self.feet.map(|f| f.down);
        let mut push = [[0.; 3]; 2];
        let mut short = [0.; 2];
        let (blow, wade, _) = self.around();
        let outer = [blow[0] + wade[0], blow[2] + wade[2]];
        let pushed = outer[0].hypot(outer[1]) / m;
        if down != [false; 2] {
            let share = self.shares(gait, walks);
            let up = self.push_up(gait, share, speed, h);
            let ask = self.ask(rel, speed);
            let (mut hold, mut bore) = (0., 0.);
            let onward = self.wish.map(|w| w / want.max(1e-9));
            // A foot that still sinks leaves the rest to the other one.
            let bears = self
                .feet
                .map(|f| if f.down { f.bed.bears(f.sink) } else { 0. });
            let mut loads = [0, 1].map(|i| (up * share[i]).min(bears[i].max(0.1 * up * share[i])));
            for i in 0..2 {
                self.feet[i].asks = up * share[i];
                let rest = up * share[1 - i] - loads[1 - i];
                loads[i] += rest.min(bears[i] - loads[i]).max(0.);
            }
            for i in 0..2 {
                if !down[i] {
                    continue;
                }
                let load = loads[i];
                let f = &self.feet[i];
                // Force runs from the nearest point of the sole towards the body.
                let arm = self.lever(f);
                let tall = (self.hip[1] - f.at[1]).max(0.4);
                let free = [0, 1].map(|k| load * (ask[k] / g.max(0.1) + 0.53 * arm[k] / tall));
                let want = limit(
                    free,
                    self.habit.margin * self.hold * load * (1. - self.leant),
                );
                // What wind and water push with and the feet cannot hold.
                let beyond =
                    (pushed / g.max(0.1) - self.habit.margin * self.hold).max(0.) * load / m;
                let lost = outer.map(|f| f / (pushed * m).max(1e-9) * beyond);
                let force = [want[0], load, want[1]];
                let n = dot(force, f.normal).max(0.);
                let tangent = sub(force, scale(f.normal, dot(force, f.normal)));
                let most = match f.deck {
                    Some((d, _)) => self.decks[d].grip * n,
                    None => footing::grip(ground, f.at[0], f.at[2], n, f.sink),
                };
                hold += most;
                bore += n;
                let need = norm(tangent);
                let slips = need > most;
                let held = if slips {
                    scale(tangent, most / need)
                } else {
                    tangent
                };
                push[i] = add(scale(f.normal, n), held);
                // A little less than they counted on goes unnoticed.
                let trips = if slips {
                    smooth((need / most.max(1e-9) - 1.1) / 0.3)
                } else {
                    0.
                };
                // Whoever slips while they push off has the weight over the other foot
                // soon. Heels that slide ahead are what throws people (Redfern et al. 2001).
                let mut miss = [0, 1].map(|k| want[k] - push[i][2 * k]);
                let pushing_off = (miss[0] * onward[0] + miss[1] * onward[1]).max(0.);
                for k in 0..2 {
                    miss[k] -= 0.75 * pushing_off * onward[k];
                    short[k] += trips * miss[k] / m + lost[k];
                }
                // A sole that does not hold runs away from the body.
                let mut slide = [0.; 3];
                if slips {
                    let v = [rel[0] - self.wish[0], 0., rel[1] - self.wish[1]];
                    let v = sub(v, scale(f.normal, dot(v, f.normal)));
                    if dot(v, held) < 0. {
                        // Whoever feels it go takes the weight off before it goes faster
                        // (0.5 to 2 m/s, Redfern et al. 2001).
                        slide = scale(v, (2. / norm(v)).min(1.));
                    }
                }
                let f = &mut self.feet[i];
                (f.load, f.push) = (n, push[i]);
                f.slip = add(f.slip, scale(sub(slide, f.slip), (h / 0.02).min(1.)));
                let step = scale(f.slip, h);
                f.at = add(f.at, step);
            }
            // They remember the steps that bore their weight.
            self.hold += (hold - self.hold * bore) / (m * g.max(0.1)) * (h / 0.3).min(1.);
        }

        // On top of something that is no floor hands and feet push them off it. Whoever flies
        // free is that slow for no longer than their weight needs to change it.
        let hangs = down == [false; 2] && (self.velocity[1] - self.carried[1]).abs() < 0.6;
        self.perched = if hangs { self.perched + h } else { 0. };
        if self.perched > 0.1 + 1.2 / g.max(0.1) && want > 0.02 {
            let more = [0, 1].map(|k| (self.wish[k] - rel[k]).clamp(-3. * h, 3. * h));
            let push = [more[0] * m, 0., more[1] * m];
            self.velocity = add(self.velocity, scale(push, 1. / m));
            self.books.feet = add(self.books.feet, push);
            let [x, y, z] = self.hip;
            let top = self.under(ground, x, y, z, ahead).1.top;
            self.lay([x, top, z], Y, scale(push, -1.));
        }

        // Air and water.
        // Steps push a little more than they brake. Keep to the speed that is wanted.
        for k in 0..2 {
            let off = rel[k] - self.wish[k];
            let calm = want > 0.02 && off.abs() < 0.4;
            self.drift[k] = if calm {
                (self.drift[k] + off * h / 0.6).clamp(-0.2, 0.2)
            } else {
                self.drift[k] * (1. - 3. * h)
            };
        }
        let (blow, wade, wet) = self.around();
        let lifted = if self.wet.depth > 0. {
            water::lift_with(self.build.mass, water::sunk(wet), g, &self.water_body)
        } else {
            0.
        };
        let feet = add(add(push[0], push[1]), self.vault(ahead, h));
        let total = [
            feet[0] + blow[0] + wade[0],
            feet[1] + lifted - m * g,
            feet[2] + blow[2] + wade[2],
        ];
        self.velocity = add(self.velocity, scale(total, h / m));
        self.hip = add(self.hip, scale(self.velocity, h));
        for (i, &force) in push.iter().enumerate() {
            self.book(i, force, ahead, h);
            if let Some((d, _)) = self.feet[i].deck
                && self.feet[i].slip != [0.; 3]
            {
                let at = self.feet[i].at;
                if self.decks[d]
                    .top([at[0], at[1] + 0.05, at[2]], self.origin, ahead)
                    .is_some()
                {
                    self.feet[i].deck = Some((d, self.decks[d].local(at, self.origin, ahead)));
                } else if let (Some(other), bed) =
                    self.under(ground, at[0], at[1] + 0.05, at[2], ahead)
                    && (bed.top - at[1]).abs() < 0.08
                {
                    let f = &mut self.feet[i];
                    f.at[1] = bed.top;
                    f.normal = bed.normal;
                    (f.bed, f.seen) = (bed, bed.top);
                    f.deck = Some((other, self.decks[other].local(f.at, self.origin, ahead)));
                } else {
                    self.leave(i);
                }
            }
        }
        self.books.wind = add(self.books.wind, scale(blow, h));
        self.books.water = add(self.books.water, scale(add(wade, [0., lifted, 0.]), h));
        self.books.weight = add(self.books.weight, [0., -m * g * h, 0.]);
        self.stirred = sub(self.stirred, scale(wade, h));

        // Balance. What the feet could not give, and what pushes from the side,
        // tips the body. Feet bring the weight back as far as they reach.
        let omega = (g.max(0.2) / STAND).sqrt();
        let grounded = down != [false; 2];
        // Whoever is carried along against their will has their feet behind. The
        // 1.5 makes them fall in 0.35 m at 2.4 m/s (Jonkman and Penning-Rowsell
        // 2008).
        let (blew, waded, _) = self.forces(self.carried);
        let force = [blew[0] + waded[0], blew[2] + waded[2]];
        let way = force.map(|f| f / force[0].hypot(force[1]).max(1e-9));
        let along = |v: [f64; 2]| v[0] * way[0] + v[1] * way[1];
        let more = along(rel) - along(self.wish).max(0.);
        let swept = way.map(|w| w * 1.5 * smooth(pushed / 2.) * more.max(0.) / omega);
        let left = side(self.yaw, 0);
        let face = heading(self.yaw);
        let coat_com = [
            (self.coat_first[0] * left[0] + self.coat_first[2] * face[0]) / m,
            (self.coat_first[0] * left[1] + self.coat_first[2] * face[1]) / m,
        ];
        for k in 0..2 {
            let turn = 1.3 * blow[2 * k] + 0.5 * wet * wade[2 * k];
            let lean = if grounded {
                turn / (m * g - lifted).max(0.15 * m * g) + swept[k] + coat_com[k]
            } else {
                0.
            };
            self.tip[k] = lean;
        }
        let out = [self.sway[0] + self.tip[0], self.sway[1] + self.tip[1]];
        let back = limit(
            [
                2.5 * self.sway[0] + self.tip[0],
                2.5 * self.sway[1] + self.tip[1],
            ],
            self.habit.catch,
        );
        for k in 0..2 {
            let rate = if grounded {
                omega * (out[k] - back[k]) + short[k] / omega
            } else {
                0.
            };
            self.sway[k] += rate * h;
        }
        let a = scale(total, 1. / m);
        for k in 0..2 {
            self.pull[k] += (a[2 * k] - self.pull[k]) * (h / 0.15).min(1.);
        }
        let brace_s = (h / self.reach.brace_tau.max(h)).min(1.);
        for k in 0..2 {
            self.brace_now[k] += (self.brace[k] - self.brace_now[k]) * brace_s;
        }
        let off = self.sway[0].hypot(self.sway[1]);
        // The legs gave way. Snow and mud that they sink into are no floor yet.
        let (floor, deck) = if grounded {
            (self.level, None)
        } else {
            let [x, y, z] = self.hip;
            let (deck, bed) = self.under(ground, x, y, z, ahead);
            (bed.floor(), deck)
        };
        let deep = self.hip[1] < floor + 0.28 && self.velocity[1] < 0.;
        // A short drop can be arrested by the same leg force as a
        // landing after a jump. Start trying to break a worse fall in
        // the air, before the soles have used up the whole compression.
        let over = if !grounded && self.wet.depth < 0.35 {
            let descent = deck.map_or(0., |i| {
                let d = &self.decks[i];
                let arm = sub(self.hip, d.world([0.; 3], self.origin, ahead));
                d.velocity_at(arm)[1]
            }) - self.velocity[1];
            let left = (STAND - self.habit.squat).max(0.);
            let drop = (self.hip[1] - floor - STAND).max(0.);
            let needed = m * (0.5 * descent * descent + g * (drop + left));
            descent > 0.6 && needed > self.build.legs * left
        } else {
            false
        };
        if off > self.habit.lost || deep || over {
            self.topple();
            return;
        }
        self.collide(ground, ahead, h);

        // Rest once nothing changes any more.
        let calm = want < 0.02
            && speed < 0.02
            && down == [true; 2]
            && self.spring.is_none()
            && off < 0.02
            && self.velocity[1].abs() < 0.02
            && !self.intent.jump;
        self.still = if calm { self.still + h } else { 0. };
    }

    /// Feet on a deck go where it goes.
    fn stand_on_decks(&mut self, ahead: f64) {
        for i in 0..2 {
            if let (true, Some((d, at))) = (self.feet[i].down, self.feet[i].deck) {
                match self.decks.get(d).filter(|d| !d.boxes.is_empty()) {
                    Some(deck) => self.feet[i].at = deck.world(at, self.origin, ahead),
                    // It was taken from under them.
                    None => self.leave(i),
                }
            }
        }
    }
    /// Velocity of what the feet stand on.
    fn carrier(&mut self, ahead: f64) -> Vec3 {
        let on = self
            .feet
            .iter()
            .filter(|f| f.down)
            .min_by(|a, b| a.time.total_cmp(&b.time));
        if let Some(f) = on {
            self.carried = match f.deck {
                Some((d, _)) => {
                    let deck = &self.decks[d];
                    let centre = deck.world([0.; 3], self.origin, ahead);
                    deck.velocity_at(sub(f.at, centre))
                }
                None => [0.; 3],
            };
        }
        self.carried
    }

    /// The yaw that the hips turn to.
    fn hips_aim(&self) -> f64 {
        if self.floating {
            return self.aim;
        }
        let v = sub(self.velocity, self.carried);
        let (way, speed) = (v[0].atan2(v[2]), v[0].hypot(v[2]));
        if self.intent.face.is_none() {
            if speed <= 2. {
                return self.aim;
            }
            // Legs only run ahead. A runner who wants to go elsewhere leans into a bend
            // and the body follows the way.
            let free = PI - (PI - 0.5) * smooth((speed - 2.) / 1.5);
            return way + self.prep.angle(way, self.aim).clamp(-free, free);
        }
        // Who looks elsewhere turns only chest and head there and lets the hips go with
        // the way, or against it. Else the legs would cross.
        let off = between(self.aim, way);
        // Whoever goes one way or the other keeps to it for a little.
        let backs = between(self.yaw, way).abs() > 0.5 * PI;
        let from = self.habit.backs + if backs { -0.15 } else { 0.15 };
        let off = if off.abs() > from {
            off - PI.copysign(off)
        } else {
            off
        };
        self.aim + off.clamp(-self.habit.yields, self.habit.yields) * smooth((speed - 0.5) / 0.9)
    }

    pub(crate) fn turn(&mut self, speed: f64, h: f64) {
        let whole = self.prep.angle(self.yaw, self.hips_aim());
        let whole = self
            .hip_turn
            .map_or(whole, |[low, high]| whole.clamp(low, high));
        // Nobody turns a run on the spot.
        let rate = self.habit.turns * (1. + 0.1 * speed) / (1. + 0.35 * speed);
        let mut by = (whole * (10. * h).min(1.)).clamp(-rate * h, rate * h);
        if !self.floating && self.intent.face.is_none() && self.wish != [0.; 2] {
            // Give head and shoulders a lead before the hips follow.
            by *= smooth((self.prep.since - 0.055) / 0.06);
        }
        // The hips turn as far over a foot that stands as a hip lets them. Whoever goes
        // somewhere takes the foot along on its ball, and others wait for the next step.
        let going = self.wish != [0.; 2];
        let mut spins = [0.; 2];
        if !self.floating && self.fall.is_none() {
            for i in 0..2 {
                let f = &self.feet[i];
                if !f.down || self.run && !going {
                    continue;
                }
                let own = if i == 0 { 1. } else { -1. };
                let over = own * between(f.yaw, self.yaw + by);
                let past =
                    (over - self.habit.twist_in).max(0.) + (over + self.habit.twist_out).min(0.);
                let back = own * past;
                if back * by <= 0. {
                    continue;
                }
                if going && f.sink < 0.1 {
                    spins[i] = back.clamp(-rate * h, rate * h);
                } else if !self.run {
                    by -= back.signum() * back.abs().min(by.abs());
                }
            }
        }
        // Nor do they turn away from a foot until it stands on the wrong side of them,
        // unless the whole turn brings it back.
        for (i, f) in self.feet.iter().enumerate().filter(|(_, f)| f.down) {
            let off = [f.at[0] - self.hip[0], f.at[2] - self.hip[2]];
            let own = |yaw: f64| {
                let [x, z] = side(yaw, i);
                off[0] * x + off[1] * z
            };
            let (now, then) = (own(self.yaw), own(self.yaw + by));
            if then < now && own(self.yaw + whole) < now {
                by *= smooth((then + 0.10) / 0.10);
            }
        }
        for (f, spin) in self.feet.iter_mut().zip(spins) {
            f.yaw += spin;
        }
        self.yaw = between(0., self.yaw + by);
    }

    fn jump(&mut self, ahead: f64, h: f64) {
        self.asked = if self.intent.jump && !self.jumped {
            0.
        } else {
            self.asked + h
        };
        self.jumped = self.intent.jump;
        let ready = self.spring.is_none() && self.grounded() && !self.hard;
        if self.asked < self.habit.waits && ready {
            self.asked = f64::INFINITY;
            let running = self.velocity[0].hypot(self.velocity[2]) > 1.8;
            self.mount = self.mount(ahead);
            self.spring = Some(Spring {
                time: 0.,
                dip: if running { 0. } else { 0.11 },
                push: 0.24,
                speed: 0.,
            });
        }
        let Some(mut s) = self.spring else { return };
        s.time += h;
        if s.speed == 0. {
            if self.intent.jump && s.time < 0.24 {
                s.dip = s.dip.max(s.time);
            }
            if s.time >= s.dip {
                // Legs push over a stroke that grows with the dip, and less the
                // faster they stretch. That gives 0.35 m on Earth (Koivunen et
                // al. 2026) and 8 times that on the Moon (Spady and Krasnow 1966).
                let stroke = 0.26 + 0.14 * ((s.dip - 0.11) / 0.13).clamp(0., 1.);
                // Out of a crouch the push is longer, and as fast at its end.
                let crouched = (self.level + STAND + 0.22 - stroke - self.hip[1]).clamp(0., 0.5);
                let force = 0.876 * self.build.legs / self.mass();
                let slows = 0.22 * stroke * force;
                s.speed =
                    (slows * slows + 2. * stroke * (force - self.gravity).max(1.)).sqrt() - slows;
                s.push = 2. * (stroke + crouched) / s.speed;
                s.time = 0.;
            }
        } else if s.time >= s.push || !self.grounded() {
            for i in 0..2 {
                self.leave(i);
            }
            self.spring = None;
            return;
        }
        self.spring = Some(s);
    }

    pub(crate) fn leave(&mut self, i: usize) {
        // It leaves the ground as far tipped as the leg pulled it.
        let pitch = self.tips(i);
        let f = &mut self.feet[i];
        if !f.down {
            return;
        }
        // The next step starts with a leg out of its hole. Foot and shin rise by
        // its depth and the thigh by a third of it, 10 % of the body in all
        // (masses of de Leva 1996).
        let lifted = 0.10 * self.build.mass * self.gravity * f.sink;
        self.crushed += lifted;
        *f = Foot {
            down: false,
            time: 0.,
            from: f.at,
            trail: sub(f.at, self.hip),
            from_yaw: f.yaw,
            pitch,
            from_pitch: pitch,
            gone: 0.,
            given: f.given,
            pressed: f.pressed,
            slip: f.slip,
            sink: f.sink,
            ..*f
        };
        f.load = 0.;
        f.deck = None;
    }

    fn lift(&mut self, gait: Gait, moving: bool) {
        // Who lands in full career runs on. Others first catch themselves with both legs.
        let falls = self.velocity[1] - self.carried[1] < -0.6;
        if self.spring.is_some() || self.hard && (!moving || falls) {
            return;
        }
        let far = |f: &Foot| (f.at[0] - self.hip[0]).hypot(f.at[2] - self.hip[2]);
        let away = self.feet.map(|f| far(&f));
        // Stretched to the tip of the toes.
        let long = [0, 1].map(|i| self.hip[1] - self.feet[i].at[1] > reach_back(away[i]) + 0.004);
        let [a, b] = self.feet.map(|f| f.down);
        if let Some(start) = self.prep.first {
            if a && b && start.phase < 1. {
                return;
            }
            self.prep.first = None;
            if a && b {
                self.leave(start.foot);
                if self.run {
                    self.feet[1 - start.foot].time = 0.;
                    self.prep.launch = 1.;
                }
                return;
            }
        }
        if self.run {
            if a && b {
                // The first push of a run comes from the leg in front.
                let first = self.behind();
                self.leave(first);
                self.feet[1 - first].time = self.feet[1 - first].time.min(0.3 * gait.contact);
                return;
            }
            for i in 0..2 {
                let f = &self.feet[i];
                if f.down
                    && (f.time >= gait.contact
                        || away[i] > 0.75
                        || long[i] && f.time > 0.3 * gait.contact)
                {
                    self.leave(i);
                }
            }
            return;
        }
        if !(a && b) {
            for i in 0..2 {
                if self.feet[i].down && away[i] > 0.78 {
                    self.leave(i);
                }
            }
            return;
        }
        let since = self.feet[0].time.min(self.feet[1].time);
        if moving {
            let older = usize::from(self.feet[1].time > self.feet[0].time);
            let newer = &self.feet[1 - older];
            let sinks =
                since < 0.5 && newer.bed.bears(newer.sink) < 0.8 * self.mass() * self.gravity;
            // Until the new foot bears them the old one stays, and the hips come down to it.
            // Whoever comes faster than that is past it before.
            let [x, _, z] = sub(self.velocity, self.carried);
            let slow = 1. - smooth(x.hypot(z) - 1.3);
            let holds = if sinks {
                self.hip[1] - self.feet[older].at[1] < reach_back(away[older]) + 0.06 * slow
                    && away[older] < 0.5 + 0.24 * slow
            } else {
                since < gait.contact - gait.step && away[older] < 0.68 && !long[older]
            };
            if holds {
                return;
            }
            let first = if since > 0.6 { self.behind() } else { older };
            self.leave(first);
        } else if since > 0.12
            && let Some(last) = self.apart()
        {
            self.leave(last);
        }
    }
    /// Use the same error to place the next boot and decide whether
    /// both can bear a tool load without a corrective step.
    fn mark_gap(&self, i: usize, to: [f64; 2], facing: f64) -> f64 {
        let f = &self.feet[i];
        let turned = 0.25 * (between(f.yaw, facing).abs() - 0.35).max(0.);
        (f.at[0] - to[0]).hypot(f.at[2] - to[1]) + turned
    }

    /// Both soles at rest on the marks in the requested direction.
    pub fn planted(&self, marks: [Location; 2], facing: f64) -> bool {
        marks.into_iter().enumerate().all(|(i, mark)| {
            let [x, _, z] = mark.relative_to(self.origin);
            let f = &self.feet[i];
            f.down
                && norm(f.slip) < self.habit.working_speed
                && self.mark_gap(i, [x, z], facing) <= self.habit.working_gap
        })
    }

    /// The foot that has yet to close the stride of somebody who stands: the one
    /// farther from the body. Once both are side by side that is all, unless something
    /// pushes the body off its feet.
    fn apart(&self) -> Option<usize> {
        let away = self
            .feet
            .map(|f| (f.at[0] - self.hip[0]).hypot(f.at[2] - self.hip[2]));
        let gaps = [0, 1].map(|i| self.mark_gap(i, self.beside(i), self.aim));
        // The one that points farther from the way to face, or else is farther off. Of two
        // that are about as far the one behind: nobody goes back for a step.
        let ahead = heading(self.yaw);
        let way = [0, 1].map(|k| self.velocity[2 * k] - self.carried[2 * k] + 0.1 * ahead[k]);
        let long = way[0].hypot(way[1]).max(1e-9);
        let late = [0, 1].map(|i| {
            let f = &self.feet[i];
            let on = (f.at[0] - self.hip[0]) * way[0] + (f.at[2] - self.hip[2]) * way[1];
            gaps[i] + 0.1 * away[i] - 0.04 * on / long
        });
        let last = usize::from(late[1] > late[0]);
        if self.stance.is_some() {
            // A planted rear foot can have a higher score than the front
            // foot which has yet to reach its mark.
            return [last, 1 - last]
                .into_iter()
                .find(|&i| gaps[i] > self.habit.working_gap);
        }
        (gaps[last] > self.habit.apart || away[last] > 0.3).then_some(last)
    }
    /// The place of a foot next to the other one.
    fn beside(&self, i: usize) -> [f64; 2] {
        if let Some(marks) = self.stance {
            let [x, _, z] = marks[i].relative_to(self.origin);
            return [x, z];
        }
        let (other, out) = (self.feet[1 - i].at, side(self.yaw, i));
        [
            other[0] + self.habit.beside * out[0],
            other[2] + self.habit.beside * out[1],
        ]
    }

    /// Whether a foot in the air may close the stride: 1 while the body has not passed
    /// the other foot, along the way that this one comes, and 0 from 6 cm on. Nobody
    /// goes back for a step. The foot then lands under the body, and the other closes.
    fn leads(&self, i: usize) -> f64 {
        let (from, other) = (self.feet[i].from, self.feet[1 - i].at);
        let way = [self.hip[0] - from[0], self.hip[2] - from[2]];
        let behind = (self.hip[0] - other[0]) * way[0] + (self.hip[2] - other[2]) * way[1];
        (1. - behind / way[0].hypot(way[1]).max(0.1) / 0.06).clamp(0., 1.)
    }

    /// The foot that goes first: the one behind, or the one on the side to go to.
    fn behind(&self) -> usize {
        let [x, z] = if self.wish[0].hypot(self.wish[1]) > 0.02 {
            self.wish
        } else {
            let v = sub(self.velocity, self.carried);
            let omega = (self.gravity.max(0.2) / STAND).sqrt();
            [v[0] + omega * self.sway[0], v[2] + omega * self.sway[1]]
        };
        let lag = |i: usize| {
            let (f, out) = (&self.feet[i], side(self.yaw, i));
            let behind = (self.hip[0] - f.at[0]) * x + (self.hip[2] - f.at[2]) * z;
            behind + 0.2 * (out[0] * x + out[1] * z)
        };
        usize::from(lag(1) >= lag(0))
    }

    /// Move the feet that are in the air, and put them down.
    fn swing(&mut self, ground: &dyn Ground, gait: Gait, rel: [f64; 2], ahead: f64, h: f64) {
        let speed = rel[0].hypot(rel[1]);
        let want = self.wish[0].hypot(self.wish[1]);
        let airborne = !self.grounded();
        for i in 0..2 {
            if self.feet[i].down {
                continue;
            }
            let mut f = self.feet[i];
            // The short step that closes a stride takes less.
            let own = side(self.yaw, i);
            let [x, z] = [0, 1].map(|k| self.hip[2 * k] + HALF * own[k] - f.from[2 * k]);
            let short = self.halts * (1. - x.hypot(z) / 0.4).clamp(0., 1.);
            let whole = (2. * gait.step - gait.contact).max(0.16);
            // Late or falling over: hurry.
            let falls = (self.sway[0].hypot(self.sway[1]) / self.habit.lost).min(1.);
            let hurry = (1. + 3. * falls) * (1. + 0.55 * short);
            f.time += h * (hurry - 1.);
            let s = (f.time / whole).min(1.);
            // Of two feet in the air that which left first lands first.
            let first = f.time >= self.feet[1 - i].time;
            let left = if airborne && first && self.velocity[1] < 0. {
                0.03
            } else {
                whole * (1. - s)
            };

            // Land so that the body passes over the foot in the middle of its
            // time on the ground, further out to brake and further back to push.
            // Runners like to put their feet on one line (Arellano and Kram 2011).
            let wide = if self.run {
                1.3 - 0.8 * smooth(speed / 3.)
            } else {
                1.
            };
            let outside = if i == 0 {
                self.prep.pivot < 0.
            } else {
                self.prep.pivot > 0.
            };
            let plant = if outside {
                0.095 * self.prep.braking
            } else {
                0.
            };
            let mut out = side(self.yaw, i).map(|v| v * (wide * HALF + plant));
            let share = if self.run {
                self.habit.front_run
            } else {
                self.habit.front
            };
            let mut half = if speed > 0.1 || want > 0.02 {
                share * gait.contact
            } else {
                0.
            };
            if !self.run {
                // The last step is as long as the body takes to stop over it.
                half += (half.min(0.5 * speed / self.stops(speed)) - half) * self.halts;
            }
            // Whoever is held up steps on as if they were not, or they never get up on it.
            let tries = smooth((self.held - 0.25) / 0.25);
            let mut to = [0, 1].map(|k| {
                let brake = (0.06 * (rel[k] - self.wish[k])).clamp(-0.15, 0.15);
                let free = rel[k] * half + brake;
                free + (self.wish[k] * half - free) * tries + 0.6 * self.sway[k]
            });
            if speed < 0.1 && want < 0.02 {
                out = out.map(|v| v * 1.25);
            }
            // Feet do not cross when somebody goes sideways, but a braking plant still
            // reaches ahead of the momentum while the hips turn.
            let across = to[0] * out[0] + to[1] * out[1];
            if across < 0. {
                let unit = side(self.yaw, i);
                let relief = if self.run {
                    0.65 * self.prep.braking
                } else {
                    0.
                };
                let c = 0.75 * (1. - relief) * (to[0] * unit[0] + to[1] * unit[1]);
                to = [to[0] - c * unit[0], to[1] - c * unit[1]];
            }
            // So far from the hips as they will be when it lands.
            let to = limit(to, if self.run { 0.6 } else { 0.72 });
            let to = [0, 1].map(|k| to[k] + (rel[k] + self.carried[2 * k]) * left);
            let mut aim = [self.hip[0] + to[0] + out[0], self.hip[2] + to[1] + out[1]];
            // Who stops closes the stride: next to the foot that carries the body, as
            // long as it does and the body has not left it behind.
            let next = self.feet[1 - i];
            if next.down {
                let off = (next.at[0] - self.hip[0]).hypot(next.at[2] - self.hip[2]);
                let closes = self.halts
                    * self.leads(i)
                    * (1. - speed / self.habit.stands).clamp(0., 1.)
                    * ((0.4 - off) / 0.1).clamp(0., 1.);
                let beside = self.beside(i);
                if self.stance.is_some()
                    && speed < self.habit.stands
                    && want < self.habit.working_speed
                {
                    // Only the airborne foot aims for the mark. The
                    // ground and the reach of the leg decide the landing.
                    aim = beside;
                } else {
                    aim = [0, 1].map(|k| aim[k] + (beside[k] - aim[k]) * closes);
                }
            }
            // Nor does a foot come down on the other one or behind it.
            let own = side(self.yaw, i);
            let beside = |aim: [f64; 2]| {
                let apart = (aim[0] - next.at[0]) * own[0] + (aim[1] - next.at[2]) * own[1];
                let lacks = if next.down && (!self.run || speed < 2.) {
                    (1.8 * HALF - apart).max(0.)
                } else {
                    0.
                };
                [0, 1].map(|k| aim[k] + lacks * own[k])
            };
            aim = beside(aim);
            let base = self.level;
            // Tuck a knee up to the lip under the hand, only on the way up to it.
            let highest = self
                .lip(ahead)
                .filter(|_| airborne || self.spring.is_some_and(|s| s.speed > 0.))
                .map_or(base + self.habit.step_up, |at| {
                    (at[1] + 0.002).max(base + self.habit.step_up)
                });
            let find = |[x, z]: [f64; 2]| self.under(ground, x, highest + 0.35, z, ahead);
            let mut spot = find(aim);
            // Too high to step on: come closer.
            for share in [0.6, 0.25] {
                if spot.1.floor() <= highest {
                    break;
                }
                aim = [
                    self.hip[0] + share * to[0] + out[0],
                    self.hip[2] + share * to[1] + out[1],
                ];
                spot = find(aim);
            }
            if spot.1.floor() > highest {
                aim = [self.hip[0] + out[0], self.hip[2] + out[1]];
                spot = find(aim);
            }
            // Look for a flat spot next to a steep one.
            if spot.1.normal[1] < 0.86 && s < 1. {
                let dir = if want > 0.02 {
                    self.wish.map(|w| w / want)
                } else {
                    heading(self.yaw)
                };
                let good = |b: &Bed, off: f64| b.normal[1] - 0.6 * off.abs();
                for off in [0.13, -0.13, 0.24, -0.24] {
                    let next = [aim[0] + off * dir[0], aim[1] + off * dir[1]];
                    let other = find(next);
                    if other.1.floor() <= highest && good(&other.1, off) > good(&spot.1, 0.) {
                        spot = other;
                        aim = next;
                    }
                }
            }
            // Out of reach: put it down closer, where the leg is long enough.
            let to = [0, 1].map(|k| aim[k] - self.hip[2 * k]);
            let far = to[0].hypot(to[1]);
            let tall = self.hip[1] - spot.1.top;
            let near = span(tall);
            // A runner comes down onto the leg in front and does not cut the
            // flight short.
            let flown = self.feet[1 - i].time < gait.step - gait.contact - 0.5 * h;
            let early = self.run
                && airborne
                && s < 1.
                && flown
                && tall > reach(self.habit.front_run * gait.contact * speed) - 0.08;
            let drops = self.velocity[1] - self.carried[1] < 0.15;
            // But never back under the hips, over which the rest of the body would go.
            let near = if airborne && self.run {
                near.max(0.6 * far)
            } else {
                near
            };
            let late = if airborne { drops && first } else { s > 0.9 };
            if late && far > near && !early {
                aim = beside([0, 1].map(|k| self.hip[2 * k] + to[k] * near / far));
                spot = find(aim);
            }
            let (deck, bed) = spot;
            let floor = bed.top;

            // The hips go on until it lands. Where the leg will not reach the ground, the
            // foot stays over it.
            let then =
                [0, 1].map(|k| aim[k] - self.hip[2 * k] - (rel[k] + self.carried[2 * k]) * left);
            let long = reach(then[0].hypot(then[1]));
            let goal = floor.max(self.hip[1] - long);
            let lands = self.lands_in(gait, i, left / hurry, goal);
            f.gone += (1. - f.gone) * (h / lands.max(h)).min(1.);
            self.carry(&mut f, i, [aim[0], goal, aim[1]], lands, h);
            (f.part, f.meets) = (s, bed.floor() + long);
            f.normal = Y;
            // After a jump a runner comes down on one foot, that which left first.
            let second = !first && !next.down && speed > 1.5;
            let lands = if self.run || airborne {
                s > 0.45 && drops
            } else {
                s >= 1.
            };
            // It comes down where it is, if something kept it from its place.
            let off = (f.at[0] - aim[0]).hypot(f.at[2] - aim[1]);
            let late = airborne || f.time > whole + 0.1;
            let (aim, (deck, bed)) = if off > 0.03 && late {
                let aim = [f.at[0], f.at[2]];
                (aim, find(aim))
            } else {
                (aim, (deck, bed))
            };
            let floor = bed.top;
            let aside = (aim[0] - self.hip[0]).hypot(aim[1] - self.hip[2]);
            let hang = self.hip[1] - reach(aside);
            let high = if self.run { 0.03 } else { 0.012 };
            let there = (off < 0.03 || late && bed.floor() <= highest) && f.at[1] < floor + high;
            if lands && there && !early && !second && floor >= hang - 0.008 {
                let (aim, (deck, bed)) = if off > 0. {
                    let here = [f.at[0], f.at[2]];
                    let spot = find(here);
                    if spot.1.floor() <= highest && f.at[1] < spot.1.top + high {
                        (here, spot)
                    } else {
                        (aim, (deck, bed))
                    }
                } else {
                    (aim, (deck, bed))
                };
                f.at = [aim[0], bed.top, aim[1]];
                f.down = true;
                f.time = 0.;
                (f.sink, f.slip, f.load) = (0., [0.; 3], 0.);
                f.asks = 0.;
                (f.bed, f.seen) = (bed, bed.top);
                f.normal = bed.normal;
                f.deck = deck.map(|d| (d, self.decks[d].local(f.at, self.origin, ahead)));
                if airborne {
                    self.level = bed.floor().min(self.hip[1] - self.habit.squat);
                    self.hard |= self.velocity[1] - self.carried[1] < -1.7;
                }
                if self.run && !next.down {
                    // The other one still has a step to go.
                    let left = (whole - gait.step).max(0.);
                    self.feet[1 - i].time = self.feet[1 - i].time.min(left);
                }
                self.books.steps += 1;
                self.phase = 0.5 * i as f64;
            }
            self.feet[i] = f;
        }
        let steps = h / gait.step * smooth(3. * speed.max(want));
        self.phase = (self.phase + 0.5 * steps).rem_euclid(1.);
        self.gone += steps;

        // Loaded soles go down as far as the ground lets them.
        for i in 0..2 {
            let f = self.feet[i];
            if f.down {
                let (next, soon) = if let Some(s) = self.spring.filter(|s| s.speed > 0.) {
                    // Over the toes at the end of a jump's push.
                    (0.95 * smooth(2. * s.time / s.push - 0.9), 0.008)
                } else if self.prep.first.is_none() && (want > 0.02 || speed > 0.3) {
                    let part = f.time / gait.contact;
                    let flat = self.strike_angle() * (1. - smooth(part / 0.34));
                    (
                        stride::along(&self.limbs.mix, part, |g| &g.stands) + flat,
                        0.03,
                    )
                } else {
                    (0., 0.03)
                };
                self.feet[i].pitch += (next - f.pitch) * -(-h / soon).exp_m1();
                if self.prep.first.is_none() && (want > 0.02 || speed > 0.3) {
                    let tipped = self.tips(i);
                    self.feet[i].pitch += (tipped - self.feet[i].pitch).clamp(-30. * h, 30. * h);
                }
            }
            let f = self.feet[i];
            if !f.down || f.deck.is_some() {
                continue;
            }
            let f = &mut self.feet[i];
            // Somebody who stands does so on the whole sole.
            let part = if want > 0.02 || speed > 0.1 { 1. } else { 0.5 };
            // A runner's foot comes down faster than one that walks, and no body falls past
            // its own foot: the leg pushes it down.
            let falls = (self.carried[1] - self.velocity[1]).max(0.);
            let quick = (1.2 + 0.6 * (speed - 2.).max(0.) + falls) * h;
            let more = (f.bed.depth(part * f.asks) - f.sink).clamp(0., quick);
            f.sink += more;
            self.crushed += more * f.load;
            let slides = norm(f.slip) > 0.05;
            let y = f.bed.top - f.sink;
            f.at[1] = if slides { y } else { y.min(f.at[1]) };
            f.normal = f.bed.normal;
        }
    }

    /// How far a foot tips that stands: onto its ball or its heel, as far as the leg is too
    /// short for what it wants.
    fn tips(&self, i: usize) -> f64 {
        let f = &self.feet[i];
        let (hip, ahead) = (self.joint(i), heading(f.yaw));
        let toward = tips_toward(f.pitch);
        let mut pitch = f.pitch;
        for _ in 0..3 {
            let [up, on] = ankle_over(pitch);
            let ankle = add(f.at, [on * ahead[0], up, on * ahead[1]]);
            let lacks = norm(sub(ankle, hip)) - 0.998 * LEG;
            if lacks <= 0. {
                break;
            }
            pitch = (pitch + toward * lacks / 0.15).clamp(f.pitch.min(-0.6), f.pitch.max(TIPTOE));
        }
        pitch
    }
    /// The joint between hip and thigh.
    fn joint(&self, i: usize) -> Vec3 {
        let [x, z] = side(self.yaw, i).map(|v| 0.11 * v);
        add(self.hip, [x, 0., z])
    }

    /// Seconds until a foot in the air lands, if nothing changes.
    fn lands_in(&self, gait: Gait, i: usize, left: f64, floor: f64) -> f64 {
        let other = &self.feet[1 - i];
        if self.grounded() {
            return if self.run {
                (gait.contact - other.time).max(0.) + (gait.step - gait.contact).max(0.03)
            } else {
                left
            };
        }
        let (g, up) = (self.gravity.max(0.1), self.velocity[1] - self.carried[1]);
        let drop = (self.hip[1] - floor - reach(0.)).max(0.);
        let flies = (up + (up * up + 2. * g * drop).max(0.).sqrt()) / g;
        // They come down on the foot that left first, and on the other a step later.
        let second = self.feet[i].time < other.time;
        flies.max(0.) + if second { gait.step } else { 0. }
    }

    /// The boot arrives flatter at speed. Carry the same adjustment
    /// through touchdown, then let it roll on the ball as usual.
    fn strike_angle(&self) -> f64 {
        // Accelerating and changing direction also call for the ball
        // of the foot. Use the closing speed as well as the pace.
        let v = sub(self.velocity, self.carried);
        let change = (v[0] - self.wish[0]).hypot(v[2] - self.wish[1]);
        let pace = v[0].hypot(v[2]).max(self.wish[0].hypot(self.wish[1]));
        -0.065 * self.limbs.mix[2] * smooth((4.4 - pace) / 1.35) * smooth(1. - change / 2.)
    }

    /// Move a foot through the air as people do, to a place where it lands in `soon` seconds.
    fn carry(&self, f: &mut Foot, i: usize, goal: Vec3, soon: f64, h: f64) {
        let (at, pitch, yaw) = (f.at, f.pitch, f.yaw);
        let mix = &self.limbs.mix;
        let own = side(self.yaw, i);
        let out = if i == 0 {
            self.habit.toe_out
        } else {
            -self.habit.toe_out
        };
        // The foot already points to where the body turns.
        let turns = self.prep.angle(self.yaw, self.hips_aim()).clamp(-0.6, 0.6);
        let part = f.gone;
        let still = 1. - mix.iter().sum::<f64>().min(1.);
        f.yaw = f.from_yaw
            + between(f.from_yaw, self.yaw + out + turns * (0.4 + 0.6 * still)) * smooth(part);
        let ahead = heading(f.yaw);
        let lift = |at: Vec3, pitch: f64, [x, z]: [f64; 2]| {
            let [up, on] = ankle_over(pitch);
            add(at, [on * x, up, on * z])
        };
        let ankle = if self.grounded() || self.run {
            let flat = self.strike_angle();
            let tips = |part: f64| {
                stride::along(mix, part, |g| &g.tips) + flat * smooth((part - 0.72) / 0.28)
            };
            let late = 1. - part;
            f.pitch = tips(part) + (f.from_pitch - tips(0.)) * late * late;
            // Up first and then forward, by as much as the foot is stuck.
            let slow = 0.25 * (f.sink / 0.3).min(1.);
            let from = lift(f.from, f.from_pitch, heading(f.from_yaw));
            let to = lift(goal, tips(1.), ahead);
            // How it goes back and forth under the hips changes little with the length of
            // the stride. A sprinter's foot does not go twice as far behind as a jogger's.
            let far = (to[0] - from[0]).hypot(to[2] - from[2]);
            let size = far / stride::long(mix);
            let on = ((part - slow) / (1. - slow)).max(0.);
            let on = on + (stride::along(mix, on, |g| &g.along) - on) * size.max(1.).powf(-0.7);
            // Higher ground is reached early, lower ground late.
            let climb = goal[1] - f.from[1];
            let step = climb
                * smooth(if climb > 0. {
                    1.6 * part
                } else {
                    1.6 * part - 0.6
                });
            let lift = 1.
                + (0.12 * self.sprint() - 0.12 * mix[2] * (1. - self.stamina()))
                    * smooth((0.80 - part) / 0.24);
            let rise = stride::along(mix, part, |g| &g.rise) * size.clamp(0.1, 1.7).sqrt() * lift;
            // The way out of its hole, where the next place does not lead up as far anyway.
            let stuck = 0.9 * f.sink * (PI * part).sin().max(0.).powf(0.8);
            let stuck = (stuck - step.max(0.)).max(0.);
            let level = (from[1] - f.from[1]) * late + (to[1] - goal[1]) * part;
            let mut at = [
                from[0] + (to[0] - from[0]) * on,
                f.from[1] + step + level + rise.hypot(stuck),
                from[2] + (to[2] - from[2]) * on,
            ];
            // Around the leg that stands, not through it.
            let other = &self.feet[1 - i];
            if other.down {
                let [x, z] = [at[0] - other.at[0], at[2] - other.at[2]];
                let [hx, hz] = heading(self.yaw);
                let (apart, along) = (x * own[0] + z * own[1], x * hx + z * hz + BEHIND);
                let near = smooth(1.5 - along.abs() / 0.2) * (PI * part).sin().max(0.).sqrt();
                let lacks = (self.habit.past - apart).clamp(0., 0.35) * near;
                at = add(at, [lacks * own[0], 0., lacks * own[1]]);
            }
            at
        } else {
            // A jump: the legs hang, a little bent and one ahead of the other, and stretch
            // for the ground before it comes.
            let near = smooth(1. - soon / 0.28);
            let begun = smooth(f.time / 0.2);
            let start = lift(f.trail, f.from_pitch, heading(f.from_yaw));
            let [hx, hz] = heading(self.yaw);
            let fore = if i == 0 { 0.05 } else { -0.10 };
            let hangs = [
                0.10 * own[0] + fore * hx,
                -LEG + 0.09,
                0.10 * own[1] + fore * hz,
            ];
            f.pitch = f.from_pitch + (0.65 * (1. - near) + 0.12 - f.from_pitch) * begun;
            let to = sub(lift(goal, f.pitch, ahead), self.hip);
            let by = |k: usize| {
                let hangs = start[k] + (hangs[k] - start[k]) * begun;
                hangs + (to[k] - hangs) * near
            };
            add(self.hip, [by(0), by(1), by(2)])
        };
        // Whatever changes about the goal, the foot goes there from where it is.
        let ankle = self.swings(lift(at, pitch, heading(yaw)), ankle, i, h);
        f.pitch = pitch + (f.pitch - pitch).clamp(-30. * h, 30. * h);
        f.yaw = yaw + between(yaw, f.yaw).clamp(-20. * h, 20. * h);
        let ([up, on], ahead) = (ankle_over(f.pitch), heading(f.yaw));
        f.at = sub(ankle, [on * ahead[0], up, on * ahead[1]]);
    }

    /// Where the ankle of a free foot gets from `was` on its way `to` in one step of time:
    /// no faster than a leg swings, and around the other leg instead of through it.
    fn swings(&self, was: Vec3, to: Vec3, i: usize, h: f64) -> Vec3 {
        let v = sub(self.velocity, self.carried);
        let most = (self.habit.leg + 1.3 * v[0].hypot(v[2])) * h;
        // It hangs on the hips.
        let was = add(was, scale(self.velocity, h));
        let way = sub(to, was);
        let mut at = add(was, scale(way, (most / norm(way).max(1e-9)).min(1.)));
        // And reaches no farther than the leg, nor nearer than one whose knee is bent by 130
        // degrees. In snow up to the thighs the foot goes through it instead of over it.
        let hip = self.joint(i);
        let leg = sub(at, hip);
        let folded = FOLDED.min(norm(sub(was, hip)));
        let long = norm(leg).max(1e-9);
        at = add(hip, scale(leg, long.clamp(folded, 0.998 * LEG) / long));

        let other = &self.feet[1 - i];
        let ([up, on], [x, z]) = (ankle_over(other.pitch), heading(other.yaw));
        let stands = add(other.at, [on * x, up, on * z]);
        // The leg goes from there to its hip.
        let leg = sub(self.joint(1 - i), stands);
        let high = ((at[1] - stands[1]) / leg[1].max(0.3)).clamp(0., 0.6);
        let stands = add(stands, scale(leg, high));
        let flat = |v: Vec3| [v[0] - stands[0], v[2] - stands[2]];
        let room = 0.8 * self.habit.past;
        let off = flat(at);
        let far = off[0].hypot(off[1]);
        if far >= room {
            return at;
        }
        let out = if far > 0.01 {
            off.map(|v| v / far)
        } else {
            side(self.yaw, i)
        };
        // What it cannot go on through the leg it goes along the circle: past it on its own
        // side, and else the short way.
        let across = [-out[1], out[0]];
        let on = |v: [f64; 2], d: [f64; 2]| v[0] * d[0] + v[1] * d[1];
        let goal = flat(to);
        let turn = on(goal, across).atan2(on(goal, out));
        let own = side(self.yaw, i);
        let own = on(own, across).atan2(on(own, out));
        let passes = turn.abs() > 0.4 * PI && own.abs() > 0.3;
        let sign = if passes { own } else { turn }.signum();
        let from = flat(was);
        let gone = (room * out[0] - from[0]).hypot(room * out[1] - from[1]);
        let angle = ((most - gone).max(0.) / room).min(turn.abs());
        let (sin, cos) = angle.sin_cos();
        let round = [0, 1].map(|k| room * (cos * out[k] + sign * sin * across[k]));
        // Whoever stood closer than that before does not jump out either.
        let step = [round[0] - from[0], round[1] - from[1]];
        let share = (most / step[0].hypot(step[1]).max(1e-9)).min(1.);
        (at[0], at[2]) = (was[0] + share * step[0], was[2] + share * step[1]);
        at
    }

    /// How the load is split between the feet on the ground.
    fn shares(&self, gait: Gait, moving: bool) -> [f64; 2] {
        let [a, b] = &self.feet;
        match (a.down, b.down) {
            (true, false) => return [1., 0.],
            (false, true) => return [0., 1.],
            (false, false) => return [0.; 2],
            _ => {}
        }
        if let Some(start) = self.prep.first {
            return start.shares(self.run);
        }
        if moving && self.spring.is_none() && a.time != b.time && a.time.min(b.time) < 0.5 {
            let fresh = smooth(a.time.min(b.time) / (gait.contact - gait.step).max(0.05));
            return if a.time < b.time {
                [fresh, 1. - fresh]
            } else {
                [1. - fresh, fresh]
            };
        }
        let line = [b.at[0] - a.at[0], b.at[2] - a.at[2]];
        let long = line[0] * line[0] + line[1] * line[1];
        let t = ((self.hip[0] - a.at[0]) * line[0] + (self.hip[2] - a.at[2]) * line[1])
            / long.max(1e-6);
        let t = t.clamp(0., 1.);
        [1. - t, t]
    }

    /// From the nearest point of a sole to the hips, across the ground.
    fn lever(&self, f: &Foot) -> [f64; 2] {
        let (d, [fx, fz]) = (
            [self.hip[0] - f.at[0], self.hip[2] - f.at[2]],
            heading(f.yaw),
        );
        let along = d[0] * fx + d[1] * fz;
        let across = d[0] * fz - d[1] * fx;
        let a = along - along.clamp(-0.10, 0.12);
        let c = across - across.clamp(-0.035, 0.035);
        [a * fx + c * fz, a * fz - c * fx]
    }

    /// Force upwards from both legs, N.
    fn push_up(&mut self, gait: Gait, share: [f64; 2], speed: f64, h: f64) -> f64 {
        let (g, m) = (self.gravity, self.mass());
        let v = self.velocity[1] - self.carried[1];
        let down = self.feet.map(|f| f.down);
        let both = down == [true; 2];
        let strong = self.build.legs * if both { 1. } else { 0.7 };
        // People know how deep the next step will go and keep their height.
        let floors = self.feet.map(|f| {
            if f.deck.is_some() {
                f.at[1]
            } else {
                f.at[1].min(f.bed.floor())
            }
        });
        let floor: f64 = (0..2).map(|i| share[i] * floors[i]).sum();
        // A deck that rises takes their height along. That is no step up.
        self.level += self.carried[1] * h;
        let before = self.level;
        let pace = (0.6 + 1.5 * speed) * h;
        // Gently at the top, or a high step ends in a hop.
        let eases = (5. * (floor - self.level).max(0.)).sqrt() * h;
        self.level += (floor - self.level).clamp(-pace.max(2. * h), pace.min(eases.max(0.1 * h)));
        let rate = (self.level - before) / h - SQUAT * self.limbs.stoop[1];
        // To the speed `to` when `whole` seconds on the ground are over.
        let kick = |time: f64, whole: f64, to: f64| {
            let part = (PI * (time / whole).min(1.)).cos();
            let left = (whole - time).max(0.);
            let top = m * (to - v + g * left) * PI / whole / (1. + part).max(0.05);
            top * (PI * (time / whole).min(1.)).sin()
        };
        if let Some(s) = self.spring
            && s.speed > 0.
        {
            return kick(s.time, s.push, s.speed).clamp(0., self.build.legs * 1.1);
        }
        let crouch = SQUAT
            * if self.heave.is_some() {
                self.limbs.stoop[0].max(0.)
            } else {
                (self.limbs.crouches() + self.brace_dip()).clamp(0., 1.)
            };
        // Lower the centre of mass on the approach to a stop or a cut.
        let braking = 0.06 * self.prep.braking;
        if self.run && !both && !self.hard && self.spring.is_none() {
            let f = self
                .feet
                .iter()
                .find(|f| f.down)
                .expect("a foot is on the ground");
            // Come back up to the usual height if the last steps were low.
            let part = (PI * f.time / gait.contact).sin();
            let low = (floor + reach(self.habit.front_run * gait.contact * speed)
                - 0.05 * part
                - braking
                - self.hip[1])
                .clamp(-0.1, 0.2);
            let air = (gait.step - gait.contact).max(0.08);
            let rate = if low < 0. && (self.prep.braking > 0.05 || self.prep.launch > 0.) {
                low / gait.step.max(0.28)
            } else {
                low / air
            };
            let launch = 0.30 * self.prep.launch;
            return kick(f.time, gait.contact, gait.leap(g) + rate + launch)
                .clamp(0., strong * 1.3);
        }
        let dip = if self.spring.is_some() && !self.intent.crouch {
            0.24
        } else if self.prep.first.is_some() && self.run {
            0.075
        } else {
            0.
        };
        // Between two steps the hips rise by 2.7 cm at 0.7 m/s and by 4.8 cm at
        // 1.6 m/s (Orendurff et al. 2004), and are lowest while both feet are
        // down.
        let rise = (0.004 + 0.0325 * speed) * smooth(speed / 0.4) * (1. - 2. * crouch);
        let low = STAND.min(reach(self.habit.front * gait.contact * speed) + rise) - rise;
        let since = self
            .feet
            .iter()
            .filter(|f| f.down)
            .map(|f| f.time)
            .fold(f64::MAX, f64::min);
        let part = (since - 0.5 * (gait.contact - gait.step)) / gait.step;
        let (sin, cos) = (TAU * part.min(1.)).sin_cos();
        let quick = if part < 1. { TAU / gait.step } else { 0. };
        // Somebody who stands still straightens their knees.
        let tall = 0.012 + 0.004 * smooth(self.rest);
        let usual =
            self.level + low + tall + 0.5 * rise * (1. - cos) - crouch - dip - 0.5 * braking;
        let (mut to, mut reaches) = (usual, f64::MAX);
        for f in &self.feet {
            if !f.down {
                // Come down in time for the next foot, at most into a squat.
                let part = smooth((f.part - 0.35) / 0.5);
                to = to.min(usual + (f.meets.max(self.level + 0.5) + 0.012 - usual) * part);
                continue;
            }
            let d = [f.at[0] - self.hip[0], f.at[2] - self.hip[2]];
            let far = d[0].hypot(d[1]);
            let front = d[0] * self.velocity[0] + d[1] * self.velocity[2] > 0.;
            let most = f.at[1] + if front { reach(far) } else { reach_back(far) } + 0.01;
            reaches = reaches.min(most);
            to = to.min(most);
        }
        let wave = if to < usual {
            [0.; 2]
        } else {
            [0.5 * rise * quick * sin, 0.5 * rise * quick * quick * cos]
        };
        let mut a = wave[1] + 200. * (to - self.hip[1]) + 24. * (rate + wave[0] - v);
        // Nobody comes up so fast that they leave the ground at the top.
        let up = (to - self.hip[1]).max(0.);
        let slack = 0.3 + wave[0].abs() + rate.max(0.);
        a = a.min(((0.6 * g * up).sqrt() + slack - v) / 0.02);
        // Nor drops onto the next step. But legs that are too short do not push, or
        // whoever leans on an edge hangs there.
        let short = smooth((self.hip[1] - reaches - 0.02) / 0.04);
        a = a.max(-(0.45 + 0.55 * short) * g);
        // Stop a fall within what is left of the legs.
        let room = (self.hip[1] - self.level - self.habit.squat).max(0.04);
        let need = v * v / (2. * room);
        if v < 0. && need > 8. {
            a = a.max(need);
        }
        if self.hard && v > -0.2 {
            self.hard = false;
        }
        (m * (g + a)).clamp(0., strong)
    }

    /// Acceleration along the ground that the legs try to give.
    fn ask(&self, rel: [f64; 2], speed: f64) -> [f64; 2] {
        let both = self.feet.iter().all(|f| f.down);
        let stands = self.wish[0].hypot(self.wish[1]) < 0.02
            && speed < self.habit.stands
            && (self.prep.braking < 0.04 || both && self.prep.braking < 0.12);
        let soon = if stands { 0.08 } else { 0.12 };
        let wish = if stands { self.gather() } else { self.wish };
        let mut a = [0, 1].map(|k| (wish[k] - self.drift[k] - rel[k]) / soon);
        // Hold against wind and water, which the legs feel.
        let (blow, wade, _) = self.around();
        a[0] -= (blow[0] + wade[0]) / self.mass();
        a[1] -= (blow[2] + wade[2]) / self.mass();
        let launching = self.run && (self.prep.first.is_some() || self.prep.launch > 0.);
        let (most, top) = (
            self.build.drive * if launching { 1.22 } else { 1. },
            self.build.fades.max(self.build.run),
        );
        if speed > 0.1 {
            let dir = [rel[0] / speed, rel[1] / speed];
            let along = a[0] * dir[0] + a[1] * dir[1];
            // The first steps lean into the run and lose less of the push.
            let loses = if launching {
                0.7
            } else if self.prep.first.is_some() {
                0.
            } else {
                1.
            };
            let room = most * (1. - loses * speed / top).max(0.);
            if along > room {
                a = [0, 1].map(|k| a[k] + (room - along) * dir[k]);
            }
            let brake = self.stops(speed);
            if along < -brake {
                a = [0, 1].map(|k| a[k] - (brake + along) * dir[k]);
            }
        }
        self.brake_to_turn(rel, speed, limit(a, most))
    }

    /// Hardest stop at a speed, m/s².
    fn stops(&self, speed: f64) -> f64 {
        // Whoever turns keeps the feet under them for the way back.
        let stays = self.wish[0].hypot(self.wish[1]) < 0.02;
        let digs = if stays { 0.95 } else { 0.18 };
        (self.habit.brake + digs * self.prep.braking - self.habit.fades * speed).max(2.)
    }
    /// Velocity with which somebody who stands brings the body over the feet, or to
    /// where it will be between them when the stride is closed.
    fn gather(&self) -> [f64; 2] {
        let (last, share) = match self.feet.map(|f| f.down) {
            [false, false] => return [0.; 2],
            [true, true] => (self.apart(), 1.),
            [first, _] => (Some(usize::from(first)), self.leads(usize::from(first))),
        };
        let [a, b] = match last {
            Some(last) => [
                [self.feet[1 - last].at[0], self.feet[1 - last].at[2]],
                self.beside(last),
            ],
            None => self.feet.map(|f| [f.at[0], f.at[2]]),
        };
        limit(
            [0, 1].map(|k| share * (0.5 * (a[k] + b[k]) - self.hip[2 * k]) / 0.25),
            0.3,
        )
    }

    /// Forces of the air and of the water on somebody upright, and how deep they
    /// stand in it.
    pub(crate) fn around(&self) -> (Vec3, Vec3, f64) {
        self.forces(self.velocity)
    }
    /// Whether whoever gets onto their feet here stays on them: the water neither pushes the
    /// boots along nor tips them, as in [`Self::legs`]. `share` is how much of that is enough.
    pub(crate) fn finds_footing(&self, ground: &dyn Ground, ahead: f64, share: f64) -> bool {
        if self.wet.depth <= 0. {
            return true;
        }
        let (_, wade, wet) = self.forces_at(self.carried, self.wet.depth.min(1.78));
        let g = self.gravity;
        let all = self.mass() * g;
        let lifted = water::lift_with(self.build.mass, water::sunk(wet), g, &self.water_body);
        let weight = (all - lifted).max(0.15 * all);
        let [x, _, z] = self.hip;
        let push = norm(wade);
        let holds = match self.under_hips(ground, ahead).0 {
            Some(d) => self.decks[d].grip * weight,
            None => footing::grip(ground, x, z, weight, 0.),
        };
        push <= share * holds && 0.5 * wet * push <= share * self.habit.catch * weight
    }
    /// The same for somebody who moves with `velocity`.
    fn forces(&self, velocity: Vec3) -> (Vec3, Vec3, f64) {
        let level = if self.wet.depth > 0. {
            (self.wet.top - self.hip[1] + STAND).clamp(0., 1.78)
        } else {
            0.
        };
        self.forces_at(velocity, level)
    }
    /// The same for somebody upright in water up to this level.
    fn forces_at(&self, velocity: Vec3, level: f64) -> (Vec3, Vec3, f64) {
        let w = sub(self.wind, velocity);
        let w = [w[0], 0., w[2]];
        let blow = scale(w, 0.5 * self.air * 0.60 * norm(w));
        if level <= 0. {
            return (blow, [0.; 3], 0.);
        }
        let q = [
            self.wet.flow[0] - velocity[0],
            0.,
            self.wet.flow[1] - velocity[2],
        ];
        (
            scale(blow, 1. - level / 1.78),
            water::drag_with(water::front(level), q, &self.water_body),
            level,
        )
    }

    fn book(&mut self, i: usize, force: Vec3, ahead: f64, h: f64) {
        if force == [0.; 3] {
            return;
        }
        let back = scale(force, -h);
        self.books.feet = sub(self.books.feet, back);
        let heel = self.heel(self.feet[i].yaw);
        let f = &mut self.feet[i];
        match f.deck {
            Some((d, _)) => {
                if heel == 0. {
                    self.decks[d].push(f.at, back, self.origin, ahead);
                    return;
                }
                let [x, z] = heading(f.yaw);
                let n = f.normal;
                let forward = unit_or(sub([x, 0., z], scale(n, x * n[0] + z * n[2])), [x, 0., z]);
                let at = add(f.at, scale(forward, -2. * heel * footing::HALVES));
                self.decks[d].push(at, back, self.origin, ahead);
            }
            None => {
                f.heel += heel * f.load * h;
                f.given = add(f.given, back);
                f.pressed += f.load * h;
            }
        }
    }

    /// Hand the loads of the tick to the ground.
    fn press(&mut self, ground: &mut dyn Ground, dt: f64) {
        crate::fall::press(&mut self.printed, ground, dt);
        for i in 0..2 {
            let f = &mut self.feet[i];
            let (given, pressed, heel) = (
                std::mem::take(&mut f.given),
                std::mem::take(&mut f.pressed),
                std::mem::take(&mut f.heel),
            );
            if pressed <= 0. {
                continue;
            }
            let [x, z] = heading(f.yaw);
            let n = f.normal;
            let forward = unit_or(sub([x, 0., z], scale(n, x * n[0] + z * n[2])), [x, 0., z]);
            let across = cross(n, forward);
            // Heel and ball together. Soft ground keeps the deepest that it was pressed, and
            // one after the other would leave a ridge between them.
            let heel = heel / pressed;
            for toes in [false, true] {
                let share = if toes { 0.5 - heel } else { 0.5 + heel };
                let (load, given) = (share * pressed / dt, scale(given, share));
                let off = if toes {
                    footing::HALVES
                } else {
                    -footing::HALVES
                };
                let contact = Contact {
                    wheel: Some(self.prints + 2 * i + usize::from(toes)),
                    point: add(f.at, scale(forward, off)),
                    normal: n,
                    forward,
                    impulse: given,
                    normal_load: load,
                    pressure: load / footing::AREA,
                    slip_speed: dot(f.slip, forward),
                    lateral_speed: dot(f.slip, across),
                    length: 0.5 * SOLE[0],
                    width: SOLE[1],
                    dt,
                    sinkage: f.sink,
                    ..Contact::default()
                };
                ground.apply_shape(contact, footing::sole(i == 0, toes));
            }
        }
        // The water takes what it can. The body feels only that.
        self.splash(ground, dt);
        let stirred = std::mem::take(&mut self.stirred);
        if stirred != [0.; 3] {
            let level = self.wet.top - 0.5 * self.wet.depth.min(1.);
            let took = ground.stir([self.hip[0], level, self.hip[2]], stirred);
            let rest = sub([stirred[0], 0., stirred[2]], [took[0], 0., took[2]]);
            self.velocity = add(self.velocity, scale(rest, 1. / self.mass()));
            self.books.water = add(self.books.water, rest);
        }
        for (at, push, size) in self.washed {
            if size > 0. {
                let took = ground.stir(scale(at, 1. / size), push);
                let rest = sub([push[0], 0., push[2]], [took[0], 0., took[2]]);
                self.velocity = add(self.velocity, scale(rest, 1. / self.mass()));
                self.books.water = add(self.books.water, rest);
            }
        }
        if let Some((at, normal, force)) = self.laid.take() {
            let load = dot(force, normal).abs() / dt;
            let mut contact = Contact {
                point: at,
                normal,
                forward: [normal[1], -normal[0], 0.],
                impulse: force,
                moment: std::mem::take(&mut self.laid_turn),
                normal_load: load,
                pressure: load / (BACK[0] * BACK[1]),
                length: BACK[0],
                width: BACK[1],
                dt,
                ..Contact::default()
            };
            if normal[1] > 0.5
                && let Some((_, spin)) = self.tumbles()
            {
                // A rolling body can be at rest at its support even while
                // the hips move. Report the velocity at the print.
                let speed = add(self.velocity, cross(spin, sub(at, self.hip)));
                let along = unit_or(contact.forward, X);
                contact.slip_speed = dot(speed, along);
                contact.lateral_speed = dot(speed, cross(normal, along));
            }
            // Whoever leans on a wall touches it with their side.
            if normal[1] > 0.5 {
                ground.apply_shape(contact, &BACK_SIDE);
            } else {
                ground.apply(contact);
            }
        }
    }

    // The waterline under the hips can be different, or absent, at the
    // leading boot. Interpolate the signed gap at each end of its swing
    // segment. Toe-off and the middle of a submerged stroke are distinct.
    fn boot_crossing(
        &self,
        ground: &dyn Ground,
        i: usize,
        (was, gone): (Vec3, f64),
        elapsed: f64,
        h: f64,
    ) -> Option<BootWater> {
        let f = &self.feet[i];
        if f.at == was {
            return None;
        }
        let surface = |[x, _, z]: Vec3| water::surface(ground, &ground.sample(x, z), x, z);
        let delta = sub(f.at, was);
        let mut before = surface(was);
        let mut after = surface(f.at);
        let motion = match (
            before.depth > 0. && was[1] < before.top,
            after.depth > 0. && f.at[1] < after.top,
        ) {
            (false, true) => BootMotion::Enter,
            (true, false) => BootMotion::Leave,
            (true, true) if gone < 0.5 && f.gone >= 0.5 => BootMotion::Stride,
            _ => return None,
        };
        // Clip to the wet side before solving for the surface. A dry
        // bed flush with the sole has zero gap but no water to displace.
        // Only a crossing at the shore needs the extra ground samples.
        let mut lo = 0.;
        let mut hi = 1.;
        if before.depth <= 0. || after.depth <= 0. {
            let (mut dry, mut wet, edge) = if before.depth <= 0. {
                (0., 1., after)
            } else {
                (1., 0., before)
            };
            let mut shore = edge;
            for _ in 0..12 {
                let mid = 0.5 * (dry + wet);
                let water = surface(add(was, scale(delta, mid)));
                if water.depth > 0. {
                    wet = mid;
                    shore = water;
                } else {
                    dry = mid;
                }
            }
            if before.depth <= 0. {
                (lo, before) = (wet, shore);
            } else {
                (hi, after) = (wet, shore);
            }
        }
        let start = was[1] + delta[1] * lo - before.top;
        let end = f.at[1] - delta[1] * (1. - hi) - after.top;
        let part = match motion {
            BootMotion::Stride => (0.5 - gone) / (f.gone - gone),
            BootMotion::Enter if start <= 0. => 0.,
            BootMotion::Leave if end <= 0. => 1.,
            _ => start / (start - end),
        };
        let fraction = lo + (hi - lo) * part;
        let blend = |a: f64, b: f64| a + (b - a) * part;
        let depth = blend(before.depth, after.depth);
        let mut at = add(was, scale(delta, fraction));
        at[1] = blend(before.top, after.top);
        let mut velocity = scale(delta, 1. / h);
        velocity[0] -= blend(before.flow[0], after.flow[0]);
        if hi > lo {
            // A slope of the water adds to the way down. What is steeper than
            // one in one is a front that they walk into, and counts as that.
            let wet = hi - lo;
            let run = wet * delta[0].hypot(delta[2]);
            velocity[1] -= (after.top - before.top).clamp(-run, run) / (wet * h);
        }
        velocity[2] -= blend(before.flow[1], after.flow[1]);
        let area = boot_area(velocity);
        let spray = match motion {
            BootMotion::Enter => oxel_hydro::spray(norm(velocity), area, self.gravity),
            _ => 0.,
        };
        Some(BootWater {
            spray: spray * FRAC_1_SQRT_2,
            foot: i,
            at: self.origin.translated(at),
            when: elapsed + fraction * h,
            velocity,
            area,
            depth,
            motion,
        })
    }

    /// Boots that come down into water. They throw it up as hands and feet of swimmers do.
    fn wet_feet(&mut self, ground: &dyn Ground, was: [(Vec3, f64); 2], elapsed: f64, h: f64) {
        for (i, from) in was.into_iter().enumerate() {
            if let Some(hit) = self.boot_crossing(ground, i, from, elapsed, h)
                && let Some(slot) = self.boot_water.iter_mut().find(|s| s.is_none())
            {
                *slot = Some(hit);
            }
        }
        // Keep the same minimum depth and bulk flow for the solver's jet.
        const HOLDS: f64 = 1.05;
        if self.wet.depth < 0.005 {
            return;
        }
        let flow = [self.wet.flow[0], 0., self.wet.flow[1]];
        for (i, (was, _)) in was.into_iter().enumerate() {
            let f = &self.feet[i];
            let velocity = sub(scale(sub(f.at, was), 1. / h), flow);
            let speed = norm(velocity);
            let area = boot_area(velocity);
            let wet = ((self.wet.top - f.at[1]) / HIGH).clamp(0., 1.);
            let [x, z] = heading(f.yaw);
            let edge = Edge {
                at: sub(f.at, self.hip),
                velocity,
                long: [x, 0., z],
                shadow: area,
                opens: area,
                wet,
                drag: 0.5 * water::WATER * HOLDS * area * wet * speed * speed,
            };
            self.breaks[i + 2].go(&edge, self.hip, self.gravity, h);
        }
    }

    /// Air goes under behind the hands and feet that break the surface, and water flies
    /// up from both sides of them. They have paid for that with their drag.
    fn splash(&mut self, ground: &mut dyn Ground, dt: f64) {
        let flow = [self.wet.flow[0], 0., self.wet.flow[1]];
        for (i, b) in self.breaks.into_iter().enumerate() {
            if b.air > 0. {
                let [at, velocity] = b.left.map(|v| scale(v, 1. / b.air));
                // By assumption the water behind it goes half as fast.
                ground.breathe(at, add(flow, scale(velocity, 0.5)), b.air, 0.);
            }
            if b.thrown <= 0. {
                continue;
            }
            let [mut at, long] = b.from.map(|v| scale(v, 1. / b.thrown));
            at[1] = self.wet.top;
            let (wide, up) = (b.wide / b.thrown, b.up / b.thrown);
            let along = unit_or([long[0], 0., long[2]], X);
            for left in [false, true] {
                let out = scale(cross(Y, along), if left { 1. } else { -1. });
                let lip = LIPS | ((self.prints as u32) << 3) | (2 * i as u32) | u32::from(left);
                let gone = ground.peel(&Jet {
                    at: add(at, scale(out, wide)),
                    edge: scale(along, 2. * wide),
                    edge_velocity: flow,
                    // Outwards as fast as up, by assumption.
                    velocity: add(flow, scale(add(out, Y), up * FRAC_1_SQRT_2)),
                    volume: 0.5 * b.thrown,
                    thick: 0.5 * b.thrown / (2. * wide * up * dt),
                    from: add(at, scale(out, 0.5 * wide)),
                    across: scale(out, wide),
                    dt,
                    seed: self.ticks.wrapping_mul(0x9e37_79b9) ^ lip,
                    lip,
                    step: self.ticks,
                    ..Jet::default()
                });
                // The air has it now, until it lands.
                let gave = if self.floating {
                    &mut self.washed[i + 1].1
                } else {
                    &mut self.stirred
                };
                *gave = sub(*gave, [gone[0], 0., gone[2]]);
            }
        }
        self.splash_down(ground, flow, dt);
    }

    fn splash_down(&mut self, ground: &mut dyn Ground, flow: Vec3, dt: f64) {
        let body = self.body_entry;
        if body.air > 0. {
            let [at, velocity] = body.left.map(|v| scale(v, 1. / body.air));
            ground.breathe(at, add(flow, scale(velocity, 0.5)), body.air, 0.);
        }
        if body.thrown > 0. {
            let [mut at, _] = body.from.map(|v| scale(v, 1. / body.thrown));
            at[1] = self.wet.top;
            let (wide, up) = (body.wide / body.thrown, body.up / body.thrown);
            let edge_len = 0.5 * PI * wide;
            let each = 0.25 * body.thrown;
            // A separate range from the two lips of each hand and foot.
            for (k, out) in [X, Z, scale(X, -1.), scale(Z, -1.)].into_iter().enumerate() {
                let along = cross(Y, out);
                let lip = (2 * LIPS) | ((self.prints as u32) << 2) | k as u32;
                let gone = ground.peel(&Jet {
                    at: add(at, scale(out, wide)),
                    edge: scale(along, edge_len),
                    edge_velocity: flow,
                    velocity: add(flow, scale(add(out, Y), up * FRAC_1_SQRT_2)),
                    volume: each,
                    thick: each / (edge_len * up * dt).max(1e-9),
                    from: add(at, scale(out, 0.5 * wide)),
                    across: scale(out, wide),
                    dt,
                    seed: self.ticks.wrapping_mul(0x9e37_79b9) ^ lip,
                    lip,
                    step: self.ticks,
                    ..Jet::default()
                });
                self.stirred = sub(self.stirred, [gone[0], 0., gone[2]]);
            }
        }
        let [impulse, energy, area] = self.plunge;
        if impulse > 0. && self.wet.depth > 0.05 {
            let radius = (area / PI).sqrt().clamp(0.25, 0.75);
            if energy > 0. {
                let at = [self.hip[0], self.wet.top, self.hip[2]];
                ground.froth(
                    at,
                    at,
                    radius,
                    oxel_ground::foam::broken_under(
                        energy,
                        radius.min(self.wet.depth.max(0.1)),
                        self.gravity,
                    ),
                );
            }
            if let Some(waves) = ground.waves() {
                let cell = oxel_ground::swell::CELLS[0];
                let loc = self.origin.translated([self.hip[0], 0., self.hip[2]]);
                let [(cx, fx), (cz, fz)] = oxel_ground::swell::cell(loc);
                let sigma = (0.5 * radius).max(cell);
                const HALF: i128 = 3;
                const SIDE: usize = (2 * HALF + 1) as usize;
                let mut weights = [0.0_f64; SIDE * SIDE];
                let mut sum = 0.0_f64;
                for dz in -HALF..=HALF {
                    for dx in -HALF..=HALF {
                        let rx = (dx as f64 + 0.5 - fx) * cell;
                        let rz = (dz as f64 + 0.5 - fz) * cell;
                        let w = (-(rx * rx + rz * rz) / (2. * sigma * sigma)).exp();
                        let idx = ((dz + HALF) as usize) * SIDE + ((dx + HALF) as usize);
                        weights[idx] = w;
                        sum += w;
                    }
                }
                if sum > 0. {
                    // Downward water-entry impulse J_y (N s) shifts surface velocity
                    // potential by -J_y / (rho * cell^2) (Cauchy-Poisson / Kranzer & Keller 1959).
                    let factor = -impulse / (water::WATER * cell * cell * sum);
                    let cells: [[f32; 2]; SIDE * SIDE] = weights.map(|w| [0., (w * factor) as f32]);
                    waves.give(&oxel_ground::swell::Gift {
                        chart: loc.chart,
                        corner: [cx - HALF, cz - HALF],
                        size: [SIDE; 2],
                        cells: &cells,
                    });
                }
            }
        }
    }

    /// Breath, and what the ground and the water took per metre.
    fn tire(&mut self, speed: f64, dt: f64) {
        if self.gone > 1. {
            self.books.ground += self.crushed;
            let step = std::mem::take(&mut self.crushed) / std::mem::take(&mut self.gone);
            let chose = self.wish[0].hypot(self.wish[1]);
            // One step into a hole, or the first after a run, says little about the way.
            let known = self.way.drag * self.build.mass * self.covers(chose);
            let [a, b] = self.took.unwrap_or([known; 2]);
            self.took = Some([b, step]);
            let step = a.min(b).max(a.max(b).min(step));
            let drag = step / (self.build.mass * self.covers(chose));
            // Steps on the way to a pace push harder than those that hold it.
            let near = (speed / chose.max(0.3)).min(1.).powi(2);
            self.way.drag += (drag - self.way.drag) * self.effort.tires.learns * near;
        } else if speed < 0.05 {
            self.crushed = 0.;
        }
        let (blow, wade, _) = self.around();
        // The reference paces are outdoors. Charge the extra work against
        // a headwind, without charging for still air a second time.
        let v = sub(self.velocity, self.carried);
        let speed_over_ground = v[0].hypot(v[2]);
        let wind = -(blow[0] * v[0] + blow[2] * v[2]) / speed_over_ground.max(0.1);
        let extra = (wind - 0.5 * self.air * 0.60 * speed_over_ground.powi(2)).max(0.);
        let along = extra - (wade[0] * v[0] + wade[2] * v[2]) / speed_over_ground.max(0.1);
        self.wading += (along.max(0.) - self.wading) * -(-dt / 0.5).exp_m1();
        // Each step takes as much on the way to that pace and on the way to a stop.
        let chose = self.wish[0].hypot(self.wish[1]);
        let step = self.way.drag * self.covers(chose);
        let way = Way {
            drag: step / self.covers(speed) + self.wading / self.build.mass,
            ..self.way
        };
        let work = std::mem::take(&mut self.muscle_work);
        let power = if self.lies() || work > 0. {
            self.effort.standing + work / (self.build.mass * dt * effort::MUSCLE)
        } else if self.floating {
            let [x, z] = [0, 1].map(|k| self.velocity[2 * k] - self.wet.flow[k]);
            effort::swimming_with(x.hypot(z), self.swim.flat, &self.effort)
        } else if self.run {
            effort::running_with(speed, way, &self.effort)
        } else {
            effort::walking_with(speed, way, &self.effort)
        };
        self.books.burned += power * self.build.mass * dt;
        self.wind_left.spend_with(power, dt, &self.effort);
        self.exertion.advance(self.wind_left, &self.effort, dt);
    }

    pub(crate) fn lay(&mut self, at: Vec3, normal: Vec3, back: Vec3) {
        let (was, before) = self.laid.map_or((at, [0.; 3]), |l| (l.0, l.2));
        // The same moment as before about the new place.
        self.laid_turn = add(self.laid_turn, cross(sub(was, at), before));
        self.laid = Some((at, normal, add(before, back)));
    }

    /// Do not walk into walls: of the ground, or of a deck.
    pub(crate) fn collide(&mut self, ground: &dyn Ground, ahead: f64, h: f64) {
        let v = sub(self.velocity, self.carried);
        let fast = v[0].hypot(v[2]);
        // The head of a swimmer comes first, and nobody steps up there.
        let (base, reach) = match self.floating {
            true => (self.hip[1] - 0.5, 0.26 + 0.6 * self.swim.tilt.sin().max(0.)),
            false => (
                self.hip[1] - if self.fall.is_some() { 0.1 } else { STAND },
                0.26,
            ),
        };
        if fast > 1e-3 {
            let dir = [v[0] / fast, v[2] / fast];
            let at = [self.hip[0] + reach * dir[0], self.hip[2] + reach * dir[1]];
            let top = ground.height(at[0], at[1]);
            if top > base + 0.75 {
                // Out along the way down, sideways motion stays.
                let s = ground.sample(at[0], at[1]);
                let slope = [s.normal[0], s.normal[2]];
                let steep = slope[0].hypot(slope[1]);
                if steep > 0.05 {
                    let n = slope.map(|v| v / steep);
                    let into = -(v[0] * n[0] + v[2] * n[1]);
                    if into > 0. {
                        let j = scale([n[0], 0., n[1]], into * self.mass());
                        self.velocity = add(self.velocity, scale(j, 1. / self.mass()));
                        self.hip = add(self.hip, scale([n[0], 0., n[1]], into * h));
                        self.books.feet = add(self.books.feet, j);
                        self.lay([at[0], base + 0.8, at[1]], [n[0], 0., n[1]], scale(j, -1.));
                    }
                }
            }
        }
        for i in 0..self.decks.len() {
            let (clears, tall) = if self.mount.is_some() && self.spring.is_none_or(|s| s.speed > 0.)
            {
                (self.hip[1] - 0.21, 0.93)
            } else {
                (base + self.habit.step_up, 1.1)
            };
            let low = [self.hip[0], clears, self.hip[2]];
            let Some(out) = self.decks[i].aside(low, 0.2, tall, self.origin, ahead) else {
                continue;
            };
            let deep = norm(out);
            let n = scale(out, 1. / deep.max(1e-9));
            let arm = sub(low, self.decks[i].world([0.; 3], self.origin, ahead));
            let into = -dot(sub(self.velocity, self.decks[i].velocity_at(arm)), n);
            self.hip = add(self.hip, scale(out, (10. * h).min(1.)));
            if into > 0. {
                let j = scale(n, into * self.mass());
                self.velocity = add(self.velocity, scale(n, into));
                self.books.feet = add(self.books.feet, j);
                self.decks[i].push(low, scale(j, -1.), self.origin, ahead);
            }
        }
    }
}

#[cfg(test)]
mod boots {
    use super::*;

    #[test]
    fn a_working_stance_moves_the_foot_off_its_mark() {
        let mut p = Person::new(Location::ZERO, 0.);
        p.stance = Some([[0.15, 0., 0.07], [-0.15, 0., -0.07]].map(|x| p.origin.translated(x)));
        p.feet[0].at = [0.15, 0., 0.13];
        p.feet[1].at = [-0.15, 0., -0.07];
        let marks = p.stance.unwrap();
        for f in &mut p.feet {
            f.down = true;
        }
        assert_eq!(p.apart(), Some(0));
        assert!(!p.planted(marks, 0.));
        p.feet[0].at[2] = 0.119;
        assert_eq!(p.apart(), Some(0));
        assert!(!p.planted(marks, 0.));
        p.feet[0].at[2] = 0.07;
        p.feet[0].yaw = 0.56;
        assert_eq!(p.apart(), Some(0));
        assert!(!p.planted(marks, 0.));
        p.feet[0].yaw = 0.;
        assert_eq!(p.apart(), None);
        assert!(p.planted(marks, 0.));
    }

    // A wet strip apart from the hips. Its surface rises 5 cm along x.
    struct Strip(f64);
    impl Ground for Strip {
        fn sample(&self, x: f64, _: f64) -> oxel_systems::ground::Surface {
            let depth = if x > 0.5 { self.0 } else { 0. };
            oxel_systems::ground::Surface {
                height: 0.4 + 0.05 * (x - 1.) - depth,
                water_depth: depth,
                water_velocity: [0.3, -0.4],
                ..Default::default()
            }
        }
    }
    /// Move one sole through a known waterline with the hips still.
    /// The crossing falls strictly inside a leg substep at every rate.
    #[test]
    fn the_sole_crosses_at_the_same_instant_at_each_step_rate() {
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            let steps = (dt * 240_f64).ceil() as usize;
            let h = dt / steps as f64;
            for (normal, depth) in [(-1.7, 0.4), (1.7, 0.4), (1.7, 0.003)] {
                let mut p = Person::new(Location::ZERO, 0.);
                let ground = Strip(depth);
                let time = 0.07313;
                let sole = |t: f64| {
                    [
                        1. + 0.7 * t,
                        0.4 + 0.035 * t + normal * (t - time),
                        2. - 0.2 * t,
                    ]
                };
                p.feet[0].at = sole(0.);
                for k in 0..(hz / 5) {
                    let start = f64::from(k) * dt;
                    for n in 0..steps {
                        let ahead = n as f64 * h;
                        let was = p.feet.map(|f| (f.at, f.gone));
                        p.feet[0].at = sole(start + ahead + h);
                        p.wet_feet(&ground, was, ahead, h);
                    }
                    let hits = p.boot_water().collect::<Vec<_>>();
                    if (start..start + dt).contains(&time) {
                        assert_eq!(hits.len(), 1);
                        let hit = hits[0];
                        assert_eq!(hit.foot, 0);
                        assert_eq!(
                            hit.motion,
                            if normal < 0. {
                                BootMotion::Enter
                            } else {
                                BootMotion::Leave
                            }
                        );
                        assert_eq!(hit.depth, depth);
                        assert!((start + hit.when - time).abs() < 1e-10);
                        assert!(norm(sub(hit.at.relative_to(p.origin), sole(time))) < 1e-10);
                        assert!(norm(sub(hit.velocity, [0.4, normal, 0.2])) < 1e-10);
                        assert_eq!(p.velocity, [0.; 3]);
                    } else {
                        assert!(hits.is_empty());
                    }
                    p.boot_water = Default::default();
                }
            }
        }
    }

    // A level shore with a sharp change in depth. Either slide in at
    // bed level or step over the lip and meet the surface a little later.
    struct Shore(f64);
    impl Ground for Shore {
        fn sample(&self, x: f64, _: f64) -> oxel_systems::ground::Surface {
            oxel_systems::ground::Surface {
                water_depth: if x > 0.5 { self.0 } else { 0. },
                water_velocity: [0.3, -0.4],
                ..Default::default()
            }
        }
    }

    #[test]
    fn a_level_sole_crosses_the_shore_once_each_way() {
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            let steps = (dt * 240_f64).ceil() as usize;
            let h = dt / steps as f64;
            for depth in [0.03, 0.20] {
                for direction in [1., -1.] {
                    for raised in [false, true] {
                        let mut p = Person::new(Location::ZERO, 0.);
                        let ground = Shore(depth);
                        let time = 0.07313;
                        let speed = 1.25 * direction;
                        let vertical = if raised { -direction } else { 0. };
                        let place = if raised { 0.500125 } else { 0.5 };
                        let sole = |t: f64| {
                            [
                                place + speed * (t - time),
                                if raised {
                                    depth + vertical * (t - time)
                                } else {
                                    0.
                                },
                                0.,
                            ]
                        };
                        p.feet[0].at = sole(0.);
                        let mut count = 0;
                        for frame in 0..hz / 6 {
                            let start = f64::from(frame) * dt;
                            for n in 0..steps {
                                let was = p.feet.map(|f| (f.at, f.gone));
                                let ahead = n as f64 * h;
                                p.feet[0].at = sole(start + ahead + h);
                                p.wet_feet(&ground, was, ahead, h);
                            }
                            for hit in p.boot_water() {
                                count += 1;
                                assert_eq!(hit.foot, 0);
                                assert_eq!(hit.depth, depth);
                                assert!((start + hit.when - time).abs() < 2e-6);
                                assert!(
                                    norm(sub(hit.at.relative_to(p.origin), [place, depth, 0.]))
                                        < 3e-6
                                );
                                assert!(
                                    norm(sub(hit.velocity, [speed - 0.3, vertical, 0.4])) < 1e-9
                                );
                                assert!(hit.area > 0.);
                                // The hips are still over dry land. The boot splashes all the same.
                                assert_eq!(hit.spray > 0., direction > 0.);
                                assert_eq!(
                                    hit.motion,
                                    if direction > 0. {
                                        BootMotion::Enter
                                    } else {
                                        BootMotion::Leave
                                    }
                                );
                            }
                            p.boot_water = Default::default();
                        }
                        assert_eq!(
                            count, 1,
                            "{hz} Hz, {depth} m, direction {direction}, raised {raised}"
                        );
                    }
                }
            }
        }
    }
}
